//! Real-server timeline view tests for plan rows. Spec 11 B18, B19, B63, A18 and 05 B25.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::plan_row::{plan_detail, plan_summary};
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
const PROVIDER_ID: &str = "local-acp";
const PROJECT_ID: &str = "project-plan-real";
const THREAD_ID: &str = "thread-plan-real";
const START_MESSAGE_ID: &str = "message-plan-start";
const START_MESSAGE_TEXT: &str = "Run plan turn";
const CMD_SETTINGS: &str = "cmd-plan-settings";
const CMD_CHECK: &str = "cmd-plan-check";
const CMD_PROJECT: &str = "cmd-plan-project";
const CMD_THREAD: &str = "cmd-plan-thread";
const CMD_SEND: &str = "cmd-plan-send";
const SCRIPT_FOUR_REMOVED: &str = "plan-four-removed";
const SCRIPT_FOUR_THEN_EMPTY: &str = "plan-four-then-empty";
const SCRIPT_FOUR_THEN_CANCELLED: &str = "plan-four-then-cancelled";
const SCRIPT_EMPTY: &str = "plan-empty";
const SCRIPT_FIRST_CANCELLED: &str = "plan-first-cancelled";
const GATE_DIR_NAME: &str = "plan-gate";
const STAGE_1_DONE: &str = "stage-1.done";
const STAGE_2_GO: &str = "stage-2.go";
const STAGE_2_DONE: &str = "stage-2.done";
const STAGE_3_GO: &str = "stage-3.go";
const GATE_GO_CONTENT: &[u8] = b"go";
const ITEM_TYPE_PLAN: &str = "plan";
const STATUS_COMPLETED: &str = "completed";
const STEP_ONE: &str = "Step one done";
const STEP_TWO: &str = "Step two running";
const STEP_THREE: &str = "Step three pending";
const STEP_FOUR: &str = "Step four pending";
const PLAN_COUNT_LABEL: &str = "Plan: 1 of 4 steps done";
const PLAN_ZERO_LABEL: &str = "Plan: 0 of 0 steps done";
const TOOL_ROW_PREFIX: &str = "timeline-tool-row-";
const TOOL_HEADER_PREFIX: &str = "timeline-tool-header-";
const TOOL_DETAIL_PREFIX: &str = "timeline-tool-detail-";
const TOOL_DISCLOSURE_PREFIX: &str = "timeline-tool-disclosure-";
const FOLD_RUN_PREFIX: &str = "fold:run:";

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let dir = format!("raktar-app-plan-real-{name}-{}-{id}", std::process::id());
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
    args: &[String],
) -> String {
    let executable = support::find_fake_agent_binary()
        .to_string_lossy()
        .into_owned();
    let update = LocalAgentSettingsUpdate {
        enabled: true,
        display_name: Some("Fake agent".to_string()),
        executable,
        arguments: args.to_vec(),
        environment_variables: Vec::new(),
    };
    shell.with(|h| {
        h.start_local_agent_settings_update(CMD_SETTINGS.to_string(), update)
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
        h.request_check(CMD_CHECK.to_string(), check)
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
        title: "Plan project".to_string(),
        workspace_root: workspace.to_string_lossy().into_owned(),
        create_folder: true,
    };
    shell.with(|h| {
        h.start_project_create(CMD_PROJECT.to_string(), project)
            .expect("project")
    });
    wait_event(shell, events, |event| {
        matches!(event, ShellEvent::ProjectCreate { command_id, result }
            if command_id == CMD_PROJECT && result.is_ok())
    });
    let thread = CreateThreadInput {
        thread_id: Some(THREAD_ID.to_string()),
        project_id: PROJECT_ID.to_string(),
        title: "Plan thread".to_string(),
        provider_id: PROVIDER_ID.to_string(),
        model,
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::NormalWork,
        first_message: None,
    };
    shell.with(|h| {
        h.start_create_thread(CMD_THREAD.to_string(), thread)
            .expect("thread")
    });
    wait_event(shell, events, |event| {
        matches!(event, ShellEvent::CreateThread { command_id, result }
            if command_id == CMD_THREAD && result.is_ok())
    });
    shell.with(|h| {
        h.set_thread(Some(THREAD_ID.to_string()))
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

fn start_session(cx: &mut TestAppContext, home: &TempHome, args: &[String]) -> Session {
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
            h.start_send_message(CMD_SEND.to_string(), input)
                .expect("send")
        });
    }

    fn open_run_folds(&mut self) {
        let keys: Vec<String> = timeline_ids(self)
            .into_iter()
            .filter(|id| id.starts_with(FOLD_RUN_PREFIX))
            .collect();
        if !keys.is_empty() {
            composer::with_main_view(&mut self.visual, self.window, |view, _, cx| {
                view.open_timeline_folds(&keys, cx);
            });
            support::draw(&mut self.visual);
        }
    }

    fn shutdown(self) {
        self.shell.shutdown();
    }
}

fn find_plan_item(projection: &Value) -> Option<&Value> {
    projection
        .get("items")?
        .as_array()?
        .iter()
        .find(|entry| entry.get("type").and_then(Value::as_str) == Some(ITEM_TYPE_PLAN))
}

fn plan_steps_len(projection: &Value) -> Option<usize> {
    find_plan_item(projection)?
        .get("body")?
        .get("steps")?
        .as_array()
        .map(Vec::len)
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

fn timeline_ids(session: &mut Session) -> Vec<String> {
    composer::with_main_view(&mut session.visual, session.window, |view, _, cx| {
        view.timeline_row_ids(cx)
    })
}

fn wait_gate_file(path: &Path) {
    let deadline = Instant::now() + WAIT_LIMIT;
    while !path.is_file() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {}",
            path.display()
        );
        thread::sleep(POLL_STEP);
    }
}

fn write_gate(dir: &Path, name: &str) {
    fs::write(dir.join(name), GATE_GO_CONTENT).expect("write gate");
}

fn gated_args(script: &str, gate_dir: &Path) -> Vec<String> {
    vec![
        "--turn-script".to_string(),
        script.to_string(),
        "--plan-gate-dir".to_string(),
        gate_dir.to_string_lossy().into_owned(),
    ]
}

fn wait_and_open_plan_row(session: &mut Session) -> String {
    let mut plan_id = String::new();
    session.wait_pumped("four-step plan row", |session| {
        let Some(plan) = session.latest_projection.as_ref().and_then(find_plan_item) else {
            return false;
        };
        let Some(id) = plan.get("item_id").and_then(Value::as_str) else {
            return false;
        };
        if support::bounds_of(&mut session.visual, &format!("{TOOL_HEADER_PREFIX}{id}")).is_some() {
            plan_id = id.to_string();
            return true;
        }
        false
    });
    let header = support::bounds_of(
        &mut session.visual,
        &format!("{TOOL_HEADER_PREFIX}{plan_id}"),
    )
    .expect("plan header bounds");
    session
        .visual
        .simulate_click(header.center(), Modifiers::default());
    support::draw(&mut session.visual);
    plan_id
}

fn assert_four_step_row_open(visual: &mut VisualTestContext, plan_id: &str, plan_item: &Value) {
    let tree = support::a11y_tree(visual);
    let label = element_aria_label(&tree, &format!("{TOOL_HEADER_PREFIX}{plan_id}"))
        .expect("plan row header label");
    assert!(
        label.contains(PLAN_COUNT_LABEL),
        "unexpected label: {label}"
    );
    assert!(label.contains(STEP_TWO), "missing current step: {label}");
    assert!(support::bounds_of(visual, &format!("{TOOL_DETAIL_PREFIX}{plan_id}")).is_some());
    let summary = plan_summary(plan_item).expect("plan summary");
    assert_eq!((summary.done, summary.total), (1, 4));
    assert_eq!(summary.current.as_deref(), Some(STEP_TWO));
    let detail = plan_detail(plan_item).expect("plan detail");
    for expected in [STEP_ONE, STEP_TWO, STEP_THREE, STEP_FOUR] {
        assert!(detail.contains(expected), "missing {expected} in {detail}");
    }
}

fn assert_zero_of_zero_cannot_open(visual: &mut VisualTestContext, plan_id: &str) {
    let header = support::bounds_of(visual, &format!("{TOOL_HEADER_PREFIX}{plan_id}"))
        .expect("zero of zero plan header");
    assert!(support::bounds_of(visual, &format!("{TOOL_DISCLOSURE_PREFIX}{plan_id}")).is_none());
    assert!(support::bounds_of(visual, &format!("{TOOL_DETAIL_PREFIX}{plan_id}")).is_none());
    visual.simulate_click(header.center(), Modifiers::default());
    support::draw(visual);
    assert!(support::bounds_of(visual, &format!("{TOOL_DETAIL_PREFIX}{plan_id}")).is_none());
    let tree = support::a11y_tree(visual);
    assert!(
        tree.contains(PLAN_ZERO_LABEL),
        "missing {PLAN_ZERO_LABEL} in a11y tree"
    );
    assert!(!tree.contains(STEP_TWO), "unexpected old step in a11y tree");
}

fn start_gated_four_step_session(
    cx: &mut TestAppContext,
    name: &str,
    script: &str,
) -> (TempHome, PathBuf, Session, String) {
    let home = TempHome::new(name);
    let gate_dir = home.path().join(GATE_DIR_NAME);
    fs::create_dir_all(&gate_dir).expect("create gate dir");
    let mut session = start_session(cx, &home, &gated_args(script, &gate_dir));
    session.send_start_message();
    wait_gate_file(&gate_dir.join(STAGE_1_DONE));
    let plan_id = wait_and_open_plan_row(&mut session);
    let before = session
        .latest_projection
        .as_ref()
        .and_then(find_plan_item)
        .expect("plan before update")
        .clone();
    assert_four_step_row_open(&mut session.visual, &plan_id, &before);
    (home, gate_dir, session, plan_id)
}

#[gpui::test]
fn b63_b19_a18_a25_real_server_empty_update_shows_zero_of_zero_and_stays_below_final(
    cx: &mut TestAppContext,
) {
    let (_home, gate_dir, mut session, plan_id) =
        start_gated_four_step_session(cx, "four-empty", SCRIPT_FOUR_THEN_EMPTY);
    write_gate(&gate_dir, STAGE_2_GO);
    wait_gate_file(&gate_dir.join(STAGE_2_DONE));
    session.wait_pumped("empty steps on plan item", |session| {
        session.latest_projection.as_ref().and_then(plan_steps_len) == Some(0)
    });
    assert_zero_of_zero_cannot_open(&mut session.visual, &plan_id);
    write_gate(&gate_dir, STAGE_3_GO);
    session.wait_pumped("run completed", |session| {
        session
            .latest_projection
            .as_ref()
            .and_then(first_run_status)
            == Some(STATUS_COMPLETED)
    });
    assert_zero_of_zero_cannot_open(&mut session.visual, &plan_id);
    session.shutdown();
}

#[gpui::test]
fn b63_b19_a18_real_server_all_cancelled_shows_zero_of_zero_and_folds(cx: &mut TestAppContext) {
    let (_home, gate_dir, mut session, plan_id) =
        start_gated_four_step_session(cx, "four-cancelled", SCRIPT_FOUR_THEN_CANCELLED);
    write_gate(&gate_dir, STAGE_2_GO);
    wait_gate_file(&gate_dir.join(STAGE_2_DONE));
    session.wait_pumped("all-cancelled plan completed", |session| {
        session.latest_projection.as_ref().and_then(plan_steps_len) == Some(0)
            && session
                .latest_projection
                .as_ref()
                .and_then(find_plan_item)
                .and_then(|plan| plan.get("status"))
                .and_then(Value::as_str)
                == Some(STATUS_COMPLETED)
    });
    assert_zero_of_zero_cannot_open(&mut session.visual, &plan_id);
    write_gate(&gate_dir, STAGE_3_GO);
    session.wait_pumped("run completed", |session| {
        session
            .latest_projection
            .as_ref()
            .and_then(first_run_status)
            == Some(STATUS_COMPLETED)
    });
    assert!(
        support::bounds_of(&mut session.visual, &format!("{TOOL_ROW_PREFIX}{plan_id}")).is_none()
    );
    assert!(
        timeline_ids(&mut session)
            .iter()
            .any(|id| id.starts_with(FOLD_RUN_PREFIX))
    );
    session.shutdown();
}

#[gpui::test]
fn b63_a18_real_server_removed_plan_keeps_row_counts_and_open_detail(cx: &mut TestAppContext) {
    let (_home, gate_dir, mut session, plan_id) =
        start_gated_four_step_session(cx, "four-removed", SCRIPT_FOUR_REMOVED);
    write_gate(&gate_dir, STAGE_2_GO);
    wait_gate_file(&gate_dir.join(STAGE_2_DONE));
    session.wait_pumped("removed plan status completed", |session| {
        session
            .latest_projection
            .as_ref()
            .and_then(find_plan_item)
            .and_then(|plan| plan.get("status"))
            .and_then(Value::as_str)
            == Some(STATUS_COMPLETED)
    });
    let after = session
        .latest_projection
        .as_ref()
        .and_then(find_plan_item)
        .expect("plan after removal")
        .clone();
    assert_four_step_row_open(&mut session.visual, &plan_id, &after);
    write_gate(&gate_dir, STAGE_3_GO);
    session.wait_pumped("run completed", |session| {
        session
            .latest_projection
            .as_ref()
            .and_then(first_run_status)
            == Some(STATUS_COMPLETED)
    });
    assert!(
        support::bounds_of(&mut session.visual, &format!("{TOOL_ROW_PREFIX}{plan_id}")).is_none()
    );
    assert!(
        timeline_ids(&mut session)
            .iter()
            .any(|id| id.starts_with(FOLD_RUN_PREFIX))
    );
    session.shutdown();
}

#[gpui::test]
fn b63_b19_real_server_initial_empty_and_cancelled_plans_show_zero_of_zero(
    cx: &mut TestAppContext,
) {
    for (name, script) in [
        ("initial-empty", SCRIPT_EMPTY),
        ("initial-cancelled", SCRIPT_FIRST_CANCELLED),
    ] {
        let home = TempHome::new(name);
        let args = vec!["--turn-script".to_string(), script.to_string()];
        let mut session = start_session(cx, &home, &args);
        session.send_start_message();
        session.wait_pumped("scripted run completed", |session| {
            session
                .latest_projection
                .as_ref()
                .and_then(first_run_status)
                == Some(STATUS_COMPLETED)
        });
        let plan_id = session
            .latest_projection
            .as_ref()
            .and_then(find_plan_item)
            .and_then(|plan| plan.get("item_id"))
            .and_then(Value::as_str)
            .expect("plan item id")
            .to_string();
        assert!(
            support::bounds_of(&mut session.visual, &format!("{TOOL_ROW_PREFIX}{plan_id}"))
                .is_none()
        );
        session.open_run_folds();
        assert_zero_of_zero_cannot_open(&mut session.visual, &plan_id);
        session.shutdown();
    }
}
