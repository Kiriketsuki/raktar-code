mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, FocusHandle, Modifiers, Pixels, TestAppContext,
    VisualTestContext, Window, point, px, size,
};
use raktar_app::dialog::{Dialog, DialogView};
use raktar_app::error_notice::ErrorOrigin;
use raktar_app::main_window::{
    AppRuntime, MainWindow, install_quit_observer, open_error_window, open_main_window,
};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::shortcuts::{Platform, effective_work_panel_toggle_chord, shortcut_label};
use raktar_app::sidebar_view::SIDEBAR_PANEL_ID;
use raktar_app::storage::FileStateStore;
use raktar_app::theme::TOP_BAR_HEIGHT;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_model::{WorkPanelPlacement, WorkPanelThreadState};
use raktar_app::work_panel_texts;
use raktar_app::work_panel_view::{
    WORK_PANEL_CONTENT_ID, WORK_PANEL_EMPTY_ID, WORK_PANEL_OVERLAY_DIM_ID, WORK_PANEL_OVERLAY_ID,
    WORK_PANEL_PANEL_ID, WORK_PANEL_TOGGLE_ID, work_panel_toggle_tooltip,
};
use raktar_client::{CatalogPhase, ThreadPhase};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-panel-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn toggle_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-alt-b"
    } else {
        "ctrl-alt-b"
    }
}

fn close_tab_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-w"
    } else {
        "ctrl-w"
    }
}

fn sidebar_toggle_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-b"
    } else {
        "ctrl-b"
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

fn open_raw(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
    height: i32,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    let placement = Placement {
        x: 0,
        y: 0,
        width,
        height,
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
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn thread_route(thread_id: &str) -> Route {
    Route::Thread {
        environment_id: "env-1".to_string(),
        thread_id: thread_id.to_string(),
    }
}

fn catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Work".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![
            ThreadRow {
                thread_id: "t1".to_string(),
                project_id: "p1".to_string(),
                title: "Alpha".to_string(),
                retired: false,
                created_at: None,
                last_person_message_at: None,
                provider: String::new(),
                presented_run: None,
            },
            ThreadRow {
                thread_id: "t2".to_string(),
                project_id: "p1".to_string(),
                title: "Beta".to_string(),
                retired: false,
                created_at: None,
                last_person_message_at: None,
                provider: String::new(),
                presented_run: None,
            },
        ]
        .into(),
    }
}

fn open_thread_at(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
    height: i32,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_raw(cx, name, width, height);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route("t1"), window, cx);
        view.apply_catalog_data(catalog(), cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn switch_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, thread_id: &str) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(thread_route(thread_id), window, cx);
    });
    support::draw(visual);
}

fn state(visual: &mut VisualTestContext, window: AnyWindowHandle) -> WorkPanelThreadState {
    with_main_view(visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    })
}

fn is_focused(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    handle: &FocusHandle,
) -> bool {
    with_main_view(visual, window, |_view, window, _cx| {
        handle.is_focused(window)
    })
}

fn click_bounds(visual: &mut VisualTestContext, bounds: Bounds<Pixels>) {
    let x = bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0;
    let y = bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0;
    visual.simulate_click(point(px(x), px(y)), Modifiers::none());
    support::draw(visual);
}

fn click_selector(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    click_bounds(visual, bounds);
}

fn press_toggle(visual: &mut VisualTestContext) {
    support::press(visual, toggle_key());
    support::draw(visual);
}

fn toggle_open_in_wide_window(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_thread_at(cx, name, width, 700);
    press_toggle(&mut visual);
    (dir, window, visual)
}

#[gpui::test]
fn b1_b2_b3_b4_a1_toggle_control_tooltip_chord_and_pressed_state(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_thread_at(cx, "toggle", 1100, 700);
    assert!(visual.debug_bounds(WORK_PANEL_TOGGLE_ID).is_some());
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    let tooltip = work_panel_toggle_tooltip(false, Platform::current());
    let expected = format!(
        "Show work panel ({})",
        shortcut_label(&effective_work_panel_toggle_chord(), Platform::current())
    );
    assert_eq!(tooltip, expected);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(&expected));
    press_toggle(&mut visual);
    let panel = visual
        .debug_bounds(WORK_PANEL_PANEL_ID)
        .expect("open panel");
    let hide_tooltip = work_panel_toggle_tooltip(true, Platform::current());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(&hide_tooltip));
    assert!(tree.contains("Hide work panel"));
    assert!(panel.size.width.as_f32() > 0.0);
    click_selector(&mut visual, WORK_PANEL_TOGGLE_ID);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    click_selector(&mut visual, WORK_PANEL_TOGGLE_ID);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
}

#[gpui::test]
fn b5_e15_b1_a1_toggle_disabled_without_project_and_shortcut_ignored(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_raw(cx, "no-project", 1100, 700);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route("t1"), window, cx);
        view.apply_thread_data(
            Some(ThreadData {
                thread_id: "t1".to_string(),
                revision: 0,
                phase: ThreadPhase::Live,
                has_projection: true,
                failure: None,
                absent: false,
                title: None,
                note: None,
                projection: None,
                item_overrides: None,
            }),
            cx,
        );
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_TOGGLE_ID).is_some());
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(work_panel_texts::TOGGLE_SHOW_LABEL));
    assert!(tree.contains("Disabled"));
    press_toggle(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    click_selector(&mut visual, WORK_PANEL_TOGGLE_ID);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
}

#[gpui::test]
fn b6_b7_b8_b10_e17_a2_tabs_hide_reopen_and_threads_keep_state(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = toggle_open_in_wide_window(cx, "tabs", 1600);
    assert!(visual.debug_bounds(WORK_PANEL_EMPTY_ID).is_some());
    assert!(visual.debug_bounds(WORK_PANEL_CONTENT_ID).is_none());
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_work_panel_preview("src/main.rs", None, window, cx);
        view.open_work_panel_preview("docs/readme.md", Some(3), window, cx);
        view.open_work_panel_diff(window, cx);
    });
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("main.rs"));
    assert!(tree.contains("readme.md"));
    assert!(tree.contains(work_panel_texts::DIFF_TAB_TITLE));
    assert!(!tree.contains(work_panel_texts::EMPTY_STATE_TEXT));
    let tabs = state(&mut visual, window);
    assert_eq!(tabs.tabs().len(), 3);
    assert_eq!(tabs.active_index(), Some(2));
    assert_eq!(tabs.tabs()[1].preview_line_target(), Some(3));
    press_toggle(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    assert_eq!(state(&mut visual, window).tabs().len(), 3);
    press_toggle(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    assert_eq!(state(&mut visual, window).active_index(), Some(2));
    switch_thread(&mut visual, window, "t2");
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    assert!(state(&mut visual, window).tabs().is_empty());
    switch_thread(&mut visual, window, "t1");
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    assert_eq!(state(&mut visual, window).tabs().len(), 3);
}

#[gpui::test]
fn b9_b11_b12_e17_a2_empty_state_close_click_neighbor_and_last_hides(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = toggle_open_in_wide_window(cx, "close", 1100);
    assert!(visual.debug_bounds(WORK_PANEL_EMPTY_ID).is_some());
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_work_panel_preview("a.rs", None, window, cx);
        view.open_work_panel_preview("b.rs", None, window, cx);
    });
    support::draw(&mut visual);
    assert_eq!(state(&mut visual, window).active_index(), Some(1));
    click_selector(&mut visual, "work-panel-tab-0");
    assert_eq!(state(&mut visual, window).active_index(), Some(0));
    click_selector(&mut visual, "work-panel-tab-close-0");
    let after_close = state(&mut visual, window);
    assert_eq!(after_close.tabs().len(), 1);
    assert_eq!(after_close.active_index(), Some(0));
    assert_eq!(after_close.tabs()[0].title(), "b.rs");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_work_panel_preview("c.rs", None, window, cx);
    });
    support::draw(&mut visual);
    click_selector(&mut visual, "work-panel-tab-close-0");
    let adjusted = state(&mut visual, window);
    assert_eq!(adjusted.tabs().len(), 1);
    assert_eq!(adjusted.active_index(), Some(0));
    assert_eq!(adjusted.tabs()[0].title(), "c.rs");
    click_selector(&mut visual, "work-panel-tab-close-0");
    let empty = state(&mut visual, window);
    assert!(!empty.is_open());
    assert!(empty.tabs().is_empty());
    assert_eq!(empty.active_index(), None);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    press_toggle(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_EMPTY_ID).is_some());
}

#[gpui::test]
fn b13_b67_a2_close_shortcut_closes_active_tab_and_moves_focus(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = toggle_open_in_wide_window(cx, "shortcut", 1100);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_work_panel_preview("a.rs", None, window, cx);
        view.open_work_panel_preview("b.rs", None, window, cx);
    });
    support::draw(&mut visual);
    assert!(with_main_view(&mut visual, window, |view, window, _cx| {
        view.work_panel_has_focus(window)
    }));
    support::press(&mut visual, close_tab_key());
    support::draw(&mut visual);
    let remaining = state(&mut visual, window);
    assert_eq!(remaining.tabs().len(), 1);
    assert_eq!(remaining.active_index(), Some(0));
    assert_eq!(remaining.tabs()[0].title(), "a.rs");
    assert!(with_main_view(&mut visual, window, |view, window, _cx| {
        view.work_panel_has_focus(window)
    }));
    support::press(&mut visual, close_tab_key());
    support::draw(&mut visual);
    let empty = state(&mut visual, window);
    assert!(empty.tabs().is_empty());
    assert!(!empty.is_open());
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    let composer = with_main_view(&mut visual, window, |view, _window, cx| {
        view.composer_view()
            .expect("composer")
            .read_with(cx, |composer, cx| composer.focus_handle(cx))
    });
    assert!(is_focused(&mut visual, window, &composer));
}

#[gpui::test]
fn b52_a15_docked_width_stands_beside_chat_and_gives_way(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = toggle_open_in_wide_window(cx, "docked", 1600);
    let panel = visual
        .debug_bounds(WORK_PANEL_PANEL_ID)
        .expect("docked panel");
    assert!((panel.size.width.as_f32() - 540.0).abs() < 0.5);
    assert!((panel.origin.x.as_f32() - 1060.0).abs() < 0.5);
    assert!(visual.debug_bounds(WORK_PANEL_OVERLAY_ID).is_none());
    let chat = visual
        .debug_bounds(raktar_app::work_panel_view::WORK_PANEL_CONVERSATION_ID)
        .expect("chat area");
    assert!((chat.size.width.as_f32() - 804.0).abs() < 0.5);
    visual.simulate_resize(size(px(1000.0), px(700.0)));
    visual.run_until_parked();
    support::draw(&mut visual);
    let narrower = visual
        .debug_bounds(WORK_PANEL_PANEL_ID)
        .expect("narrower panel");
    assert!((narrower.size.width.as_f32() - 384.0).abs() < 0.5);
    let chat = visual
        .debug_bounds(raktar_app::work_panel_view::WORK_PANEL_CONVERSATION_ID)
        .expect("narrow chat area");
    assert!((chat.size.width.as_f32() - 360.0).abs() < 0.5);
    assert!(visual.debug_bounds(WORK_PANEL_OVERLAY_DIM_ID).is_none());
}

#[gpui::test]
fn b53_a16_overlay_width_right_side_and_top_inset(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = toggle_open_in_wide_window(cx, "overlay-width", 950);
    let panel = visual
        .debug_bounds(WORK_PANEL_PANEL_ID)
        .expect("overlay panel");
    assert!((panel.size.width.as_f32() - 399.0).abs() < 0.5);
    assert!((panel.origin.x.as_f32() - 551.0).abs() < 0.5);
    let dim = visual
        .debug_bounds(WORK_PANEL_OVERLAY_DIM_ID)
        .expect("overlay dim");
    assert!((dim.size.width.as_f32() - 551.0).abs() < 0.5);
    assert!(visual.debug_bounds(WORK_PANEL_OVERLAY_ID).is_some());
    if cfg!(target_os = "macos") {
        assert!((panel.origin.y.as_f32() - 0.0).abs() < 1.0);
    } else {
        assert!((panel.origin.y.as_f32() - TOP_BAR_HEIGHT).abs() < 1.0);
        assert!(visual.debug_bounds("window-close").is_some());
    }
    visual.simulate_resize(size(px(759.0), px(700.0)));
    visual.run_until_parked();
    support::draw(&mut visual);
    let narrow = visual
        .debug_bounds(WORK_PANEL_PANEL_ID)
        .expect("narrow panel");
    assert!((narrow.size.width.as_f32() - 384.0).abs() < 0.5);
}

#[gpui::test]
fn b53_a16_overlay_escape_outside_press_and_reopen_keep_tabs(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = toggle_open_in_wide_window(cx, "overlay-close", 950);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_work_panel_preview("a.rs", None, window, cx);
        view.open_work_panel_preview("b.rs", None, window, cx);
    });
    support::draw(&mut visual);
    assert_eq!(state(&mut visual, window).tabs().len(), 2);
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    let hidden = state(&mut visual, window);
    assert!(!hidden.is_open());
    assert_eq!(hidden.tabs().len(), 2);
    press_toggle(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    assert_eq!(state(&mut visual, window).tabs().len(), 2);
    let panel = visual
        .debug_bounds(WORK_PANEL_PANEL_ID)
        .expect("open panel");
    click_bounds(&mut visual, panel);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    visual.simulate_click(point(px(100.0), px(300.0)), Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    let outside_closed = state(&mut visual, window);
    assert!(!outside_closed.is_open());
    assert_eq!(outside_closed.tabs().len(), 2);
}

#[gpui::test]
fn b53_a16_crossing_980_keeps_tabs_and_docks_again(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = toggle_open_in_wide_window(cx, "overlay-resize", 950);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_work_panel_preview("a.rs", None, window, cx);
        view.open_work_panel_preview("b.rs", None, window, cx);
    });
    support::draw(&mut visual);
    visual.simulate_resize(size(px(759.0), px(700.0)));
    visual.run_until_parked();
    support::draw(&mut visual);
    let narrow = visual
        .debug_bounds(WORK_PANEL_PANEL_ID)
        .expect("narrow overlay");
    assert!((narrow.size.width.as_f32() - 384.0).abs() < 0.5);
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    press_toggle(&mut visual);
    assert_eq!(state(&mut visual, window).tabs().len(), 2);
    visual.simulate_resize(size(px(1600.0), px(700.0)));
    visual.run_until_parked();
    support::draw(&mut visual);
    let docked = visual
        .debug_bounds(WORK_PANEL_PANEL_ID)
        .expect("docked panel");
    assert!((docked.size.width.as_f32() - 540.0).abs() < 0.5);
    assert!(visual.debug_bounds(WORK_PANEL_OVERLAY_DIM_ID).is_none());
    assert_eq!(state(&mut visual, window).tabs().len(), 2);
}

#[gpui::test]
fn b48_b68_a23_escape_closes_one_overlay_then_the_other(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_thread_at(cx, "escape-order", 700, 700);
    press_toggle(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    support::press(&mut visual, sidebar_toggle_key());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    assert!(!state(&mut visual, window).is_open());
}

#[gpui::test]
fn b48_b53_a16_only_one_overlay_takes_the_press_outside(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_thread_at(cx, "outside-both", 700, 700);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_work_panel_preview("a.rs", None, window, cx);
    });
    support::draw(&mut visual);
    support::press(&mut visual, sidebar_toggle_key());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    visual.simulate_click(point(px(694.0), px(300.0)), Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    visual.simulate_click(point(px(100.0), px(300.0)), Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
}

#[gpui::test]
fn b222_a68_work_panel_shortcuts_do_nothing_with_a_modal_part(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = toggle_open_in_wide_window(cx, "modal-shortcuts", 1100);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_work_panel_preview("a.rs", None, window, cx);
        view.open_work_panel_preview("b.rs", None, window, cx);
    });
    support::draw(&mut visual);
    assert_eq!(state(&mut visual, window).tabs().len(), 2);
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
    with_main_view(&mut visual, window, |view, window, cx| {
        let focus = view.work_panel_conversation_focus().clone();
        window.focus(&focus, cx);
    });
    support::draw(&mut visual);
    press_toggle(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    support::press(&mut visual, close_tab_key());
    support::draw(&mut visual);
    assert_eq!(state(&mut visual, window).tabs().len(), 2);
    assert_eq!(state(&mut visual, window).active_index(), Some(1));
    dialog.update_in(&mut visual, |dialog, window, cx| dialog.close(window, cx));
    support::draw(&mut visual);
    press_toggle(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
}

#[gpui::test]
fn b222_error_screen_work_panel_shortcuts_do_nothing(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = toggle_open_in_wide_window(cx, "error-shortcuts", 1100);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_work_panel_preview("a.rs", None, window, cx);
        view.open_work_panel_preview("b.rs", None, window, cx);
    });
    support::draw(&mut visual);
    assert_eq!(state(&mut visual, window).tabs().len(), 2);
    cx.update(|app| {
        open_error_window(app, ErrorOrigin::Running, "the server stopped".to_string());
    });
    cx.run_until_parked();
    support::draw(&mut visual);
    press_toggle(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    support::press(&mut visual, close_tab_key());
    support::draw(&mut visual);
    let state = state(&mut visual, window);
    assert!(state.is_open());
    assert_eq!(state.tabs().len(), 2);
    assert_eq!(state.active_index(), Some(1));
}

#[gpui::test]
fn b222_work_panel_shortcuts_do_nothing_before_the_app_shows(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_raw(cx, "boot-shortcuts", 1100, 700);
    support::press(&mut visual, toggle_key());
    support::draw(&mut visual);
    let hidden = state(&mut visual, window);
    assert!(!hidden.is_open());
    assert!(hidden.tabs().is_empty());
    assert_eq!(hidden.active_index(), None);
    support::press(&mut visual, close_tab_key());
    support::draw(&mut visual);
    let still_hidden = state(&mut visual, window);
    assert!(!still_hidden.is_open());
    assert_eq!(still_hidden, hidden);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    assert!(visual.debug_bounds(WORK_PANEL_TOGGLE_ID).is_none());
}

fn placement_of(visual: &mut VisualTestContext, window: AnyWindowHandle) -> WorkPanelPlacement {
    with_main_view(visual, window, |view, _window, _cx| {
        view.work_panel_frame_view().placement
    })
}

#[gpui::test]
fn b52_b53_a15_a16_frame_placement_follows_the_width_rules(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = toggle_open_in_wide_window(cx, "placement", 1600);
    assert_eq!(
        placement_of(&mut visual, window),
        WorkPanelPlacement::Docked
    );
    visual.simulate_resize(size(px(950.0), px(700.0)));
    visual.run_until_parked();
    support::draw(&mut visual);
    assert_eq!(
        placement_of(&mut visual, window),
        WorkPanelPlacement::Overlay
    );
    visual.simulate_resize(size(px(980.0), px(700.0)));
    visual.run_until_parked();
    support::draw(&mut visual);
    assert_eq!(
        placement_of(&mut visual, window),
        WorkPanelPlacement::Overlay
    );
    visual.simulate_resize(size(px(981.0), px(700.0)));
    visual.run_until_parked();
    support::draw(&mut visual);
    assert_eq!(
        placement_of(&mut visual, window),
        WorkPanelPlacement::Docked
    );
}
