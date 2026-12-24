mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, FocusHandle, Pixels, TestAppContext, VisualTestContext,
    Window, point, px,
};
use jiff::Timestamp;
use raktar_app::catalog_data::{
    CatalogData, PendingRequestRow, PresentedRunRow, ProjectRow, ThreadRow,
};
use raktar_app::draft_rows_texts::DRAFT_ROW_MARK;
use raktar_app::draft_rows_view::{DRAFT_ROWS_SEPARATOR_ID, draft_row_id};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_state::Draft;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::shortcuts::{Platform, effective_new_thread_chords, shortcut_label};
use raktar_app::sidebar_view::SIDEBAR_LIST_ID;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::texts;
use raktar_app::texts::SIDEBAR_LIST_PLACEHOLDER;
use raktar_app::theme::{SIDEBAR_PART_HEIGHT, SIDEBAR_ROW_HEIGHT, SIDEBAR_WIDTH, TOP_BAR_HEIGHT};
use raktar_app::thread_list_view::SIDEBAR_NEW_THREAD_ID;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::ConnectionState;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-thread-list-{name}-{}-{id}",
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

fn with_main_view<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut gpui::Context<MainWindow>) -> R,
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

fn open_at(cx: &mut TestAppContext, name: &str) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    open_at_with(cx, name, |_| {})
}

fn open_at_with_drafts(
    cx: &mut TestAppContext,
    name: &str,
    drafts: Vec<Draft>,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    open_at_with(cx, name, move |store| {
        let map: BTreeMap<String, Draft> = drafts
            .into_iter()
            .map(|item| (item.draft_id.clone(), item))
            .collect();
        store.save_drafts(&map).expect("save drafts");
    })
}

fn open_at_with(
    cx: &mut TestAppContext,
    name: &str,
    prepare: impl FnOnce(&FileStateStore),
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path.clone());
    prepare(&store);
    let placement = Placement {
        x: 0,
        y: 0,
        width: 1100,
        height: 700,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        install_quit_observer(app);
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    set_connected(&mut visual, window);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    draw(&mut visual);
    (dir, window, visual)
}

fn draft(id: &str, created_at_ms: i64, text: &str) -> Draft {
    Draft {
        draft_id: id.to_string(),
        environment_id: "env-1".to_string(),
        project_id: "p1".to_string(),
        created_at_ms,
        text: text.to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn click_sidebar_row(visual: &mut VisualTestContext, index: usize) {
    let y = TOP_BAR_HEIGHT + SIDEBAR_PART_HEIGHT + SIDEBAR_ROW_HEIGHT * (index as f32 + 0.5);
    visual.simulate_click(
        point(px(SIDEBAR_WIDTH / 2.0), px(y)),
        gpui::Modifiers::none(),
    );
    visual.run_until_parked();
    draw(visual);
}

fn scroll_sidebar(visual: &mut VisualTestContext, delta_y: f32) {
    let position = point(
        px(SIDEBAR_WIDTH / 2.0),
        px(TOP_BAR_HEIGHT + SIDEBAR_PART_HEIGHT + 40.0),
    );
    visual.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(delta_y))),
        ..Default::default()
    });
    draw(visual);
}

fn focus_composer(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    support::activate(visual);
    with_main_view(visual, window, |view, window, cx| {
        if let Some(composer) = view.composer_view() {
            let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
            window.focus(&handle, cx);
        }
    });
    draw(visual);
}

fn composer_text(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Option<String> {
    with_main_view(visual, window, |view, _window, cx| {
        view.composer_view()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.text(cx)))
    })
}

fn draw(visual: &mut VisualTestContext) {
    support::draw(visual);
}

fn set_connection(visual: &mut VisualTestContext, window: AnyWindowHandle, state: ConnectionState) {
    with_main_view(visual, window, |view, _window, cx| {
        let snapshot = ShellSnapshot {
            view: LocalConnectionView {
                state,
                identity: Some("env-1".to_string()),
                ..LocalConnectionView::initial()
            },
            server_ready: true,
            readiness_seen: true,
        };
        view.apply_shell_event(ShellEvent::Snapshot(snapshot), Duration::ZERO, cx);
    });
    draw(visual);
}

fn set_connected(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    set_connection(visual, window, ConnectionState::Connected);
}

fn apply_catalog(visual: &mut VisualTestContext, window: AnyWindowHandle, data: CatalogData) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(data, cx);
    });
    draw(visual);
}

fn ts(offset_ms: i64) -> Timestamp {
    let now = Timestamp::now().as_millisecond();
    Timestamp::from_millisecond(now + offset_ms).expect("timestamp")
}

fn project(id: &str) -> ProjectRow {
    ProjectRow {
        project_id: id.to_string(),
        title: "Harbor Notes".to_string(),
        workspace_root: String::new(),
        updated_at: Some(ts(-10_000)),
    }
}

fn row(id: &str, title: &str, created_offset_ms: i64) -> ThreadRow {
    ThreadRow {
        thread_id: id.to_string(),
        project_id: "p1".to_string(),
        title: title.to_string(),
        created_at: Some(ts(created_offset_ms)),
        updated_at: Some(ts(-120_000)),
        ..Default::default()
    }
}

fn run(status: &str, started: Option<i64>, completed: Option<i64>) -> PresentedRunRow {
    PresentedRunRow {
        run_id: format!("run-{status}"),
        status: status.to_string(),
        requested_at: Some(ts(-300_000)),
        started_at: started.map(ts),
        completed_at: completed.map(ts),
    }
}

fn catalog(threads: Vec<ThreadRow>) -> CatalogData {
    CatalogData {
        phase: raktar_client::CatalogPhase::Live,
        projects: vec![project("p1")].into(),
        threads: threads.into(),
    }
}

fn route(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Route {
    with_main_view(visual, window, |view, _window, _cx| view.route().clone())
}

fn first_visible_thread(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Option<String> {
    with_main_view(visual, window, |view, _window, _cx| {
        view.thread_list_first_visible_thread()
    })
}

fn click_id(visual: &mut VisualTestContext, id: &'static str) {
    let bounds: Bounds<Pixels> = visual.debug_bounds(id).expect("control bounds");
    visual.simulate_click(bounds.center(), gpui::Modifiers::none());
    visual.run_until_parked();
    draw(visual);
}

fn focus_at(visual: &mut VisualTestContext, window: AnyWindowHandle, handle: &FocusHandle) {
    with_main_view(visual, window, |_view, window, cx| {
        window.focus(handle, cx);
    });
    draw(visual);
}

fn state_rows() -> Vec<ThreadRow> {
    let mut retired = row("retired", "Retired thread", -10_000);
    retired.retired = true;
    let mut working = row("working", "Working thread", 1_000);
    working.presented_run = Some(run("running", Some(-5_000), None));
    let mut failed = row("failed", "Failed thread", 2_000);
    failed.presented_run = Some(run("failed", Some(-30_000), Some(-10_000)));
    failed.last_visited_at = raktar_app::catalog_data::ServerVisitTime::Value(Some(ts(-60_000)));
    let mut done = row("done", "Done thread", 3_000);
    done.presented_run = Some(run("completed", Some(-30_000), Some(-10_000)));
    done.last_visited_at = raktar_app::catalog_data::ServerVisitTime::Value(Some(ts(-60_000)));
    let mut pending = row("pending", "Pending thread", 4_000);
    pending.presented_run = Some(run("running", Some(-5_000), None));
    pending.pending_request = Some(PendingRequestRow {
        request_id: "q1".to_string(),
        kind: "command".to_string(),
        created_at: Some(ts(-4_000)),
    });
    let idle = row("idle", "Idle thread", 5_000);
    vec![retired, working, failed, done, pending, idle]
}

#[gpui::test]
fn b1_b4_to_b12_a1_to_a8_rows_show_states_and_live_updates(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "states");
    apply_catalog(&mut visual, window, catalog(state_rows()));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Working thread"));
    assert!(tree.contains("Failed thread"));
    assert!(tree.contains("Done thread"));
    assert!(tree.contains("Pending thread"));
    assert!(!tree.contains("Retired thread"));
    assert!(tree.contains("Working"));
    assert!(tree.contains("Failed"));
    assert!(tree.contains("Done"));
    assert!(tree.contains(texts::THREAD_ROW_PENDING_REQUEST));
    assert!(tree.contains("2m"));
    assert!(visual.debug_bounds(SIDEBAR_LIST_ID).is_some());
    assert!(visual.debug_bounds("thread-list-rows").is_some());
}

#[gpui::test]
fn a3_a10_live_update_and_connection_state_change_the_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "live-update");
    let mut working = row("working", "Working thread", 1_000);
    working.presented_run = Some(run("running", Some(-5_000), None));
    apply_catalog(&mut visual, window, catalog(vec![working.clone()]));
    assert!(support::a11y_tree(&mut visual).contains("Working thread"));
    let reordered = catalog(vec![
        row("idle", "Idle thread renamed", 5_000),
        working.clone(),
    ]);
    apply_catalog(&mut visual, window, reordered);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Idle thread renamed"));
    let snapshot = ShellSnapshot {
        view: LocalConnectionView {
            state: ConnectionState::Reconnecting,
            identity: Some("env-1".to_string()),
            ..LocalConnectionView::initial()
        },
        server_ready: true,
        readiness_seen: true,
    };
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(ShellEvent::Snapshot(snapshot), Duration::ZERO, cx);
    });
    draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Reconnecting"));
    assert!(tree.contains("Idle thread renamed"));
}

#[gpui::test]
fn a1_e15_empty_project_shows_the_empty_note(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "empty");
    apply_catalog(&mut visual, window, catalog(Vec::new()));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(SIDEBAR_LIST_PLACEHOLDER));
    assert!(tree.contains("Threads"));
}

#[gpui::test]
fn a9_click_enter_and_space_open_the_thread_route(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "open");
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![row("t1", "Alpha", 1_000)]),
    );
    click_sidebar_row(&mut visual, 0);
    assert_eq!(
        route(&mut visual, window),
        Route::Thread {
            environment_id: "env-1".to_string(),
            thread_id: "t1".to_string(),
        }
    );
    for key in ["enter", "space"] {
        with_main_view(&mut visual, window, |view, window, cx| {
            view.open_route(Route::Unknown, window, cx);
        });
        draw(&mut visual);
        let handle = with_main_view(&mut visual, window, |view, _window, _cx| {
            view.thread_row_focus_handle("t1").expect("row focus")
        });
        focus_at(&mut visual, window, &handle);
        support::press(&mut visual, key);
        draw(&mut visual);
        assert_eq!(
            route(&mut visual, window),
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            "{key}"
        );
    }
}

#[gpui::test]
fn b16_b17_b18_e13_a11_a12_new_thread_action_and_reuse(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "new-thread");
    let empty_tree = support::a11y_tree(&mut visual);
    assert!(empty_tree.contains(texts::SIDEBAR_NEW_THREAD_LABEL));
    assert!(empty_tree.contains("Disabled"));
    click_id(&mut visual, SIDEBAR_NEW_THREAD_ID);
    assert_eq!(route(&mut visual, window), Route::Home);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(Route::Unknown, window, cx);
    });
    draw(&mut visual);
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![row("t1", "Alpha", 1_000)]),
    );
    let chords = effective_new_thread_chords(None);
    let labels: Vec<String> = chords
        .iter()
        .map(|chord| shortcut_label(chord, Platform::current()))
        .collect();
    let tooltip = texts::sidebar_tooltip_text(texts::SIDEBAR_NEW_THREAD_LABEL, &labels.join(", "));
    assert!(support::a11y_tree(&mut visual).contains(&tooltip));
    click_id(&mut visual, SIDEBAR_NEW_THREAD_ID);
    let first = route(&mut visual, window);
    let Route::Draft { draft_id } = first else {
        panic!("expected a draft route");
    };
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(Route::Unknown, window, cx);
    });
    draw(&mut visual);
    click_id(&mut visual, SIDEBAR_NEW_THREAD_ID);
    assert_eq!(route(&mut visual, window), Route::Draft { draft_id });
}

#[gpui::test]
fn b53_a19_opening_a_failed_thread_records_a_visit_and_clears_unread(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "visits");
    let mut failed = row("t1", "Alpha", 1_000);
    failed.presented_run = Some(run("failed", Some(-30_000), Some(-10_000)));
    failed.updated_at = Some(ts(-10_000));
    apply_catalog(&mut visual, window, catalog(vec![failed]));
    assert!(support::a11y_tree(&mut visual).contains("Failed"));
    support::activate(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
    });
    draw(&mut visual);
    assert!(!support::a11y_tree(&mut visual).contains("Failed"));
}

#[gpui::test]
fn v1_open_thread_clears_unread_when_a_run_ends_with_the_same_updated_at(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "v1-run-end");
    let updated_at = ts(-60_000);
    let mut running = row("t1", "Alpha", 1_000);
    running.updated_at = Some(updated_at);
    running.presented_run = Some(PresentedRunRow {
        run_id: "r1".to_string(),
        status: "running".to_string(),
        requested_at: Some(ts(-30_000)),
        started_at: Some(ts(-20_000)),
        completed_at: None,
    });
    apply_catalog(&mut visual, window, catalog(vec![running.clone()]));
    support::activate(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
    });
    draw(&mut visual);
    let mut completed = running;
    completed.updated_at = Some(updated_at);
    completed.presented_run = Some(PresentedRunRow {
        run_id: "r1".to_string(),
        status: "completed".to_string(),
        requested_at: Some(ts(-30_000)),
        started_at: Some(ts(-20_000)),
        completed_at: Some(ts(-5_000)),
    });
    apply_catalog(&mut visual, window, catalog(vec![completed]));
    assert!(!support::a11y_tree(&mut visual).contains("Done"));
}

#[gpui::test]
fn v5_new_row_above_keeps_the_scrolled_first_visible_thread(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "scroll-anchor");
    let rows: Vec<ThreadRow> = (0..100)
        .map(|index| {
            row(
                &format!("t{index:03}"),
                &format!("Thread {index}"),
                index as i64 * 1_000,
            )
        })
        .collect();
    apply_catalog(&mut visual, window, catalog(rows.clone()));
    draw(&mut visual);
    assert_eq!(
        first_visible_thread(&mut visual, window).as_deref(),
        Some("t099")
    );
    scroll_sidebar(&mut visual, -64.0);
    let scrolled = first_visible_thread(&mut visual, window).expect("scrolled row");
    assert_ne!(scrolled, "t099");
    let mut with_new = rows;
    with_new.push(row("t-new", "New top", 200_000));
    apply_catalog(&mut visual, window, catalog(with_new));
    draw(&mut visual);
    assert_eq!(
        first_visible_thread(&mut visual, window).as_deref(),
        Some(scrolled.as_str())
    );
}

#[gpui::test]
fn o2_o3_open_row_sets_aria_selected_and_keeps_open_for_a_screen_reader(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "open-row-a11y");
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![row("t1", "Alpha", 1_000)]),
    );
    support::activate(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
    });
    draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("\"selected\": true"));
    assert!(tree.contains("Open"));
}

#[gpui::test]
fn v1_connection_away_keeps_row_unread_until_server_reports_visit(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "visit-away");
    let finish = ts(-10_000);
    let mut failed = row("newest", "Alpha", 1_000);
    failed.presented_run = Some(PresentedRunRow {
        run_id: "r1".to_string(),
        status: "failed".to_string(),
        requested_at: Some(ts(-30_000)),
        started_at: Some(ts(-30_000)),
        completed_at: Some(finish),
    });
    failed.last_visited_at = raktar_app::catalog_data::ServerVisitTime::Value(Some(ts(-20_000)));
    set_connection(&mut visual, window, ConnectionState::Reconnecting);
    apply_catalog(&mut visual, window, catalog(vec![failed.clone()]));
    assert!(support::a11y_tree(&mut visual).contains("Failed"));
    support::activate(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "newest".to_string(),
            },
            window,
            cx,
        );
    });
    draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains("Failed"));
    set_connected(&mut visual, window);
    assert!(support::a11y_tree(&mut visual).contains("Failed"));
    let mut reported = failed;
    reported.last_visited_at = raktar_app::catalog_data::ServerVisitTime::Value(Some(finish));
    apply_catalog(&mut visual, window, catalog(vec![reported]));
    assert!(!support::a11y_tree(&mut visual).contains("Failed"));
}

#[gpui::test]
fn b66_b67_b69_a35_draft_rows_show_above_threads_and_open(cx: &mut TestAppContext) {
    let drafts = vec![
        draft("draft-old", 1_000, "Older draft line\nsecond"),
        draft("draft-new", 2_000, "Newest draft line"),
    ];
    let (_dir, window, mut visual) = open_at_with_drafts(cx, "draft-rows", drafts);
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![row("t1", "Alpha", 1_000)]),
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(DRAFT_ROW_MARK));
    let newest = tree
        .find("Draft, Newest draft line, Harbor Notes")
        .expect("newest draft row");
    let older = tree
        .find("Draft, Older draft line, Harbor Notes")
        .expect("older draft row");
    let thread = tree.find("Alpha").expect("thread row");
    assert!(newest < older && older < thread);
    assert!(visual.debug_bounds(DRAFT_ROWS_SEPARATOR_ID).is_some());
    click_sidebar_row(&mut visual, 0);
    assert_eq!(
        route(&mut visual, window),
        Route::Draft {
            draft_id: "draft-new".to_string()
        }
    );
    click_sidebar_row(&mut visual, 1);
    assert_eq!(
        route(&mut visual, window),
        Route::Draft {
            draft_id: "draft-old".to_string()
        }
    );
}

#[gpui::test]
fn b68_b69_a35_open_draft_row_keeps_old_text_and_does_not_rebuild_on_key(cx: &mut TestAppContext) {
    let drafts = vec![draft("draft-old", 1_000, "Old draft text")];
    let (_dir, window, mut visual) = open_at_with_drafts(cx, "draft-open-old", drafts);
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![row("t1", "Alpha", 1_000)]),
    );
    click_sidebar_row(&mut visual, 0);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Draft, Old draft text, Harbor Notes"));
    assert!(tree.contains("\"selected\": true"));
    let revision_before = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.draft_rows_revision()
    });
    focus_composer(&mut visual, window);
    visual.simulate_input("plus");
    draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains("Draft, Old draft text, Harbor Notes"));
    let revision_after = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.draft_rows_revision()
    });
    assert_eq!(revision_before, revision_after);
    let typed = composer_text(&mut visual, window).expect("composer text");
    let first_line = typed.trim().to_string();
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
    });
    draw(&mut visual);
    assert!(
        support::a11y_tree(&mut visual).contains(&format!("Draft, {first_line}, Harbor Notes"))
    );
}

#[gpui::test]
fn b69_a35_click_enter_and_space_open_a_draft_row(cx: &mut TestAppContext) {
    let drafts = vec![draft("draft-a", 1_000, "Draft body")];
    let (_dir, window, mut visual) = open_at_with_drafts(cx, "draft-open-keys", drafts);
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![row("t1", "Alpha", 1_000)]),
    );
    click_sidebar_row(&mut visual, 0);
    let expected = Route::Draft {
        draft_id: "draft-a".to_string(),
    };
    assert_eq!(route(&mut visual, window), expected);
    for key in ["enter", "space"] {
        with_main_view(&mut visual, window, |view, window, cx| {
            view.open_route(
                Route::Thread {
                    environment_id: "env-1".to_string(),
                    thread_id: "t1".to_string(),
                },
                window,
                cx,
            );
        });
        draw(&mut visual);
        let handle = with_main_view(&mut visual, window, |view, _window, _cx| {
            view.draft_row_focus_handle("draft-a").expect("draft focus")
        });
        focus_at(&mut visual, window, &handle);
        support::press(&mut visual, key);
        draw(&mut visual);
        assert_eq!(route(&mut visual, window), expected, "{key}");
    }
}

#[gpui::test]
fn b68_a35_empty_open_draft_has_no_row_until_the_person_leaves(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "draft-empty-open");
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![row("t1", "Alpha", 1_000)]),
    );
    assert!(with_main_view(&mut visual, window, |view, _window, _cx| {
        view.route().draft_id().is_some()
    }));
    focus_composer(&mut visual, window);
    visual.simulate_input("typednow");
    draw(&mut visual);
    assert!(!support::a11y_tree(&mut visual).contains("Draft, typednow, Harbor Notes"));
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
    });
    draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains("Draft, typednow, Harbor Notes"));
}

#[gpui::test]
fn b66_b67_separator_and_empty_note_follow_the_thread_rows(cx: &mut TestAppContext) {
    let drafts = vec![draft("draft-a", 1_000, "Draft body")];
    let (_dir, window, mut visual) = open_at_with_drafts(cx, "draft-sep", drafts);
    apply_catalog(&mut visual, window, catalog(Vec::new()));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Draft, Draft body, Harbor Notes"));
    assert!(tree.contains(SIDEBAR_LIST_PLACEHOLDER));
    assert!(visual.debug_bounds(DRAFT_ROWS_SEPARATOR_ID).is_none());
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![row("t1", "Alpha", 1_000)]),
    );
    assert!(visual.debug_bounds(DRAFT_ROWS_SEPARATOR_ID).is_some());
    assert_eq!(draft_row_id("draft-a"), "draft-row:draft-a");
}

#[gpui::test]
fn b66_a35_new_draft_row_above_keeps_the_scrolled_first_visible_thread(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "draft-scroll-anchor");
    let rows: Vec<ThreadRow> = (0..100)
        .map(|index| {
            row(
                &format!("t{index:03}"),
                &format!("Thread {index}"),
                index as i64 * 1_000,
            )
        })
        .collect();
    apply_catalog(&mut visual, window, catalog(rows));
    draw(&mut visual);
    scroll_sidebar(&mut visual, -64.0);
    let scrolled = first_visible_thread(&mut visual, window).expect("scrolled thread");
    assert_ne!(scrolled, "t099");
    focus_composer(&mut visual, window);
    visual.simulate_input("draftabove");
    draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t099".to_string(),
            },
            window,
            cx,
        );
    });
    draw(&mut visual);
    assert_eq!(
        first_visible_thread(&mut visual, window).as_deref(),
        Some(scrolled.as_str())
    );
    scroll_sidebar(&mut visual, 1_000.0);
    assert!(support::a11y_tree(&mut visual).contains("Draft, draftabove, Harbor Notes"));
}
