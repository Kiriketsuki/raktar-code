mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Context, Modifiers, TestAppContext, VisualTestContext, Window,
};
use jiff::Timestamp;
use raktar_app::add_step_view::ADD_STEP_ROOT_ID;
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadData, ThreadRow};
use raktar_app::draft_view::{DRAFT_COMPOSER_ID, DRAFT_HEADING_ID, DRAFT_VIEW_ID};
use raktar_app::home_route::HomeContent;
use raktar_app::home_view::{HOME_ADD_CONTROL_ID, HOME_RETRY_CONTROL_ID};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_state::Draft;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::{Route, RouteContent, RouteResult, RouteView};
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::storage::{DRAFTS_FILE, FileStateStore, LocalStateStore};
use raktar_app::texts;
use raktar_app::window_placement::{PlacementTracker, default_placement};
use raktar_client::{CatalogPhase, ConnectionState, ConnectionUpdate, ThreadPhase};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const CREATED_TIME: &str = "2027-01-01T00:00:00Z";
const IDENTITY: &str = "env-home";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-home-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn project(id: &str, title: &str, updated_at: &str) -> ProjectRow {
    ProjectRow {
        project_id: id.to_string(),
        title: title.to_string(),
        workspace_root: String::new(),
        updated_at: Some(time(updated_at)),
    }
}

fn time(value: &str) -> Timestamp {
    value.parse().expect("timestamp")
}

fn thread(
    id: &str,
    project_id: &str,
    title: &str,
    created_at: &str,
    last_person_message_at: Option<&str>,
) -> ThreadRow {
    ThreadRow {
        thread_id: id.to_string(),
        project_id: project_id.to_string(),
        title: title.to_string(),
        retired: false,
        created_at: Some(time(created_at)),
        last_person_message_at: last_person_message_at.map(time),
    }
}

fn live(projects: Vec<ProjectRow>, threads: Vec<ThreadRow>) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: projects.into(),
        threads: threads.into(),
    }
}

fn thread_route(thread_id: &str) -> Route {
    Route::Thread {
        environment_id: IDENTITY.to_string(),
        thread_id: thread_id.to_string(),
    }
}

fn connected_snapshot(identity: &str) -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: Some(identity.to_string()),
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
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

fn open_home(cx: &mut TestAppContext, name: &str) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    open_home_prepared(cx, name, |_| {})
}

fn open_home_prepared(
    cx: &mut TestAppContext,
    name: &str,
    prepare: impl FnOnce(&TempDir),
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    open_home_with(cx, name, prepare, true)
}

fn open_home_unconnected(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    open_home_with(cx, name, |_| {}, false)
}

fn open_home_with(
    cx: &mut TestAppContext,
    name: &str,
    prepare: impl FnOnce(&TempDir),
    connected: bool,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    prepare(&dir);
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
    if connected {
        with_main_view(&mut visual, window, |view, _window, cx| {
            view.apply_shell_event(connected_snapshot(IDENTITY), Duration::ZERO, cx);
            view.poll_at(Duration::ZERO, cx);
        });
        support::draw(&mut visual);
    }
    (dir, window, visual)
}

fn draft_for(draft_id: &str, project_id: &str, text: &str) -> Draft {
    Draft {
        draft_id: draft_id.to_string(),
        environment_id: IDENTITY.to_string(),
        project_id: project_id.to_string(),
        created_at_ms: 1,
        text: text.to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    condition()
}

fn remove_thread(catalog: &CatalogData, thread_id: &str) -> CatalogData {
    let threads: Vec<ThreadRow> = catalog
        .threads
        .iter()
        .filter(|row| row.thread_id != thread_id)
        .cloned()
        .collect();
    CatalogData {
        phase: catalog.phase,
        projects: catalog.projects.clone(),
        threads: threads.into(),
    }
}

fn apply_absent_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, thread_id: &str) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(
            Some(ThreadData {
                thread_id: thread_id.to_string(),
                revision: 0,
                phase: ThreadPhase::Synchronizing,
                has_projection: false,
                failure: None,
                absent: true,
                title: None,
                note: None,
                projection: None,
                item_overrides: None,
            }),
            cx,
        );
    });
    support::draw(visual);
}

fn apply_catalog(visual: &mut VisualTestContext, window: AnyWindowHandle, data: CatalogData) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(data, cx);
    });
    support::draw(visual);
}

fn route_of(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Route {
    with_main_view(visual, window, |view, _window, _cx| view.route().clone())
}

fn a22_projects() -> Vec<ProjectRow> {
    vec![
        project("p", "Harbor Notes", "2027-01-01T00:00:00Z"),
        project("q", "Field Guide", "2027-01-01T00:00:00Z"),
        project("r", "Studio Plan", "2027-01-01T00:00:00Z"),
    ]
}

fn a22_initial_catalog() -> CatalogData {
    live(
        a22_projects(),
        vec![
            thread("p-old", "p", "Old notes", CREATED_TIME, None),
            thread(
                "p-live",
                "p",
                "Release plan",
                "2027-01-02T00:00:00Z",
                Some("2027-01-06T00:00:00Z"),
            ),
            thread(
                "q-live",
                "q",
                "New field notes",
                "2027-01-05T00:00:00Z",
                Some("2027-01-05T00:00:00Z"),
            ),
        ],
    )
}

#[test]
fn b43_b41_home_keeps_a_thread_opened_while_the_draft_is_on_its_way() {
    let data = live(
        vec![project("p", "Harbor Notes", CREATED_TIME)],
        vec![thread("t1", "p", "Release plan", CREATED_TIME, None)],
    );
    let view = RouteView::new().apply_catalog(data);
    assert_eq!(
        view.result(),
        RouteResult::Ready(RouteContent::Home(HomeContent::Opening))
    );
    let (view, request) = view.begin_home_draft();
    let request = request.expect("held draft request");
    let view = view.open(thread_route("t1"));
    let view = view.complete_home_draft(request.request_id, Ok("draft-1".to_string()));
    assert_eq!(view.route(), &thread_route("t1"));
    assert_eq!(view.history().entries().len(), 2);
}

#[test]
fn b41_b44_b45_home_waits_for_live_catalog_and_opens_first_project_draft() {
    let held = CatalogData {
        phase: CatalogPhase::Held,
        projects: vec![project("p", "Harbor Notes", CREATED_TIME)].into(),
        threads: Vec::new().into(),
    };
    let view = RouteView::new().apply_catalog(held);
    assert_eq!(
        view.result(),
        RouteResult::Ready(RouteContent::Home(HomeContent::Loading))
    );
    assert_eq!(view.clone().begin_home_draft().1, None);
    let view = RouteView::new().apply_catalog(live(Vec::new(), Vec::new()));
    assert_eq!(
        view.result(),
        RouteResult::Ready(RouteContent::Home(HomeContent::Empty))
    );
    let view = view.apply_catalog(live(
        vec![project("p", "Harbor Notes", CREATED_TIME)],
        Vec::new(),
    ));
    let (view, request) = view.begin_home_draft();
    let request = request.expect("first project draft request");
    assert_eq!(request.project_id, "p");
    let view = view.complete_home_draft(request.request_id, Ok("draft-1".to_string()));
    assert_eq!(
        view.route(),
        &Route::Draft {
            draft_id: "draft-1".to_string()
        }
    );
}

#[gpui::test]
fn b44_b45_a23_empty_home_shows_one_control_and_opens_first_project_draft(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_home(cx, "empty-first-project");
    apply_catalog(&mut visual, window, live(Vec::new(), Vec::new()));
    assert_eq!(route_of(&mut visual, window), Route::Home);
    assert!(visual.debug_bounds(HOME_ADD_CONTROL_ID).is_some());
    assert!(visual.debug_bounds(HOME_RETRY_CONTROL_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::ADD_PROJECT_LABEL));
    assert!(!tree.contains(texts::DRAFT_NEW_THREAD_TEXT));
    let control = visual
        .debug_bounds(HOME_ADD_CONTROL_ID)
        .expect("add control");
    visual.simulate_click(control.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(ADD_STEP_ROOT_ID).is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(ADD_STEP_ROOT_ID).is_none());
    apply_catalog(
        &mut visual,
        window,
        live(vec![project("p", "Harbor Notes", CREATED_TIME)], Vec::new()),
    );
    let route = route_of(&mut visual, window);
    assert!(matches!(route, Route::Draft { .. }));
    assert!(visual.debug_bounds(DRAFT_VIEW_ID).is_some());
    assert!(visual.debug_bounds(DRAFT_HEADING_ID).is_some());
    assert!(visual.debug_bounds(DRAFT_COMPOSER_ID).is_some());
    assert!(!dir.path.join(DRAFTS_FILE).exists());
}

#[gpui::test]
fn b41_b42_b43_a22_home_opens_project_draft_and_reuses_it_after_delete(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_home(cx, "a22-reuse");
    apply_catalog(&mut visual, window, a22_initial_catalog());
    let Route::Draft { draft_id } = route_of(&mut visual, window) else {
        panic!("draft route");
    };
    let history_len = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.route_history().entries().len()
    });
    assert_eq!(history_len, 1);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route("p-old"), window, cx);
    });
    support::draw(&mut visual);
    assert_eq!(route_of(&mut visual, window), thread_route("p-old"));
    apply_catalog(
        &mut visual,
        window,
        remove_thread(&a22_initial_catalog(), "p-old"),
    );
    apply_absent_thread(&mut visual, window, "p-old");
    assert_eq!(
        route_of(&mut visual, window),
        Route::Draft {
            draft_id: draft_id.clone()
        }
    );
}

#[gpui::test]
fn b41_e16_a22_home_draft_open_failure_shows_error_and_retry_opens_draft(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_home_unconnected(cx, "e16-missing-env");
    apply_catalog(
        &mut visual,
        window,
        live(vec![project("p", "Harbor Notes", CREATED_TIME)], Vec::new()),
    );
    assert_eq!(route_of(&mut visual, window), Route::Home);
    assert!(visual.debug_bounds(HOME_RETRY_CONTROL_ID).is_some());
    assert!(visual.debug_bounds(HOME_ADD_CONTROL_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::HOME_DRAFT_RETRY_ARIA_LABEL));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(IDENTITY), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        let focus = view.home_focus().clone();
        window.focus(&focus, cx);
    });
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert!(matches!(route_of(&mut visual, window), Route::Draft { .. }));
    assert!(visual.debug_bounds(DRAFT_VIEW_ID).is_some());
    assert!(visual.debug_bounds(DRAFT_HEADING_ID).is_some());
    assert!(visual.debug_bounds(DRAFT_COMPOSER_ID).is_some());
}

#[gpui::test]
fn w1_w2_home_open_defers_the_draft_write_and_keeps_the_other_draft_text(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_home_prepared(cx, "w1-deferred-write", |dir| {
        let store = FileStateStore::new(dir.path.clone());
        let mut drafts = BTreeMap::new();
        drafts.insert(
            "draft-other".to_string(),
            draft_for("draft-other", "other", "Pending note"),
        );
        store.save_drafts(&drafts).expect("seed pending draft");
    });
    let drafts_path = dir.path.join(DRAFTS_FILE);
    fs::remove_file(&drafts_path).expect("remove seeded drafts file");
    apply_catalog(
        &mut visual,
        window,
        live(vec![project("p", "Harbor Notes", CREATED_TIME)], Vec::new()),
    );
    let Route::Draft { draft_id } = route_of(&mut visual, window) else {
        panic!("draft route");
    };
    assert!(
        !drafts_path.exists(),
        "the calling thread writes no draft file"
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.poll_at(Duration::from_secs(1), cx);
    });
    let store = FileStateStore::new(dir.path.clone());
    assert!(wait_for(|| store
        .load_state()
        .drafts
        .contains_key("draft-other")));
    let loaded = store.load_state().drafts;
    assert_eq!(
        loaded.get("draft-other").map(|draft| draft.text.as_str()),
        Some("Pending note")
    );
    assert!(!loaded.contains_key(&draft_id));
}

#[gpui::test]
fn w2_chosen_mode_empty_draft_stays_and_opens_again(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_home_prepared(cx, "w2-chosen-mode", |dir| {
        let store = FileStateStore::new(dir.path.clone());
        let mut chosen = draft_for("draft-chosen", "p", "");
        chosen.permission_mode = Some("ask_first".to_string());
        let mut drafts = BTreeMap::new();
        drafts.insert("draft-chosen".to_string(), chosen);
        store.save_drafts(&drafts).expect("seed chosen draft");
    });
    let drafts_path = dir.path.join(DRAFTS_FILE);
    fs::remove_file(&drafts_path).expect("remove seeded drafts file");
    apply_catalog(
        &mut visual,
        window,
        live(vec![project("p", "Harbor Notes", CREATED_TIME)], Vec::new()),
    );
    assert_eq!(
        route_of(&mut visual, window),
        Route::Draft {
            draft_id: "draft-chosen".to_string()
        }
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.poll_at(Duration::from_secs(1), cx);
    });
    let store = FileStateStore::new(dir.path.clone());
    assert!(wait_for(|| store
        .load_state()
        .drafts
        .contains_key("draft-chosen")));
    let loaded = store.load_state().drafts;
    assert_eq!(
        loaded
            .get("draft-chosen")
            .and_then(|draft| draft.permission_mode.as_deref()),
        Some("ask_first")
    );
}
