//! Real-server end-to-end tests for the agent reason on approval cards.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::approval_texts;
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
use serde_json::{Value, json};
use support::composer;

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const PIXEL_TOLERANCE: f32 = 1.0;
const MAX_FOLD_OPEN_PASSES: usize = 4;
const FOLD_PREFIX: &str = "fold:";
const RUN_STATUS_COMPLETED: &str = "completed";
const PROVIDER_ID: &str = "local-acp";
const PROJECT_ID: &str = "project-reason-real";
const THREAD_ID: &str = "thread-reason-real";
const START_MESSAGE_ID: &str = "message-start";
const START_MESSAGE_TEXT: &str = "Start scripted turn";
const SCRIPTED_TOOL_ID: &str = "scripted-tool";
const TOOL_TITLE: &str = "Run the tests";
const TOOL_KIND_EXECUTE: &str = "execute";
const CMD_SETTINGS: &str = "cmd-settings";
const CMD_CHECK: &str = "cmd-check";
const CMD_PROJECT: &str = "cmd-project";
const CMD_THREAD: &str = "cmd-thread";
const CMD_SEND: &str = "cmd-send";
const ROLE_LABEL: &str = "Label";
const NORMAL_REASON: &str = "Need to run tests before editing the file.";
const NORMAL_COMMAND: &str = "echo hello";
const INVISIBLE_REASON: &str = "Check \u{202E}first second\u{200B} now";
const INVISIBLE_COMMAND: &str = "echo check";
const INVISIBLE_PARTS: [&str; 5] = ["Check ", "U+202E", "first second", "U+200B", " now"];
const FORBIDDEN_RAW_CHARS: [char; 2] = ['\u{202E}', '\u{200B}'];
const FIRST_INVISIBLE_NAME: &str = "U+202E";
const BLANK_REASON: &str = "   \t\n  ";
const BLANK_COMMAND: &str = "echo blank";

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let dir = format!("raktar-app-reason-{name}-{}-{id}", std::process::id());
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

struct ShellGuard(SharedShell);

impl Drop for ShellGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

struct Session {
    _home: TempHome,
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
    tool_call: &Value,
) -> String {
    let executable = support::find_fake_agent_binary()
        .to_string_lossy()
        .into_owned();
    let arguments = vec![
        "--turn-script".to_string(),
        "full".to_string(),
        "--raw-permission-tool-call".to_string(),
        tool_call.to_string(),
    ];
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
    check_default_model(shell, events)
}

fn check_default_model(shell: &SharedShell, events: &mut Vec<ShellEvent>) -> String {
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
    } = wait_event(shell, events, |event| {
        matches!(event, ShellEvent::CheckRequest { command_id, result }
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
        title: "Approval reason thread".to_string(),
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

fn start_session(cx: &mut TestAppContext, name: &str, tool_call: Value) -> Session {
    let home = TempHome::new(name);
    let (shell, guard, mut events, environment_id) = spawn_connected_shell(home.path());
    let model = configure_fake_agent(&shell, &mut events, &tool_call);
    create_project_and_thread(&shell, &mut events, &home.path().join("workspace"), model);
    let (window, visual) = open_fresh_window(cx, home.path());
    let mut session = Session {
        _home: home,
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
        let port = Box::new(self.shell.clone());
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
            view.set_timeline_answer_port(port, cx);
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

    fn wait_pending_card(&mut self, expect_reason: bool) -> String {
        let mut found = None;
        self.wait_pumped("pending approval card", |session| {
            let Some(id) = session
                .latest_projection
                .as_ref()
                .and_then(first_pending_request_id)
            else {
                return false;
            };
            let card_ready = has_card_bounds(&mut session.visual, &id, expect_reason);
            if card_ready {
                found = Some(id);
                return true;
            }
            false
        });
        found.expect("pending request id")
    }

    fn wait_card_done(&mut self, request_id: &str) {
        let card_id = format!("timeline-approval-card-{request_id}");
        self.wait_pumped("approved card and run to complete", |session| {
            let Some(projection) = session.latest_projection.as_ref() else {
                return false;
            };
            pending_count(projection) == 0
                && first_run_status(projection) == Some(RUN_STATUS_COMPLETED)
                && support::bounds_of(&mut session.visual, &card_id).is_none()
        });
        self.open_all_folds();
        let done_id = format!("timeline-approval-done-{request_id}");
        assert!(
            support::bounds_of(&mut self.visual, &done_id).is_some(),
            "ended approval row {done_id} missing after opening run folds"
        );
        assert!(
            support::bounds_of(
                &mut self.visual,
                &format!("timeline-approval-reason-{request_id}")
            )
            .is_none(),
            "ended approval row must not show reason box"
        );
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

    fn shutdown(self) {
        let Self {
            _guard,
            shell,
            mut visual,
            ..
        } = self;
        visual.update(|window, _| window.remove_window());
        drop(visual);
        shell.shutdown();
    }
}

fn has_card_bounds(visual: &mut VisualTestContext, id: &str, expect_reason: bool) -> bool {
    let base_present = [
        format!("timeline-approval-card-{id}"),
        format!("timeline-approval-text-{id}"),
        format!("timeline-approval-approve-{id}"),
        format!("timeline-approval-decline-{id}"),
    ]
    .iter()
    .all(|selector| support::bounds_of(visual, selector).is_some());
    if !base_present || !expect_reason {
        return base_present;
    }
    support::bounds_of(visual, &format!("timeline-approval-reason-label-{id}")).is_some()
        && support::bounds_of(visual, &format!("timeline-approval-reason-{id}")).is_some()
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

fn pending_count(projection: &Value) -> usize {
    projection
        .get("pending_requests")
        .and_then(Value::as_array)
        .map_or(0, Vec::len)
}

fn first_run_status(projection: &Value) -> Option<&str> {
    projection
        .get("runs")?
        .as_array()?
        .first()?
        .get("status")
        .and_then(Value::as_str)
}

fn required_bounds(visual: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
    support::bounds_of(visual, selector)
        .unwrap_or_else(|| panic!("missing element bounds for {selector}"))
}

fn assert_above(upper_name: &str, upper: Bounds<Pixels>, lower_name: &str, lower: Bounds<Pixels>) {
    let upper_bottom = upper.bottom().as_f32();
    let lower_top = lower.origin.y.as_f32();
    assert!(
        upper_bottom <= lower_top + PIXEL_TOLERANCE,
        "{upper_name} ({upper:?}, bottom={upper_bottom}) must sit above {lower_name} ({lower:?}, top={lower_top}) within {PIXEL_TOLERANCE}px"
    );
}

fn parse_a11y_tree(tree_json: &str) -> (Value, serde_json::Map<String, Value>) {
    let root: Value = serde_json::from_str(tree_json).expect("valid a11y tree json");
    let nodes = root
        .get("nodes")
        .and_then(Value::as_object)
        .cloned()
        .expect("a11y nodes map");
    (root, nodes)
}

fn is_label_role(node: &Value) -> bool {
    node.pointer("/aria/role").and_then(Value::as_str) == Some(ROLE_LABEL)
}

fn aria_pair(node: &Value) -> (Option<&str>, Option<&str>) {
    (
        node.pointer("/aria/label").and_then(Value::as_str),
        node.pointer("/aria/value").and_then(Value::as_str),
    )
}

fn element_id(node: &Value) -> Option<&str> {
    node.get("element_id")
        .and_then(Value::as_str)
        .map(support::normalize_element_id)
}

fn assert_single_label_text(nodes: &serde_json::Map<String, Value>, expected: &str) {
    let matches: Vec<_> = nodes
        .values()
        .filter(|node| is_label_role(node) && aria_pair(node).0 == Some(expected))
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected one Label node for {expected:?}, got {matches:?}"
    );
    let (label, value) = aria_pair(matches[0]);
    assert_eq!(label, value, "aria.label must equal aria.value");
}

fn assert_parts_in_order(text: &str, parts: &[&str]) {
    let mut rest = text;
    for part in parts {
        let offset = rest
            .find(part)
            .unwrap_or_else(|| panic!("missing {part:?} in order inside {text:?}"));
        rest = &rest[offset + part.len()..];
    }
}

fn assert_no_raw_chars(value: &Value, forbidden: &[char]) {
    match value {
        Value::String(text) => {
            for ch in forbidden {
                assert!(
                    !text.contains(*ch),
                    "found raw U+{:04X} in accessibility text {text:?}",
                    u32::from(*ch)
                );
            }
        }
        Value::Array(items) => {
            for item in items {
                assert_no_raw_chars(item, forbidden);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                for ch in forbidden {
                    assert!(
                        !key.contains(*ch),
                        "found raw U+{:04X} in accessibility key {key:?}",
                        u32::from(*ch)
                    );
                }
                assert_no_raw_chars(item, forbidden);
            }
        }
        _ => {}
    }
}

#[gpui::test]
fn b1_b4_a1_real_server_shows_normal_agent_reason_on_card_and_approves(cx: &mut TestAppContext) {
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL_ID,
        "title": TOOL_TITLE,
        "kind": TOOL_KIND_EXECUTE,
        "reason": NORMAL_REASON,
        "rawInput": {"command": NORMAL_COMMAND},
    });
    let mut session = start_session(cx, "normal", tool_call);
    session.send_start_message();
    let request_id = session.wait_pending_card(true);
    let detail_bounds = required_bounds(
        &mut session.visual,
        &format!("timeline-approval-text-{request_id}"),
    );
    let label_bounds = required_bounds(
        &mut session.visual,
        &format!("timeline-approval-reason-label-{request_id}"),
    );
    let reason_bounds = required_bounds(
        &mut session.visual,
        &format!("timeline-approval-reason-{request_id}"),
    );
    let approve_bounds = required_bounds(
        &mut session.visual,
        &format!("timeline-approval-approve-{request_id}"),
    );
    assert_above("detail box", detail_bounds, "reason label", label_bounds);
    assert_above("reason label", label_bounds, "reason box", reason_bounds);
    assert_above(
        "reason box",
        reason_bounds,
        "approve button",
        approve_bounds,
    );
    let tree = support::a11y_tree(&mut session.visual);
    let (_root, nodes) = parse_a11y_tree(&tree);
    assert_single_label_text(&nodes, NORMAL_REASON);
    assert_single_label_text(&nodes, approval_texts::APPROVAL_REASON_LABEL);
    session
        .visual
        .simulate_click(approve_bounds.center(), Modifiers::none());
    support::draw(&mut session.visual);
    session.wait_card_done(&request_id);
    session.shutdown();
}

#[gpui::test]
fn b4_b31_b34_a18_real_server_names_invisible_chars_in_reason_and_keeps_order(
    cx: &mut TestAppContext,
) {
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL_ID,
        "title": TOOL_TITLE,
        "kind": TOOL_KIND_EXECUTE,
        "rawInput": {"command": INVISIBLE_COMMAND, "reason": INVISIBLE_REASON},
    });
    let mut session = start_session(cx, "invisible", tool_call);
    session.send_start_message();
    let request_id = session.wait_pending_card(true);
    let tree = support::a11y_tree(&mut session.visual);
    let (root, nodes) = parse_a11y_tree(&tree);
    let reason_selector = format!("timeline-approval-reason-{request_id}");
    let reason_nodes: Vec<_> = nodes
        .values()
        .filter(|node| element_id(node) == Some(reason_selector.as_str()))
        .collect();
    assert_eq!(reason_nodes.len(), 1, "expected one reason node");
    let reason_node = reason_nodes[0];
    assert!(
        is_label_role(reason_node),
        "reason node must have Label role"
    );
    let (label, value) = aria_pair(reason_node);
    assert_eq!(label, value, "aria.label must equal aria.value");
    let text = label.expect("reason aria label");
    assert_parts_in_order(text, &INVISIBLE_PARTS);
    let named_count = nodes
        .values()
        .filter(|node| {
            is_label_role(node)
                && aria_pair(node)
                    .0
                    .is_some_and(|item| item.contains(FIRST_INVISIBLE_NAME))
        })
        .count();
    assert_eq!(
        named_count, 1,
        "expected one Label node naming invisible chars"
    );
    assert_no_raw_chars(&root, &FORBIDDEN_RAW_CHARS);
    session.shutdown();
}

#[gpui::test]
fn b1_b4_b19_b21_real_server_omits_blank_reason_on_card(cx: &mut TestAppContext) {
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL_ID,
        "title": TOOL_TITLE,
        "kind": TOOL_KIND_EXECUTE,
        "reason": BLANK_REASON,
        "rawInput": {"command": BLANK_COMMAND},
    });
    let mut session = start_session(cx, "blank", tool_call);
    session.send_start_message();
    let request_id = session.wait_pending_card(false);
    assert!(
        support::bounds_of(
            &mut session.visual,
            &format!("timeline-approval-reason-{request_id}")
        )
        .is_none()
    );
    assert!(
        support::bounds_of(
            &mut session.visual,
            &format!("timeline-approval-reason-label-{request_id}")
        )
        .is_none()
    );
    let tree = support::a11y_tree(&mut session.visual);
    assert!(
        !tree.contains(approval_texts::APPROVAL_REASON_LABEL),
        "blank reason must omit the reason label from accessibility tree"
    );
    session.shutdown();
}
