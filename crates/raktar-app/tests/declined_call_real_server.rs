//! Real-server and long-window tests for declined and waiting call marks.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px,
};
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
    PermissionMode, SendMessageInput, StopThreadInput, WorkStyle,
};
use serde_json::{Value, json};
use support::composer;

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const PROVIDER_ID: &str = "local-acp";
const PROJECT_ID: &str = "project-declined-real";
const THREAD_ID: &str = "thread-declined-real";
const START_MESSAGE_ID: &str = "message-start";
const START_MESSAGE_TEXT: &str = "Start scripted turn";
const FULL_SCRIPT_ARGS: [&str; 2] = ["--turn-script", "full"];
const STOP_SCRIPT_ARGS: [&str; 4] = ["--turn-script", "legacy", "--permission-kind", "execute"];
const CMD_SETTINGS: &str = "cmd-settings";
const CMD_CHECK: &str = "cmd-check";
const CMD_PROJECT: &str = "cmd-project";
const CMD_THREAD: &str = "cmd-thread";
const CMD_SEND: &str = "cmd-send";
const CMD_DECLINE: &str = "cmd-decline";
const CMD_STOP: &str = "cmd-stop";
const APPROVAL_CARD_TEXT: &str = "Command approval request";
const STATE_WAITING: &str = "Waiting";
const STATE_RUNNING: &str = "Running";
const STATE_DECLINED: &str = "Declined";
const STATE_STOPPED: &str = "Stopped";
const STATE_FAILED: &str = "Failed";
const STATUS_COMPLETED: &str = "completed";
const STATUS_INTERRUPTED: &str = "interrupted";
const FOLD_PREFIX: &str = "fold:";
const TOOL_HEADER_PREFIX: &str = "timeline-tool-header-";
const FOLD_HEADER_PREFIX: &str = "timeline-fold-header-";
const MAX_FOLD_OPEN_PASSES: usize = 4;
const FILLER_COUNT: usize = 30;
const SCROLL_POINT_X: f32 = 600.0;
const SCROLL_POINT_Y: f32 = 300.0;
const SCROLL_UP_LINES: f32 = 20.0;
const MAX_SCROLL_STEPS: usize = 30;
const LONG_RUN_ID: &str = "run-1";
const LONG_FIRST_MSG_ID: &str = "m1";
const LONG_DECLINED_CMD_ID: &str = "cmd-declined";
const LONG_STOPPED_CMD_ID: &str = "cmd-stopped";
const LONG_GROUP_OK_ID: &str = "cmd-group-ok";
const LONG_GROUP_DECLINED_ID: &str = "cmd-group-declined";
const LONG_WAIT_FIRST_ID: &str = "cmd-wait-first";
const LONG_RUN_SECOND_ID: &str = "cmd-run-second";
const LONG_GROUP_FOLD_KEY: &str = "fold:group:run-1:cmd-group-ok";

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let dir = format!("raktar-app-declined-{name}-{}-{id}", std::process::id());
        let path = std::env::temp_dir().join(dir);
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
        action(guard.as_ref().expect("shell still running"))
    }

    fn shutdown(&self) {
        if let Some(handle) = self.inner.lock().expect("shell lock").take() {
            handle.shutdown().expect("shutdown shell");
        }
    }
}

struct ShellGuard(SharedShell);

impl Drop for ShellGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

struct Session {
    _guard: ShellGuard,
    shell: SharedShell,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    started: Instant,
    environment_id: String,
    latest_projection: Option<Value>,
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

fn spawn_connected_shell(state_home: &Path) -> (SharedShell, ShellGuard, Vec<ShellEvent>, String) {
    let binary = find_server_binary().expect("find server binary");
    let config = LauncherConfig::new(state_home.to_path_buf());
    let launcher = LocalServerLauncher::with_binary(config, binary).expect("create launcher");
    let mut local_shell = LocalConnectionShell::new(launcher);
    local_shell.start(Duration::ZERO).expect("start shell");
    let handle = ShellHandle::spawn(local_shell, Instant::now()).expect("spawn shell worker");
    let shell = SharedShell::new(handle);
    let guard = ShellGuard(shell.clone());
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
    (shell, guard, events, environment_id)
}

fn configure_fake_agent(
    shell: &SharedShell,
    events: &mut Vec<ShellEvent>,
    args: &[&str],
) -> String {
    let executable = support::find_fake_agent_binary()
        .to_string_lossy()
        .into_owned();
    let arguments = args.iter().map(|arg| (*arg).to_string()).collect();
    let update = LocalAgentSettingsUpdate {
        enabled: true,
        display_name: Some("Fake agent".to_string()),
        executable,
        arguments,
        environment_variables: Vec::new(),
    };
    shell.with(|h| {
        h.for_identity(h.live_connection().1)
            .start_local_agent_settings_update(CMD_SETTINGS.to_string(), update)
            .expect("start settings update");
    });
    wait_event(shell, events, |event| {
        matches!(event, ShellEvent::LocalAgentSettingsUpdate { command_id, result }
            if command_id == CMD_SETTINGS && result.is_ok())
    });
    let check = CheckRequestInput {
        provider_id: Some(PROVIDER_ID.to_string()),
    };
    shell.with(|h| {
        h.for_identity(h.live_connection().1)
            .request_check(CMD_CHECK.to_string(), check)
            .expect("request check")
    });
    let ShellEvent::CheckRequest {
        result: Ok(reply), ..
    } = wait_event(shell, events, |e| {
        matches!(e, ShellEvent::CheckRequest { command_id, result }
            if command_id == CMD_CHECK && result.is_ok())
    })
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

fn create_project_and_thread(
    shell: &SharedShell,
    events: &mut Vec<ShellEvent>,
    workspace: &Path,
    model: String,
) {
    let project = CreateProjectInput {
        project_id: PROJECT_ID.to_string(),
        title: "Project".to_string(),
        workspace_root: workspace.to_string_lossy().into_owned(),
        create_folder: true,
    };
    shell.with(|h| {
        h.for_identity(h.live_connection().1)
            .start_project_create(CMD_PROJECT.to_string(), project)
            .expect("project")
    });
    wait_event(shell, events, |event| {
        matches!(event, ShellEvent::ProjectCreate { command_id, result }
            if command_id == CMD_PROJECT && result.is_ok())
    });
    let thread = CreateThreadInput {
        thread_id: Some(THREAD_ID.to_string()),
        project_id: PROJECT_ID.to_string(),
        title: "Declined thread".to_string(),
        provider_id: PROVIDER_ID.to_string(),
        model,
        permission_mode: PermissionMode::AskFirst,
        work_style: WorkStyle::NormalWork,
        first_message: None,
    };
    shell.with(|h| {
        h.for_identity(h.live_connection().1)
            .start_create_thread(CMD_THREAD.to_string(), thread)
            .expect("thread")
    });
    wait_event(shell, events, |event| {
        matches!(event, ShellEvent::CreateThread { command_id, result }
            if command_id == CMD_THREAD && result.is_ok())
    });
    shell.with(|h| {
        h.for_identity(h.live_connection().1)
            .set_thread(Some(THREAD_ID.to_string()))
            .expect("subscribe thread")
    });
}

fn open_fresh_window(
    cx: &mut TestAppContext,
    state_home: &Path,
) -> (AnyWindowHandle, VisualTestContext) {
    let store = FileStateStore::new(state_home);
    let placement = initial_placement(None, None, None, &[]);
    let before = cx.windows().len();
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
    let window = cx.windows()[before];
    let mut visual = VisualTestContext::from_window(window, cx);
    composer::with_main_view(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (window, visual)
}

fn start_fresh_session(cx: &mut TestAppContext, home: &TempHome, args: &[&str]) -> Session {
    let (shell, guard, mut events, environment_id) = spawn_connected_shell(home.path());
    let model = configure_fake_agent(&shell, &mut events, args);
    create_project_and_thread(&shell, &mut events, &home.path().join("workspace"), model);
    let (window, visual) = open_fresh_window(cx, home.path());
    let mut session = Session {
        _guard: guard,
        shell,
        window,
        visual,
        started: Instant::now(),
        environment_id,
        latest_projection: None,
    };
    session.open_thread_with_events(events);
    session
}

fn start_restarted_session(cx: &mut TestAppContext, home: &TempHome) -> Session {
    let (shell, guard, events, environment_id) = spawn_connected_shell(home.path());
    shell.with(|h| {
        h.for_identity(h.live_connection().1)
            .set_thread(Some(THREAD_ID.to_string()))
            .expect("subscribe thread")
    });
    let (window, visual) = open_fresh_window(cx, home.path());
    let mut session = Session {
        _guard: guard,
        shell,
        window,
        visual,
        started: Instant::now(),
        environment_id,
        latest_projection: None,
    };
    session.open_thread_with_events(events);
    session
}

impl Session {
    fn record_thread_event(&mut self, event: &ShellEvent) {
        if let ShellEvent::Thread(Some(data)) = event
            && data.thread_id == THREAD_ID
            && let Some(content) = data.content()
        {
            self.latest_projection = Some(content.clone());
        }
    }

    fn open_thread_with_events(&mut self, initial_events: Vec<ShellEvent>) {
        let route = Route::Thread {
            environment_id: self.environment_id.clone(),
            thread_id: THREAD_ID.to_string(),
        };
        let now = self.started.elapsed();
        let (thread_events, other_events): (Vec<_>, Vec<_>) = initial_events
            .into_iter()
            .partition(|event| matches!(event, ShellEvent::Thread(_)));
        for event in &thread_events {
            self.record_thread_event(event);
        }
        composer::with_main_view(&mut self.visual, self.window, |view, window, cx| {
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

    fn pump_once(&mut self) {
        let events = self.shell.with(ShellHandle::drain_events);
        let now = self.started.elapsed();
        for event in &events {
            self.record_thread_event(event);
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

    fn send_start_message(&self) {
        let input = SendMessageInput {
            thread_id: THREAD_ID.to_string(),
            message_id: START_MESSAGE_ID.to_string(),
            text: START_MESSAGE_TEXT.to_string(),
            delivery: MessageDelivery::Automatic,
        };
        self.shell.with(|h| {
            h.for_identity(h.live_connection().1)
                .start_send_message(CMD_SEND.to_string(), input)
                .expect("send")
        });
    }

    fn decline_request(&self, request_id: String) {
        let input = AnswerApprovalRequestInput {
            thread_id: THREAD_ID.to_string(),
            request_id,
            decision: ApprovalDecision::Decline,
        };
        self.shell.with(|h| {
            h.for_identity(h.live_connection().1)
                .start_approval_answer(CMD_DECLINE.to_string(), input)
                .expect("decline")
        });
    }

    fn stop_thread(&self) {
        let input = StopThreadInput {
            thread_id: THREAD_ID.to_string(),
        };
        self.shell.with(|h| {
            h.for_identity(h.live_connection().1)
                .start_stop_thread(CMD_STOP.to_string(), input)
                .expect("stop")
        });
    }

    fn open_all_folds(&mut self) {
        for _ in 0..MAX_FOLD_OPEN_PASSES {
            let fold_keys =
                composer::with_main_view(&mut self.visual, self.window, |view, _window, cx| {
                    view.timeline_row_ids(cx)
                        .into_iter()
                        .filter(|id| id.starts_with(FOLD_PREFIX))
                        .collect::<Vec<_>>()
                });
            if fold_keys.is_empty() {
                break;
            }
            composer::with_main_view(&mut self.visual, self.window, |view, _window, cx| {
                view.open_timeline_folds(&fold_keys, cx);
            });
            support::draw(&mut self.visual);
        }
    }

    fn wait_pending_card_and_command(&mut self) -> (String, String) {
        let mut found = None;
        self.wait_pumped("pending approval card and waiting command", |session| {
            let Some(projection) = session.latest_projection.as_ref() else {
                return false;
            };
            let Some(request_id) = first_pending_request_id(projection) else {
                return false;
            };
            let Some(command_id) = first_command_item_id(projection) else {
                return false;
            };
            let tree = support::a11y_tree(&mut session.visual);
            if !tree.contains(APPROVAL_CARD_TEXT) {
                return false;
            }
            if tool_header_label(&tree, &command_id).is_some_and(|l| l.contains(STATE_WAITING)) {
                found = Some((request_id, command_id));
                return true;
            }
            false
        });
        found.expect("pending request and command ids")
    }

    fn wait_run_status(&mut self, expected: &str) {
        self.wait_pumped(&format!("run status {expected}"), |session| {
            session
                .latest_projection
                .as_ref()
                .and_then(first_run_status)
                == Some(expected)
        });
    }

    fn shutdown(self) {
        self.shell.shutdown();
    }
}

fn first_pending_request_id(projection: &Value) -> Option<String> {
    projection
        .get("pending_requests")?
        .as_array()?
        .first()?
        .get("request_id")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn first_command_item_id(projection: &Value) -> Option<String> {
    projection
        .get("items")?
        .as_array()?
        .iter()
        .find(|item| {
            matches!(
                item.get("type").and_then(Value::as_str),
                Some("command" | "file_read")
            )
        })
        .and_then(|item| item.get("item_id"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn first_run_status(projection: &Value) -> Option<&str> {
    projection
        .get("runs")?
        .as_array()?
        .first()?
        .get("status")
        .and_then(Value::as_str)
}

fn element_aria_label(tree: &str, element_id: &str) -> Option<String> {
    let root: Value = serde_json::from_str(tree).ok()?;
    let nodes = root.get("nodes")?.as_object()?;
    nodes
        .values()
        .find(|node| {
            node.get("element_id")
                .and_then(Value::as_str)
                .map(support::normalize_element_id)
                == Some(element_id)
        })
        .and_then(|node| node.get("aria"))
        .and_then(|aria| aria.get("label"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn tool_header_label(tree: &str, item_id: &str) -> Option<String> {
    element_aria_label(tree, &format!("{TOOL_HEADER_PREFIX}{item_id}"))
}

fn fold_header_label(tree: &str, fold_key: &str) -> Option<String> {
    element_aria_label(tree, &format!("{FOLD_HEADER_PREFIX}{fold_key}"))
}

fn assert_declined_tool_row(visual: &mut VisualTestContext, command_id: &str) {
    let tree = support::a11y_tree(visual);
    let label = tool_header_label(&tree, command_id)
        .unwrap_or_else(|| panic!("missing command tool header for {command_id}"));
    assert!(
        label.contains(STATE_DECLINED),
        "expected Declined in {label}"
    );
    assert!(
        !label.contains(STATE_STOPPED),
        "unexpected Stopped in {label}"
    );
    assert!(
        !label.contains(STATE_FAILED),
        "unexpected Failed in {label}"
    );
}

#[gpui::test]
fn declined_call_real_server_shows_declined_and_survives_restart(cx: &mut TestAppContext) {
    let home = TempHome::new("restart");
    let mut first = start_fresh_session(cx, &home, &FULL_SCRIPT_ARGS);
    first.send_start_message();
    let (request_id, command_id) = first.wait_pending_card_and_command();
    first.decline_request(request_id);
    first.wait_run_status(STATUS_COMPLETED);
    first.open_all_folds();
    assert_declined_tool_row(&mut first.visual, &command_id);
    first.shutdown();

    let mut second = start_restarted_session(cx, &home);
    second.wait_run_status(STATUS_COMPLETED);
    second.open_all_folds();
    assert_declined_tool_row(&mut second.visual, &command_id);
    second.shutdown();
}

#[gpui::test]
fn stopped_request_real_server_shows_stopped_not_declined(cx: &mut TestAppContext) {
    let home = TempHome::new("stopped");
    let mut session = start_fresh_session(cx, &home, &STOP_SCRIPT_ARGS);
    session.send_start_message();
    let (_request_id, command_id) = session.wait_pending_card_and_command();
    session.stop_thread();
    session.wait_run_status(STATUS_INTERRUPTED);
    session.open_all_folds();
    let tree = support::a11y_tree(&mut session.visual);
    let label = tool_header_label(&tree, &command_id)
        .unwrap_or_else(|| panic!("missing command tool header for {command_id}"));
    assert!(label.contains(STATE_STOPPED), "expected Stopped in {label}");
    assert!(
        !label.contains(STATE_DECLINED),
        "unexpected Declined in {label}"
    );
    session.shutdown();
}

fn long_item(ordinal: usize, item_id: &str, item_type: &str, status: &str, body: Value) -> Value {
    json!({
        "item_id": item_id, "thread_id": composer::THREAD_ID, "run_id": LONG_RUN_ID,
        "ordinal": ordinal, "type": item_type, "status": status, "body": body,
        "updated_at": "2026-12-24T04:00:00Z"
    })
}

fn long_declined_request(ordinal: usize, request_id: &str, tool_item_id: &str) -> Value {
    let body = json!({
        "request_id": request_id, "kind": "command", "detail": format!("echo {tool_item_id}"),
        "approval_decision": "decline", "tool_item_id": tool_item_id,
        "started_at": "2026-12-24T04:00:01Z", "completed_at": "2026-12-24T04:00:02Z"
    });
    long_item(
        ordinal,
        &format!("request:{request_id}"),
        "approval_request",
        "cancelled",
        body,
    )
}

fn long_command(ordinal: usize, item_id: &str, status: &str, title: &str) -> Value {
    let body = json!({
        "title": title, "input": format!("echo {item_id}"),
        "created_at": "2026-12-24T04:00:01Z"
    });
    long_item(ordinal, item_id, "command", status, body)
}

fn long_notice(ordinal: usize, item_id: &str, text: &str) -> Value {
    long_item(
        ordinal,
        item_id,
        "notice",
        "completed",
        json!({"text": text}),
    )
}

fn long_user(ordinal: usize, item_id: &str, text: &str) -> Value {
    let body = json!({
        "role": "user", "maker": "user", "text": text,
        "created_at": "2026-12-24T04:00:00Z"
    });
    long_item(ordinal, item_id, "message", "completed", body)
}

fn long_timeline_items() -> Vec<Value> {
    let mut items = vec![
        long_user(1, LONG_FIRST_MSG_ID, "Start long run."),
        long_declined_request(2, "req-declined", LONG_DECLINED_CMD_ID),
        long_notice(3, "n-sep-1", "First request ended."),
        long_command(4, LONG_DECLINED_CMD_ID, "cancelled", "First check"),
        long_notice(5, "n-sep-2", "Second command ended."),
        long_command(6, LONG_STOPPED_CMD_ID, "cancelled", "Second check"),
        long_notice(7, "n-sep-3", "Group begins next."),
        long_command(8, LONG_GROUP_OK_ID, "completed", "Group first"),
        long_declined_request(9, "req-group", LONG_GROUP_DECLINED_ID),
        long_command(10, LONG_GROUP_DECLINED_ID, "cancelled", "Group second"),
    ];
    for index in 1..=FILLER_COUNT {
        let text = format!("Filler row {index} to overflow the window.");
        items.push(long_user(10 + index, &format!("m-fill-{index}"), &text));
    }
    let tail = 10 + FILLER_COUNT;
    items.push(long_command(
        tail + 1,
        LONG_WAIT_FIRST_ID,
        "running",
        "Alpha task",
    ));
    items.push(long_item(
        tail + 2,
        "request:req-wait",
        "approval_request",
        "waiting",
        json!({
            "request_id": "req-wait", "kind": "command", "detail": "echo cmd-wait-first",
            "tool_item_id": LONG_WAIT_FIRST_ID, "started_at": "2026-12-24T04:01:00Z"
        }),
    ));
    items.push(long_command(
        tail + 3,
        LONG_RUN_SECOND_ID,
        "running",
        "Beta task",
    ));
    items
}

fn long_timeline_projection() -> Value {
    json!({
        "thread": {"thread_id": composer::THREAD_ID, "title": "Release plan"},
        "runs": [{
            "run_id": LONG_RUN_ID, "thread_id": composer::THREAD_ID, "ordinal": 1,
            "status": "running", "user_message_id": LONG_FIRST_MSG_ID,
            "started_at": "2026-12-24T04:00:00Z"
        }],
        "pending_requests": [{
            "request_id": "req-wait", "kind": "command", "state": "pending",
            "answer_state": "live", "created_at": "2026-12-24T04:01:00Z"
        }],
        "items": long_timeline_items()
    })
}

fn scroll_up_once(visual: &mut VisualTestContext) {
    let at = point(px(SCROLL_POINT_X), px(SCROLL_POINT_Y));
    visual.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
    support::draw(visual);
    visual.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0.0, SCROLL_UP_LINES)),
        ..Default::default()
    });
    support::draw(visual);
    support::draw(visual);
}

fn collect_earlier_labels(
    visual: &mut VisualTestContext,
) -> (Option<String>, Option<String>, Option<String>) {
    let (mut declined, mut stopped, mut group) = (None, None, None);
    for _ in 0..MAX_SCROLL_STEPS {
        let tree = support::a11y_tree(visual);
        declined = declined.or_else(|| tool_header_label(&tree, LONG_DECLINED_CMD_ID));
        stopped = stopped.or_else(|| tool_header_label(&tree, LONG_STOPPED_CMD_ID));
        group = group.or_else(|| fold_header_label(&tree, LONG_GROUP_FOLD_KEY));
        if declined.is_some() && stopped.is_some() && group.is_some() {
            break;
        }
        scroll_up_once(visual);
    }
    (declined, stopped, group)
}

#[gpui::test]
fn declined_and_waiting_rows_in_long_timeline_window(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = composer::open_window(cx, "declined-long", |_| {});
    composer::setup_thread(&mut visual, window, long_timeline_projection());
    let bottom_tree = support::a11y_tree(&mut visual);
    assert!(support::bounds_of(&mut visual, "timeline-row-m1").is_none());
    let wait_label = tool_header_label(&bottom_tree, LONG_WAIT_FIRST_ID).expect("first command");
    assert!(wait_label.contains(STATE_WAITING) && !wait_label.contains(STATE_RUNNING));
    let run_label = tool_header_label(&bottom_tree, LONG_RUN_SECOND_ID).expect("second command");
    assert!(run_label.contains(STATE_RUNNING) && !run_label.contains(STATE_WAITING));
    let (declined, stopped, group) = collect_earlier_labels(&mut visual);
    let declined_label = declined.expect("declined command row");
    assert!(declined_label.contains(STATE_DECLINED) && !declined_label.contains(STATE_STOPPED));
    let stopped_label = stopped.expect("stopped command row");
    assert!(stopped_label.contains(STATE_STOPPED) && !stopped_label.contains(STATE_DECLINED));
    assert!(
        group
            .expect("closed group fold row")
            .contains(STATE_DECLINED)
    );
}
