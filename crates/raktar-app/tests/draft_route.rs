mod support;

use support::connected_snapshot;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Context, TestAppContext, VisualTestContext, Window, px, size,
};
use raktar_app::catalog_data::{CatalogData, ProjectRow};
use raktar_app::chooser_texts;
use raktar_app::dialog::{Dialog, DialogView};
use raktar_app::draft_view::{DRAFT_COMPOSER_ID, DRAFT_HEADING_ID, DRAFT_VIEW_ID};
use raktar_app::local_state::{
    Draft, LocalState, SavedThreadTexts, ThreadTextEntry, set_draft_text,
};
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::state_writer::StateWriteRunner;
use raktar_app::storage::{DRAFTS_FILE, FileStateStore, LocalStateStore};
use raktar_app::texts;
use raktar_app::theme::{
    COMPOSER_ROW_HEIGHT, CONTENT_GAP, TEXT_FIELD_BORDER_WIDTH, TEXT_FIELD_LINE_HEIGHT,
    TEXT_FIELD_MAX_HEIGHT, TEXT_FIELD_MIN_LINES, TEXT_FIELD_PADDING_Y, TOP_BAR_HEIGHT,
};
use raktar_app::window_placement::{Placement, PlacementTracker, initial_placement};
use raktar_client::CatalogPhase;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const ENVIRONMENT_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const PROJECT_TITLE: &str = "Harbor Notes";
const DRAFT_ID: &str = "draft-1";
const SECOND_DRAFT_ID: &str = "draft-2";
const TEXT: &str = "hello\nworld";
const WAIT_LIMIT: Duration = Duration::from_secs(5);
const WAIT_STEP: Duration = Duration::from_millis(10);
const PIXEL_TOLERANCE: f32 = 1.0;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-draft-{name}-{}-{id}",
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

fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < WAIT_LIMIT {
        if condition() {
            return true;
        }
        std::thread::sleep(WAIT_STEP);
    }
    condition()
}

fn draft(id: &str, environment_id: &str, project_id: &str, text: &str) -> Draft {
    Draft {
        draft_id: id.to_string(),
        environment_id: environment_id.to_string(),
        project_id: project_id.to_string(),
        created_at_ms: 10,
        text: text.to_string(),
        configured_provider: Some("provider-1".to_string()),
        model: Some("model-1".to_string()),
        permission_mode: Some("unrestricted".to_string()),
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn save_drafts(store: &FileStateStore, drafts: &[Draft]) {
    let mut map = BTreeMap::new();
    for item in drafts {
        map.insert(item.draft_id.clone(), item.clone());
    }
    store.save_drafts(&map).expect("save drafts");
}

fn project(id: &str, title: &str) -> ProjectRow {
    ProjectRow {
        project_id: id.to_string(),
        title: title.to_string(),
        workspace_root: String::new(),
        updated_at: "2027-01-01T00:00:00Z".parse().ok(),
    }
}

fn live_catalog(projects: Vec<ProjectRow>) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: projects.into(),
        threads: Vec::new().into(),
    }
}

fn install_runtime(
    cx: &mut TestAppContext,
    placement: Placement,
    store: FileStateStore,
    quit_observer: bool,
) {
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<raktar_app::shell_runner::ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        if quit_observer {
            install_quit_observer(app);
        }
    });
}

fn open_window(
    cx: &mut TestAppContext,
    name: &str,
    placement: Option<Placement>,
    quit_observer: bool,
    prepare: impl FnOnce(&TempDir),
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    prepare(&dir);
    let placement = placement.unwrap_or_else(|| initial_placement(None, None, None, &[]));
    install_runtime(
        cx,
        placement,
        FileStateStore::new(dir.path()),
        quit_observer,
    );
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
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

fn open_draft(visual: &mut VisualTestContext, window: AnyWindowHandle, draft_id: &str) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(
            Route::Draft {
                draft_id: draft_id.to_string(),
            },
            window,
            cx,
        );
    });
    support::activate(visual);
    support::draw(visual);
}

fn route_of(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Route {
    with_main_view(visual, window, |view, _window, _cx| view.route().clone())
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
            composer
                .read_with(cx, |composer, cx| composer.focus_handle(cx))
                .is_focused(window)
        })
    })
}

fn composer_undo_depth(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Option<usize> {
    with_main_view(visual, window, |view, _window, cx| {
        view.composer_view()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.undo_depth(cx)))
    })
}

fn bounds_top(bounds: gpui::Bounds<gpui::Pixels>) -> f32 {
    bounds.origin.y.as_f32()
}

fn bounds_bottom(bounds: gpui::Bounds<gpui::Pixels>) -> f32 {
    bounds.origin.y.as_f32() + bounds.size.height.as_f32()
}

fn approx(left: f32, right: f32) -> bool {
    (left - right).abs() <= PIXEL_TOLERANCE
}

fn empty_draft_placement() -> Placement {
    Placement {
        x: 10,
        y: 10,
        width: 900,
        height: 545,
        maximized: false,
    }
}

fn open_a17_window(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let saved = draft(DRAFT_ID, ENVIRONMENT_ID, PROJECT_ID, "");
    let (dir, window, mut visual) =
        open_window(cx, name, Some(empty_draft_placement()), false, move |dir| {
            save_drafts(&FileStateStore::new(dir.path()), &[saved]);
        });
    send_event(
        &mut visual,
        window,
        connected_snapshot(ENVIRONMENT_ID),
        Duration::ZERO,
    );
    apply_catalog(
        &mut visual,
        window,
        live_catalog(vec![project(PROJECT_ID, PROJECT_TITLE)]),
    );
    open_draft(&mut visual, window, DRAFT_ID);
    (dir, window, visual)
}

#[gpui::test]
fn a1_b2_b3_b4_b5_draft_route_shows_saved_fields_and_restores(cx: &mut TestAppContext) {
    let saved = draft(DRAFT_ID, ENVIRONMENT_ID, PROJECT_ID, TEXT);
    let (dir, window, mut visual) = open_window(cx, "a1", None, false, {
        let seeded = saved.clone();
        move |dir| {
            save_drafts(&FileStateStore::new(dir.path()), &[seeded]);
        }
    });
    send_event(
        &mut visual,
        window,
        connected_snapshot(ENVIRONMENT_ID),
        Duration::ZERO,
    );
    apply_catalog(
        &mut visual,
        window,
        live_catalog(vec![project(PROJECT_ID, PROJECT_TITLE)]),
    );
    open_draft(&mut visual, window, DRAFT_ID);
    assert_eq!(
        route_of(&mut visual, window),
        Route::Draft {
            draft_id: DRAFT_ID.to_string()
        }
    );
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(TEXT));
    let top = with_main_view(&mut visual, window, |view, _window, cx| {
        view.top_bar_content(cx)
    });
    assert_eq!(top.project_title.as_deref(), Some(PROJECT_TITLE));
    assert_eq!(
        top.thread_title.as_deref(),
        Some(texts::DRAFT_NEW_THREAD_TEXT)
    );
    assert!(visual.debug_bounds(DRAFT_VIEW_ID).is_some());
    assert!(visual.debug_bounds(DRAFT_HEADING_ID).is_some());
    let restored = FileStateStore::new(dir.path())
        .load_state()
        .drafts
        .get(DRAFT_ID)
        .cloned()
        .expect("restored draft");
    assert_eq!(restored, saved);
}

#[gpui::test]
fn e6_a1_unknown_draft_returns_home_and_replaces_history(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "e6", None, false, |_| {});
    open_draft(&mut visual, window, "missing-draft");
    assert_eq!(route_of(&mut visual, window), Route::Home);
    let entries = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.route_history()
            .entries()
            .into_iter()
            .cloned()
            .collect::<Vec<_>>()
    });
    assert!(
        !entries
            .iter()
            .any(|route| matches!(route, Route::Draft { .. }))
    );
    assert_eq!(entries.last(), Some(&Route::Home));
    assert!(visual.debug_bounds(DRAFT_VIEW_ID).is_none());
}

#[gpui::test]
fn b67_gone_project_keeps_draft_title_text_and_plain_heading(cx: &mut TestAppContext) {
    let saved = draft(DRAFT_ID, ENVIRONMENT_ID, "gone-project", "keep me");
    let (dir, window, mut visual) = open_window(cx, "b67", None, false, move |dir| {
        save_drafts(&FileStateStore::new(dir.path()), &[saved]);
    });
    send_event(
        &mut visual,
        window,
        connected_snapshot(ENVIRONMENT_ID),
        Duration::ZERO,
    );
    apply_catalog(
        &mut visual,
        window,
        live_catalog(vec![project(PROJECT_ID, PROJECT_TITLE)]),
    );
    open_draft(&mut visual, window, DRAFT_ID);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("keep me")
    );
    let top = with_main_view(&mut visual, window, |view, _window, cx| {
        view.top_bar_content(cx)
    });
    assert_eq!(top.project_title, None);
    assert_eq!(
        top.thread_title.as_deref(),
        Some(texts::DRAFT_NEW_THREAD_TEXT)
    );
    assert!(visual.debug_bounds(DRAFT_HEADING_ID).is_some());
    assert!(
        FileStateStore::new(dir.path())
            .load_state()
            .drafts
            .contains_key(DRAFT_ID)
    );
}

#[gpui::test]
fn b70_a17_composer_place_at_545_and_heading_sits_above(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_a17_window(cx, "a17-high");
    let draft_bounds = visual.debug_bounds(DRAFT_VIEW_ID).expect("draft view");
    let composer_bounds = visual.debug_bounds(DRAFT_COMPOSER_ID).expect("composer");
    let heading_bounds = visual.debug_bounds(DRAFT_HEADING_ID).expect("heading");
    let area_height = 545.0 - TOP_BAR_HEIGHT;
    assert!(approx(
        bounds_top(composer_bounds) - bounds_top(draft_bounds),
        area_height * 0.5 - 80.0
    ));
    let min_height = TEXT_FIELD_MIN_LINES as f32 * TEXT_FIELD_LINE_HEIGHT
        + 2.0 * TEXT_FIELD_PADDING_Y
        + 2.0 * TEXT_FIELD_BORDER_WIDTH;
    assert!(approx(composer_bounds.size.height.as_f32(), min_height));
    assert!(approx(
        bounds_top(composer_bounds) - bounds_bottom(heading_bounds),
        CONTENT_GAP
    ));
}

#[gpui::test]
fn b71_b72_a17_low_window_grows_down_moves_up_and_caps_at_208(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_a17_window(cx, "a17-low");
    visual.simulate_resize(size(px(900.0), px(544.0)));
    support::draw(&mut visual);
    let draft_bounds = visual.debug_bounds(DRAFT_VIEW_ID).expect("draft view low");
    let composer_bounds = visual
        .debug_bounds(DRAFT_COMPOSER_ID)
        .expect("composer low");
    let low_area = 544.0 - TOP_BAR_HEIGHT;
    assert!(approx(
        bounds_top(composer_bounds) - bounds_top(draft_bounds),
        low_area - 192.0
    ));

    for _ in 0..12 {
        support::press(&mut visual, "shift-enter");
    }
    support::draw(&mut visual);
    let draft_bounds = visual.debug_bounds(DRAFT_VIEW_ID).expect("draft view long");
    let composer_bounds = visual
        .debug_bounds(DRAFT_COMPOSER_ID)
        .expect("composer long");
    assert!(approx(
        composer_bounds.size.height.as_f32(),
        TEXT_FIELD_MAX_HEIGHT
    ));
    let mode_bounds = visual
        .debug_bounds(chooser_texts::MODE_CONTROL_ID)
        .expect("draft mode control");
    let rows_below_field = 2.0 * (CONTENT_GAP + COMPOSER_ROW_HEIGHT);
    assert!(
        approx(
            bounds_bottom(composer_bounds) + rows_below_field,
            bounds_bottom(draft_bounds)
        ),
        "composer bottom {} + rows {} != draft bottom {}",
        bounds_bottom(composer_bounds),
        rows_below_field,
        bounds_bottom(draft_bounds)
    );
    assert!(
        approx(bounds_bottom(mode_bounds), bounds_bottom(draft_bounds)),
        "mode bottom {} != draft bottom {}",
        bounds_bottom(mode_bounds),
        bounds_bottom(draft_bounds)
    );
    assert!(
        approx(
            bounds_top(composer_bounds) - bounds_top(draft_bounds),
            low_area - TEXT_FIELD_MAX_HEIGHT - rows_below_field
        ),
        "composer top offset {} != expected {}",
        bounds_top(composer_bounds) - bounds_top(draft_bounds),
        low_area - TEXT_FIELD_MAX_HEIGHT - rows_below_field
    );
    let value = composer_text(&mut visual, window).expect("composer text");
    assert_eq!(value.matches('\n').count(), 12);
    let visible_rows = with_main_view(&mut visual, window, |view, _window, cx| {
        let composer = view.composer_view().expect("composer");
        let field = composer.read_with(cx, |composer, _| composer.field().clone());
        field.read_with(cx, |field, _| field.visible_rows().len())
    });
    assert!(visible_rows < 13);
}

#[gpui::test]
fn b76_a18_draft_focus_typing_and_separate_field_state(cx: &mut TestAppContext) {
    let first = draft(DRAFT_ID, ENVIRONMENT_ID, PROJECT_ID, "alpha");
    let second = draft(SECOND_DRAFT_ID, ENVIRONMENT_ID, PROJECT_ID, "beta");
    let (_dir, window, mut visual) = open_window(cx, "a18", None, false, move |dir| {
        save_drafts(&FileStateStore::new(dir.path()), &[first, second]);
    });
    send_event(
        &mut visual,
        window,
        connected_snapshot(ENVIRONMENT_ID),
        Duration::ZERO,
    );
    apply_catalog(
        &mut visual,
        window,
        live_catalog(vec![project(PROJECT_ID, PROJECT_TITLE)]),
    );
    open_draft(&mut visual, window, DRAFT_ID);
    assert!(composer_focused(&mut visual, window));
    visual.simulate_keystrokes("x");
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("alphax")
    );

    open_draft(&mut visual, window, SECOND_DRAFT_ID);
    assert!(composer_focused(&mut visual, window));
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("beta"));
    assert_eq!(composer_undo_depth(&mut visual, window), Some(0));
    visual.simulate_keystrokes("y");
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("betay"));

    open_draft(&mut visual, window, DRAFT_ID);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("alphax")
    );
    assert_eq!(composer_undo_depth(&mut visual, window), Some(0));
}

#[gpui::test]
fn b76_dialog_keeps_focus_until_close_then_composer_takes_it(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "b76-dialog", None, false, |_| {});
    send_event(
        &mut visual,
        window,
        connected_snapshot(ENVIRONMENT_ID),
        Duration::ZERO,
    );
    let parts = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.open_parts().clone()
    });
    let dialog = visual.new(|cx| DialogView::new(cx, parts));
    dialog.update_in(&mut visual, |dialog, window, cx| {
        dialog.open(
            Dialog::new("Delete thread", "This clears history.", "Delete"),
            window,
            cx,
        );
    });
    support::draw(&mut visual);
    let dialog_focus = visual.update(|window, cx| window.focused(cx).expect("dialog focus"));
    apply_catalog(
        &mut visual,
        window,
        live_catalog(vec![project(PROJECT_ID, PROJECT_TITLE)]),
    );
    assert!(dialog.read_with(&visual, |dialog, _| dialog.is_open()));
    assert!(matches!(route_of(&mut visual, window), Route::Draft { .. }));
    assert!(!composer_focused(&mut visual, window));
    assert!(visual.update(|window, _| dialog_focus.is_focused(window)));
    dialog.update_in(&mut visual, |dialog, window, cx| dialog.close(window, cx));
    support::draw(&mut visual);
    assert!(!dialog.read_with(&visual, |dialog, _| dialog.is_open()));
    assert!(composer_focused(&mut visual, window));
}

#[gpui::test]
fn b76_composer_focus_handle_is_a_tab_stop(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "b76-tab-stop", None, false, |_| {});
    open_draft(&mut visual, window, DRAFT_ID);
    let is_tab_stop = with_main_view(&mut visual, window, |view, _window, cx| {
        view.composer_view().is_some_and(|composer| {
            composer.read_with(cx, |composer, cx| composer.focus_handle(cx).tab_stop)
        })
    });
    assert!(is_tab_stop);
}

#[gpui::test]
fn b27_close_flushes_pending_draft_text_at_once(cx: &mut TestAppContext) {
    let saved = draft(DRAFT_ID, ENVIRONMENT_ID, PROJECT_ID, "old");
    let (dir, window, mut visual) = open_window(cx, "b27-close", None, false, move |dir| {
        save_drafts(&FileStateStore::new(dir.path()), &[saved]);
    });
    open_draft(&mut visual, window, DRAFT_ID);
    visual.simulate_keystrokes("x");
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("oldx"));
    assert!(visual.simulate_close());
    let restored = FileStateStore::new(dir.path()).load_state();
    assert_eq!(
        restored
            .drafts
            .get(DRAFT_ID)
            .map(|draft| draft.text.as_str()),
        Some("oldx")
    );
}

#[gpui::test]
fn b27_quit_flushes_pending_draft_text_at_once(cx: &mut TestAppContext) {
    let saved = draft(DRAFT_ID, ENVIRONMENT_ID, PROJECT_ID, "old");
    let (dir, window, mut visual) = open_window(cx, "b27-quit", None, true, move |dir| {
        save_drafts(&FileStateStore::new(dir.path()), &[saved]);
    });
    open_draft(&mut visual, window, DRAFT_ID);
    visual.simulate_keystrokes("y");
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("oldy"));
    cx.update(|app| app.shutdown());
    let restored = FileStateStore::new(dir.path()).load_state();
    assert_eq!(
        restored
            .drafts
            .get(DRAFT_ID)
            .map(|draft| draft.text.as_str()),
        Some("oldy")
    );
}

fn saved_text_entry(text: &str) -> ThreadTextEntry {
    ThreadTextEntry {
        text: text.to_string(),
        message_id: None,
        notice_offered: false,
        sent_this_run: false,
    }
}

fn b161_thread_texts() -> SavedThreadTexts {
    SavedThreadTexts {
        environments: BTreeMap::from([
            (
                "env-a".to_string(),
                BTreeMap::from([("thread-a".to_string(), vec![saved_text_entry("old unsent")])]),
            ),
            (
                "env-b".to_string(),
                BTreeMap::from([(
                    "thread-b".to_string(),
                    vec![saved_text_entry("other unsent")],
                )]),
            ),
        ]),
    }
}

#[gpui::test]
fn b161_a50_identity_change_deletes_old_drafts_and_unsent_texts(cx: &mut TestAppContext) {
    let first = draft("draft-a", "env-a", PROJECT_ID, "old draft");
    let second = draft("draft-b", "env-b", PROJECT_ID, "other draft");
    let texts = b161_thread_texts();
    let (dir, window, mut visual) = open_window(cx, "b161", None, false, move |dir| {
        let store = FileStateStore::new(dir.path());
        save_drafts(&store, &[first, second]);
        store.save_thread_texts(&texts).expect("save thread texts");
    });
    send_event(
        &mut visual,
        window,
        connected_snapshot("env-a"),
        Duration::ZERO,
    );
    open_draft(&mut visual, window, "draft-a");
    send_event(
        &mut visual,
        window,
        connected_snapshot("env-b"),
        Duration::from_secs(1),
    );
    assert_eq!(route_of(&mut visual, window), Route::Home);
    let store = FileStateStore::new(dir.path());
    assert!(wait_for(|| {
        with_main_view(&mut visual, window, |view, _window, cx| {
            view.poll_state_writes_due(cx);
        });
        let state = store.load_state();
        !state.drafts.contains_key("draft-a")
            && state.drafts.contains_key("draft-b")
            && !state.thread_texts.environments.contains_key("env-a")
            && state.thread_texts.environments.contains_key("env-b")
    }));
}

#[test]
fn b27_draft_text_write_waits_300_ms_after_the_last_change() {
    let dir = TempDir::new("b27-delay");
    let store = FileStateStore::new(dir.path());
    let initial = draft(DRAFT_ID, ENVIRONMENT_ID, PROJECT_ID, "start");
    let mut state = LocalState::default();
    state.drafts.insert(DRAFT_ID.to_string(), initial);
    let mut runner = StateWriteRunner::new(state, store.clone());
    runner.set_draft_text(DRAFT_ID, "first".to_string(), 1_000);
    runner.poll(1_299);
    assert!(!dir.path().join(DRAFTS_FILE).exists());
    runner.set_draft_text(DRAFT_ID, "second".to_string(), 1_200);
    runner.poll(1_499);
    assert!(!dir.path().join(DRAFTS_FILE).exists());
    assert!(support::state_wait::wait_for_saved_state(
        &mut runner,
        1_500,
        || {
            store
                .load_state()
                .drafts
                .get(DRAFT_ID)
                .map(|draft| draft.text.as_str())
                == Some("second")
        }
    ));
    runner.shutdown(2_000);
}

#[test]
fn f2_draft_debug_shows_text_length_and_hides_text() {
    let saved = draft(DRAFT_ID, ENVIRONMENT_ID, PROJECT_ID, TEXT);
    let debug = format!("{saved:?}");
    assert!(!debug.contains(TEXT));
    assert!(!debug.contains("hello"));
    assert!(debug.contains("text_len"));
    assert!(debug.contains(&TEXT.chars().count().to_string()));
}

#[test]
fn b27_draft_text_change_does_not_copy_the_120000_char_text() {
    let mut state = LocalState::default();
    state.drafts.insert(
        DRAFT_ID.to_string(),
        draft(DRAFT_ID, ENVIRONMENT_ID, PROJECT_ID, ""),
    );
    let big = "a".repeat(120_000);
    let big_pointer = big.as_ptr();
    let state = set_draft_text(state, DRAFT_ID, big);
    let stored = &state.drafts.get(DRAFT_ID).expect("draft").text;
    assert_eq!(stored.len(), 120_000);
    assert_eq!(stored.as_ptr(), big_pointer);
    let mut runner = StateWriteRunner::memory_only(state);
    let next = "b".repeat(120_000);
    let next_pointer = next.as_ptr();
    runner.set_draft_text(DRAFT_ID, next, 1_000);
    let stored = &runner.state().drafts.get(DRAFT_ID).expect("draft").text;
    assert_eq!(stored.len(), 120_000);
    assert_eq!(stored.as_ptr(), next_pointer);
}
