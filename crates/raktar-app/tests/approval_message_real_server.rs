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
    AnswerApprovalRequestInput, ApprovalDecision, CheckRequestInput, ConnectionState,
    CreateProjectInput, CreateThreadInput, LocalAgentSettingsUpdate, MessageDelivery,
    PermissionMode, SendMessageInput, WorkStyle,
};
use serde_json::Value;
use support::composer;

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const AGENT_EXE_STEM: &str = "two_approval_agent";
const AGENT_LOG_FILE: &str = "agent.log";
const PROVIDER_ID: &str = "local-acp";
const PROJECT_ID: &str = "project-approval-real";
const THREAD_ID: &str = "thread-approval-real";
const FIRST_MESSAGE_ID: &str = "message-start";
const FIRST_MESSAGE_TEXT: &str = "start";
const A12_SECOND_TEXT: &str = "Use plan B";
const A13_SECOND_TEXT: &str = "Do not send";
const FIRST_REQUEST_JSON_ID: &str = "1001";
const SECOND_REQUEST_JSON_ID: &str = "1002";
const OTHER_CLIENT_COMMAND_ID: &str = "cmd-other-client-answer";

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-approval-real-{name}-{}-{id}",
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
        let _ = fs::remove_dir_all(&self.path);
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

impl Drop for SharedShell {
    fn drop(&mut self) {
        // Keep the shell alive until all clones drop or shutdown runs.
    }
}

impl ApprovalAnswerPort for SharedShell {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_approval_answer(call.command_id, call.input)
                .map_err(|error| error.message().to_string())
        })
    }
}

impl SendMessageCall for SharedShell {
    fn start_send_message(&self, command_id: String, input: SendMessageInput) {
        self.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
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
    window: AnyWindowHandle,
    visual: VisualTestContext,
    started: Instant,
    environment_id: String,
    latest_projection: Option<Value>,
}

fn agent_binary() -> PathBuf {
    let server = find_server_binary().expect("find real server binary");
    let profile = server.parent().expect("server profile folder");
    let helper = profile
        .join("examples")
        .join(format!("{AGENT_EXE_STEM}{}", std::env::consts::EXE_SUFFIX));
    assert!(
        helper.is_file(),
        "missing example binary at {}",
        helper.display()
    );
    helper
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
        assert!(
            Instant::now() < deadline,
            "the real server event did not arrive"
        );
        thread::sleep(POLL_STEP);
    }
}

fn update_agent_settings(shell: &SharedShell, events: &mut Vec<ShellEvent>, log_path: &Path) {
    let agent_path = agent_binary().to_string_lossy().into_owned();
    let log_text = log_path.to_string_lossy().into_owned();
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .start_local_agent_settings_update(
                "cmd-settings".to_string(),
                LocalAgentSettingsUpdate {
                    enabled: true,
                    display_name: Some("Two approval agent".to_string()),
                    executable: agent_path,
                    arguments: vec!["--log".to_string(), log_text],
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

fn configure_agent(shell: &SharedShell, events: &mut Vec<ShellEvent>, log_path: &Path) -> String {
    update_agent_settings(shell, events, log_path);
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .request_check(
                "cmd-check".to_string(),
                CheckRequestInput {
                    provider_id: Some(PROVIDER_ID.to_string()),
                },
            )
            .expect("request check");
    });
    let checked = wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::CheckRequest { command_id, result }
                if command_id == "cmd-check" && result.is_ok()
        )
    });
    let ShellEvent::CheckRequest {
        result: Ok(reply), ..
    } = checked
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
            .for_identity(handle.live_connection().1)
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
            .for_identity(handle.live_connection().1)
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
            .for_identity(handle.live_connection().1)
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

fn start_harness(cx: &mut TestAppContext, name: &str) -> (Harness, String, String) {
    let home = TempHome::new(name);
    let log_path = home.path().join(AGENT_LOG_FILE);
    let binary = find_server_binary().expect("find server binary");
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(home.path().to_path_buf()), binary)
            .expect("create launcher");
    let mut local_shell = LocalConnectionShell::new(launcher);
    local_shell.start(Duration::ZERO).expect("start shell");
    let handle = ShellHandle::spawn(local_shell, Instant::now()).expect("spawn shell worker");
    let shell = SharedShell::new(handle);
    let guard = ShellGuard {
        shell: shell.clone(),
    };
    let mut events = Vec::new();
    let connected = wait_event(&shell, &mut events, |event| {
        matches!(
            event,
            ShellEvent::Snapshot(snapshot) if snapshot.view.state == ConnectionState::Connected
        )
    });
    let ShellEvent::Snapshot(snapshot) = connected else {
        unreachable!("connected snapshot");
    };
    let environment_id = snapshot
        .view
        .identity
        .clone()
        .expect("environment identity");
    let model = configure_agent(&shell, &mut events, &log_path);
    create_project_and_thread(&shell, &mut events, &home.path().join("workspace"), model);
    let (window, visual) = open_test_window(cx, home.path());
    let mut harness = Harness {
        _home: home,
        _guard: guard,
        shell,
        log_path,
        window,
        visual,
        started: Instant::now(),
        environment_id,
        latest_projection: None,
    };
    harness.install_ports_and_open_thread(events);
    let (first_id, second_id) = harness.send_start_and_wait_two_cards();
    (harness, first_id, second_id)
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
        composer::with_main_view(&mut self.visual, self.window, |view, window, cx| {
            view.set_timeline_answer_port(port, cx);
            view.set_send_call(send_call);
            for event in other_events {
                view.apply_shell_event(event, now, cx);
            }
            view.open_route(route, window, cx);
            for event in thread_events {
                if let ShellEvent::Thread(Some(data)) = &event
                    && data.thread_id == THREAD_ID
                    && let Some(content) = data.content()
                {
                    self.latest_projection = Some(content.clone());
                }
                view.apply_shell_event(event, now, cx);
            }
            view.poll_at(now, cx);
        });
        support::draw(&mut self.visual);
        support::activate(&mut self.visual);
        support::draw(&mut self.visual);
    }

    fn pump_once(&mut self) {
        let events = self.shell.with(ShellHandle::drain_events);
        let now = self.started.elapsed();
        for event in &events {
            if let ShellEvent::Thread(Some(data)) = event
                && data.thread_id == THREAD_ID
                && let Some(content) = data.content()
            {
                self.latest_projection = Some(content.clone());
            }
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

    fn send_start_and_wait_two_cards(&mut self) -> (String, String) {
        self.shell.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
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
        let mut pair = None;
        self.wait_pumped("two visible approval cards and note", |harness| {
            let Some(ids) = harness.latest_projection.as_ref().and_then(two_pending_ids) else {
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
            if tree.matches("Command approval request").count() != 2
                || !tree.contains(approval_decline_texts::COMPOSER_APPROVAL_NOTE_MANY)
            {
                return false;
            }
            pair = Some(ids);
            true
        });
        pair.expect("two pending request ids")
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

    fn wait_log_contains(&self, expected: &str) {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            if self.log_lines().iter().any(|line| line == expected) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for log line {expected}"
            );
            thread::sleep(POLL_STEP);
        }
    }

    fn shutdown(self) {
        self.shell.shutdown();
    }
}

fn two_pending_ids(projection: &Value) -> Option<(String, String)> {
    let pending = projection.get("pending_requests")?.as_array()?;
    if pending.len() != 2 {
        return None;
    }
    let first = request_id_for_detail(projection, "echo first")?;
    let second = request_id_for_detail(projection, "echo second")?;
    let has_first = pending
        .iter()
        .any(|entry| entry.get("request_id").and_then(Value::as_str) == Some(first.as_str()));
    let has_second = pending
        .iter()
        .any(|entry| entry.get("request_id").and_then(Value::as_str) == Some(second.as_str()));
    (has_first && has_second).then_some((first, second))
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

fn assert_a12_log_order(lines: &[String], expected_prompt: &str) {
    let start_idx = line_index(lines, &format!("prompt:{FIRST_MESSAGE_TEXT}"));
    let first_answer_idx = line_index(
        lines,
        &format!("answer:{FIRST_REQUEST_JSON_ID}:reject-once"),
    );
    let second_answer_idx = line_index(
        lines,
        &format!("answer:{SECOND_REQUEST_JSON_ID}:reject-once"),
    );
    let second_prompt_idx = line_index(lines, expected_prompt);
    assert!(start_idx < first_answer_idx);
    assert!(first_answer_idx < second_answer_idx);
    assert!(second_answer_idx < second_prompt_idx);
}

fn assert_a13_log_state(lines: &[String]) {
    let first_declined = format!("answer:{FIRST_REQUEST_JSON_ID}:reject-once");
    let second_allowed = format!("answer:{SECOND_REQUEST_JSON_ID}:allow-once");
    let blocked_prompt = format!("prompt:{A13_SECOND_TEXT}");
    assert!(lines.iter().any(|line| line == &first_declined));
    assert!(lines.iter().any(|line| line == &second_allowed));
    assert!(!lines.iter().any(|line| line == &blocked_prompt));
}

#[gpui::test]
fn a12_real_server_two_requests_decline_then_send_message_in_order(cx: &mut TestAppContext) {
    let (mut harness, first_id, second_id) = start_harness(cx, "a12");
    harness.type_and_send(A12_SECOND_TEXT);

    let expected_prompt = format!("prompt:{A12_SECOND_TEXT}");
    harness.wait_pumped("declines and second message", |harness| {
        let Some(projection) = harness.latest_projection.as_ref() else {
            return false;
        };
        let cleared =
            composer::composer_text(&mut harness.visual, harness.window).as_deref() == Some("");
        pending_count(projection) == 0
            && projection_has_user_text(projection, A12_SECOND_TEXT)
            && harness
                .log_lines()
                .iter()
                .any(|line| line == &expected_prompt)
            && cleared
    });

    assert_a12_log_order(&harness.log_lines(), &expected_prompt);
    let projection = harness
        .latest_projection
        .as_ref()
        .expect("latest projection");
    assert_eq!(
        approval_item_status(projection, &first_id).as_deref(),
        Some("cancelled")
    );
    assert_eq!(
        approval_item_status(projection, &second_id).as_deref(),
        Some("cancelled")
    );
    harness.shutdown();
}

#[gpui::test]
fn a13_real_server_second_answer_refused_stops_message_and_keeps_text(cx: &mut TestAppContext) {
    let (mut harness, _first_id, second_id) = start_harness(cx, "a13");
    harness.shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .start_approval_answer(
                OTHER_CLIENT_COMMAND_ID.to_string(),
                AnswerApprovalRequestInput {
                    thread_id: THREAD_ID.to_string(),
                    request_id: second_id,
                    decision: ApprovalDecision::Approve,
                },
            )
            .expect("other client approves second request");
    });
    harness.wait_log_contains(&format!("answer:{SECOND_REQUEST_JSON_ID}:allow-once"));

    // Do not pump window events yet so both cards stay visible in MainWindow.
    harness.type_and_send(A13_SECOND_TEXT);

    harness.wait_pumped("decline stopped notice", |harness| {
        composer::with_main_view(&mut harness.visual, harness.window, |view, _window, cx| {
            view.notice_ids(cx)
                .iter()
                .any(|id| id == approval_decline_texts::DECLINE_STOPPED_NOTICE_ID)
        })
    });

    harness.wait_log_contains(&format!("answer:{FIRST_REQUEST_JSON_ID}:reject-once"));
    assert_a13_log_state(&harness.log_lines());
    assert_eq!(
        composer::composer_text(&mut harness.visual, harness.window).as_deref(),
        Some(A13_SECOND_TEXT)
    );
    let projection = harness
        .latest_projection
        .as_ref()
        .expect("latest projection");
    assert!(!projection_has_user_text(projection, A13_SECOND_TEXT));
    let tree = support::a11y_tree(&mut harness.visual);
    assert!(tree.contains(approval_decline_texts::DECLINE_REQUEST_ENDED_TEXT));
    harness.shutdown();
}
