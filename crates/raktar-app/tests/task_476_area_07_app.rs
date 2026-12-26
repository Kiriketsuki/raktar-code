mod support;

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, App, Background, Bounds, Context, Modifiers, Pixels, Quad, ScrollDelta,
    ScrollEvent, TestAppContext, VisualTestContext, Window, point, rgb,
};
use raktar_app::add_step_model::{AddStepModel, ProjectCreateCall, ProjectCreateRequest};
use raktar_app::add_step_view::{
    ADD_STEP_ADD_ID, ADD_STEP_FOLDER_ID, ADD_STEP_ROOT_ID, AddStepView, FolderDialogCallback,
    FolderDialogOutcome, FolderDialogPort,
};
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadRow};
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::home_view::HOME_ADD_CONTROL_ID;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::letter_tile::letter_tile;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::project_path::PathPlatform;
use raktar_app::route_view::Route;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::sidebar_view::{SIDEBAR_PANEL_ID, SIDEBAR_SETTINGS_ID};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::{LETTER_TILE_RADIUS, LETTER_TILE_SIZE, TOP_BAR_HEIGHT, letter_tile_color};
use raktar_app::thread_list_view::SIDEBAR_NEW_THREAD_ID;
use raktar_app::welcome_gate_model::WelcomeOutput;
use raktar_app::welcome_gate_view::{
    WELCOME_AGENT_ROW_ID, WELCOME_COLUMN_ID, WELCOME_GATE_ID, WELCOME_HEADLINE_ID,
    WELCOME_OPEN_PROVIDERS_ID, WELCOME_START_ACTIONS_ID, WELCOME_START_PRIMARY_ID,
    WELCOME_START_WITHOUT_AGENT_ID,
};
use raktar_app::window_placement::{Placement, PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ClientError, ConnectionState, CreateProjectInput};
use raktar_store::{CommandStatus, CommitRequest, ReadModelChange, Store, TargetKind};
use raktar_wire::{ErrorPayload, ErrorReason, ErrorTag, PAYLOAD_FIELD_REASON};
use serde_json::{Map, Value, json};
use support::composer::{
    self, ENVIRONMENT_ID, PROJECT_ID, THREAD_ID, TempDir, with_main_view as with_main,
};

const NOTICE_LEAD: &str = "No project was added";
const WINDOWS_PATH_REASON: &str = "a Windows path is not valid for this environment";
const TRAILING_SPACE_REASON: &str = "the folder name ends in white space";
const NOT_CONNECTED_REASON: &str = "the environment is not connected";
const NO_SCOPE_REASON: &str = "This connection cannot add projects.";
const PROJECT_TITLE: &str = "Harbor Notes";
const PROJECT_SIGNS: &str = "HN";
const THREAD_TITLE: &str = "Release plan";
const TILE_SELECTOR: &str = "top-bar-letter-tile-HN";
const WELCOME_HEADLINE_HEADING_ID: &str = "welcome-gate-headline-heading";
const PIXEL_TOLERANCE: f32 = 1.0;
const DRAW_PASSES: usize = 3;
const SMALL_WIDTH: i32 = 400;
const SMALL_HEIGHT: i32 = 360;
const LONG_AGENT_LEN: usize = 160;
const SCROLL_LINES_DOWN: f32 = -20.0;
const SERVER_WAIT: Duration = Duration::from_secs(60);
const SERVER_POLL: Duration = Duration::from_millis(25);
const UI_WAIT: Duration = Duration::from_secs(5);
const UI_STEP: Duration = Duration::from_millis(10);
const RESTART_PROJECT_ID: &str = "project-a25-03";
const RESTART_CREATE_CMD: &str = "cmd-a25-03-create";
const RESTART_DELETE_CMD: &str = "cmd-a25-03-delete-row";
const PROJECT_KIND: &str = "project";
const STATE_DB_FILE: &str = "state.db";
const MINIMAL_ICON_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x08, 0xd7, 0x63, 0xf8, 0xcf, 0xc0, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xdd, 0x8d, 0xb0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

struct RecordingCall {
    requests: Mutex<Vec<ProjectCreateRequest>>,
    create_folders: bool,
}
impl RecordingCall {
    fn new(create_folders: bool) -> Arc<Self> {
        Arc::new(Self {
            requests: Mutex::new(Vec::new()),
            create_folders,
        })
    }
    fn requests(&self) -> Vec<ProjectCreateRequest> {
        self.requests.lock().expect("requests").clone()
    }
}
impl ProjectCreateCall for RecordingCall {
    fn start_project_create(&self, request: ProjectCreateRequest) {
        if self.create_folders {
            let _ = fs::create_dir_all(&request.folder);
        }
        self.requests.lock().expect("requests").push(request);
    }
}

struct StandInDialog(Mutex<Option<FolderDialogOutcome>>);
impl StandInDialog {
    fn new(outcome: FolderDialogOutcome) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Some(outcome))))
    }
}
impl FolderDialogPort for StandInDialog {
    fn pick_folder(
        &self,
        _: String,
        window: &mut Window,
        cx: &mut Context<AddStepView>,
        on_result: FolderDialogCallback,
    ) {
        let out = self
            .0
            .lock()
            .expect("next")
            .take()
            .unwrap_or(FolderDialogOutcome::Cancelled);
        cx.spawn_in(window, async move |_, cx| {
            let _ = cx.update(|w, cx| on_result(out, w, cx));
        })
        .detach();
    }
}

struct ShellGuard(Option<ShellHandle>);
impl ShellGuard {
    fn handle(&self) -> &ShellHandle {
        self.0.as_ref().expect("shell running")
    }
    fn shutdown(mut self) {
        if let Some(shell) = self.0.take() {
            shell.shutdown().expect("stop server");
        }
    }
}
impl Drop for ShellGuard {
    fn drop(&mut self) {
        if let Some(shell) = self.0.take() {
            let _ = shell.shutdown();
        }
    }
}

fn draw(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
}

fn empty_catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: Vec::new().into(),
    }
}

fn open_window(
    cx: &mut TestAppContext,
    dir: &TempDir,
    placement: Placement,
    skip_gate: bool,
) -> (AnyWindowHandle, VisualTestContext) {
    let store = FileStateStore::new(dir.path());
    cx.update(|app| {
        let rt = AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        );
        app.set_global(rt);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = *cx.windows().last().expect("main window");
    let mut visual = VisualTestContext::from_window(window, cx);
    draw(&mut visual);
    if skip_gate {
        with_main(&mut visual, window, |view, _, cx| {
            view.apply_shell_event(composer::connected_snapshot(), Duration::ZERO, cx);
            view.apply_catalog_data(empty_catalog(), cx);
            view.welcome_start_without_agent(cx);
            view.poll_at(Duration::ZERO, cx);
        });
        draw(&mut visual);
    }
    (window, visual)
}

fn setup_add_step(
    cx: &mut TestAppContext,
    name: &str,
    other: bool,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordingCall>,
) {
    let dir = TempDir::new(name);
    let (window, mut visual) =
        open_window(cx, &dir, initial_placement(None, None, None, &[]), true);
    let call = RecordingCall::new(!other);
    with_main(&mut visual, window, |view, _, cx| {
        view.add_step().update(cx, |step, _| {
            step.set_call(call.clone());
            if other {
                let mut env = step.model().environment().clone();
                env.platform = PathPlatform::Other;
                env.home_folder = Some("/home/person".to_string());
                step.set_environment(env);
            }
        });
    });
    click(&mut visual, HOME_ADD_CONTROL_ID);
    (dir, window, visual, call)
}

fn click(visual: &mut VisualTestContext, id: &'static str) {
    let bounds = visual.debug_bounds(id).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    draw(visual);
}

fn set_path(visual: &mut VisualTestContext, window: AnyWindowHandle, text: &str) {
    with_main(visual, window, |view, w, cx| {
        view.add_step()
            .update(cx, |s, cx| s.set_path_text(text, w, cx));
    });
    support::draw(visual);
}

fn step_model(visual: &mut VisualTestContext, window: AnyWindowHandle) -> AddStepModel {
    with_main(visual, window, |view, _, cx| {
        view.add_step().read_with(cx, |s, _| s.model().clone())
    })
}

fn wait_ui(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    mut done: impl FnMut(&MainWindow, &App) -> bool,
) -> bool {
    let start = Instant::now();
    while start.elapsed() < UI_WAIT {
        let ready = with_main(visual, window, |view, _, cx| {
            view.poll_at(Duration::ZERO, cx);
            done(view, cx)
        });
        if ready {
            return true;
        }
        thread::sleep(UI_STEP);
    }
    false
}

fn assert_dialog_notice(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    chosen: &str,
    expected_reason: &str,
    call: &Arc<RecordingCall>,
) {
    let dialog = StandInDialog::new(FolderDialogOutcome::Chosen(chosen.to_string()));
    with_main(visual, window, |v, _, cx| {
        v.add_step().update(cx, |s, _| s.set_dialog(dialog));
    });
    click(visual, ADD_STEP_FOLDER_ID);
    assert!(wait_ui(visual, window, |v, cx| {
        v.add_step()
            .read_with(cx, |s, _| s.model().path() == chosen)
    }));
    draw(visual);
    let model = step_model(visual, window);
    assert!(model.is_open() && model.path() == chosen && call.requests().is_empty());
    let tree = support::a11y_tree(visual);
    assert!(tree.contains(NOTICE_LEAD), "missing lead in {tree}");
    assert!(tree.contains(expected_reason), "missing {expected_reason}");
}

fn refusal_error(reason: ErrorReason) -> ClientError {
    let mut details = Map::new();
    details.insert(
        PAYLOAD_FIELD_REASON.to_string(),
        Value::String(reason.as_str().to_string()),
    );
    ClientError::server(ErrorPayload::new(ErrorTag::Conflict, "").with_details(details))
}

// Area 07 A4, A20 (07-A4-01, 07-A20-01). Windows-style path refusal shows its notice.
#[gpui::test]
fn task_476_07_a4_01_a20_01_windows_path_shows_error_notice(cx: &mut TestAppContext) {
    let (_d, w, mut v, call) = setup_add_step(cx, "a4-01", true);
    assert_dialog_notice(&mut v, w, "C:\\work\\folder", WINDOWS_PATH_REASON, &call);
}

// Area 07 A4, A20 (07-A4-02, 07-A20-01). Trailing whitespace path refusal shows its notice.
#[gpui::test]
fn task_476_07_a4_02_a20_01_trailing_space_path_shows_error_notice(cx: &mut TestAppContext) {
    let (_d, w, mut v, call) = setup_add_step(cx, "a4-02", true);
    assert_dialog_notice(&mut v, w, "/home/name ", TRAILING_SPACE_REASON, &call);
}

// Area 07 A20 (07-A20-02). Server refusals E6 to E10 show notices and keep step open.
#[gpui::test]
fn task_476_07_a20_02_server_refusals_show_error_notices_and_keep_step_open(
    cx: &mut TestAppContext,
) {
    let (_d, w, mut v, call) = setup_add_step(cx, "a20-02", true);
    let cases = [
        (
            ErrorReason::Other("project-folder-not-directory".to_string()),
            "the path is not a folder",
        ),
        (
            ErrorReason::Other("project-folder-create-failed".to_string()),
            "the folder could not be created",
        ),
        (
            ErrorReason::ProjectWorkspaceRootTaken,
            "another active project uses this folder",
        ),
        (
            ErrorReason::Other("project-wsl-share".to_string()),
            "WSL network shares are not supported",
        ),
        (
            ErrorReason::Other("project-worktree-metadata".to_string()),
            "this folder holds only worktree metadata. Choose a worktree folder instead.",
        ),
    ];
    for (idx, (reason, expected_reason)) in cases.into_iter().enumerate() {
        let path = format!("/home/person/refused-{idx}");
        set_path(&mut v, w, &path);
        click(&mut v, ADD_STEP_ADD_ID);
        assert!(wait_ui(&mut v, w, |_, _| call.requests().len() > idx));
        let cmd_id = call.requests()[idx].command_id.clone();
        let err = refusal_error(reason);
        with_main(&mut v, w, |view, _, cx| {
            view.add_step()
                .update(cx, |s, cx| s.apply_project_result(&cmd_id, Err(err), cx));
        });
        draw(&mut v);
        let model = step_model(&mut v, w);
        assert!(model.is_open() && model.path() == path);
        let tree = support::a11y_tree(&mut v);
        assert!(tree.contains(NOTICE_LEAD));
        assert!(tree.contains(expected_reason));
    }
}

// Area 07 A20 (07-A20-03). Disconnected dialog refusal shows its notice.
#[gpui::test]
fn task_476_07_a20_03_disconnected_folder_dialog_shows_error_notice(cx: &mut TestAppContext) {
    let (_d, w, mut v, call) = setup_add_step(cx, "a20-03", true);
    with_main(&mut v, w, |view, _, cx| {
        view.apply_shell_event(composer::reconnecting_snapshot(), Duration::ZERO, cx);
    });
    assert!(wait_ui(&mut v, w, |view, cx| {
        view.add_step()
            .read_with(cx, |s, _| !s.model().add_enabled())
    }));
    assert_dialog_notice(
        &mut v,
        w,
        "/home/person/disconnected",
        NOT_CONNECTED_REASON,
        &call,
    );
}

// Area 07 A20 (07-A20-04). Session without state-operate shows its notice.
#[gpui::test]
fn task_476_07_a20_04_read_only_folder_dialog_shows_error_notice(cx: &mut TestAppContext) {
    let (_d, w, mut v, call) = setup_add_step(cx, "a20-04", true);
    with_main(&mut v, w, |view, _, cx| {
        view.add_step().update(cx, |s, _| {
            let mut env = s.model().environment().clone();
            env.can_operate = false;
            s.set_environment(env);
        });
    });
    assert_dialog_notice(&mut v, w, "/home/person/read-only", NO_SCOPE_REASON, &call);
}

// Area 07 A18 (07-A18-03). Clicking the Add button creates the project and opens its draft.
#[gpui::test]
fn task_476_07_a18_03_add_button_submits_folder_and_opens_draft(cx: &mut TestAppContext) {
    let (dir, w, mut v, call) = setup_add_step(cx, "a18-03", false);
    let target = dir.path().join("button-project");
    set_path(&mut v, w, &target.to_string_lossy());
    click(&mut v, ADD_STEP_ADD_ID);
    assert!(wait_ui(&mut v, w, |_, _| !call.requests().is_empty()));
    let req = call.requests()[0].clone();
    assert_eq!(req.folder, target.to_string_lossy().into_owned());
    assert!(req.title == "button-project" && req.create_missing && target.is_dir());
    with_main(&mut v, w, |view, _, cx| {
        let id = req.project_id.clone();
        view.add_step().update(cx, |s, cx| {
            s.apply_project_result(&req.command_id, Ok(id), cx)
        });
    });
    draw(&mut v);
    assert!(!step_model(&mut v, w).is_open());
    assert!(matches!(
        with_main(&mut v, w, |view, _, _| view.route().clone()),
        Route::Draft { .. }
    ));
    assert!(composer::composer_focused(&mut v, w));
}

fn find_tile_quad(visual: &mut VisualTestContext, expected_bg: Background) -> (Quad, f32) {
    let drag = visual.debug_bounds("top-bar-drag").expect("top bar drag");
    let (quads, scale) = visual.update(|w, _| (w.painted_quads(), w.scale_factor()));
    let quad = quads
        .into_iter()
        .filter(|q| {
            let (l, t) = (
                q.bounds.origin.x.as_f32() / scale,
                q.bounds.origin.y.as_f32() / scale,
            );
            let (w, h) = (
                q.bounds.size.width.as_f32() / scale,
                q.bounds.size.height.as_f32() / scale,
            );
            l >= drag.left().as_f32() - PIXEL_TOLERANCE
                && l + w <= drag.right().as_f32() + PIXEL_TOLERANCE
                && t >= -PIXEL_TOLERANCE
                && t + h <= TOP_BAR_HEIGHT + PIXEL_TOLERANCE
                && (w - LETTER_TILE_SIZE).abs() <= PIXEL_TOLERANCE
                && (h - LETTER_TILE_SIZE).abs() <= PIXEL_TOLERANCE
                && q.background == expected_bg
        })
        .find(|q| q.corner_radii.top_left.as_f32() > 0.0)
        .expect("rounded letter tile quad");
    (quad, scale)
}

fn open_project_thread(v: &mut VisualTestContext, win: AnyWindowHandle, root: &Path, rev: u64) {
    let project = ProjectRow {
        project_id: PROJECT_ID.to_string(),
        title: PROJECT_TITLE.to_string(),
        workspace_root: root.to_string_lossy().into_owned(),
        updated_at: None,
    };
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![project].into(),
        threads: vec![ThreadRow::plain(THREAD_ID, PROJECT_ID, THREAD_TITLE)].into(),
    };
    let proj = json!({"thread": {"thread_id": THREAD_ID, "title": THREAD_TITLE}, "runs": [], "pending_requests": [], "items": []});
    let mut data = composer::thread_data(THREAD_ID, proj);
    data.revision = rev;
    with_main(v, win, |view, w, cx| {
        view.apply_catalog_data(catalog, cx);
        view.open_route(composer::thread_route(THREAD_ID), w, cx);
        view.apply_thread_data(Some(data), cx);
    });
    draw(v);
}

// Area 07 A17 (07-A17-05). Icon file in project folder does not change the letter tile.
#[gpui::test]
fn task_476_07_a17_05_project_icon_png_does_not_change_letter_tile(cx: &mut TestAppContext) {
    let dir = TempDir::new("a17-05");
    let (w, mut v) = open_window(cx, &dir, initial_placement(None, None, None, &[]), true);
    let tile = letter_tile(PROJECT_TITLE);
    assert_eq!(tile.signs, PROJECT_SIGNS);
    let expected = Background::from(rgb(letter_tile_color(tile.color_index)));
    let (plain, with_icon) = (dir.path().join("plain"), dir.path().join("with-icon"));
    fs::create_dir_all(&plain).expect("create plain root");
    fs::create_dir_all(&with_icon).expect("create icon root");
    let icon_path = with_icon.join("icon.png");
    fs::write(&icon_path, MINIMAL_ICON_PNG).expect("write icon png");
    assert!(icon_path.is_file());

    open_project_thread(&mut v, w, &plain, 1);
    let plain_bounds = v.debug_bounds(TILE_SELECTOR).expect("plain tile");
    let (plain_quad, plain_scale) = find_tile_quad(&mut v, expected);
    open_project_thread(&mut v, w, &with_icon, 2);
    let icon_bounds = v.debug_bounds(TILE_SELECTOR).expect("icon tile");
    let (icon_quad, icon_scale) = find_tile_quad(&mut v, expected);

    assert_eq!(icon_bounds, plain_bounds);
    assert_eq!(icon_quad.background, plain_quad.background);
    let r_icon = icon_quad.corner_radii.top_left.as_f32() / icon_scale;
    let r_plain = plain_quad.corner_radii.top_left.as_f32() / plain_scale;
    assert!((r_icon - LETTER_TILE_RADIUS).abs() <= PIXEL_TOLERANCE);
    assert!((r_icon - r_plain).abs() <= PIXEL_TOLERANCE);
}

fn has_project_control_label(tree: &str, check_add: bool) -> bool {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    root.get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|nodes| nodes.values())
        .any(|node| {
            let label = node
                .get("aria")
                .and_then(|a| a.get("label"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            label.contains("remove project")
                || label.contains("delete project")
                || (check_add && label.contains("add project"))
        })
}

// Area 07 A20 (07-A20-06). No control adds a second project or removes a project.
#[gpui::test]
fn task_476_07_a20_06_no_second_project_or_remove_project_control(cx: &mut TestAppContext) {
    let dir = TempDir::new("a20-06");
    let (w, mut v) = open_window(cx, &dir, initial_placement(None, None, None, &[]), true);
    assert!(v.debug_bounds(HOME_ADD_CONTROL_ID).is_some());
    assert!(!has_project_control_label(
        &support::a11y_tree(&mut v),
        false
    ));
    open_project_thread(&mut v, w, dir.path(), 1);
    assert!(v.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    assert!(v.debug_bounds(SIDEBAR_NEW_THREAD_ID).is_some());
    assert!(v.debug_bounds(SIDEBAR_SETTINGS_ID).is_some());
    assert!(v.debug_bounds(HOME_ADD_CONTROL_ID).is_none());
    assert!(v.debug_bounds(ADD_STEP_ROOT_ID).is_none());
    assert!(!has_project_control_label(
        &support::a11y_tree(&mut v),
        true
    ));
}

fn assert_above(label: &str, upper: Bounds<Pixels>, lower: Bounds<Pixels>) {
    assert!(
        upper.bottom().as_f32() <= lower.origin.y.as_f32() + PIXEL_TOLERANCE,
        "{label}: {upper:?} vs {lower:?}"
    );
}

fn long_agent_env() -> EnvironmentViewData {
    let long = "x".repeat(LONG_AGENT_LEN);
    let profile = json!({"environment_identity": ENVIRONMENT_ID, "display_name": "Workstation", "platform": {"os": "windows", "architecture": "x86_64"}, "server_version": env!("CARGO_PKG_VERSION"), "protocol_version": 1});
    let rec = json!([{"provider_id": "local-acp", "status": "warning", "found": true, "version": long, "sign_in_status": "unauthenticated", "message": long, "checked_at": "2027-01-01T00:00:00Z", "models": [{"id": "default", "name": "Default", "default_flag": true}]}]);
    let agent = LocalAgentSettings {
        provider_id: "local-acp".to_string(),
        enabled: true,
        display_name: Some(long),
        executable: String::new(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    };
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(profile),
        server_settings: Arc::new(json!({"display_name": "Workstation"})),
        keyboard_bindings: Arc::new(KeyboardBindings {
            effective: Vec::new(),
            problems: Vec::new(),
        }),
        provider_records: Arc::new(rec),
        local_agent_settings: Arc::new(vec![agent]),
        startup_report: Arc::new(Some(
            json!({"start_folder": "/work", "start_folder_name": "work"}),
        )),
    }))
}

fn scroll_welcome_column(visual: &mut VisualTestContext) {
    let col = visual.debug_bounds(WELCOME_COLUMN_ID).expect("column");
    visual.simulate_mouse_move(col.center(), None::<gpui::MouseButton>, Modifiers::none());
    draw(visual);
    visual.simulate_event(ScrollEvent {
        position: col.center(),
        delta: ScrollDelta::Lines(point(0.0, SCROLL_LINES_DOWN)),
        ..Default::default()
    });
    draw(visual);
}

// Area 07 A22 (07-A22-01). Welcome gate column scrolls with headline, agent, and actions.
#[gpui::test]
fn task_476_07_a22_01_welcome_gate_column_order_and_scroll(cx: &mut TestAppContext) {
    let dir = TempDir::new("a22-01");
    let placement = Placement {
        x: 0,
        y: 0,
        width: SMALL_WIDTH,
        height: SMALL_HEIGHT,
        maximized: false,
    };
    let (w, mut v) = open_window(cx, &dir, placement, false);
    let env_data = long_agent_env();
    with_main(&mut v, w, |view, _, cx| {
        view.apply_shell_event(composer::connected_snapshot(), Duration::ZERO, cx);
        view.apply_catalog_data(empty_catalog(), cx);
        view.apply_shell_event(ShellEvent::Environment(env_data), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    draw(&mut v);
    assert_eq!(
        WELCOME_HEADLINE_HEADING_ID,
        format!("{WELCOME_HEADLINE_ID}-heading")
    );
    let headline = v
        .debug_bounds(WELCOME_HEADLINE_HEADING_ID)
        .expect("headline");
    let agent = v.debug_bounds(WELCOME_AGENT_ROW_ID).expect("agent row");
    let actions = v.debug_bounds(WELCOME_START_ACTIONS_ID).expect("actions");
    let providers = v
        .debug_bounds(WELCOME_OPEN_PROVIDERS_ID)
        .expect("providers");
    let without = v
        .debug_bounds(WELCOME_START_WITHOUT_AGENT_ID)
        .expect("without");
    let primary = v.debug_bounds(WELCOME_START_PRIMARY_ID).expect("primary");
    assert_above("headline above agent", headline, agent);
    assert_above("agent above actions", agent, actions);
    assert_above("providers above without", providers, without);
    assert_above("without above primary", without, primary);
    scroll_welcome_column(&mut v);
    assert!(
        v.debug_bounds(WELCOME_START_PRIMARY_ID)
            .expect("primary after")
            .origin
            .y
            < primary.origin.y
    );
}

fn start_real_server(home_path: &Path) -> ShellGuard {
    let binary = find_server_binary().expect("find server binary");
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(home_path.to_path_buf()), binary)
            .expect("create launcher");
    let mut local = LocalConnectionShell::new(launcher);
    local.start(Duration::ZERO).expect("start shell");
    ShellGuard(Some(
        ShellHandle::spawn(local, Instant::now()).expect("spawn shell worker"),
    ))
}

fn wait_shell_event(
    shell: &ShellHandle,
    buf: &mut Vec<ShellEvent>,
    mut done: impl FnMut(&ShellEvent) -> bool,
) {
    let deadline = Instant::now() + SERVER_WAIT;
    loop {
        buf.extend(shell.drain_events());
        if buf.iter().any(&mut done) {
            return;
        }
        assert!(Instant::now() < deadline, "real server event timed out");
        thread::sleep(SERVER_POLL);
    }
}

fn pump_until(
    shell: &ShellHandle,
    v: &mut VisualTestContext,
    win: AnyWindowHandle,
    buf: &mut Vec<ShellEvent>,
    mut done: impl FnMut(&MainWindow) -> bool,
) {
    let deadline = Instant::now() + SERVER_WAIT;
    loop {
        let mut events = std::mem::take(buf);
        events.extend(shell.drain_events());
        with_main(v, win, |view, _, cx| {
            for event in events {
                view.apply_shell_event(event, Duration::ZERO, cx);
            }
            view.poll_at(Duration::ZERO, cx);
        });
        draw(v);
        if with_main(v, win, |view, _, _| done(view)) {
            return;
        }
        assert!(Instant::now() < deadline, "welcome gate state timed out");
        thread::sleep(SERVER_POLL);
    }
}

fn create_restart_project(shell: &ShellHandle, buf: &mut Vec<ShellEvent>, workspace: &Path) {
    wait_shell_event(
        shell,
        buf,
        |e| matches!(e, ShellEvent::Snapshot(s) if s.view.state == ConnectionState::Connected),
    );
    let input = CreateProjectInput {
        project_id: RESTART_PROJECT_ID.to_string(),
        title: PROJECT_TITLE.to_string(),
        workspace_root: workspace.to_string_lossy().into_owned(),
        create_folder: true,
    };
    shell
        .for_identity(shell.live_connection().1)
        .start_project_create(RESTART_CREATE_CMD.to_string(), input)
        .expect("start project create");
    wait_shell_event(
        shell,
        buf,
        |e| matches!(e, ShellEvent::ProjectCreate { command_id, result } if command_id == RESTART_CREATE_CMD && result.is_ok()),
    );
}

fn delete_project_row(state_home: &Path, project_id: &str) {
    let mut store = Store::open(state_home.join(STATE_DB_FILE)).expect("open state db");
    let req = CommitRequest {
        command_id: RESTART_DELETE_CMD.to_string(),
        target_kind: TargetKind::Project,
        target: project_id.to_string(),
        target_stream: format!("project:{project_id}"),
        command_name: "delete_project_read_model".to_string(),
        accepted_at: 0,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: Vec::new(),
        read_model_changes: vec![ReadModelChange::Delete {
            kind: PROJECT_KIND.to_string(),
            key: project_id.to_string(),
        }],
        queued_actions: Vec::new(),
    };
    store.commit(req).expect("delete project row");
}

// Area 07 A25 (07-A25-03). Deleting the project in storage makes the welcome gate return.
#[gpui::test]
fn task_476_07_a25_03_deleted_project_in_store_shows_welcome_gate_on_restart(
    cx: &mut TestAppContext,
) {
    let home = TempDir::new("a25-03");
    let placement = initial_placement(None, None, None, &[]);
    let first = start_real_server(home.path());
    let mut ev1 = Vec::new();
    create_restart_project(first.handle(), &mut ev1, &home.path().join("workspace"));
    let (w1, mut v1) = open_window(cx, &home, placement, false);
    pump_until(first.handle(), &mut v1, w1, &mut ev1, |v| {
        v.welcome_gate_output() == WelcomeOutput::Skipped
            && v.route_view()
                .catalog()
                .project(RESTART_PROJECT_ID)
                .is_some()
    });
    assert!(v1.debug_bounds(WELCOME_GATE_ID).is_none());
    first.shutdown();
    v1.update(|window, _| window.remove_window());
    drop(v1);
    cx.run_until_parked();

    delete_project_row(home.path(), RESTART_PROJECT_ID);

    let second = start_real_server(home.path());
    let mut ev2 = Vec::new();
    let (w2, mut v2) = open_window(cx, &home, placement, false);
    pump_until(second.handle(), &mut v2, w2, &mut ev2, |v| {
        matches!(v.welcome_gate_output(), WelcomeOutput::Gate(_))
            && v.route_view().catalog().phase == CatalogPhase::Live
            && v.route_view().catalog().projects.is_empty()
    });
    assert!(v2.debug_bounds(WELCOME_GATE_ID).is_some());
    second.shutdown();
}
