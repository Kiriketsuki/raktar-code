mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Context, KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext,
    VisualTestContext, Window, px, size,
};
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadRow};
use raktar_app::draft_view::{DRAFT_COMPOSER_ID, DRAFT_VIEW_ID};
use raktar_app::environment_bindings::{KeyboardBindingRule, KeyboardBindings, NEW_THREAD_ACTION};
use raktar_app::environment_data::{
    EnvironmentAction, EnvironmentDataController, EnvironmentEvent, EnvironmentViewData,
};
use raktar_app::error_notice::ErrorOrigin;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_state::Draft;
use raktar_app::main_window::{AppRuntime, MainWindow, open_error_window, open_main_window};
use raktar_app::new_thread::{new_thread_allowed, new_thread_project_id};
use raktar_app::route_view::{Route, TopBarContent};
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::shortcuts::{Chord, Platform, effective_new_thread_chords, shortcut_label};
use raktar_app::storage::FileStateStore;
use raktar_app::texts;
use raktar_app::window_placement::{PlacementTracker, default_placement};
use raktar_client::{CatalogPhase, ConnectionState, ConnectionUpdate};
use raktar_wire::EnvironmentSnapshot;
use serde_json::json;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const ENVIRONMENT_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const PROJECT_TITLE: &str = "Harbor Notes";
const THREAD_ID: &str = "t1";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-new-thread-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> PathBuf {
        self.path.clone()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn primary_key(key: &'static str) -> &'static str {
    match (Platform::current(), key) {
        (Platform::MacOs, "n") => "cmd-n",
        (Platform::MacOs, "shift-o") => "cmd-shift-o",
        (Platform::MacOs, "k") => "cmd-k",
        (_, "n") => "ctrl-n",
        (_, "shift-o") => "ctrl-shift-o",
        (_, "k") => "ctrl-k",
        _ => key,
    }
}

fn press_shortcut(visual: &mut VisualTestContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).expect("keystroke");
    visual.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    visual.simulate_event(KeyUpEvent { keystroke });
    support::draw(visual);
}

fn project(id: &str, title: &str, updated_at: &str) -> ProjectRow {
    ProjectRow {
        project_id: id.to_string(),
        title: title.to_string(),
        workspace_root: String::new(),
        updated_at: updated_at.parse().ok(),
    }
}

fn thread_row(id: &str, project_id: &str, title: &str) -> ThreadRow {
    ThreadRow {
        thread_id: id.to_string(),
        project_id: project_id.to_string(),
        title: title.to_string(),
        retired: false,
        created_at: "2027-01-01T00:00:00Z".parse().ok(),
        last_person_message_at: None,
    }
}

fn live_catalog(projects: Vec<ProjectRow>, threads: Vec<ThreadRow>) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: projects.into(),
        threads: threads.into(),
    }
}

fn connected_snapshot(identity: &str) -> ShellEvent {
    connected_snapshot_optional(Some(identity))
}

fn connected_snapshot_optional(identity: Option<&str>) -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: identity.map(str::to_string),
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
}

fn open_window(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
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
    support::activate(&mut visual);
    support::draw(&mut visual);
    (dir, window, visual)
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

fn send_event(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    event: ShellEvent,
    now: Duration,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(event, now, cx);
        view.poll_at(now, cx);
    });
    support::draw(visual);
}

fn apply_catalog(visual: &mut VisualTestContext, window: AnyWindowHandle, data: CatalogData) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(data, cx);
    });
    support::draw(visual);
}

fn focus_root(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        let focus = view.root_focus().clone();
        window.focus(&focus, cx);
    });
    support::draw(visual);
}

fn open_route(visual: &mut VisualTestContext, window: AnyWindowHandle, route: Route) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(route, window, cx);
    });
    support::draw(visual);
}

fn route_of(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Route {
    with_main_view(visual, window, |view, _window, _cx| view.route().clone())
}

fn draft_id(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Option<String> {
    match route_of(visual, window) {
        Route::Draft { draft_id } => Some(draft_id),
        _ => None,
    }
}

fn history_len(visual: &mut VisualTestContext, window: AnyWindowHandle) -> usize {
    with_main_view(visual, window, |view, _window, _cx| {
        view.route_history().entries().len()
    })
}

fn top_bar(visual: &mut VisualTestContext, window: AnyWindowHandle) -> TopBarContent {
    with_main_view(visual, window, |view, _window, cx| view.top_bar_content(cx))
}

fn composer_text(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Option<String> {
    with_main_view(visual, window, |view, _window, cx| {
        view.composer_view()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.text(cx)))
    })
}

fn composer_focused(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, window, cx| {
        view.composer_view().is_some_and(|composer| {
            composer.read_with(cx, |composer, cx| {
                composer.focus_handle(cx).is_focused(window)
            })
        })
    })
}

fn composer_undo_depth(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Option<usize> {
    with_main_view(visual, window, |view, _window, cx| {
        view.composer_view()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.undo_depth(cx)))
    })
}

fn thread_route() -> Route {
    Route::Thread {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: THREAD_ID.to_string(),
    }
}

fn catalog_with_project_and_thread() -> CatalogData {
    live_catalog(
        vec![project(PROJECT_ID, PROJECT_TITLE, "2027-01-01T00:00:00Z")],
        vec![thread_row(THREAD_ID, PROJECT_ID, "Release plan")],
    )
}

fn environment_data_with_new_thread(chord: &str) -> EnvironmentViewData {
    let now = Instant::now();
    let (controller, actions) =
        EnvironmentDataController::new().apply(EnvironmentEvent::Connected, now);
    let token = match actions.as_slice() {
        [EnvironmentAction::Subscribe(token)] => *token,
        other => panic!("expected subscribe, got {other:?}"),
    };
    let snapshot = EnvironmentSnapshot {
        environment_profile: json!({"environment_identity": "env-1", "display_name": "Workstation", "platform": {"os": "windows", "architecture": "x86_64"}, "server_version": "0.1.0", "protocol_version": 1}),
        server_settings: json!({"display_name": "Workstation"}),
        keyboard_bindings: json!({"effective": [{"action": NEW_THREAD_ACTION, "chord": chord}], "problems": []}),
        provider_records: json!([]),
        local_agent_settings: json!([]),
        startup_report: None,
    };
    let event = EnvironmentEvent::Snapshot(token, Box::new(snapshot));
    controller.apply(event, now).0.view().clone()
}

fn open_thread_fixture(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name);
    send_event(
        &mut visual,
        window,
        connected_snapshot(ENVIRONMENT_ID),
        Duration::ZERO,
    );
    open_route(&mut visual, window, thread_route());
    apply_catalog(&mut visual, window, catalog_with_project_and_thread());
    focus_root(&mut visual, window);
    (dir, window, visual)
}

#[test]
fn b29_b34_a16_new_thread_chords_and_labels() {
    let chords = effective_new_thread_chords(None);
    assert_eq!(chords.len(), 2);
    assert_eq!(chords[0], Chord::primary("n"));
    assert_eq!(chords[1].key, "o");
    assert!(chords[1].primary && chords[1].shift && !chords[1].control && !chords[1].alt);
    assert_eq!(shortcut_label(&chords[0], Platform::MacOs), "Command+N");
    assert_eq!(shortcut_label(&chords[0], Platform::Other), "Control+N");
    assert_eq!(
        shortcut_label(&chords[1], Platform::MacOs),
        "Command+Shift+O"
    );
    assert_eq!(
        shortcut_label(&chords[1], Platform::Other),
        "Control+Shift+O"
    );
    let bindings = KeyboardBindings {
        effective: vec![KeyboardBindingRule {
            action: NEW_THREAD_ACTION.to_string(),
            chord: "primary+k".to_string(),
            condition: None,
        }],
        problems: Vec::new(),
    };
    assert_eq!(
        effective_new_thread_chords(Some(&bindings)),
        vec![Chord::primary("k")]
    );
}

#[test]
fn b30_e8_e9_new_thread_gate_blocks_boot_error_modal_and_no_project() {
    assert!(new_thread_allowed(true, false, false, true));
    assert!(!new_thread_allowed(false, false, false, true));
    assert!(!new_thread_allowed(true, true, false, true));
    assert!(!new_thread_allowed(true, false, true, true));
    assert!(!new_thread_allowed(true, false, false, false));
}

#[test]
fn b30_new_thread_project_follows_the_open_thread_or_draft() {
    let (catalog, drafts) = project_catalog_and_drafts();
    let thread = Route::Thread {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: "t-p".to_string(),
    };
    assert_eq!(
        new_thread_project_id(&thread, &catalog, &drafts).as_deref(),
        Some("p")
    );
    let draft = Route::Draft {
        draft_id: "draft-p".to_string(),
    };
    assert_eq!(
        new_thread_project_id(&draft, &catalog, &drafts).as_deref(),
        Some("p")
    );
}

#[test]
fn b30_new_thread_project_falls_back_to_the_default_project_or_none() {
    let (catalog, drafts) = project_catalog_and_drafts();
    assert_eq!(
        new_thread_project_id(&Route::Home, &catalog, &drafts).as_deref(),
        Some("q")
    );
    let empty = CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: Vec::new().into(),
    };
    assert_eq!(new_thread_project_id(&Route::Home, &empty, &drafts), None);
}

fn project_catalog_and_drafts() -> (CatalogData, BTreeMap<String, Draft>) {
    let catalog = live_catalog(
        vec![
            project("p", "Old", "2027-01-01T00:00:00Z"),
            project("q", "New", "2027-01-02T00:00:00Z"),
        ],
        vec![thread_row("t-p", "p", "Thread P")],
    );
    let mut drafts = BTreeMap::new();
    drafts.insert(
        "draft-p".to_string(),
        Draft {
            draft_id: "draft-p".to_string(),
            environment_id: ENVIRONMENT_ID.to_string(),
            project_id: "p".to_string(),
            created_at_ms: 1,
            text: String::new(),
            configured_provider: None,
            model: None,
            permission_mode: None,
            promotion_target: None,
            first_message_id: None,
            promotion_started_this_run: false,
        },
    );
    (catalog, drafts)
}

#[gpui::test]
fn b30_a16_new_thread_shortcut_opens_a_project_draft(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_thread_fixture(cx, "shortcut-open");
    press_shortcut(&mut visual, primary_key("n"));
    let first = draft_id(&mut visual, window).expect("new draft");
    assert!(!first.is_empty());
    let top = top_bar(&mut visual, window);
    assert_eq!(top.project_title.as_deref(), Some(PROJECT_TITLE));
    assert_eq!(
        top.thread_title.as_deref(),
        Some(texts::DRAFT_NEW_THREAD_TEXT)
    );
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
    visual.simulate_keystrokes("note");
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("note"));
    assert!(visual.debug_bounds(DRAFT_VIEW_ID).is_some());
    assert!(visual.debug_bounds(DRAFT_COMPOSER_ID).is_some());
}

#[gpui::test]
fn a16_b17_shift_shortcut_creates_a_draft_and_reuses_the_empty_one(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_thread_fixture(cx, "shortcut-reuse");
    press_shortcut(&mut visual, primary_key("n"));
    let first = draft_id(&mut visual, window).expect("new draft");
    visual.simulate_keystrokes("note");
    support::draw(&mut visual);
    open_route(&mut visual, window, thread_route());
    focus_root(&mut visual, window);
    press_shortcut(&mut visual, primary_key("shift-o"));
    let second = draft_id(&mut visual, window).expect("second draft");
    assert_ne!(second, first);
    open_route(
        &mut visual,
        window,
        Route::Draft {
            draft_id: first.clone(),
        },
    );
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("note"));
    open_route(&mut visual, window, thread_route());
    focus_root(&mut visual, window);
    press_shortcut(&mut visual, primary_key("shift-o"));
    assert_eq!(
        draft_id(&mut visual, window).as_deref(),
        Some(second.as_str())
    );
}

#[gpui::test]
fn b30_a16_new_thread_shortcut_follows_environment_bindings(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_thread_fixture(cx, "shortcut-bindings");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::Environment(environment_data_with_new_thread("primary+k")),
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    focus_root(&mut visual, window);
    press_shortcut(&mut visual, primary_key("n"));
    assert_eq!(route_of(&mut visual, window), thread_route());
    press_shortcut(&mut visual, primary_key("k"));
    assert!(draft_id(&mut visual, window).is_some());
}

#[gpui::test]
fn e9_a17_new_thread_shortcut_with_no_project_changes_nothing(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "shortcut-no-project");
    send_event(
        &mut visual,
        window,
        connected_snapshot(ENVIRONMENT_ID),
        Duration::ZERO,
    );
    apply_catalog(&mut visual, window, live_catalog(Vec::new(), Vec::new()));
    focus_root(&mut visual, window);
    let history_before = history_len(&mut visual, window);
    press_shortcut(&mut visual, primary_key("n"));
    press_shortcut(&mut visual, primary_key("shift-o"));
    assert_eq!(route_of(&mut visual, window), Route::Home);
    assert_eq!(history_len(&mut visual, window), history_before);
    assert!(visual.debug_bounds(DRAFT_VIEW_ID).is_none());
    assert!(!dir.path().join("drafts.json").exists());
}

#[gpui::test]
fn e8_a16_new_thread_shortcut_does_nothing_on_boot_screen(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "shortcut-boot");
    focus_root(&mut visual, window);
    press_shortcut(&mut visual, primary_key("n"));
    press_shortcut(&mut visual, primary_key("shift-o"));
    assert_eq!(route_of(&mut visual, window), Route::Home);
    assert_eq!(history_len(&mut visual, window), 1);
    assert!(visual.debug_bounds(DRAFT_VIEW_ID).is_none());
    assert!(!dir.path().join("drafts.json").exists());
}

#[gpui::test]
fn e8_a16_new_thread_shortcut_does_nothing_over_dialog(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_thread_fixture(cx, "shortcut-dialog");
    let parts = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.open_parts().clone()
    });
    let dialog = visual.new(|cx| raktar_app::dialog::DialogView::new(cx, parts));
    dialog.update_in(&mut visual, |dialog, window, cx| {
        dialog.open(
            raktar_app::dialog::Dialog::new("Delete thread", "This clears history.", "Delete"),
            window,
            cx,
        );
    });
    focus_root(&mut visual, window);
    press_shortcut(&mut visual, primary_key("n"));
    assert_eq!(route_of(&mut visual, window), thread_route());
    assert!(dialog.read_with(&visual, |dialog, _| dialog.is_open()));
}

#[gpui::test]
fn b30_a16_new_thread_shortcut_closes_overlay_and_opens_draft(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_thread_fixture(cx, "shortcut-overlay");
    open_overlay(&mut visual, window);
    press_shortcut(&mut visual, primary_key("n"));
    assert!(draft_id(&mut visual, window).is_some());
    let (parts_empty, overlay_open) = with_main_view(&mut visual, window, |view, _window, cx| {
        (
            view.open_parts().read(cx).is_empty(),
            view.sidebar_frame().overlay_open(),
        )
    });
    assert!(parts_empty);
    assert!(!overlay_open);
}

#[gpui::test]
fn e9_a16_new_thread_shortcut_does_nothing_over_settings(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_thread_fixture(cx, "shortcut-settings");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(None, window, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_some());
    let history_before = history_len(&mut visual, window);
    press_shortcut(&mut visual, primary_key("n"));
    press_shortcut(&mut visual, primary_key("shift-o"));
    assert_eq!(route_of(&mut visual, window), thread_route());
    assert_eq!(history_len(&mut visual, window), history_before);
    assert!(draft_id(&mut visual, window).is_none());
    assert!(visual.debug_bounds("settings-screen").is_some());
}

#[gpui::test]
fn b76_a16_new_thread_shortcut_on_open_draft_focuses_composer(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_thread_fixture(cx, "shortcut-open-draft-focus");
    press_shortcut(&mut visual, primary_key("n"));
    let draft = draft_id(&mut visual, window).expect("new draft");
    assert!(composer_focused(&mut visual, window));
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let text_before = composer_text(&mut visual, window);
    let undo_before = composer_undo_depth(&mut visual, window);
    assert_eq!(text_before.as_deref(), Some("\n"));
    assert!(undo_before.is_some_and(|depth| depth > 0));
    with_main_view(&mut visual, window, |view, window, cx| {
        let focus = view.sidebar_toggle_focus().clone();
        window.focus(&focus, cx);
    });
    support::draw(&mut visual);
    assert!(!composer_focused(&mut visual, window));
    press_shortcut(&mut visual, primary_key("n"));
    assert_eq!(
        draft_id(&mut visual, window).as_deref(),
        Some(draft.as_str())
    );
    assert!(composer_focused(&mut visual, window));
    assert_eq!(composer_text(&mut visual, window), text_before);
    assert_eq!(composer_undo_depth(&mut visual, window), undo_before);
}

#[gpui::test]
fn d1_new_thread_failure_shows_a_notice_with_the_reason(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "shortcut-failure-notice");
    send_event(
        &mut visual,
        window,
        connected_snapshot_optional(None),
        Duration::ZERO,
    );
    open_route(&mut visual, window, thread_route());
    apply_catalog(&mut visual, window, catalog_with_project_and_thread());
    focus_root(&mut visual, window);
    press_shortcut(&mut visual, primary_key("n"));
    assert_eq!(route_of(&mut visual, window), thread_route());
    support::draw(&mut visual);
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("The new thread could not open"));
    assert!(tree.contains("the environment of the draft is not known"));
}

fn open_overlay(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    visual.simulate_resize(size(px(700.0), px(700.0)));
    support::draw(visual);
    with_main_view(visual, window, |view, window, cx| {
        view.toggle_sidebar(window, cx);
    });
    support::draw(visual);
}

#[gpui::test]
fn e8_a16_new_thread_shortcut_does_nothing_on_error_screen(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "shortcut-error");
    send_event(
        &mut visual,
        window,
        connected_snapshot(ENVIRONMENT_ID),
        Duration::ZERO,
    );
    cx.update(|app| {
        open_error_window(
            app,
            ErrorOrigin::Running,
            "the app stopped because of an error".to_string(),
        );
    });
    cx.run_until_parked();
    focus_root(&mut visual, window);
    press_shortcut(&mut visual, primary_key("n"));
    assert_eq!(route_of(&mut visual, window), Route::Home);
    assert_eq!(history_len(&mut visual, window), 1);
    assert!(visual.debug_bounds(DRAFT_VIEW_ID).is_none());
}
