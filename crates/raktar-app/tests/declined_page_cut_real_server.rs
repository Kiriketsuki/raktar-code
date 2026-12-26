//! Real-server desktop test proving declined request-call pairs do not split at page cuts.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px, size,
};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::timeline_history::{HistoryLoadPort, HistoryLoadRequest, HistoryPhase};
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{
    CheckRequestInput, ConnectionState, CreateProjectInput, CreateThreadInput,
    LocalAgentSettingsUpdate, PermissionMode, WorkStyle,
};
use raktar_store::{CommandStatus, CommitRequest, ReadModelChange, Store, TargetKind};
use serde_json::Value;
use support::composer;

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const PROVIDER_ID: &str = "local-acp";
const PROJECT_ID: &str = "project-page-cut";
const THREAD_ID: &str = "thread-page-cut";
const RUN_ID: &str = "run-1";
const DEFAULT_MODEL: &str = "default";
const CMD_SETTINGS: &str = "cmd-settings";
const CMD_CHECK: &str = "cmd-check";
const CMD_PROJECT: &str = "cmd-project";
const CMD_THREAD: &str = "cmd-thread";
const SEED_COMMAND_ID: &str = "cmd-seed-page-cut";
const SEED_COMMAND_NAME: &str = "seed-page-cut";
const SEED_ACCEPTED_AT: i64 = 1;
const STATE_DB_FILE: &str = "state.db";
const KIND_RUN: &str = "run";
const KIND_APPROVAL_REQUEST: &str = "approval_request";
const KIND_ACTIVITY_ITEM: &str = "activity_item";
const THREAD_STREAM_PREFIX: &str = "thread:";
const RKM_HEADER: &str = "rkm1 1";
const START_MSG_ID: &str = "msg-start";
const END_MSG_ID: &str = "msg-end";
const REQ_PAGE_1_ID: &str = "req-page-1";
const CMD_PAGE_1_ID: &str = "cmd-page-1";
const REQ_PAGE_2_ID: &str = "req-page-2";
const CMD_PAGE_2_ID: &str = "cmd-page-2";
const ORDINAL_START: u64 = 1;
const ORDINAL_REQ_PAGE_2: u64 = 431;
const ORDINAL_CMD_PAGE_2: u64 = 432;
const ORDINAL_REQ_PAGE_1: u64 = 1430;
const ORDINAL_CMD_PAGE_1: u64 = 1431;
const ORDINAL_END: u64 = 1505;
const STAMP_START: &str = "2026-12-24T04:00:00Z";
const STAMP_PAGE_2_START: &str = "2026-12-24T04:01:00Z";
const STAMP_PAGE_2_END: &str = "2026-12-24T04:01:01Z";
const STAMP_PAGE_1_START: &str = "2026-12-24T04:02:00Z";
const STAMP_PAGE_1_END: &str = "2026-12-24T04:02:01Z";
const STAMP_END: &str = "2026-12-24T04:10:00Z";
const WINDOW_WIDTH: f32 = 1000.0;
const WINDOW_HEIGHT: f32 = 700.0;
const SCROLL_POINT_X: f32 = 580.0;
const SCROLL_POINT_Y: f32 = 260.0;
const SCROLL_UP_FINE_LINES: f32 = 12.0;
const SCROLL_UP_COARSE_LINES: f32 = 24.0;
const SCROLL_DOWN_FINE_LINES: f32 = -12.0;
const MAX_FINE_SCROLL_STEPS: usize = 40;
const MAX_COARSE_SCROLL_STEPS: usize = 200;
const MAX_DOWN_SCROLL_STEPS: usize = 120;
const MAX_FOLD_OPEN_PASSES: usize = 4;
const FOLD_PREFIX: &str = "fold:";
const TOOL_HEADER_PREFIX: &str = "timeline-tool-header-";
const START_ROW_SELECTOR: &str = "timeline-row-msg-start";
const STATE_DECLINED: &str = "Declined";
const STATE_STOPPED: &str = "Stopped";
const STATE_FAILED: &str = "Failed";

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let dir = format!("raktar-app-page-cut-{name}-{}-{id}", std::process::id());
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

impl HistoryLoadPort for SharedShell {
    fn start_history_load(&mut self, request: HistoryLoadRequest) -> Result<(), String> {
        self.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_history_page_read(request.request_id, request.thread_id, request.token)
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

fn spawn_real_shell(home: &Path) -> (ShellHandle, String, Vec<ShellEvent>) {
    let binary = find_server_binary().expect("find server binary");
    let config = LauncherConfig::new(home.to_path_buf());
    let launcher = LocalServerLauncher::with_binary(config, binary).expect("create launcher");
    let mut local_shell = LocalConnectionShell::new(launcher);
    local_shell.start(Duration::ZERO).expect("start shell");
    let shell = ShellHandle::spawn(local_shell, Instant::now()).expect("spawn shell worker");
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
    (shell, environment_id, events)
}

fn wait_event(
    shell: &ShellHandle,
    buffer: &mut Vec<ShellEvent>,
    mut done: impl FnMut(&ShellEvent) -> bool,
) -> ShellEvent {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        buffer.extend(shell.drain_events());
        if let Some(event) = buffer.iter().find(|event| done(event)) {
            return event.clone();
        }
        assert!(Instant::now() < deadline, "real server event timed out");
        thread::sleep(POLL_STEP);
    }
}

fn configure_fake_agent(shell: &ShellHandle, events: &mut Vec<ShellEvent>) -> String {
    let executable = support::find_fake_agent_binary()
        .to_string_lossy()
        .into_owned();
    let update = LocalAgentSettingsUpdate {
        enabled: true,
        display_name: Some("Fake agent".to_string()),
        executable,
        arguments: vec!["--turn-script".to_string(), "end-turn".to_string()],
        environment_variables: Vec::new(),
    };
    shell
        .for_identity(shell.live_connection().1)
        .start_local_agent_settings_update(CMD_SETTINGS.to_string(), update)
        .expect("start settings update");
    wait_event(shell, events, |event| {
        matches!(event, ShellEvent::LocalAgentSettingsUpdate { command_id, result }
            if command_id == CMD_SETTINGS && result.is_ok())
    });
    let check = CheckRequestInput {
        provider_id: Some(PROVIDER_ID.to_string()),
    };
    shell
        .for_identity(shell.live_connection().1)
        .request_check(CMD_CHECK.to_string(), check)
        .expect("request check");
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
        .unwrap_or_else(|| DEFAULT_MODEL.to_string())
}

fn create_project_and_thread(
    shell: &ShellHandle,
    events: &mut Vec<ShellEvent>,
    workspace: &Path,
    model: String,
) {
    let project = CreateProjectInput {
        project_id: PROJECT_ID.to_string(),
        title: "Page cut project".to_string(),
        workspace_root: workspace.to_string_lossy().into_owned(),
        create_folder: true,
    };
    shell
        .for_identity(shell.live_connection().1)
        .start_project_create(CMD_PROJECT.to_string(), project)
        .expect("create project");
    wait_event(shell, events, |event| {
        matches!(event, ShellEvent::ProjectCreate { command_id, result }
            if command_id == CMD_PROJECT && result.is_ok())
    });
    let thread = CreateThreadInput {
        thread_id: Some(THREAD_ID.to_string()),
        project_id: PROJECT_ID.to_string(),
        title: "Page cut thread".to_string(),
        provider_id: PROVIDER_ID.to_string(),
        model,
        permission_mode: PermissionMode::AskFirst,
        work_style: WorkStyle::NormalWork,
        first_message: None,
    };
    shell
        .for_identity(shell.live_connection().1)
        .start_create_thread(CMD_THREAD.to_string(), thread)
        .expect("create thread");
    wait_event(shell, events, |event| {
        matches!(event, ShellEvent::CreateThread { command_id, result }
            if command_id == CMD_THREAD && result.is_ok())
    });
}

fn run_record_text() -> String {
    format!(
        "{RKM_HEADER} {{\"run_id\":\"{RUN_ID}\",\"thread_id\":\"{THREAD_ID}\",\
         \"ordinal\":u1,\"user_message_id\":\"{START_MSG_ID}\",\"status\":\"completed\",\
         \"provider\":\"{PROVIDER_ID}\",\"model\":\"{DEFAULT_MODEL}\",\
         \"requested_at\":\"{STAMP_START}\",\"started_at\":\"{STAMP_START}\",\
         \"completed_at\":\"{STAMP_END}\"}}"
    )
}

fn item_record_text(
    item_id: &str,
    ordinal: u64,
    item_type: &str,
    status: &str,
    body: &str,
    updated_at: &str,
) -> String {
    format!(
        "{RKM_HEADER} {{\"item_id\":\"{item_id}\",\"thread_id\":\"{THREAD_ID}\",\
         \"run_id\":\"{RUN_ID}\",\"ordinal\":u{ordinal},\"type\":\"{item_type}\",\
         \"status\":\"{status}\",\"body\":{body},\"updated_at\":\"{updated_at}\"}}"
    )
}

fn put_row(kind: &str, key: String, record_text: String, ordinal: u64) -> ReadModelChange {
    let place = i64::try_from(ordinal).expect("ordinal fits i64");
    ReadModelChange::Put {
        kind: kind.to_string(),
        key,
        record_text,
        thread_id: Some(THREAD_ID.to_string()),
        place: Some(place),
    }
}

fn activity_item_change(
    item_id: &str,
    ordinal: u64,
    item_type: &str,
    status: &str,
    body: &str,
    updated_at: &str,
) -> ReadModelChange {
    let text = item_record_text(item_id, ordinal, item_type, status, body, updated_at);
    put_row(KIND_ACTIVITY_ITEM, item_id.to_string(), text, ordinal)
}

fn declined_request_change(
    req_id: &str,
    tool_id: &str,
    detail: &str,
    ordinal: u64,
    start: &str,
    end: &str,
) -> ReadModelChange {
    let id = format!("request:{req_id}");
    let body = format!(
        "{{\"request_id\":\"{req_id}\",\"kind\":\"command\",\"detail\":\"{detail}\",\
         \"started_at\":\"{start}\",\"completed_at\":\"{end}\",\
         \"approval_decision\":\"decline\",\"tool_item_id\":\"{tool_id}\"}}"
    );
    activity_item_change(&id, ordinal, "approval_request", "cancelled", &body, end)
}

fn command_change(
    item_id: &str,
    ordinal: u64,
    title: &str,
    input: &str,
    start: &str,
    end: &str,
) -> ReadModelChange {
    let body =
        format!("{{\"title\":\"{title}\",\"input\":\"{input}\",\"created_at\":\"{start}\"}}");
    activity_item_change(item_id, ordinal, "command", "cancelled", &body, end)
}

fn pair_item_change(ordinal: u64) -> Option<ReadModelChange> {
    let change = match ordinal {
        ORDINAL_REQ_PAGE_2 => declined_request_change(
            REQ_PAGE_2_ID,
            CMD_PAGE_2_ID,
            "echo page-2",
            ordinal,
            STAMP_PAGE_2_START,
            STAMP_PAGE_2_END,
        ),
        ORDINAL_CMD_PAGE_2 => command_change(
            CMD_PAGE_2_ID,
            ordinal,
            "Page two check",
            "echo page-2",
            STAMP_PAGE_2_START,
            STAMP_PAGE_2_END,
        ),
        ORDINAL_REQ_PAGE_1 => declined_request_change(
            REQ_PAGE_1_ID,
            CMD_PAGE_1_ID,
            "echo page-1",
            ordinal,
            STAMP_PAGE_1_START,
            STAMP_PAGE_1_END,
        ),
        ORDINAL_CMD_PAGE_1 => command_change(
            CMD_PAGE_1_ID,
            ordinal,
            "Page one check",
            "echo page-1",
            STAMP_PAGE_1_START,
            STAMP_PAGE_1_END,
        ),
        _ => return None,
    };
    Some(change)
}

fn item_change_for_ordinal(ordinal: u64) -> ReadModelChange {
    if let Some(change) = pair_item_change(ordinal) {
        return change;
    }
    match ordinal {
        ORDINAL_START => {
            let body = format!(
                "{{\"role\":\"user\",\"maker\":\"user\",\"text\":\"Start long run.\",\"created_at\":\"{STAMP_START}\"}}"
            );
            activity_item_change(
                START_MSG_ID,
                ordinal,
                "message",
                "completed",
                &body,
                STAMP_START,
            )
        }
        ORDINAL_END => {
            let body = format!(
                "{{\"role\":\"assistant\",\"maker\":\"agent\",\"text\":\"Done.\",\"created_at\":\"{STAMP_END}\"}}"
            );
            activity_item_change(
                END_MSG_ID,
                ordinal,
                "message",
                "completed",
                &body,
                STAMP_END,
            )
        }
        _ => {
            let id = format!("notice-{ordinal:04}");
            let body = format!("{{\"text\":\"Step {ordinal}\"}}");
            activity_item_change(&id, ordinal, "notice", "completed", &body, STAMP_START)
        }
    }
}

fn approval_record_change(req_id: &str, ordinal: u64, start: &str, end: &str) -> ReadModelChange {
    let text = format!(
        "{RKM_HEADER} {{\"request_id\":\"{req_id}\",\"kind\":\"command\",\
         \"state\":\"resolved\",\"approval_decision\":\"decline\",\"answer_state\":\"live\",\
         \"created_at\":\"{start}\",\"resolved_at\":\"{end}\"}}"
    );
    put_row(KIND_APPROVAL_REQUEST, req_id.to_string(), text, ordinal)
}

fn build_seed_changes() -> Vec<ReadModelChange> {
    let mut changes = Vec::with_capacity(usize::try_from(ORDINAL_END).expect("len") + 3);
    changes.push(put_row(KIND_RUN, RUN_ID.to_string(), run_record_text(), 1));
    changes.push(approval_record_change(
        REQ_PAGE_2_ID,
        ORDINAL_REQ_PAGE_2,
        STAMP_PAGE_2_START,
        STAMP_PAGE_2_END,
    ));
    changes.push(approval_record_change(
        REQ_PAGE_1_ID,
        ORDINAL_REQ_PAGE_1,
        STAMP_PAGE_1_START,
        STAMP_PAGE_1_END,
    ));
    for ordinal in ORDINAL_START..=ORDINAL_END {
        changes.push(item_change_for_ordinal(ordinal));
    }
    changes
}

fn seed_state_db(home: &Path) {
    let mut store = Store::open(home.join(STATE_DB_FILE)).expect("open state database");
    let request = CommitRequest {
        command_id: SEED_COMMAND_ID.to_string(),
        target_kind: TargetKind::Thread,
        target: THREAD_ID.to_string(),
        target_stream: format!("{THREAD_STREAM_PREFIX}{THREAD_ID}"),
        command_name: SEED_COMMAND_NAME.to_string(),
        accepted_at: SEED_ACCEPTED_AT,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: Vec::new(),
        read_model_changes: build_seed_changes(),
        queued_actions: Vec::new(),
    };
    store.commit(request).expect("commit seeded read models");
}

fn seed_thread_for_page_cuts(home: &Path) {
    let (shell, _env, mut events) = spawn_real_shell(home);
    let model = configure_fake_agent(&shell, &mut events);
    create_project_and_thread(&shell, &mut events, &home.join("workspace"), model);
    shell.shutdown().expect("shutdown seeding shell");
    seed_state_db(home);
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
    visual.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    composer::with_main_view(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (window, visual)
}

fn pump_shell(
    shell: &SharedShell,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    now: Duration,
) {
    let events = shell.with(ShellHandle::drain_events);
    composer::with_main_view(visual, window, |view, _window, cx| {
        for event in events {
            view.apply_shell_event(event, now, cx);
        }
        view.poll_at(now, cx);
    });
    support::draw(visual);
}

fn wait_history_ready(
    shell: &SharedShell,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
    excluded_token: Option<&str>,
) -> String {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        pump_shell(shell, visual, window, started.elapsed());
        let phase = composer::with_main_view(visual, window, |view, _window, cx| {
            view.timeline_history_phase(cx)
        });
        if let HistoryPhase::Ready { token } = phase
            && excluded_token != Some(token.as_str())
        {
            return token;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for ready history phase"
        );
        thread::sleep(POLL_STEP);
    }
}

fn wait_history_hidden(
    shell: &SharedShell,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        pump_shell(shell, visual, window, started.elapsed());
        let done = composer::with_main_view(visual, window, |view, _window, cx| {
            matches!(view.timeline_history_phase(cx), HistoryPhase::Hidden)
        });
        if done {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for last history page"
        );
        thread::sleep(POLL_STEP);
    }
}

fn open_all_folds(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    for _ in 0..MAX_FOLD_OPEN_PASSES {
        let fold_keys = composer::with_main_view(visual, window, |view, _window, cx| {
            view.timeline_row_ids(cx)
                .into_iter()
                .filter(|id| id.starts_with(FOLD_PREFIX))
                .collect::<Vec<_>>()
        });
        if fold_keys.is_empty() {
            break;
        }
        composer::with_main_view(visual, window, |view, _window, cx| {
            view.open_timeline_folds(&fold_keys, cx);
        });
        support::draw(visual);
    }
}

fn scroll_lines(visual: &mut VisualTestContext, lines_y: f32) {
    let at = point(px(SCROLL_POINT_X), px(SCROLL_POINT_Y));
    visual.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
    support::draw(visual);
    visual.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0.0, lines_y)),
        ..Default::default()
    });
    support::draw(visual);
}

fn scroll_up_to_tool_header(visual: &mut VisualTestContext, item_id: &str) {
    let selector = format!("{TOOL_HEADER_PREFIX}{item_id}");
    for _ in 0..MAX_FINE_SCROLL_STEPS {
        if support::bounds_of(visual, &selector).is_some() {
            return;
        }
        scroll_lines(visual, SCROLL_UP_FINE_LINES);
    }
    panic!("tool header {selector} did not appear after scrolling up");
}

fn scroll_to_tool_header_from_far(visual: &mut VisualTestContext, item_id: &str) {
    let selector = format!("{TOOL_HEADER_PREFIX}{item_id}");
    let mut reached_top = false;
    for _ in 0..MAX_COARSE_SCROLL_STEPS {
        if support::bounds_of(visual, &selector).is_some() {
            return;
        }
        if support::bounds_of(visual, START_ROW_SELECTOR).is_some() {
            reached_top = true;
            break;
        }
        scroll_lines(visual, SCROLL_UP_COARSE_LINES);
    }
    assert!(reached_top, "did not reach top or {selector}");
    for _ in 0..MAX_DOWN_SCROLL_STEPS {
        if support::bounds_of(visual, &selector).is_some() {
            return;
        }
        scroll_lines(visual, SCROLL_DOWN_FINE_LINES);
    }
    panic!("tool header {selector} did not appear after scrolling down");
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

fn assert_command_presence(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    item_id: &str,
    expected: bool,
) {
    let present = composer::with_main_view(visual, window, |view, _window, cx| {
        view.timeline_row_ids(cx).iter().any(|id| id == item_id)
    });
    assert_eq!(present, expected, "row {item_id} presence mismatch");
    if !expected {
        let tree = support::a11y_tree(visual);
        assert!(
            tool_header_label(&tree, item_id).is_none(),
            "unexpected tool header for {item_id} on current page"
        );
    }
}

fn connect_and_open_thread(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    shell: &SharedShell,
    environment_id: String,
    initial_events: Vec<ShellEvent>,
    started: Instant,
) {
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .set_thread(Some(THREAD_ID.to_string()))
            .expect("subscribe thread");
    });
    let route = Route::Thread {
        environment_id,
        thread_id: THREAD_ID.to_string(),
    };
    composer::with_main_view(visual, window, |view, window, cx| {
        view.set_timeline_history_port(Box::new(shell.clone()), cx);
        for event in initial_events {
            view.apply_shell_event(event, started.elapsed(), cx);
        }
        view.open_route(route, window, cx);
    });
    support::draw(visual);
}

fn request_older_history(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    composer::with_main_view(visual, window, |view, _window, cx| {
        view.press_timeline_load_older_history(cx);
    });
    support::draw(visual);
}

fn assert_history_ready_token(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    expected_token: &str,
) {
    let phase = composer::with_main_view(visual, window, |view, _window, cx| {
        view.timeline_history_phase(cx)
    });
    assert_eq!(
        phase,
        HistoryPhase::Ready {
            token: expected_token.to_string()
        }
    );
}

#[gpui::test]
fn declined_page_cut_real_server_keeps_pairs_together_across_pages(cx: &mut TestAppContext) {
    let home = TempHome::new("pairs");
    seed_thread_for_page_cuts(home.path());
    let (handle, environment_id, initial_events) = spawn_real_shell(home.path());
    let shell = SharedShell::new(handle);
    let _guard = ShellGuard(shell.clone());
    let (window, mut visual) = open_test_window(cx, home.path());
    let started = Instant::now();
    connect_and_open_thread(
        &mut visual,
        window,
        &shell,
        environment_id,
        initial_events,
        started,
    );

    // Page 1 ends after the page 1 cut pair so cmd-page-1 is not shown as Stopped.
    let page_1_token = wait_history_ready(&shell, &mut visual, window, started, None);
    open_all_folds(&mut visual, window);
    assert_command_presence(&mut visual, window, CMD_PAGE_1_ID, false);
    assert_command_presence(&mut visual, window, CMD_PAGE_2_ID, false);

    // Page 2 brings req-page-1 and cmd-page-1 together while page 3 remains unloaded.
    request_older_history(&mut visual, window);
    let page_2_token =
        wait_history_ready(&shell, &mut visual, window, started, Some(&page_1_token));
    open_all_folds(&mut visual, window);
    assert_command_presence(&mut visual, window, CMD_PAGE_1_ID, true);
    assert_command_presence(&mut visual, window, CMD_PAGE_2_ID, false);
    scroll_up_to_tool_header(&mut visual, CMD_PAGE_1_ID);
    pump_shell(&shell, &mut visual, window, started.elapsed());
    assert_history_ready_token(&mut visual, window, &page_2_token);
    assert_declined_tool_row(&mut visual, CMD_PAGE_1_ID);

    // Page 3 brings req-page-2 and cmd-page-2 together with no older page remaining.
    request_older_history(&mut visual, window);
    wait_history_hidden(&shell, &mut visual, window, started);
    open_all_folds(&mut visual, window);
    assert_command_presence(&mut visual, window, CMD_PAGE_2_ID, true);
    scroll_to_tool_header_from_far(&mut visual, CMD_PAGE_2_ID);
    assert_declined_tool_row(&mut visual, CMD_PAGE_2_ID);
    shell.shutdown();
}
