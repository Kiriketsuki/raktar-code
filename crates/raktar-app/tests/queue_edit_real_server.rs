//! Real-server desktop test for editing and removing queued messages of spec 13.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::composer_host::SendMessageCall;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::queue_host::QueueCall;
use raktar_app::queue_texts;
use raktar_app::route_view::Route;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::timeline_rows::{TimelineRow, timeline_rows};
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{
    CheckRequestInput, ConnectionState, CreateProjectInput, CreateThreadInput,
    EditQueuedMessageInput, LocalAgentSettingsUpdate, MessageDelivery, PermissionMode,
    ProviderStatus, RemoveQueuedMessageInput, SendMessageInput, StopThreadInput, WorkStyle,
};
use serde_json::Value;
use support::composer;

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const PROVIDER_ID: &str = "local-acp";
const PROJECT_ID: &str = "project-queue-real";
const THREAD_ID: &str = "thread-queue-real";
const DEFAULT_MODEL: &str = "default";
const STATUS_RUNNING: &str = "running";
const STATUS_QUEUED: &str = "queued";
const STATUS_CANCELLED: &str = "cancelled";
const FIRST_MESSAGE_ID: &str = "message-wait";
const SECOND_MESSAGE_ID: &str = "message-queue-1";
const THIRD_MESSAGE_ID: &str = "message-queue-2";
const FIRST_TEXT: &str = "Wait turn";
const QUEUED_FIRST_TEXT: &str = "Queued first";
const QUEUED_SECOND_TEXT: &str = "Queued second";
const DRAFT_TEXT: &str = "Draft text";
const EDITED_FIRST_TEXT: &str = "Edited queued first";
const CMD_SETTINGS: &str = "cmd-settings";
const CMD_CHECK: &str = "cmd-check";
const CMD_PROJECT: &str = "cmd-project";
const CMD_THREAD: &str = "cmd-thread";
const CMD_SEND_FIRST: &str = "cmd-send-1";
const CMD_SEND_SECOND: &str = "cmd-send-2";
const CMD_SEND_THIRD: &str = "cmd-send-3";
const CMD_STOP: &str = "cmd-stop";

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-queue-real-{name}-{}-{id}",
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

impl QueueCall for SharedShell {
    fn start_edit_queued_message(
        &self,
        command_id: String,
        attempt_id: u64,
        input: EditQueuedMessageInput,
    ) {
        self.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_edit_queued_message(command_id, attempt_id, input)
                .expect("start edit queued message");
        });
    }

    fn start_remove_queued_message(&self, command_id: String, input: RemoveQueuedMessageInput) {
        self.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_remove_queued_message(command_id, input)
                .expect("start remove queued message");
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
    // Keep guard before home so the server stops before folder cleanup.
    _guard: ShellGuard,
    _home: TempHome,
    shell: SharedShell,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    started: Instant,
    environment_id: String,
    latest_projection: Option<Value>,
    edit_replied: bool,
    remove_replied: bool,
    stop_replied: bool,
}

fn fake_agent_binary() -> PathBuf {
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
        assert!(Instant::now() < deadline, "real server event timed out");
        thread::sleep(POLL_STEP);
    }
}

fn configure_agent(shell: &SharedShell, events: &mut Vec<ShellEvent>) -> String {
    let executable = fake_agent_binary().to_string_lossy().into_owned();
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .start_local_agent_settings_update(
                CMD_SETTINGS.to_string(),
                LocalAgentSettingsUpdate {
                    enabled: true,
                    display_name: Some("Local agent".to_string()),
                    executable,
                    arguments: vec![
                        "--turn-script".to_string(),
                        "wait-cancel".to_string(),
                        "--models".to_string(),
                        "default=Default".to_string(),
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
                if command_id == CMD_SETTINGS && result.is_ok()
        )
    });
    check_provider_ready(shell, events)
}

fn check_provider_ready(shell: &SharedShell, events: &mut Vec<ShellEvent>) -> String {
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .request_check(
                CMD_CHECK.to_string(),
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
                if command_id == CMD_CHECK && result.is_ok()
        )
    });
    let ShellEvent::CheckRequest {
        result: Ok(reply), ..
    } = checked
    else {
        unreachable!("check reply");
    };
    let record = reply
        .provider_records
        .iter()
        .find(|record| record.provider_id == PROVIDER_ID)
        .expect("local provider record");
    assert_eq!(record.status, ProviderStatus::Ready);
    record
        .models
        .first()
        .map(|model| model.id.clone())
        .unwrap_or_else(|| DEFAULT_MODEL.to_string())
}

fn create_project_and_thread(
    shell: &SharedShell,
    events: &mut Vec<ShellEvent>,
    workspace: &Path,
    model: String,
) {
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .start_project_create(
                CMD_PROJECT.to_string(),
                CreateProjectInput {
                    project_id: PROJECT_ID.to_string(),
                    title: "Queue project".to_string(),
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
                if command_id == CMD_PROJECT && result.is_ok()
        )
    });
    create_thread_and_subscribe(shell, events, model);
}

fn create_thread_and_subscribe(shell: &SharedShell, events: &mut Vec<ShellEvent>, model: String) {
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .start_create_thread(
                CMD_THREAD.to_string(),
                CreateThreadInput {
                    thread_id: Some(THREAD_ID.to_string()),
                    project_id: PROJECT_ID.to_string(),
                    title: "Queue thread".to_string(),
                    provider_id: PROVIDER_ID.to_string(),
                    model,
                    permission_mode: PermissionMode::Unrestricted,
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
                if command_id == CMD_THREAD && result.is_ok()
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

fn start_harness(cx: &mut TestAppContext, name: &str) -> Harness {
    let home = TempHome::new(name);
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
    let model = configure_agent(&shell, &mut events);
    create_project_and_thread(&shell, &mut events, &home.path().join("workspace"), model);
    let (window, visual) = open_test_window(cx, home.path());
    let mut harness = Harness {
        _guard: guard,
        _home: home,
        shell,
        window,
        visual,
        started: Instant::now(),
        environment_id,
        latest_projection: None,
        edit_replied: false,
        remove_replied: false,
        stop_replied: false,
    };
    harness.install_ports_and_open_thread(events);
    harness
}

impl Harness {
    fn install_ports_and_open_thread(&mut self, initial_events: Vec<ShellEvent>) {
        let send_call = Arc::new(self.shell.clone());
        let queue_call = Arc::new(self.shell.clone());
        let route = Route::Thread {
            environment_id: self.environment_id.clone(),
            thread_id: THREAD_ID.to_string(),
        };
        let now = self.started.elapsed();
        let (thread_events, other_events): (Vec<_>, Vec<_>) = initial_events
            .into_iter()
            .partition(|event| matches!(event, ShellEvent::Thread(_)));
        for event in &thread_events {
            self.record_event(event);
        }
        composer::with_main_view(&mut self.visual, self.window, |view, window, cx| {
            view.set_send_call(send_call);
            view.set_queue_call(queue_call);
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

    fn record_event(&mut self, event: &ShellEvent) {
        match event {
            ShellEvent::Thread(Some(data)) if data.thread_id == THREAD_ID => {
                if let Some(content) = data.content() {
                    self.latest_projection = Some(content.clone());
                }
            }
            ShellEvent::EditQueuedMessage { result: Ok(_), .. } => {
                self.edit_replied = true;
            }
            ShellEvent::RemoveQueuedMessage { result: Ok(_), .. } => {
                self.remove_replied = true;
            }
            ShellEvent::StopThread {
                command_id,
                result: Ok(_),
            } if command_id == CMD_STOP => {
                self.stop_replied = true;
            }
            _ => {}
        }
    }

    fn pump_once(&mut self) {
        let events = self.shell.with(ShellHandle::drain_events);
        let now = self.started.elapsed();
        for event in &events {
            self.record_event(event);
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

    fn send_message(&self, cmd: &str, message_id: &str, text: &str, delivery: MessageDelivery) {
        self.shell.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_send_message(
                    cmd.to_string(),
                    SendMessageInput {
                        thread_id: THREAD_ID.to_string(),
                        message_id: message_id.to_string(),
                        text: text.to_string(),
                        delivery,
                    },
                )
                .expect("send message");
        });
    }

    fn wait_run_id(&mut self, message_id: &str, status: &str) -> String {
        let mut found = None;
        self.wait_pumped(&format!("{message_id} status {status}"), |harness| {
            found = harness
                .latest_projection
                .as_ref()
                .and_then(|projection| run_id_for_message(projection, message_id, status));
            found.is_some()
        });
        found.expect("matching run id")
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

    fn click_selector(&mut self, selector: &str) {
        support::draw(&mut self.visual);
        let bounds = support::bounds_of(&mut self.visual, selector)
            .unwrap_or_else(|| panic!("missing bounds for {selector}"));
        self.visual
            .simulate_click(bounds.center(), Modifiers::none());
        support::draw(&mut self.visual);
    }

    fn stop_and_shutdown(mut self) {
        self.shell.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_stop_thread(
                    CMD_STOP.to_string(),
                    StopThreadInput {
                        thread_id: THREAD_ID.to_string(),
                    },
                )
                .expect("start stop thread");
        });
        self.wait_pumped("stop thread reply", |harness| harness.stop_replied);
        self.shell.shutdown();
    }
}

fn run_id_for_message(projection: &Value, message_id: &str, status: &str) -> Option<String> {
    projection
        .get("runs")?
        .as_array()?
        .iter()
        .find(|run| {
            run.get("user_message_id").and_then(Value::as_str) == Some(message_id)
                && run.get("status").and_then(Value::as_str) == Some(status)
        })
        .and_then(|run| run.get("run_id").and_then(Value::as_str))
        .map(str::to_string)
}

fn run_status(projection: &Value, run_id: &str) -> Option<String> {
    projection
        .get("runs")?
        .as_array()?
        .iter()
        .find(|run| run.get("run_id").and_then(Value::as_str) == Some(run_id))
        .and_then(|run| run.get("status").and_then(Value::as_str))
        .map(str::to_string)
}

fn timeline_rows_contain_text(projection: &Value, expected: &str) -> bool {
    let thread = projection.get("thread").unwrap_or(&Value::Null);
    let runs = projection
        .get("runs")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let pending = projection
        .get("pending_requests")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let items = projection
        .get("items")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    timeline_rows(thread, runs, pending, items, None)
        .iter()
        .any(|row| match row {
            TimelineRow::User(msg) | TimelineRow::Assistant(msg) => msg.text.contains(expected),
            TimelineRow::Tool(tool) => {
                tool.label.contains(expected)
                    || tool
                        .text
                        .as_deref()
                        .is_some_and(|text| text.contains(expected))
                    || tool
                        .thought
                        .as_deref()
                        .is_some_and(|text| text.contains(expected))
            }
            TimelineRow::Approval(_) | TimelineRow::Fold(_) => false,
        })
}

fn seed_running_and_two_queued(harness: &mut Harness) -> (String, String) {
    harness.send_message(
        CMD_SEND_FIRST,
        FIRST_MESSAGE_ID,
        FIRST_TEXT,
        MessageDelivery::Automatic,
    );
    harness.wait_run_id(FIRST_MESSAGE_ID, STATUS_RUNNING);
    harness.send_message(
        CMD_SEND_SECOND,
        SECOND_MESSAGE_ID,
        QUEUED_FIRST_TEXT,
        MessageDelivery::Queue,
    );
    let run_2 = harness.wait_run_id(SECOND_MESSAGE_ID, STATUS_QUEUED);
    harness.send_message(
        CMD_SEND_THIRD,
        THIRD_MESSAGE_ID,
        QUEUED_SECOND_TEXT,
        MessageDelivery::Queue,
    );
    let run_3 = harness.wait_run_id(THIRD_MESSAGE_ID, STATUS_QUEUED);
    harness.wait_pumped("two queued rows", |harness| {
        composer::with_main_view(&mut harness.visual, harness.window, |view, _window, _cx| {
            view.queued_messages().len() == 2
        })
    });
    (run_2, run_3)
}

fn edit_first_queued_message(harness: &mut Harness, run_2: &str) {
    harness.focus_composer();
    harness.visual.simulate_input(DRAFT_TEXT);
    support::draw(&mut harness.visual);
    assert_eq!(
        composer::composer_text(&mut harness.visual, harness.window).as_deref(),
        Some(DRAFT_TEXT)
    );
    let edit_selector = format!("{}{}", queue_texts::QUEUE_EDIT_PREFIX, run_2);
    harness.click_selector(&edit_selector);
    assert_eq!(
        composer::composer_text(&mut harness.visual, harness.window).as_deref(),
        Some(QUEUED_FIRST_TEXT)
    );
    assert!(composer::composer_focused(
        &mut harness.visual,
        harness.window
    ));
    composer::set_composer_text(&mut harness.visual, harness.window, EDITED_FIRST_TEXT);
    support::press(&mut harness.visual, "enter");
    support::draw(&mut harness.visual);
    harness.wait_pumped("edited queued message and restored draft", |harness| {
        let draft_restored = composer::composer_text(&mut harness.visual, harness.window)
            .as_deref()
            == Some(DRAFT_TEXT);
        let row_updated =
            composer::with_main_view(&mut harness.visual, harness.window, |view, _window, _cx| {
                !view.is_editing_queued_message()
                    && view.queued_messages().len() == 2
                    && view.queued_messages()[0].text == EDITED_FIRST_TEXT
                    && view.queued_messages()[1].text == QUEUED_SECOND_TEXT
            });
        harness.edit_replied && draft_restored && row_updated
    });
}

fn remove_second_queued_message(harness: &mut Harness, run_2: &str, run_3: &str) {
    let remove_selector = format!("{}{}", queue_texts::QUEUE_REMOVE_PREFIX, run_3);
    harness.click_selector(&remove_selector);
    harness.wait_pumped("removed queued message", |harness| {
        let cancelled = harness
            .latest_projection
            .as_ref()
            .and_then(|projection| run_status(projection, run_3))
            .as_deref()
            == Some(STATUS_CANCELLED);
        let single_row =
            composer::with_main_view(&mut harness.visual, harness.window, |view, _window, _cx| {
                view.queued_messages().len() == 1
                    && view.queued_messages()[0].run_id == run_2
                    && view.queued_messages()[0].text == EDITED_FIRST_TEXT
            });
        harness.remove_replied && cancelled && single_row
    });
    let projection = harness
        .latest_projection
        .as_ref()
        .expect("latest projection");
    assert!(!timeline_rows_contain_text(projection, QUEUED_SECOND_TEXT));
    let tree = support::a11y_tree(&mut harness.visual);
    assert!(tree.contains(EDITED_FIRST_TEXT));
    assert!(!tree.contains(QUEUED_SECOND_TEXT));
    assert_eq!(
        composer::composer_text(&mut harness.visual, harness.window).as_deref(),
        Some(DRAFT_TEXT)
    );
}

#[gpui::test]
fn a7_a16_b28_to_b34_b48_to_b50_real_server_edit_and_remove_queued_messages(
    cx: &mut TestAppContext,
) {
    let mut harness = start_harness(cx, "edit-and-remove");
    let (run_2, run_3) = seed_running_and_two_queued(&mut harness);
    edit_first_queued_message(&mut harness, &run_2);
    remove_second_queued_message(&mut harness, &run_2, &run_3);
    harness.stop_and_shutdown();
}
