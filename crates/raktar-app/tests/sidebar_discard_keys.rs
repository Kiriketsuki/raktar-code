//! Window tests for Z14: shared control look, Tab order and held Enter/Space guard.

mod support;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, AppContext, TestAppContext, VisualTestContext, Window, px, size};
use jiff::Timestamp;
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadRow};
use raktar_app::control_look::focus_mark_visible;
use raktar_app::control_look_rule::ControlKind;
use raktar_app::draft_rows_view::draft_row_id;
use raktar_app::local_state::{Draft, SavedThreadTexts, ThreadTextEntry};
use raktar_app::local_time::PresentTime;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::shell_runner::ShellHandle;
use raktar_app::sidebar_discard_host::{
    SIDEBAR_DISCARD_UNDO_ID, draft_discard_id, thread_discard_id,
};
use raktar_app::sidebar_view::SIDEBAR_SETTINGS_ID;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::system_clock::AppClock;
use raktar_app::theme::Theme;
use raktar_app::thread_list_view::{SIDEBAR_NEW_THREAD_ID, thread_row_id};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::CatalogPhase;
use serde_json::Value;
use support::composer::{ENVIRONMENT_ID, PROJECT_ID, TempDir};

const BASE_UNIX_SEC: i64 = 1_767_225_600;
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;
const OVERLAY_WIDTH: f32 = 700.0;
const OVERLAY_HEIGHT: f32 = 700.0;
const DRAW_PASSES: usize = 3;
const THREAD_ONE: &str = "t1";
const THREAD_TWO: &str = "t2";

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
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
                .expect("main window");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn draft_item(id: &str, created_at_ms: i64, text: &str) -> Draft {
    Draft {
        draft_id: id.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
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

fn thread_texts_for(entries: &[(&str, &str)]) -> SavedThreadTexts {
    let mut threads = BTreeMap::new();
    for (thread_id, text) in entries {
        threads.insert(
            (*thread_id).to_string(),
            vec![ThreadTextEntry {
                text: (*text).to_string(),
                message_id: None,
                notice_offered: false,
                sent_this_run: false,
            }],
        );
    }
    SavedThreadTexts {
        environments: BTreeMap::from([(ENVIRONMENT_ID.to_string(), threads)]),
    }
}

fn two_threads_catalog() -> CatalogData {
    let project = ProjectRow {
        project_id: PROJECT_ID.to_string(),
        title: "Harbor".to_string(),
        workspace_root: String::new(),
        updated_at: Timestamp::from_second(BASE_UNIX_SEC).ok(),
    };
    let rows = vec![
        ThreadRow {
            thread_id: THREAD_ONE.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Alpha".to_string(),
            created_at: Timestamp::from_second(BASE_UNIX_SEC + 2).ok(),
            updated_at: Timestamp::from_second(BASE_UNIX_SEC + 2).ok(),
            ..Default::default()
        },
        ThreadRow {
            thread_id: THREAD_TWO.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Beta".to_string(),
            created_at: Timestamp::from_second(BASE_UNIX_SEC + 1).ok(),
            updated_at: Timestamp::from_second(BASE_UNIX_SEC + 1).ok(),
            ..Default::default()
        },
    ];
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![project].into(),
        threads: rows.into(),
    }
}

fn seed_store(dir: &TempDir, drafts: Vec<Draft>, texts: SavedThreadTexts) {
    let store = FileStateStore::new(dir.path());
    if !drafts.is_empty() {
        let map: BTreeMap<String, Draft> = drafts
            .into_iter()
            .map(|draft| (draft.draft_id.clone(), draft))
            .collect();
        store.save_drafts(&map).expect("save drafts");
    }
    if !texts.environments.is_empty() {
        store.save_thread_texts(&texts).expect("save thread texts");
    }
}

fn open_keys_window(
    cx: &mut TestAppContext,
    name: &str,
    drafts: Vec<Draft>,
    texts: SavedThreadTexts,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    seed_store(&dir, drafts, texts);
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(Theme::light());
        app.set_global(AppClock(PresentTime::from_unix_seconds(BASE_UNIX_SEC)));
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(FileStateStore::new(dir.path())),
            Instant::now(),
        ));
        install_quit_observer(app);
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = *cx.windows().last().expect("opened window");
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(
            support::connected_snapshot(ENVIRONMENT_ID),
            Duration::ZERO,
            cx,
        );
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
        view.apply_catalog_data(two_threads_catalog(), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENVIRONMENT_ID.to_string(),
                thread_id: THREAD_TWO.to_string(),
            },
            window,
            cx,
        );
    });
    draw_settled(&mut visual);
    (dir, window, visual)
}

fn focused_id(visual: &mut VisualTestContext) -> Option<String> {
    let tree = support::a11y_tree(visual);
    let root: Value = serde_json::from_str(&tree).ok()?;
    let key = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(key)?
        .get("element_id")?
        .as_str()
        .map(support::normalize_element_id)
        .map(str::to_string)
}

fn step_tab(visual: &mut VisualTestContext, key: &'static str) -> Option<String> {
    support::press(visual, key);
    draw_settled(visual);
    focused_id(visual)
}

fn route(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Route {
    with_main_view(visual, window, |view, _, _| view.route().clone())
}

fn undo_count(visual: &mut VisualTestContext, window: AnyWindowHandle) -> usize {
    with_main_view(visual, window, |view, _, _| view.discard_undo_count())
}

fn assert_held_key_discard_once(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    key: &'static str,
    expected_route: &Route,
    expected_undo_before: usize,
) {
    support::key_down(visual, key, true);
    draw_settled(visual);
    support::key_up(visual, key);
    draw_settled(visual);
    assert_eq!(undo_count(visual, window), expected_undo_before);
    assert_eq!(&route(visual, window), expected_route);

    support::key_down(visual, key, false);
    draw_settled(visual);
    support::key_down(visual, key, true);
    draw_settled(visual);
    support::key_down(visual, key, true);
    draw_settled(visual);
    support::key_up(visual, key);
    draw_settled(visual);
    assert_eq!(undo_count(visual, window), expected_undo_before + 1);
    assert_eq!(&route(visual, window), expected_route);
}

fn check_held_key_on_discard(cx: &mut TestAppContext, key: &'static str) {
    let expected_route = Route::Thread {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: THREAD_TWO.to_string(),
    };
    let drafts = vec![
        draft_item("d2", 2_000, "Second draft"),
        draft_item("d1", 1_000, "First draft"),
    ];
    let texts = thread_texts_for(&[(THREAD_ONE, "Unsent thread text")]);
    let (_dir, window, mut visual) = open_keys_window(cx, &format!("held-{key}"), drafts, texts);
    with_main_view(&mut visual, window, |view, window, cx| {
        let new_thread = view.new_thread_button_focus().clone();
        window.focus(&new_thread, cx);
    });
    draw_settled(&mut visual);
    assert_eq!(
        step_tab(&mut visual, "tab").as_deref(),
        Some(draft_row_id("d2").as_str())
    );
    assert_eq!(
        step_tab(&mut visual, "tab").as_deref(),
        Some(draft_discard_id("d2").as_str())
    );
    assert_held_key_discard_once(&mut visual, window, key, &expected_route, 0);
    assert!(support::bounds_of(&mut visual, &draft_row_id("d1")).is_some());
    assert_eq!(
        focused_id(&mut visual).as_deref(),
        Some(draft_row_id("d1").as_str())
    );

    assert_eq!(
        step_tab(&mut visual, "tab").as_deref(),
        Some(draft_discard_id("d1").as_str())
    );
    assert_eq!(
        step_tab(&mut visual, "tab").as_deref(),
        Some(thread_row_id(THREAD_ONE).as_str())
    );
    assert_eq!(
        step_tab(&mut visual, "tab").as_deref(),
        Some(thread_discard_id(THREAD_ONE).as_str())
    );
    assert_held_key_discard_once(&mut visual, window, key, &expected_route, 1);
    assert_eq!(
        focused_id(&mut visual).as_deref(),
        Some(thread_row_id(THREAD_ONE).as_str())
    );
}

// Z14: held Enter on a discard control never discards twice or opens a row.
#[gpui::test]
fn z14_held_enter_on_discard_never_discards_twice_or_opens_row(cx: &mut TestAppContext) {
    check_held_key_on_discard(cx, "enter");
}

// Z14: held Space on a discard control never discards twice or opens a row.
#[gpui::test]
fn z14_held_space_on_discard_never_discards_twice_or_opens_row(cx: &mut TestAppContext) {
    check_held_key_on_discard(cx, "space");
}

fn check_overlay_tab_cycle(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    visual.simulate_resize(size(px(OVERLAY_WIDTH), px(OVERLAY_HEIGHT)));
    draw_settled(visual);
    with_main_view(visual, window, |view, window, cx| {
        view.toggle_sidebar(window, cx);
    });
    draw_settled(visual);
    let expected = [
        SIDEBAR_NEW_THREAD_ID.to_string(),
        thread_row_id(THREAD_ONE),
        thread_discard_id(THREAD_ONE),
        thread_row_id(THREAD_TWO),
        SIDEBAR_SETTINGS_ID.to_string(),
        SIDEBAR_DISCARD_UNDO_ID.to_string(),
        SIDEBAR_NEW_THREAD_ID.to_string(),
    ];
    let mut visited = Vec::new();
    for _ in 0..expected.len() {
        visited.push(step_tab(visual, "tab").unwrap_or_default());
    }
    assert_eq!(visited, expected);
}

fn assert_mark(visual: &mut VisualTestContext, handle: &gpui::FocusHandle, kind: ControlKind) {
    assert!(visual.update(|w, cx| focus_mark_visible(handle, kind, w, cx)));
}

fn check_docked_draft_tab_and_discard(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        let new_thread = view.new_thread_button_focus().clone();
        window.focus(&new_thread, cx);
    });
    draw_settled(visual);
    assert_eq!(
        step_tab(visual, "tab").as_deref(),
        Some(draft_row_id("d1").as_str())
    );
    let draft_row = with_main_view(visual, window, |view, _, _| {
        view.draft_row_focus_handle("d1").expect("draft row handle")
    });
    assert_mark(visual, &draft_row, ControlKind::Row);
    assert_eq!(
        step_tab(visual, "tab").as_deref(),
        Some(draft_discard_id("d1").as_str())
    );
    let draft_discard = with_main_view(visual, window, |view, _, _| {
        view.draft_discard_focus_handle("d1")
            .expect("draft discard handle")
    });
    assert_mark(visual, &draft_discard, ControlKind::Button);
    assert_eq!(
        step_tab(visual, "shift-tab").as_deref(),
        Some(draft_row_id("d1").as_str())
    );
    assert_eq!(
        step_tab(visual, "tab").as_deref(),
        Some(draft_discard_id("d1").as_str())
    );
    support::press(visual, "enter");
    draw_settled(visual);
    assert_eq!(
        focused_id(visual).as_deref(),
        Some(thread_row_id(THREAD_ONE).as_str())
    );
}

fn check_docked_thread_and_undo_tab(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    assert_eq!(
        step_tab(visual, "tab").as_deref(),
        Some(thread_discard_id(THREAD_ONE).as_str())
    );
    let thread_discard = with_main_view(visual, window, |view, _, _| {
        view.thread_discard_focus_handle(THREAD_ONE)
            .expect("thread discard handle")
    });
    assert_mark(visual, &thread_discard, ControlKind::Button);
    assert_eq!(
        step_tab(visual, "tab").as_deref(),
        Some(thread_row_id(THREAD_TWO).as_str())
    );
    assert_eq!(
        step_tab(visual, "tab").as_deref(),
        Some(SIDEBAR_SETTINGS_ID)
    );
    assert_eq!(
        step_tab(visual, "tab").as_deref(),
        Some(SIDEBAR_DISCARD_UNDO_ID)
    );
    let undo_handle = with_main_view(visual, window, |view, _, _| {
        view.discard_undo_focus_handle().clone()
    });
    assert_mark(visual, &undo_handle, ControlKind::Button);
    assert_eq!(
        step_tab(visual, "shift-tab").as_deref(),
        Some(SIDEBAR_SETTINGS_ID)
    );
}

// Z14: shared Tab order and focus mark cover draft discard, thread discard and undo.
#[gpui::test]
fn z14_shared_tab_order_and_focus_mark_cover_discard_and_undo_in_docked_and_overlay(
    cx: &mut TestAppContext,
) {
    let drafts = vec![draft_item("d1", 2_000, "Draft for Tab order")];
    let texts = thread_texts_for(&[(THREAD_ONE, "Unsent thread text")]);
    let (_dir, window, mut visual) = open_keys_window(cx, "tab-order", drafts, texts);
    check_docked_draft_tab_and_discard(&mut visual, window);
    check_docked_thread_and_undo_tab(&mut visual, window);
    check_overlay_tab_cycle(&mut visual, window);
}
