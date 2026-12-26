//! Real-server window tests for hidden first pages under spec 11 B30, B31, B34 and B36.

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
use raktar_app::timeline_history_texts as texts;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{
    CheckRequestInput, ConnectionState, CreateProjectInput, CreateThreadInput,
    LocalAgentSettingsUpdate, PermissionMode, WorkStyle,
};
use raktar_store::{CommandStatus, CommitRequest, ReadModelChange, Store, TargetKind};
use support::composer;

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const PROVIDER_ID: &str = "local-acp";
const PROJECT_ID: &str = "project-hidden-first";
const THREAD_ID: &str = "thread-hidden-first";
const DEFAULT_MODEL: &str = "default";
const CMD_SETTINGS: &str = "cmd-settings";
const CMD_CHECK: &str = "cmd-check";
const CMD_PROJECT: &str = "cmd-project";
const CMD_THREAD: &str = "cmd-thread";
const SEED_COMMAND_ID: &str = "cmd-seed-hidden-first";
const SEED_COMMAND_NAME: &str = "seed-hidden-first";
const SEED_ACCEPTED_AT: i64 = 1;
const STATE_DB_FILE: &str = "state.db";
const KIND_RUN: &str = "run";
const KIND_ACTIVITY_ITEM: &str = "activity_item";
const THREAD_STREAM_PREFIX: &str = "thread:";
const RKM_HEADER: &str = "rkm1 1";
const STAMP_OLDER_START: &str = "2026-12-24T04:00:00Z";
const STAMP_OLDER_END: &str = "2026-12-24T04:01:00Z";
const STAMP_HIDDEN: &str = "2026-12-24T05:00:00Z";
const EMPTY_NOTE_ID: &str = "timeline-empty";
const OLDER_RUN_COUNT: u64 = 10;
const HIDDEN_RUN_COUNT: u64 = 501;
const WINDOW_WIDTH: f32 = 1000.0;
const WINDOW_HEIGHT: f32 = 700.0;
const SCROLL_POINT_X: f32 = 580.0;
const SCROLL_POINT_Y: f32 = 260.0;
const SCROLL_UP_LINES: f32 = 12.0;
const SCROLL_DOWN_LINES: f32 = -12.0;
const MAX_SCROLL_STEPS: usize = 60;
const SETTLE_POLL_PASSES: usize = 4;
const FIRST_OLDER_ROW: &str = "timeline-row-older-u-01";
const SECOND_OLDER_ROW: &str = "timeline-row-older-a-01";

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let dir = format!("raktar-app-hidden-first-{name}-{}-{id}", std::process::id());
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
        title: "Hidden first project".to_string(),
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
        title: "Hidden first thread".to_string(),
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

fn completed_run_change(run_id: &str, run_ordinal: u64, user_msg_id: &str) -> ReadModelChange {
    let text = format!(
        "{RKM_HEADER} {{\"run_id\":\"{run_id}\",\"thread_id\":\"{THREAD_ID}\",\
         \"ordinal\":u{run_ordinal},\"user_message_id\":\"{user_msg_id}\",\"status\":\"completed\",\
         \"provider\":\"{PROVIDER_ID}\",\"model\":\"{DEFAULT_MODEL}\",\
         \"requested_at\":\"{STAMP_OLDER_START}\",\"started_at\":\"{STAMP_OLDER_START}\",\
         \"completed_at\":\"{STAMP_OLDER_END}\"}}"
    );
    put_row(KIND_RUN, run_id.to_string(), text, run_ordinal)
}

fn cancelled_run_change(run_id: &str, run_ordinal: u64, user_msg_id: &str) -> ReadModelChange {
    let text = format!(
        "{RKM_HEADER} {{\"run_id\":\"{run_id}\",\"thread_id\":\"{THREAD_ID}\",\
         \"ordinal\":u{run_ordinal},\"user_message_id\":\"{user_msg_id}\",\"status\":\"cancelled\",\
         \"provider\":\"{PROVIDER_ID}\",\"model\":\"{DEFAULT_MODEL}\",\
         \"requested_at\":\"{STAMP_HIDDEN}\"}}"
    );
    put_row(KIND_RUN, run_id.to_string(), text, run_ordinal)
}

fn message_item_change(
    item_id: &str,
    run_id: &str,
    ordinal: u64,
    role: &str,
    maker: &str,
    text: &str,
    stamp: &str,
) -> ReadModelChange {
    let body = format!(
        "{{\"role\":\"{role}\",\"maker\":\"{maker}\",\"text\":\"{text}\",\"created_at\":\"{stamp}\"}}"
    );
    let record = format!(
        "{RKM_HEADER} {{\"item_id\":\"{item_id}\",\"thread_id\":\"{THREAD_ID}\",\
         \"run_id\":\"{run_id}\",\"ordinal\":u{ordinal},\"type\":\"message\",\
         \"status\":\"completed\",\"body\":{body},\"updated_at\":\"{stamp}\"}}"
    );
    put_row(KIND_ACTIVITY_ITEM, item_id.to_string(), record, ordinal)
}

fn push_older_visible_runs(changes: &mut Vec<ReadModelChange>) {
    for index in 1..=OLDER_RUN_COUNT {
        let run_id = format!("run-older-{index:02}");
        let user_id = format!("older-u-{index:02}");
        let assistant_id = format!("older-a-{index:02}");
        let user_ord = (index - 1) * 2 + 1;
        let assistant_ord = user_ord + 1;
        let user_text = format!("Older prompt {index}.");
        let assistant_text = format!("Older reply {index}.");
        changes.push(completed_run_change(&run_id, index, &user_id));
        changes.push(message_item_change(
            &user_id,
            &run_id,
            user_ord,
            "user",
            "user",
            &user_text,
            STAMP_OLDER_START,
        ));
        changes.push(message_item_change(
            &assistant_id,
            &run_id,
            assistant_ord,
            "assistant",
            "agent",
            &assistant_text,
            STAMP_OLDER_END,
        ));
    }
}

fn push_hidden_cancelled_runs(
    changes: &mut Vec<ReadModelChange>,
    run_offset: u64,
    item_offset: u64,
) {
    for index in 1..=HIDDEN_RUN_COUNT {
        let run_id = format!("run-hidden-{index:03}");
        let user_id = format!("hidden-u-{index:03}");
        let run_ordinal = run_offset + index;
        let item_ordinal = item_offset + index;
        let text = format!("Hidden cancelled prompt {index}.");
        changes.push(cancelled_run_change(&run_id, run_ordinal, &user_id));
        changes.push(message_item_change(
            &user_id,
            &run_id,
            item_ordinal,
            "user",
            "user",
            &text,
            STAMP_HIDDEN,
        ));
    }
}

fn seed_state_db(home: &Path, include_older_messages: bool) {
    let mut changes = Vec::new();
    let (run_offset, item_offset) = if include_older_messages {
        push_older_visible_runs(&mut changes);
        (OLDER_RUN_COUNT, OLDER_RUN_COUNT * 2)
    } else {
        (0, 0)
    };
    push_hidden_cancelled_runs(&mut changes, run_offset, item_offset);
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
        read_model_changes: changes,
        queued_actions: Vec::new(),
    };
    store.commit(request).expect("commit seeded read models");
}

fn seed_thread(home: &Path, include_older_messages: bool) {
    let (shell, _env, mut events) = spawn_real_shell(home);
    let model = configure_fake_agent(&shell, &mut events);
    create_project_and_thread(&shell, &mut events, &home.join("workspace"), model);
    shell.shutdown().expect("shutdown seeding shell");
    seed_state_db(home, include_older_messages);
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
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        pump_shell(shell, visual, window, started.elapsed());
        let ready = composer::with_main_view(visual, window, |view, _window, cx| {
            matches!(view.timeline_history_phase(cx), HistoryPhase::Ready { .. })
        });
        if ready {
            return;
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
            "timed out waiting for history phase hidden"
        );
        thread::sleep(POLL_STEP);
    }
}

fn click_load_control(visual: &mut VisualTestContext) {
    let bounds = support::bounds_of(visual, texts::HISTORY_LOAD_CONTROL_ID)
        .expect("history load control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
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

fn scroll_up_until(visual: &mut VisualTestContext, selector: &str) {
    for _ in 0..MAX_SCROLL_STEPS {
        if support::bounds_of(visual, selector).is_some() {
            return;
        }
        scroll_lines(visual, SCROLL_UP_LINES);
    }
    panic!("selector {selector} did not appear after scrolling up");
}

fn assert_hidden_without_further_load(
    shell: &SharedShell,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
) {
    for _ in 0..SETTLE_POLL_PASSES {
        scroll_lines(visual, SCROLL_UP_LINES);
        scroll_lines(visual, SCROLL_DOWN_LINES);
        pump_shell(shell, visual, window, started.elapsed());
        let phase = composer::with_main_view(visual, window, |view, _window, cx| {
            view.timeline_history_phase(cx)
        });
        assert_eq!(
            phase,
            HistoryPhase::Hidden,
            "history phase left Hidden: {phase:?}"
        );
    }
}

#[gpui::test]
fn b30_b31_b36_hidden_501_runs_shows_control_and_loads_older_messages(cx: &mut TestAppContext) {
    let home = TempHome::new("with-older");
    seed_thread(home.path(), true);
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

    wait_history_ready(&shell, &mut visual, window, started);
    assert!(support::bounds_of(&mut visual, EMPTY_NOTE_ID).is_none());
    assert!(support::bounds_of(&mut visual, texts::HISTORY_LOAD_CONTROL_ID).is_some());

    click_load_control(&mut visual);
    wait_history_hidden(&shell, &mut visual, window, started);
    assert!(support::bounds_of(&mut visual, EMPTY_NOTE_ID).is_none());
    assert!(support::bounds_of(&mut visual, texts::HISTORY_LOAD_CONTROL_ID).is_none());

    scroll_up_until(&mut visual, FIRST_OLDER_ROW);
    let m1 = support::bounds_of(&mut visual, FIRST_OLDER_ROW).expect("older-u-01 bounds");
    let m2 = support::bounds_of(&mut visual, SECOND_OLDER_ROW).expect("older-a-01 bounds");
    assert!(
        m1.top() < m2.top(),
        "expected {FIRST_OLDER_ROW} top ({:?}) above {SECOND_OLDER_ROW} top ({:?})",
        m1.top(),
        m2.top()
    );
    shell.shutdown();
}

#[gpui::test]
fn b30_b36_hidden_501_runs_without_older_messages_shows_empty_note_after_load(
    cx: &mut TestAppContext,
) {
    let home = TempHome::new("only-hidden");
    seed_thread(home.path(), false);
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

    wait_history_ready(&shell, &mut visual, window, started);
    assert!(support::bounds_of(&mut visual, EMPTY_NOTE_ID).is_none());
    assert!(support::bounds_of(&mut visual, texts::HISTORY_LOAD_CONTROL_ID).is_some());

    click_load_control(&mut visual);
    wait_history_hidden(&shell, &mut visual, window, started);
    assert!(support::bounds_of(&mut visual, texts::HISTORY_LOAD_CONTROL_ID).is_none());
    assert!(support::bounds_of(&mut visual, EMPTY_NOTE_ID).is_some());

    assert_hidden_without_further_load(&shell, &mut visual, window, started);
    assert!(support::bounds_of(&mut visual, EMPTY_NOTE_ID).is_some());
    shell.shutdown();
}
