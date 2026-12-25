mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::approval_decline_texts;
use raktar_app::composer_host::SendMessageCall;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{
    CheckRequestInput, ConnectionState, CreateProjectInput, CreateThreadInput,
    LocalAgentSettingsUpdate, MessageDelivery, PermissionMode, SendMessageInput, WorkStyle,
};
use serde_json::Value;
use support::composer;

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const AGENT_LOG_FILE: &str = "agent.log";
const SECOND_GATE_FILE: &str = "second-request.go";
const PROVIDER_ID: &str = "local-acp";
const PROJECT_ID: &str = "project-proof-a17";
const THREAD_ID: &str = "thread-proof-a17";
const FIRST_MESSAGE_ID: &str = "message-start";
const FIRST_MESSAGE_TEXT: &str = "start";
const STEER_TEXT: &str = "Take a new direction";
const FIRST_REQUEST_JSON_ID: &str = "1001";
const SECOND_REQUEST_JSON_ID: &str = "1002";
const FIRST_DETAIL: &str = "echo first";
const SECOND_DETAIL: &str = "echo second";
const CARD_TITLE: &str = "Command approval request";
const ALLOW_ONCE_MARKER: &str = "allow-once";
const STATUS_CANCELLED: &str = "cancelled";
const STATUS_COMPLETED: &str = "completed";

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-proof-a17-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("could not remove temp home: {error}");
        }
    }
}

#[derive(Clone)]
struct SharedShell {
    inner: Arc<Mutex<Option<ShellHandle>>>,
}

impl SharedShell {
    fn new(handle: ShellHandle) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Some(handle))),
        }
    }

    fn with<R>(&self, action: impl FnOnce(&ShellHandle) -> R) -> R {
        let guard = self.inner.lock().expect("shell lock");
        let handle = guard.as_ref().expect("shell still running");
        action(handle)
    }

    fn shutdown(&self) {
        let handle = self.inner.lock().expect("shell lock").take();
        if let Some(handle) = handle {
            handle.shutdown().expect("shutdown shell");
        }
    }
}

impl ApprovalAnswerPort for SharedShell {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.with(|handle| {
            handle
                .start_approval_answer(call.command_id, call.input)
                .map_err(|error| error.message().to_string())
        })
    }
}

impl SendMessageCall for SharedShell {
    fn start_send_message(&self, command_id: String, input: SendMessageInput) {
        self.with(|handle| {
            handle
                .start_send_message(command_id, input)
                .expect("start send message");
        });
    }
}

struct ShellGuard {
    shell: SharedShell,
}

impl Drop for ShellGuard {
    fn drop(&mut self) {
        self.shell.shutdown();
    }
}

struct Harness {
    _home: TempHome,
    _guard: ShellGuard,
    shell: SharedShell,
    log_path: PathBuf,
    gate_path: PathBuf,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    started: Instant,
    environment_id: String,
    latest_projection: Option<Value>,
    held_events: Vec<ShellEvent>,
}

fn agent_binary() -> PathBuf {
    support::find_fake_agent_binary()
}

fn wait_event(
    shell: &SharedShell,
    buffer: &mut Vec<ShellEvent>,
    mut done: impl FnMut(&ShellEvent) -> bool,
) -> ShellEvent {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        shell.with(|handle| buffer.extend(handle.drain_events()));
        if let Some(event) = buffer.iter().find(|event| done(event)) {
            return event.clone();
        }
        assert!(Instant::now() < deadline, "server event did not arrive");
        thread::sleep(POLL_STEP);
    }
}

fn update_agent_settings(
    shell: &SharedShell,
    events: &mut Vec<ShellEvent>,
    log_path: &Path,
    gate_path: &Path,
) {
    let agent_path = agent_binary().to_string_lossy().into_owned();
    let log_text = log_path.to_string_lossy().into_owned();
    let gate_text = gate_path.to_string_lossy().into_owned();
    shell.with(|handle| {
        handle
            .start_local_agent_settings_update(
                "cmd-settings".to_string(),
                LocalAgentSettingsUpdate {
                    enabled: true,
                    display_name: Some("Two approval agent".to_string()),
                    executable: agent_path,
                    arguments: vec![
                        "--turn-script".to_string(),
                        "two-approvals".to_string(),
                        "--request-log".to_string(),
                        log_text,
                        "--second-wait-for".to_string(),
                        gate_text,
                    ],
                    environment_variables: Vec::new(),
                },
            )
            .expect("start settings update");
    });
    wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::LocalAgentSettingsUpdate { command_id, result }
                if command_id == "cmd-settings" && result.is_ok()
        )
    });
}

fn configure_agent(
    shell: &SharedShell,
    events: &mut Vec<ShellEvent>,
    log_path: &Path,
    gate_path: &Path,
) -> String {
    update_agent_settings(shell, events, log_path, gate_path);
    shell.with(|handle| {
        handle
            .request_check(
                "cmd-check".to_string(),
                CheckRequestInput {
                    provider_id: Some(PROVIDER_ID.to_string()),
                },
            )
            .expect("request check");
    });
    let ShellEvent::CheckRequest {
        result: Ok(reply), ..
    } = wait_event(
        shell,
        events,
        |event| matches!(event, ShellEvent::CheckRequest { command_id, result } if command_id == "cmd-check" && result.is_ok()),
    )
    else {
        unreachable!("check reply");
    };
    reply
        .provider_records
        .iter()
        .find(|record| record.provider_id == PROVIDER_ID)
        .and_then(|record| record.models.first())
        .map(|model| model.id.clone())
        .unwrap_or_else(|| "default".to_string())
}

fn create_project(shell: &SharedShell, events: &mut Vec<ShellEvent>, workspace: &Path) {
    shell.with(|handle| {
        handle
            .start_project_create(
                "cmd-project".to_string(),
                CreateProjectInput {
                    project_id: PROJECT_ID.to_string(),
                    title: "Project".to_string(),
                    workspace_root: workspace.to_string_lossy().into_owned(),
                    create_folder: true,
                },
            )
            .expect("start project");
    });
    wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::ProjectCreate { command_id, result }
                if command_id == "cmd-project" && result.is_ok()
        )
    });
}

fn create_project_and_thread(
    shell: &SharedShell,
    events: &mut Vec<ShellEvent>,
    workspace: &Path,
    model: String,
) {
    create_project(shell, events, workspace);
    shell.with(|handle| {
        handle
            .start_create_thread(
                "cmd-thread".to_string(),
                CreateThreadInput {
                    thread_id: Some(THREAD_ID.to_string()),
                    project_id: PROJECT_ID.to_string(),
                    title: "Approval thread".to_string(),
                    provider_id: PROVIDER_ID.to_string(),
                    model,
                    permission_mode: PermissionMode::AskFirst,
                    work_style: WorkStyle::NormalWork,
                    first_message: None,
                },
            )
            .expect("start thread");
    });
    wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::CreateThread { command_id, result }
                if command_id == "cmd-thread" && result.is_ok()
        )
    });
    shell.with(|handle| {
        handle
            .set_thread(Some(THREAD_ID.to_string()))
            .expect("subscribe thread");
    });
}

fn open_test_window(
    cx: &mut TestAppContext,
    state_home: &Path,
) -> (AnyWindowHandle, VisualTestContext) {
    let store = FileStateStore::new(state_home);
    let placement = initial_placement(None, None, None, &[]);
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    composer::with_main_view(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (window, visual)
}

fn spawn_connected_shell(home: &Path) -> (SharedShell, Vec<ShellEvent>, String) {
    let binary = find_server_binary().expect("find server binary");
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(home.to_path_buf()), binary)
            .expect("create launcher");
    let mut local_shell = LocalConnectionShell::new(launcher);
    local_shell.start(Duration::ZERO).expect("start shell");
    let handle = ShellHandle::spawn(local_shell, Instant::now()).expect("spawn shell worker");
    let shell = SharedShell::new(handle);
    let mut events = Vec::new();
    let ShellEvent::Snapshot(snapshot) = wait_event(
        &shell,
        &mut events,
        |event| matches!(event, ShellEvent::Snapshot(s) if s.view.state == ConnectionState::Connected),
    ) else {
        unreachable!("connected snapshot");
    };
    let environment_id = snapshot
        .view
        .identity
        .clone()
        .expect("environment identity");
    (shell, events, environment_id)
}

fn start_harness(cx: &mut TestAppContext, name: &str) -> (Harness, String) {
    let home = TempHome::new(name);
    let log_path = home.path().join(AGENT_LOG_FILE);
    let gate_path = home.path().join(SECOND_GATE_FILE);
    let (shell, mut events, environment_id) = spawn_connected_shell(home.path());
    let guard = ShellGuard {
        shell: shell.clone(),
    };
    let model = configure_agent(&shell, &mut events, &log_path, &gate_path);
    create_project_and_thread(&shell, &mut events, &home.path().join("workspace"), model);
    let (window, visual) = open_test_window(cx, home.path());
    let mut harness = Harness {
        _home: home,
        _guard: guard,
        shell,
        log_path,
        gate_path,
        window,
        visual,
        started: Instant::now(),
        environment_id,
        latest_projection: None,
        held_events: Vec::new(),
    };
    harness.install_ports_and_open_thread(events);
    let first_id = harness.send_start_and_wait_first_card();
    (harness, first_id)
}

impl Harness {
    fn install_ports_and_open_thread(&mut self, initial_events: Vec<ShellEvent>) {
        let port = Box::new(self.shell.clone());
        let send_call = Arc::new(self.shell.clone());
        let route = Route::Thread {
            environment_id: self.environment_id.clone(),
            thread_id: THREAD_ID.to_string(),
        };
        let now = self.started.elapsed();
        let (thread_events, other_events): (Vec<_>, Vec<_>) = initial_events
            .into_iter()
            .partition(|event| matches!(event, ShellEvent::Thread(_)));
        for event in &thread_events {
            self.record_thread_projection(event);
        }
        composer::with_main_view(&mut self.visual, self.window, |view, window, cx| {
            view.set_timeline_answer_port(port, cx);
            view.set_send_call(send_call);
            for event in other_events {
                view.apply_shell_event(event, now, cx);
            }
            view.open_route(route, window, cx);
            for event in thread_events {
                view.apply_shell_event(event, now, cx);
            }
            view.poll_at(now, cx);
        });
        support::draw(&mut self.visual);
        support::activate(&mut self.visual);
        support::draw(&mut self.visual);
    }

    fn record_thread_projection(&mut self, event: &ShellEvent) {
        if let ShellEvent::Thread(Some(data)) = event
            && data.thread_id == THREAD_ID
            && let Some(content) = data.content()
        {
            self.latest_projection = Some(content.clone());
        }
    }

    fn pump_once(&mut self) {
        let events = self.shell.with(ShellHandle::drain_events);
        self.apply_events(events);
    }

    fn pump_withholding_request(&mut self, withheld_id: &str) {
        self.shell
            .with(|handle| self.held_events.extend(handle.drain_events()));
        let queued = std::mem::take(&mut self.held_events);
        let (withheld, deliver): (Vec<_>, Vec<_>) = queued
            .into_iter()
            .partition(|event| event_has_pending_request(event, withheld_id));
        self.held_events = withheld;
        self.apply_events(deliver);
    }

    fn apply_events(&mut self, events: Vec<ShellEvent>) {
        let now = self.started.elapsed();
        for event in &events {
            self.record_thread_projection(event);
        }
        composer::with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            for event in events {
                view.apply_shell_event(event, now, cx);
            }
            view.poll_at(now, cx);
        });
        support::draw(&mut self.visual);
    }

    fn wait_pumped(&mut self, label: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            self.pump_once();
            if done(self) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {label}");
            thread::sleep(POLL_STEP);
        }
    }

    fn wait_pumped_withholding(
        &mut self,
        withheld_id: &str,
        label: &str,
        mut done: impl FnMut(&mut Self) -> bool,
    ) {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            self.pump_withholding_request(withheld_id);
            if done(self) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {label}");
            thread::sleep(POLL_STEP);
        }
    }

    fn send_start_and_wait_first_card(&mut self) -> String {
        self.shell.with(|handle| {
            handle
                .start_send_message(
                    "cmd-start".to_string(),
                    SendMessageInput {
                        thread_id: THREAD_ID.to_string(),
                        message_id: FIRST_MESSAGE_ID.to_string(),
                        text: FIRST_MESSAGE_TEXT.to_string(),
                        delivery: MessageDelivery::Automatic,
                    },
                )
                .expect("send start message");
        });
        let mut first_id = None;
        self.wait_pumped("single visible approval card and note", |harness| {
            let Some(id) = harness
                .latest_projection
                .as_ref()
                .and_then(only_first_pending_id)
            else {
                return false;
            };
            let has_note = harness
                .visual
                .debug_bounds(approval_decline_texts::COMPOSER_APPROVAL_NOTE_ID)
                .is_some();
            if !has_note {
                return false;
            }
            let tree = support::a11y_tree(&mut harness.visual);
            if tree.matches(CARD_TITLE).count() != 1
                || !tree.contains(approval_decline_texts::COMPOSER_APPROVAL_NOTE_ONE)
            {
                return false;
            }
            first_id = Some(id);
            true
        });
        first_id.expect("first pending request id")
    }

    fn release_second_request_and_wait_buffered(&mut self, first_id: &str) -> String {
        fs::write(&self.gate_path, b"go").expect("release second request gate");
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            self.shell
                .with(|handle| self.held_events.extend(handle.drain_events()));
            if let Some((seen_first, second)) = buffered_two_pending_ids(&self.held_events) {
                assert_eq!(seen_first, first_id);
                return second;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for server to emit both pending requests"
            );
            thread::sleep(POLL_STEP);
        }
    }

    fn focus_composer(&mut self) {
        composer::with_main_view(&mut self.visual, self.window, |view, window, cx| {
            if let Some(composer_view) = view.composer_view() {
                let focus = composer_view.read_with(cx, |composer, cx| composer.focus_handle(cx));
                window.focus(&focus, cx);
            }
        });
        support::draw(&mut self.visual);
    }

    fn type_and_send(&mut self, text: &str) {
        self.focus_composer();
        self.visual.simulate_input(text);
        support::draw(&mut self.visual);
        support::press(&mut self.visual, "enter");
        support::draw(&mut self.visual);
    }

    fn log_lines(&self) -> Vec<String> {
        fs::read_to_string(&self.log_path)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn shutdown(self) {
        self.shell.shutdown();
    }
}

fn event_has_pending_request(event: &ShellEvent, request_id: &str) -> bool {
    let ShellEvent::Thread(Some(data)) = event else {
        return false;
    };
    if data.thread_id != THREAD_ID {
        return false;
    }
    data.content()
        .is_some_and(|content| has_pending_request(content, request_id))
}

fn has_pending_request(projection: &Value, request_id: &str) -> bool {
    projection
        .get("pending_requests")
        .and_then(Value::as_array)
        .is_some_and(|pending| {
            pending
                .iter()
                .any(|entry| entry.get("request_id").and_then(Value::as_str) == Some(request_id))
        })
}

fn buffered_two_pending_ids(events: &[ShellEvent]) -> Option<(String, String)> {
    events.iter().find_map(|event| {
        let ShellEvent::Thread(Some(data)) = event else {
            return None;
        };
        if data.thread_id != THREAD_ID {
            return None;
        }
        data.content().and_then(two_pending_ids)
    })
}

fn only_first_pending_id(projection: &Value) -> Option<String> {
    if pending_count(projection) != 1 {
        return None;
    }
    if request_id_for_detail(projection, SECOND_DETAIL).is_some() {
        return None;
    }
    let first = request_id_for_detail(projection, FIRST_DETAIL)?;
    has_pending_request(projection, &first).then_some(first)
}

fn two_pending_ids(projection: &Value) -> Option<(String, String)> {
    if pending_count(projection) != 2 {
        return None;
    }
    let first = request_id_for_detail(projection, FIRST_DETAIL)?;
    let second = request_id_for_detail(projection, SECOND_DETAIL)?;
    (has_pending_request(projection, &first) && has_pending_request(projection, &second))
        .then_some((first, second))
}

fn request_id_for_detail(projection: &Value, expected_detail: &str) -> Option<String> {
    projection
        .get("items")?
        .as_array()?
        .iter()
        .find(|item| {
            item.get("type").and_then(Value::as_str) == Some("approval_request")
                && item
                    .get("body")
                    .and_then(|body| body.get("detail"))
                    .and_then(Value::as_str)
                    == Some(expected_detail)
        })
        .and_then(|item| {
            item.get("body")
                .and_then(|body| body.get("request_id"))
                .and_then(Value::as_str)
        })
        .map(str::to_string)
}

fn pending_count(projection: &Value) -> usize {
    projection
        .get("pending_requests")
        .and_then(Value::as_array)
        .map_or(0, Vec::len)
}

fn projection_has_user_text(projection: &Value, text: &str) -> bool {
    projection
        .get("items")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items.iter().any(|item| {
                item.get("type").and_then(Value::as_str) == Some("message")
                    && item
                        .get("body")
                        .and_then(|body| body.get("role"))
                        .and_then(Value::as_str)
                        == Some("user")
                    && item
                        .get("body")
                        .and_then(|body| body.get("text"))
                        .and_then(Value::as_str)
                        == Some(text)
            })
        })
}

fn first_run_completed(projection: &Value) -> bool {
    projection
        .get("runs")
        .and_then(Value::as_array)
        .is_some_and(|runs| {
            runs.iter()
                .any(|run| run.get("status").and_then(Value::as_str) == Some(STATUS_COMPLETED))
        })
}

fn approval_item_status(projection: &Value, request_id: &str) -> Option<String> {
    projection
        .get("items")
        .and_then(Value::as_array)?
        .iter()
        .find(|item| {
            item.get("type").and_then(Value::as_str) == Some("approval_request")
                && item
                    .get("body")
                    .and_then(|body| body.get("request_id"))
                    .and_then(Value::as_str)
                    == Some(request_id)
        })
        .and_then(|item| item.get("status").and_then(Value::as_str))
        .map(str::to_string)
}

fn line_index(lines: &[String], expected: &str) -> usize {
    lines
        .iter()
        .position(|line| line == expected)
        .unwrap_or_else(|| panic!("missing log line {expected} in {lines:?}"))
}

fn assert_a17_log(lines: &[String], expected_prompt: &str) {
    assert!(
        !lines.iter().any(|line| line.contains(ALLOW_ONCE_MARKER)),
        "neither request may be allowed: {lines:?}"
    );
    let start_idx = line_index(lines, &format!("prompt:{FIRST_MESSAGE_TEXT}"));
    let first_answer_idx = line_index(
        lines,
        &format!("answer:{FIRST_REQUEST_JSON_ID}:reject-once"),
    );
    let second_answer_idx =
        line_index(lines, &format!("answer:{SECOND_REQUEST_JSON_ID}:cancelled"));
    let steer_prompt_idx = line_index(lines, expected_prompt);
    assert!(start_idx < first_answer_idx);
    assert!(first_answer_idx < steer_prompt_idx);
    assert!(second_answer_idx < steer_prompt_idx);
}

fn assert_one_card_visible(harness: &mut Harness) {
    let projection = harness
        .latest_projection
        .as_ref()
        .expect("app projection before steer");
    assert_eq!(pending_count(projection), 1);
    assert_eq!(
        support::a11y_tree(&mut harness.visual)
            .matches(CARD_TITLE)
            .count(),
        1
    );
}

#[gpui::test]
fn spec12_a17_02_unseen_second_request_cancelled_on_steer_restart(cx: &mut TestAppContext) {
    let (mut harness, first_id) = start_harness(cx, "a17-02");
    let second_id = harness.release_second_request_and_wait_buffered(&first_id);
    assert_one_card_visible(&mut harness);
    harness.type_and_send(STEER_TEXT);
    let expected_prompt = format!("prompt:{STEER_TEXT}");
    let expected_cancel = format!("answer:{SECOND_REQUEST_JSON_ID}:cancelled");
    harness.wait_pumped_withholding(&second_id, "decline, cancel, and steer turn", |harness| {
        let Some(projection) = harness.latest_projection.as_ref() else {
            return false;
        };
        let lines = harness.log_lines();
        let cleared =
            composer::composer_text(&mut harness.visual, harness.window).as_deref() == Some("");
        pending_count(projection) == 0
            && projection_has_user_text(projection, STEER_TEXT)
            && first_run_completed(projection)
            && lines.iter().any(|line| line == &expected_prompt)
            && lines.iter().any(|line| line == &expected_cancel)
            && cleared
    });
    assert_a17_log(&harness.log_lines(), &expected_prompt);
    let projection = harness
        .latest_projection
        .as_ref()
        .expect("latest projection");
    assert_eq!(
        approval_item_status(projection, &first_id).as_deref(),
        Some(STATUS_CANCELLED)
    );
    assert_eq!(
        approval_item_status(projection, &second_id).as_deref(),
        Some(STATUS_CANCELLED)
    );
    harness.shutdown();
}
