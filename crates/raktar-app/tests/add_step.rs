mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, App, AppContext, Context, Modifiers, TestAppContext, VisualTestContext, Window,
};
use raktar_app::add_step;
use raktar_app::add_step_model::{
    AddStepEnvironment, ProjectCreateCall, ProjectCreateOutcome, ProjectCreateRequest,
};
use raktar_app::add_step_texts::{
    ADD_PROJECT_CREATE_LABEL, ADD_PROJECT_LABEL, MISSING_FOLDER_NOTE, RELATIVE_PATH_NOTE,
    SCOPE_NOTE,
};
use raktar_app::add_step_view::{
    ADD_STEP_ADD_ID, ADD_STEP_BACK_ID, ADD_STEP_FOLDER_ID, ADD_STEP_ROOT_ID, AddStepView,
    FolderDialogCallback, FolderDialogOutcome, FolderDialogPort,
};
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadRow};
use raktar_app::home_view::HOME_ADD_CONTROL_ID;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::notices::{Notice, NoticeKind};
use raktar_app::project_path::PathPlatform;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{PlacementTracker, default_placement};
use raktar_client::{CatalogPhase, ClientError, ConnectionState, ConnectionUpdate};
use raktar_wire::{
    ErrorPayload, ErrorReason, ErrorTag, PAYLOAD_FIELD_REASON, PAYLOAD_FIELD_REQUIRED_SCOPE, Scope,
};
use serde_json::{Map, Value};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const IDENTITY: &str = "env-add";
const CREATED_TIME: &str = "2027-01-01T00:00:00Z";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("raktar-app-add-{name}-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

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

struct StandInDialog {
    starts: Mutex<Vec<String>>,
    next: Mutex<Option<FolderDialogOutcome>>,
}

impl StandInDialog {
    fn new(outcome: FolderDialogOutcome) -> Arc<Self> {
        Arc::new(Self {
            starts: Mutex::new(Vec::new()),
            next: Mutex::new(Some(outcome)),
        })
    }

    fn starts(&self) -> Vec<String> {
        self.starts.lock().expect("starts").clone()
    }
}

impl FolderDialogPort for StandInDialog {
    fn pick_folder(
        &self,
        start_folder: String,
        window: &mut Window,
        cx: &mut Context<AddStepView>,
        on_result: FolderDialogCallback,
    ) {
        self.starts.lock().expect("starts").push(start_folder);
        let outcome = self
            .next
            .lock()
            .expect("next")
            .take()
            .unwrap_or(FolderDialogOutcome::Cancelled);
        cx.spawn_in(window, async move |_this, cx| {
            let _ = cx.update(|window, cx| on_result(outcome, window, cx));
        })
        .detach();
    }
}

fn server_refusal(
    tag: ErrorTag,
    reason: Option<ErrorReason>,
    scope: Option<Scope>,
    message: &str,
) -> ClientError {
    let mut details = Map::new();
    if let Some(reason) = reason {
        details.insert(
            PAYLOAD_FIELD_REASON.to_string(),
            Value::String(reason.as_str().to_string()),
        );
    }
    if let Some(scope) = scope {
        details.insert(
            PAYLOAD_FIELD_REQUIRED_SCOPE.to_string(),
            Value::String(scope.as_str().to_string()),
        );
    }
    let payload = if details.is_empty() {
        ErrorPayload::new(tag, message)
    } else {
        ErrorPayload::new(tag, message).with_details(details)
    };
    ClientError::server(payload)
}

fn snapshot(state: ConnectionState) -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state,
        failure: None,
        retry_delay: None,
        identity: Some(IDENTITY.to_string()),
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
}

fn live(projects: Vec<ProjectRow>, threads: Vec<ThreadRow>) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: projects.into(),
        threads: threads.into(),
    }
}

fn project(id: &str, root: &str) -> ProjectRow {
    ProjectRow {
        project_id: id.to_string(),
        title: "Harbor".to_string(),
        workspace_root: root.to_string(),
        updated_at: CREATED_TIME.parse().ok(),
    }
}

fn thread(id: &str, project_id: &str, created_at: &str, retired: bool) -> ThreadRow {
    ThreadRow {
        thread_id: id.to_string(),
        project_id: project_id.to_string(),
        title: id.to_string(),
        retired,
        created_at: created_at.parse().ok(),
        last_person_message_at: None,
    }
}

fn with_main_view<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) -> R,
) -> R {
    visual
        .update_window(window, |root, window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main view");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn open_empty_home(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path.clone());
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<raktar_app::shell_runner::ShellHandle>,
            PlacementTracker::new(default_placement(None)),
            Some(store),
            Instant::now(),
        ));
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(snapshot(ConnectionState::Connected), Duration::ZERO, cx);
        view.apply_catalog_data(live(Vec::new(), Vec::new()), cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn click_id(visual: &mut VisualTestContext, id: &'static str) {
    let bounds = visual.debug_bounds(id).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn open_step_from_home(visual: &mut VisualTestContext) {
    click_id(visual, HOME_ADD_CONTROL_ID);
}

fn open_step_direct(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        add_step::open_add_project(view, window, cx);
    });
    support::draw(visual);
}

fn set_path(visual: &mut VisualTestContext, window: AnyWindowHandle, text: &str) {
    with_main_view(visual, window, |view, window, cx| {
        let step = view.add_step();
        step.update(cx, |step, cx| step.set_path_text(text, window, cx));
    });
    support::draw(visual);
}

fn set_call(visual: &mut VisualTestContext, window: AnyWindowHandle, call: Arc<RecordingCall>) {
    with_main_view(visual, window, |view, _window, cx| {
        let step = view.add_step();
        step.update(cx, |step, _| step.set_call(call));
    });
}

fn step_model(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
) -> raktar_app::add_step_model::AddStepModel {
    with_main_view(visual, window, |view, _window, cx| {
        view.add_step()
            .read_with(cx, |step, _| step.model().clone())
    })
}

fn wait_for(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    mut done: impl FnMut(&MainWindow, &App) -> bool,
) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        let mut ready = false;
        visual
            .update_window(window, |root, _window, cx| {
                let view = root
                    .downcast::<MainWindow>()
                    .map_err(|_| ())
                    .expect("main view");
                view.update(cx, |view, cx| {
                    view.poll_at(Duration::from_millis(1), cx);
                    ready = done(view, cx);
                })
            })
            .expect("update main window");
        if ready {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn wait_requests(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCall>,
    count: usize,
) -> Vec<ProjectCreateRequest> {
    let call = call.clone();
    let ready = wait_for(visual, window, |_view, _cx| call.requests().len() >= count);
    assert!(ready, "requests arrive");
    call.requests()
}

fn complete_create(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    command_id: &str,
    result: ProjectCreateOutcome,
) {
    with_main_view(visual, window, |view, _window, cx| {
        let step = view.add_step();
        step.update(cx, |step, cx| {
            step.apply_project_result(command_id, result, cx);
        });
    });
    support::draw(visual);
    support::draw(visual);
}

fn route_of(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Route {
    with_main_view(visual, window, |view, _window, _cx| view.route().clone())
}

fn set_environment(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut AddStepEnvironment),
) {
    with_main_view(visual, window, |view, _window, cx| {
        let step = view.add_step();
        step.update(cx, |step, _| {
            let mut env = step.model().environment().clone();
            change(&mut env);
            step.set_environment(env);
        });
    });
    support::draw(visual);
}

fn other_platform(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    set_environment(visual, window, |env| {
        env.platform = PathPlatform::Other;
        env.home_folder = Some("/home/person".to_string());
    });
}

#[gpui::test]
fn a18_b41_b42_b48_add_step_opens_with_focus_and_closes_with_no_change(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_empty_home(cx, "a18-open");
    open_step_from_home(&mut visual);
    assert!(visual.debug_bounds(ADD_STEP_ROOT_ID).is_some());
    let model = step_model(&mut visual, window);
    assert!(model.is_open());
    assert_eq!(model.path(), "~");
    assert!(visual.debug_bounds(ADD_STEP_ADD_ID).is_some());
    assert!(visual.debug_bounds(ADD_STEP_FOLDER_ID).is_some());
    let focused = with_main_view(&mut visual, window, |view, window, cx| {
        let handle = view
            .add_step()
            .read_with(cx, |step, cx| step.field_focus_handle(cx))
            .expect("field focus");
        handle.is_focused(window)
    });
    assert!(focused);
    let field = visual.debug_bounds("text-field").expect("text field");
    let add = visual.debug_bounds(ADD_STEP_ADD_ID).expect("add button");
    assert!(add.origin.x >= field.right());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(ADD_STEP_ROOT_ID).is_none());
    assert_eq!(route_of(&mut visual, window), Route::Home);
    open_step_from_home(&mut visual);
    click_id(&mut visual, ADD_STEP_BACK_ID);
    assert!(visual.debug_bounds(ADD_STEP_ROOT_ID).is_none());
    open_step_from_home(&mut visual);
    visual.simulate_click(gpui::point(gpui::px(5.0), gpui::px(5.0)), Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(ADD_STEP_ROOT_ID).is_none());
}

#[gpui::test]
fn a18_a20_enter_and_add_button_send_create_and_open_draft(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_empty_home(cx, "a18-create");
    let call = RecordingCall::new(true);
    set_call(&mut visual, window, call.clone());
    open_step_from_home(&mut visual);
    let missing = dir.path.join("missing-project");
    set_path(&mut visual, window, &missing.to_string_lossy());
    support::press(&mut visual, "enter");
    let requests = wait_requests(&mut visual, window, &call, 1);
    let request = requests[0].clone();
    complete_create(
        &mut visual,
        window,
        &request.command_id,
        Ok(request.project_id.clone()),
    );
    assert_eq!(request.folder, missing.to_string_lossy().into_owned());
    assert_eq!(request.title, "missing-project");
    assert!(request.create_missing);
    assert!(missing.is_dir());
    assert!(!step_model(&mut visual, window).is_open());
    assert!(matches!(route_of(&mut visual, window), Route::Draft { .. }));
    let focused = with_main_view(&mut visual, window, |view, window, _cx| {
        view.root_focus().is_focused(window)
    });
    assert!(focused, "the window root has focus after success");
    let existing = dir.path.join("existing-project");
    fs::create_dir_all(&existing).expect("create existing");
    open_step_direct(&mut visual, window);
    set_path(&mut visual, window, &existing.to_string_lossy());
    click_id(&mut visual, ADD_STEP_ADD_ID);
    let requests = wait_requests(&mut visual, window, &call, 2);
    assert_eq!(requests[1].folder, existing.to_string_lossy().into_owned());
}

#[gpui::test]
fn a18_b44_folder_dialog_starts_at_folder_part_and_chooses_or_cancels(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_empty_home(cx, "a18-dialog");
    let call = RecordingCall::new(false);
    set_call(&mut visual, window, call.clone());
    other_platform(&mut visual, window);
    open_step_from_home(&mut visual);
    set_path(&mut visual, window, "/home/person/work/project");
    let dialog = StandInDialog::new(FolderDialogOutcome::Chosen(
        "/home/person/chosen".to_string(),
    ));
    with_main_view(&mut visual, window, |view, _window, cx| {
        let step = view.add_step();
        step.update(cx, |step, _| step.set_dialog(dialog.clone()));
    });
    click_id(&mut visual, ADD_STEP_FOLDER_ID);
    assert_eq!(dialog.starts(), vec!["/home/person/work/".to_string()]);
    let requests = wait_requests(&mut visual, window, &call, 1);
    let request = requests[0].clone();
    complete_create(
        &mut visual,
        window,
        &request.command_id,
        Ok(request.project_id.clone()),
    );
    assert_eq!(request.folder, "/home/person/chosen");
    assert_eq!(request.title, "chosen");
    open_step_direct(&mut visual, window);
    let cancel = StandInDialog::new(FolderDialogOutcome::Cancelled);
    with_main_view(&mut visual, window, |view, _window, cx| {
        let step = view.add_step();
        step.update(cx, |step, _| step.set_dialog(cancel.clone()));
    });
    let before = step_model(&mut visual, window);
    click_id(&mut visual, ADD_STEP_FOLDER_ID);
    assert_eq!(step_model(&mut visual, window).path(), before.path());
    assert_eq!(call.requests().len(), 1);
}

#[gpui::test]
fn b43_b47_b49_a19_visibility_disabled_reasons_and_missing_note(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_empty_home(cx, "a19-controls");
    let call = RecordingCall::new(false);
    set_call(&mut visual, window, call.clone());
    open_step_from_home(&mut visual);
    set_path(&mut visual, window, "");
    assert!(visual.debug_bounds(ADD_STEP_ADD_ID).is_none());
    support::press(&mut visual, "enter");
    set_path(&mut visual, window, "plain words");
    assert!(visual.debug_bounds(ADD_STEP_ADD_ID).is_none());
    set_path(&mut visual, window, "./child");
    let model = step_model(&mut visual, window);
    assert!(model.add_visible() && !model.add_enabled());
    assert!(model.notes().contains(&RELATIVE_PATH_NOTE));
    assert!(visual.debug_bounds(ADD_STEP_ADD_ID).is_some());
    set_path(&mut visual, window, "..");
    assert!(visual.debug_bounds(ADD_STEP_ADD_ID).is_none());
    assert!(
        step_model(&mut visual, window)
            .notes()
            .contains(&RELATIVE_PATH_NOTE)
    );
    support::press(&mut visual, "enter");
    assert!(call.requests().is_empty());
    other_platform(&mut visual, window);
    set_path(&mut visual, window, "C:\\work");
    assert!(visual.debug_bounds(ADD_STEP_ADD_ID).is_none());
    set_environment(&mut visual, window, |env| {
        env.platform = PathPlatform::current();
    });
    let missing = dir.path.join("not-there-yet");
    set_path(&mut visual, window, &missing.to_string_lossy());
    visual.executor().advance_clock(Duration::from_millis(400));
    visual.run_until_parked();
    let missing_seen = wait_for(&mut visual, window, |view, cx| {
        view.add_step()
            .read_with(cx, |step, _| step.model().missing_folder_note_visible())
    });
    assert!(missing_seen);
    let model = step_model(&mut visual, window);
    assert_eq!(model.add_label(), ADD_PROJECT_CREATE_LABEL);
    assert!(model.notes().contains(&MISSING_FOLDER_NOTE));
    support::draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains(MISSING_FOLDER_NOTE));
    let existing = dir.path.join("exists");
    fs::create_dir_all(&existing).expect("create folder");
    set_path(&mut visual, window, &existing.to_string_lossy());
    visual.executor().advance_clock(Duration::from_millis(400));
    visual.run_until_parked();
    let cleared = wait_for(&mut visual, window, |view, cx| {
        view.add_step()
            .read_with(cx, |step, _| !step.model().missing_folder_note_visible())
    });
    assert!(cleared);
    assert_eq!(
        step_model(&mut visual, window).add_label(),
        ADD_PROJECT_LABEL
    );
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains(MISSING_FOLDER_NOTE));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(snapshot(ConnectionState::Reconnecting), Duration::ZERO, cx);
    });
    let disconnected = wait_for(&mut visual, window, |view, cx| {
        view.add_step()
            .read_with(cx, |step, _| !step.model().add_enabled())
    });
    assert!(disconnected);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(snapshot(ConnectionState::Connected), Duration::ZERO, cx);
    });
    wait_for(&mut visual, window, |view, cx| {
        view.add_step()
            .read_with(cx, |step, _| step.model().environment().connected)
    });
    set_environment(&mut visual, window, |env| env.can_operate = false);
    let model = step_model(&mut visual, window);
    assert!(!model.add_enabled());
    assert!(model.notes().contains(&SCOPE_NOTE));
    support::draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains(SCOPE_NOTE));
}

#[gpui::test]
fn b46_e2_e4_e16_a20_refusals_keep_step_open_and_path(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_empty_home(cx, "a20-refusals");
    let call = RecordingCall::new(false);
    set_call(&mut visual, window, call.clone());
    other_platform(&mut visual, window);
    open_step_from_home(&mut visual);
    let dialog = StandInDialog::new(FolderDialogOutcome::Chosen("/home/name ".to_string()));
    with_main_view(&mut visual, window, |view, _window, cx| {
        let step = view.add_step();
        step.update(cx, |step, _| step.set_dialog(dialog.clone()));
    });
    click_id(&mut visual, ADD_STEP_FOLDER_ID);
    assert!(wait_for(&mut visual, window, |view, cx| {
        view.add_step()
            .read_with(cx, |step, _| step.model().path() == "/home/name ")
    }));
    let model = step_model(&mut visual, window);
    assert!(model.is_open());
    assert_eq!(model.path(), "/home/name ");
    assert!(call.requests().is_empty());
    let windows_dialog =
        StandInDialog::new(FolderDialogOutcome::Chosen("C:\\work\\folder".to_string()));
    with_main_view(&mut visual, window, |view, _window, cx| {
        let step = view.add_step();
        step.update(cx, |step, _| step.set_dialog(windows_dialog.clone()));
    });
    click_id(&mut visual, ADD_STEP_FOLDER_ID);
    assert!(wait_for(&mut visual, window, |view, cx| {
        view.add_step()
            .read_with(cx, |step, _| step.model().path() == "C:\\work\\folder")
    }));
    let model = step_model(&mut visual, window);
    assert!(model.is_open() && model.path() == "C:\\work\\folder");
    assert!(call.requests().is_empty());
    let refused = [
        ErrorReason::Other("project-folder-not-directory".to_string()),
        ErrorReason::Other("project-folder-create-failed".to_string()),
        ErrorReason::ProjectWorkspaceRootTaken,
        ErrorReason::Other("project-wsl-share".to_string()),
        ErrorReason::Other("project-worktree-metadata".to_string()),
    ];
    let refused_count = refused.len();
    for (index, reason) in refused.into_iter().enumerate() {
        let path = format!("/home/person/refused-{index}");
        set_path(&mut visual, window, &path);
        click_id(&mut visual, ADD_STEP_ADD_ID);
        let requests = wait_requests(&mut visual, window, &call, index + 1);
        let command_id = requests[index].command_id.clone();
        let error = server_refusal(ErrorTag::Conflict, Some(reason), None, "");
        complete_create(&mut visual, window, &command_id, Err(error));
        let model = step_model(&mut visual, window);
        assert!(model.is_open());
        assert_eq!(model.path(), path.as_str());
    }
    assert_eq!(call.requests().len(), refused_count);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(snapshot(ConnectionState::Reconnecting), Duration::ZERO, cx);
    });
    let disconnected_dialog =
        StandInDialog::new(FolderDialogOutcome::Chosen("/home/person/new".to_string()));
    with_main_view(&mut visual, window, |view, _window, cx| {
        let step = view.add_step();
        step.update(cx, |step, _| step.set_dialog(disconnected_dialog.clone()));
    });
    wait_for(&mut visual, window, |view, cx| {
        view.add_step()
            .read_with(cx, |step, _| !step.model().add_enabled())
    });
    click_id(&mut visual, ADD_STEP_FOLDER_ID);
    assert!(wait_for(&mut visual, window, |view, cx| {
        view.add_step()
            .read_with(cx, |step, _| step.model().path() == "/home/person/new")
    }));
    let model = step_model(&mut visual, window);
    assert!(model.is_open());
    assert_eq!(model.path(), "/home/person/new");
    assert_eq!(call.requests().len(), refused_count);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(snapshot(ConnectionState::Connected), Duration::ZERO, cx);
    });
    wait_for(&mut visual, window, |view, cx| {
        view.add_step()
            .read_with(cx, |step, _| step.model().environment().connected)
    });
    set_environment(&mut visual, window, |env| env.can_operate = false);
    let scope_dialog = StandInDialog::new(FolderDialogOutcome::Chosen(
        "/home/person/scope".to_string(),
    ));
    with_main_view(&mut visual, window, |view, _window, cx| {
        let step = view.add_step();
        step.update(cx, |step, _| step.set_dialog(scope_dialog.clone()));
    });
    click_id(&mut visual, ADD_STEP_FOLDER_ID);
    assert!(wait_for(&mut visual, window, |view, cx| {
        view.add_step()
            .read_with(cx, |step, _| step.model().path() == "/home/person/scope")
    }));
    let model = step_model(&mut visual, window);
    assert!(model.is_open());
    assert_eq!(model.path(), "/home/person/scope");
    assert_eq!(call.requests().len(), refused_count);
}

#[gpui::test]
fn a20_b8_b45_existing_project_opens_newest_thread_or_draft_without_command(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = open_empty_home(cx, "a20-existing");
    let root = dir.path.join("harbor");
    fs::create_dir_all(&root).expect("create root");
    let root_text = root.to_string_lossy().into_owned();
    let call = RecordingCall::new(false);
    set_call(&mut visual, window, call.clone());
    let catalog = live(
        vec![project("p1", &root_text)],
        vec![
            thread("t-old", "p1", "2027-01-01T00:00:00Z", false),
            thread("t-new", "p1", "2027-01-02T00:00:00Z", false),
        ],
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog, cx);
    });
    open_step_direct(&mut visual, window);
    set_path(&mut visual, window, &root_text);
    click_id(&mut visual, ADD_STEP_ADD_ID);
    support::draw(&mut visual);
    assert!(call.requests().is_empty());
    assert_eq!(
        route_of(&mut visual, window),
        Route::Thread {
            environment_id: IDENTITY.to_string(),
            thread_id: "t-new".to_string(),
        }
    );
    let plain_root = dir.path.join("plain");
    fs::create_dir_all(&plain_root).expect("create plain root");
    let plain_text = plain_root.to_string_lossy().into_owned();
    let next_catalog = live(
        vec![project("p1", &root_text), project("p2", &plain_text)],
        vec![
            thread("t-old", "p1", "2027-01-01T00:00:00Z", false),
            thread("t-new", "p1", "2027-01-02T00:00:00Z", true),
        ],
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(next_catalog, cx);
    });
    open_step_direct(&mut visual, window);
    set_path(&mut visual, window, &plain_text);
    click_id(&mut visual, ADD_STEP_ADD_ID);
    support::draw(&mut visual);
    assert!(call.requests().is_empty());
    assert!(matches!(route_of(&mut visual, window), Route::Draft { .. }));
}

#[gpui::test]
fn b46_a20_server_refusal_notice_shows_after_step_closed(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_empty_home(cx, "b46-closed");
    let call = RecordingCall::new(false);
    set_call(&mut visual, window, call.clone());
    open_step_from_home(&mut visual);
    let folder = dir.path.join("taken");
    set_path(&mut visual, window, &folder.to_string_lossy());
    click_id(&mut visual, ADD_STEP_ADD_ID);
    let requests = wait_requests(&mut visual, window, &call, 1);
    let command_id = requests[0].command_id.clone();
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    let closed = wait_for(&mut visual, window, |view, cx| {
        view.add_step()
            .read_with(cx, |step, _| !step.model().is_open())
    });
    assert!(closed);
    let error = server_refusal(
        ErrorTag::Conflict,
        Some(ErrorReason::ProjectWorkspaceRootTaken),
        None,
        "",
    );
    complete_create(&mut visual, window, &command_id, Err(error));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("No project was added: another active project uses this folder"));
    assert_eq!(call.requests().len(), 1);
}

#[gpui::test]
fn b49_a26_four_notices_show_three_and_press_beside_reaches_step(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_empty_home(cx, "b49-notices");
    with_main_view(&mut visual, window, |view, _window, cx| {
        for (id, text) in [
            ("n1", "one"),
            ("n2", "two"),
            ("n3", "three"),
            ("n4", "four"),
        ] {
            view.push_notice(Notice::timed(id, NoticeKind::Info, text), cx);
        }
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(visual.debug_bounds("notice-item-0").is_some());
    assert!(visual.debug_bounds("notice-item-1").is_some());
    assert!(visual.debug_bounds("notice-item-2").is_some());
    assert!(visual.debug_bounds("notice-item-3").is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(
        tree.contains("\"label\": \"four\"")
            && tree.contains("\"label\": \"three\"")
            && tree.contains("\"label\": \"two\"")
    );
    assert!(!tree.contains("\"label\": \"one\""));
    open_step_from_home(&mut visual);
    assert!(visual.debug_bounds(ADD_STEP_ROOT_ID).is_some());
    let notice = visual
        .debug_bounds("notice-host")
        .expect("notice host bounds");
    let beside = gpui::point(
        notice.origin.x - gpui::px(20.0),
        notice.origin.y + gpui::px(20.0),
    );
    visual.simulate_click(beside, Modifiers::none());
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(visual.debug_bounds(ADD_STEP_ROOT_ID).is_none());
}
