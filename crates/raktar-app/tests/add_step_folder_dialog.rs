mod support;

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Context, Modifiers, TestAppContext, VisualTestContext, Window,
};
use raktar_app::add_step_model::{AddStepModel, ProjectCreateCall, ProjectCreateRequest};
use raktar_app::add_step_texts::ADD_PROJECT_BUSY_LABEL;
use raktar_app::add_step_view::{
    ADD_STEP_FOLDER_ID, AddStepView, FolderDialogCallback, FolderDialogOutcome, FolderDialogPort,
};
use raktar_app::catalog_data::CatalogData;
use raktar_app::home_view::HOME_ADD_CONTROL_ID;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::CatalogPhase;
use serde_json::Value;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const IDENTITY: &str = "env-add-dialog";
const TAB_CYCLE_STEPS: usize = 6;
const WAIT_LIMIT: Duration = Duration::from_secs(5);
const WAIT_STEP: Duration = Duration::from_millis(10);
const DIALOG_FAILED_NOTICE: &str = "No project was added: the folder dialog could not open";

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-add-dialog-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct RecordingCall(Mutex<Vec<ProjectCreateRequest>>);
impl ProjectCreateCall for RecordingCall {
    fn start_project_create(&self, request: ProjectCreateRequest) {
        self.0.lock().expect("requests").push(request);
    }
}

thread_local! {
    static PENDING_CALLBACK: RefCell<Option<FolderDialogCallback>> = const { RefCell::new(None) };
}

#[derive(Clone, Default)]
struct PendingDialog {
    calls: Arc<AtomicUsize>,
}
impl PendingDialog {
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
    fn resolve(&self, visual: &mut VisualTestContext, w: AnyWindowHandle, o: FolderDialogOutcome) {
        let cb = PENDING_CALLBACK
            .with(|slot| slot.borrow_mut().take())
            .expect("pending callback");
        visual
            .update_window(w, |_, w, cx| cb(o, w, cx))
            .expect("resolve dialog");
        support::draw(visual);
    }
}
impl FolderDialogPort for PendingDialog {
    fn pick_folder(
        &self,
        _: String,
        _: &mut Window,
        _: &mut Context<AddStepView>,
        on_result: FolderDialogCallback,
    ) {
        self.calls.fetch_add(1, Ordering::SeqCst);
        PENDING_CALLBACK.with(|slot| {
            *slot.borrow_mut() = Some(on_result);
        });
    }
}

struct StandInDialog(Mutex<Option<FolderDialogOutcome>>);
impl FolderDialogPort for StandInDialog {
    fn pick_folder(
        &self,
        _: String,
        window: &mut Window,
        cx: &mut Context<AddStepView>,
        on_result: FolderDialogCallback,
    ) {
        let outcome = self
            .0
            .lock()
            .expect("next")
            .take()
            .unwrap_or(FolderDialogOutcome::Cancelled);
        cx.spawn_in(window, async move |_, cx| {
            let _ = cx.update(|w, cx| on_result(outcome, w, cx));
        })
        .detach();
    }
}

fn with_main<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) -> R,
) -> R {
    visual
        .update_window(window, |root, window, cx| {
            let Ok(view) = root.downcast::<MainWindow>() else {
                panic!("main view");
            };
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn open_step_with(
    cx: &mut TestAppContext,
    name: &str,
    dialog: Arc<dyn FolderDialogPort>,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordingCall>,
) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.0.clone());
    cx.update(|app| {
        let placement = PlacementTracker::new(initial_placement(None, None, None, &[]));
        let handle = None::<raktar_app::shell_runner::ShellHandle>;
        app.set_global(AppRuntime::new(
            handle,
            placement,
            Some(store),
            Instant::now(),
        ));
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    let call = Arc::new(RecordingCall::default());
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: Arc::new(Vec::new()),
        threads: Arc::new(Vec::new()),
    };
    with_main(&mut visual, window, |view, _, cx| {
        view.apply_shell_event(support::connected_snapshot(IDENTITY), Duration::ZERO, cx);
        view.apply_catalog_data(catalog, cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
        view.add_step().update(cx, |step, _| {
            step.set_call(call.clone());
            step.set_dialog(dialog);
        });
    });
    support::draw(&mut visual);
    click_id(&mut visual, HOME_ADD_CONTROL_ID);
    (dir, window, visual, call)
}

fn click_id(visual: &mut VisualTestContext, id: &'static str) {
    let bounds = visual.debug_bounds(id).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn step_model(visual: &mut VisualTestContext, window: AnyWindowHandle) -> AddStepModel {
    with_main(visual, window, |view, _, cx| {
        view.add_step()
            .read_with(cx, |step, _| step.model().clone())
    })
}

fn step_field_value(visual: &mut VisualTestContext, window: AnyWindowHandle) -> String {
    with_main(visual, window, |view, _, cx| {
        view.add_step()
            .read_with(cx, |step, cx| step.field_value(cx))
    })
}

fn focused_element_id(visual: &mut VisualTestContext) -> Option<String> {
    let raw = support::a11y_tree(visual);
    let root: Value = serde_json::from_str(&raw).ok()?;
    let key = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(key)?
        .get("element_id")?
        .as_str()
        .map(|id| support::normalize_element_id(id).to_string())
}

fn wait_first_request(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCall>,
) -> ProjectCreateRequest {
    let started = Instant::now();
    while started.elapsed() < WAIT_LIMIT {
        let first = with_main(visual, window, |view, _, cx| {
            view.poll_at(Duration::from_millis(1), cx);
            call.0.lock().expect("requests").first().cloned()
        });
        if let Some(request) = first {
            return request;
        }
        std::thread::sleep(WAIT_STEP);
    }
    panic!("request did not arrive");
}

#[gpui::test]
fn b44_a18_folder_dialog_button_disabled_while_open_and_ignores_second_click(
    cx: &mut TestAppContext,
) {
    let dialog = PendingDialog::default();
    let (_dir, window, mut visual, call) =
        open_step_with(cx, "b44-pending", Arc::new(dialog.clone()));
    let initial_path = step_model(&mut visual, window).path().to_string();

    click_id(&mut visual, ADD_STEP_FOLDER_ID);
    assert_eq!(dialog.calls(), 1);
    let model = step_model(&mut visual, window);
    assert!(model.is_dialog_open() && !model.folder_dialog_enabled());
    assert!(!support::a11y_tree(&mut visual).contains(ADD_PROJECT_BUSY_LABEL));

    for _ in 0..TAB_CYCLE_STEPS {
        assert_ne!(
            focused_element_id(&mut visual).as_deref(),
            Some(ADD_STEP_FOLDER_ID)
        );
        support::press(&mut visual, "tab");
        support::draw(&mut visual);
    }

    click_id(&mut visual, ADD_STEP_FOLDER_ID);
    assert_eq!(dialog.calls(), 1);

    dialog.resolve(&mut visual, window, FolderDialogOutcome::Cancelled);
    let after = step_model(&mut visual, window);
    assert!(after.is_open() && !after.is_dialog_open() && after.folder_dialog_enabled());
    assert_eq!(after.path(), initial_path);
    assert!(call.0.lock().expect("requests").is_empty());
}

#[gpui::test]
fn e18_a20_failed_folder_dialog_shows_notice_keeps_path_and_allows_typed_add(
    cx: &mut TestAppContext,
) {
    let failed = FolderDialogOutcome::Failed("portal missing".to_string());
    let dialog = Arc::new(StandInDialog(Mutex::new(Some(failed))));
    let (dir, window, mut visual, call) = open_step_with(cx, "e18-failed", dialog);
    let folder = dir.0.join("typed-project");
    fs::create_dir_all(&folder).expect("create folder");
    let folder_text = folder.to_string_lossy().into_owned();
    with_main(&mut visual, window, |view, w, cx| {
        view.add_step()
            .update(cx, |s, cx| s.set_path_text(&folder_text, w, cx));
    });
    support::draw(&mut visual);

    click_id(&mut visual, ADD_STEP_FOLDER_ID);
    assert!(support::a11y_tree(&mut visual).contains(DIALOG_FAILED_NOTICE));
    let model = step_model(&mut visual, window);
    assert!(model.is_open() && !model.is_dialog_open() && model.folder_dialog_enabled());
    assert_eq!(model.path(), folder_text);
    assert_eq!(step_field_value(&mut visual, window), folder_text);

    support::press(&mut visual, "enter");
    let request = wait_first_request(&mut visual, window, &call);
    assert_eq!(request.folder, folder_text);
    let result = Ok(request.project_id.clone());
    with_main(&mut visual, window, |view, _, cx| {
        view.add_step().update(cx, |s, cx| {
            s.apply_project_result(&request.command_id, result, cx)
        });
    });
    support::draw(&mut visual);
    let route = with_main(&mut visual, window, |view, _, _| view.route().clone());
    assert!(matches!(route, Route::Draft { .. }));
}
