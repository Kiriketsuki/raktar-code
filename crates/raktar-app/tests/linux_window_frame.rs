mod support;

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, AppContext, Context, Decorations, FocusHandle, Modifiers, MouseButton,
    MouseDownEvent, MouseUpEvent, PlatformInput, TestAppContext, Tiling, VisualTestContext, Window,
    WindowBounds, div, point, px, size,
};
use raktar_app::catalog_data::CatalogData;
use raktar_app::control_look_rule::FocusOrigin;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::TopBarContent;
use raktar_app::storage::{FileStateStore, LocalStateStore, WINDOW_PLACEMENT_FILE};
use raktar_app::theme::{TOP_BAR_HEIGHT, Theme};
use raktar_app::top_bar::{
    TOP_BAR_FREE_DRAG_ID, TopBarActions, TopBarFocus, TopBarMiddle, render_top_bar_for_platform,
    top_bar_drag_watcher,
};
use raktar_app::top_bar_rule::{TopBarDoubleClickAction, TopBarDragState, TopBarPlatform};
use raktar_app::window_frame::{
    RESIZE_BOTTOM_LEFT_ID, RESIZE_BOTTOM_RIGHT_ID, RESIZE_RIGHT_ID, RESIZE_TOP_ID,
    RESIZE_TOP_LEFT_ID, RESIZE_TOP_RIGHT_ID, WINDOW_FRAME_OVERLAY_ID, bounds_from_placement,
    defer_x11_maximize_for_app, main_window_options, set_window_system_override,
};
use raktar_app::window_frame_rule::{RESIZE_EDGE_WIDTH, WindowSystem};
use raktar_app::window_placement::{
    Placement, PlacementMode, PlacementTracker, Rect, SavedPlacement, WindowBoundsKind,
    initial_placement, initial_placement_for_mode,
};
use raktar_client::CatalogPhase;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const PLACE_TOLERANCE: f32 = 1.0;
const WINDOW_BUTTON_IDS: [&str; 3] = ["window-minimize", "window-maximize", "window-close"];
const ALL_RESIZE_IDS: [&str; 6] = [
    RESIZE_TOP_ID,
    RESIZE_RIGHT_ID,
    RESIZE_TOP_LEFT_ID,
    RESIZE_TOP_RIGHT_ID,
    RESIZE_BOTTOM_LEFT_ID,
    RESIZE_BOTTOM_RIGHT_ID,
];

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-linux-frame-{name}-{}-{id}",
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

fn open_window_for_system(
    cx: &mut TestAppContext,
    name: &str,
    system: WindowSystem,
    leave_welcome: bool,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.0.clone());
    cx.update(|app| {
        set_window_system_override(app, Some(system));
        let placement = PlacementTracker::new(initial_placement(None, None, None, &[]));
        app.set_global(AppRuntime::new(
            None::<raktar_app::shell_runner::ShellHandle>,
            placement,
            Some(store),
            Instant::now(),
        ));
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: Vec::new().into(),
    };
    with_main(&mut visual, window, |view, _, cx| {
        view.apply_shell_event(support::connected_snapshot("env-linux"), Duration::ZERO, cx);
        view.apply_catalog_data(catalog, cx);
        if leave_welcome {
            view.welcome_start_without_agent(cx);
        }
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn assert_buttons_visible(visual: &mut VisualTestContext, expected: bool) {
    for id in WINDOW_BUTTON_IDS {
        let present = visual.debug_bounds(id).is_some();
        assert_eq!(present, expected, "button {id} visible={present}");
    }
}

fn assert_free_drag_reaches_right_edge(visual: &mut VisualTestContext) {
    let root = visual
        .debug_bounds("main-window-root")
        .expect("main window root bounds");
    let drag = visual
        .debug_bounds(TOP_BAR_FREE_DRAG_ID)
        .expect("free drag bounds");
    let gap = (root.right() - drag.right()).as_f32().abs();
    assert!(
        gap <= PLACE_TOLERANCE,
        "expected no button gap: root_right={:?} drag_right={:?} gap={gap}",
        root.right(),
        drag.right()
    );
}

#[gpui::test]
fn b74_a5_x11_server_hides_buttons_without_gap_and_updates_live_on_decoration_change(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) =
        open_window_for_system(cx, "x11-live", WindowSystem::X11, false);
    // Welcome view on X11 with Server decorations: no buttons and no gap.
    assert_buttons_visible(&mut visual, false);
    assert!(visual.debug_bounds(WINDOW_FRAME_OVERLAY_ID).is_none());
    assert_free_drag_reaches_right_edge(&mut visual);

    // Narrow settings strip on X11 with Server decorations: no buttons and no gap.
    visual.simulate_resize(size(px(600.0), px(500.0)));
    with_main(&mut visual, window, |view, window, cx| {
        view.welcome_start_without_agent(cx);
        view.open_settings(None, window, cx);
    });
    support::draw(&mut visual);
    assert_buttons_visible(&mut visual, false);
    assert_free_drag_reaches_right_edge(&mut visual);
    let settings = visual
        .debug_bounds("settings-screen")
        .expect("settings screen bounds");
    let top_gap = (settings.origin.y.as_f32() - TOP_BAR_HEIGHT).abs();
    assert!(
        top_gap <= PLACE_TOLERANCE,
        "narrow settings top={:?} top_bar={TOP_BAR_HEIGHT}",
        settings.origin.y
    );

    // Switch to Client decorations while open: buttons and resize overlay appear without restart.
    visual.simulate_window_decorations_change(
        window,
        Decorations::Client {
            tiling: Tiling::default(),
        },
    );
    support::draw(&mut visual);
    assert_buttons_visible(&mut visual, true);
    assert!(visual.debug_bounds(WINDOW_FRAME_OVERLAY_ID).is_some());
    for id in ALL_RESIZE_IDS {
        assert!(visual.debug_bounds(id).is_some(), "missing {id}");
    }

    // Switch back to Server decorations while open: buttons and resize overlay disappear.
    visual.simulate_window_decorations_change(window, Decorations::Server);
    support::draw(&mut visual);
    assert_buttons_visible(&mut visual, false);
    assert!(visual.debug_bounds(WINDOW_FRAME_OVERLAY_ID).is_none());
}

#[gpui::test]
fn b74_b75_a5_wayland_always_shows_buttons_and_resize_edges_on_server_and_client(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) =
        open_window_for_system(cx, "wayland-buttons", WindowSystem::Wayland, true);
    assert_buttons_visible(&mut visual, true);
    assert!(visual.debug_bounds(WINDOW_FRAME_OVERLAY_ID).is_some());
    assert!(visual.debug_bounds(RESIZE_BOTTOM_RIGHT_ID).is_some());

    visual.simulate_window_decorations_change(
        window,
        Decorations::Client {
            tiling: Tiling::default(),
        },
    );
    support::draw(&mut visual);
    assert_buttons_visible(&mut visual, true);
    assert!(visual.debug_bounds(WINDOW_FRAME_OVERLAY_ID).is_some());
    assert!(visual.debug_bounds(RESIZE_BOTTOM_RIGHT_ID).is_some());
}

#[gpui::test]
fn b75_a39_inner_resize_overlay_keeps_viewport_size_and_tiled_edges_remove_handles(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) =
        open_window_for_system(cx, "x11-edges", WindowSystem::X11, true);
    visual.simulate_window_decorations_change(
        window,
        Decorations::Client {
            tiling: Tiling::default(),
        },
    );
    support::draw(&mut visual);
    let viewport = visual.update(|window, _| window.viewport_size());
    let root = visual
        .debug_bounds("main-window-root")
        .expect("main window root bounds");
    assert_eq!(root.origin, point(px(0.0), px(0.0)));
    assert!((root.size.width - viewport.width).as_f32().abs() <= PLACE_TOLERANCE);
    assert!((root.size.height - viewport.height).as_f32().abs() <= PLACE_TOLERANCE);

    let right_edge = visual
        .debug_bounds(RESIZE_RIGHT_ID)
        .expect("right resize handle");
    let corner = visual
        .debug_bounds(RESIZE_BOTTOM_RIGHT_ID)
        .expect("bottom right corner");
    assert!((right_edge.size.width.as_f32() - RESIZE_EDGE_WIDTH).abs() <= PLACE_TOLERANCE);
    assert!((right_edge.right() - root.right()).as_f32().abs() <= PLACE_TOLERANCE);
    assert!((corner.bottom() - root.bottom()).as_f32().abs() <= PLACE_TOLERANCE);

    // An open dialog must stay below the resize overlay.
    with_main(&mut visual, window, |view, window, cx| {
        view.add_step().update(cx, |step, cx| step.open(window, cx));
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WINDOW_FRAME_OVERLAY_ID).is_some());
    assert!(visual.debug_bounds(RESIZE_BOTTOM_RIGHT_ID).is_some());

    // Tiling all edges removes every resize edge so the close button reaches the outer corner.
    visual.simulate_window_decorations_change(
        window,
        Decorations::Client {
            tiling: Tiling::tiled(),
        },
    );
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WINDOW_FRAME_OVERLAY_ID).is_none());
    for id in ALL_RESIZE_IDS {
        assert!(visual.debug_bounds(id).is_none(), "tiled kept {id}");
    }
    let root_tiled = visual
        .debug_bounds("main-window-root")
        .expect("tiled root bounds");
    let close = visual
        .debug_bounds("window-close")
        .expect("close button bounds");
    let right_gap = (root_tiled.right() - close.right()).as_f32().abs();
    let top_gap = (close.origin.y - root_tiled.origin.y).as_f32().abs();
    assert!(
        right_gap <= PLACE_TOLERANCE && top_gap <= PLACE_TOLERANCE,
        "close button not at outer corner: close={close:?} root={root_tiled:?}"
    );
}

#[gpui::test]
fn b76_a40_wayland_placement_loads_old_file_restores_size_and_writes_size_only(
    cx: &mut TestAppContext,
) {
    let dir = TempDir::new("wayland-placement");
    let frozen_v0_1_0 = r#"{"x":90,"y":10,"width":1020,"height":710,"maximized":false}"#;
    fs::write(dir.0.join(WINDOW_PLACEMENT_FILE), frozen_v0_1_0).expect("write v0.1.0 placement");
    let store = FileStateStore::new(dir.0.clone());
    let loaded = store.load_saved_window_placement();
    let display = Rect {
        x: 0,
        y: 0,
        width: 1080,
        height: 760,
    };
    let restored =
        initial_placement_for_mode(PlacementMode::SizeOnly, None, None, loaded, &[display]);
    assert_eq!(
        (restored.x, restored.y, restored.width, restored.height),
        (0, 0, 1020, 710)
    );

    cx.update(|app| {
        set_window_system_override(app, Some(WindowSystem::Wayland));
        let tracker = PlacementTracker::new_with_mode(restored, PlacementMode::SizeOnly);
        app.set_global(AppRuntime::new(
            None::<raktar_app::shell_runner::ShellHandle>,
            tracker,
            Some(store),
            Instant::now(),
        ));
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    visual.simulate_resize(size(px(960.0), px(640.0)));
    assert!(visual.simulate_close());

    let raw = fs::read_to_string(dir.0.join(WINDOW_PLACEMENT_FILE)).expect("read saved file");
    assert!(
        !raw.contains("\"x\"") && !raw.contains("\"y\""),
        "raw={raw}"
    );
    let saved = FileStateStore::new(dir.0.clone())
        .load_saved_window_placement()
        .expect("saved placement");
    assert_eq!(
        (saved.x, saved.y, saved.width, saved.height),
        (None, None, 960, 640)
    );
}

#[test]
fn f1_linux_settled_normal_rect_survives_multi_event_maximize_and_fullscreen() {
    let normal = Rect {
        x: 36,
        y: 21,
        width: 1000,
        height: 700,
    };
    let resize_first = Rect {
        x: 36,
        y: 21,
        width: 1280,
        height: 800,
    };
    let maximized = Rect {
        x: 0,
        y: 0,
        width: 1280,
        height: 800,
    };
    let mut tracker = PlacementTracker::new_with_mode(
        Placement {
            x: normal.x,
            y: normal.y,
            width: normal.width,
            height: normal.height,
            maximized: false,
        },
        PlacementMode::PositionAndSize,
    )
    .with_preserve_normal_bounds(true);
    // X11 can emit multiple ConfigureNotify events before _NET_WM_STATE updates.
    tracker.bounds_changed(resize_first, false, Duration::from_secs(2));
    tracker.bounds_changed(maximized, false, Duration::from_millis(2_005));
    tracker.bounds_changed(maximized, false, Duration::from_millis(2_010));
    let due = tracker
        .take_due_record_live(
            Duration::from_millis(2_510),
            Some((maximized, WindowBoundsKind::Maximized)),
        )
        .expect("settled maximized");
    let expected = Placement {
        x: normal.x,
        y: normal.y,
        width: normal.width,
        height: normal.height,
        maximized: true,
    };
    assert_eq!(due, expected);
    assert_eq!(
        tracker.close_record_live(maximized, WindowBoundsKind::Maximized),
        expected
    );

    // Fullscreen never replaces the settled normal rectangle.
    let mut fs_tracker = PlacementTracker::new_with_mode(
        Placement {
            x: normal.x,
            y: normal.y,
            width: normal.width,
            height: normal.height,
            maximized: false,
        },
        PlacementMode::PositionAndSize,
    )
    .with_preserve_normal_bounds(true);
    fs_tracker.bounds_changed(maximized, false, Duration::from_secs(1));
    assert_eq!(
        fs_tracker.take_due_record_live(
            Duration::from_millis(1_500),
            Some((maximized, WindowBoundsKind::Fullscreen)),
        ),
        Some(Placement {
            x: normal.x,
            y: normal.y,
            width: normal.width,
            height: normal.height,
            maximized: false,
        })
    );
}

#[gpui::test]
fn f1_linux_live_poll_and_close_within_delay_save_real_resize(cx: &mut TestAppContext) {
    let dir = TempDir::new("x11-live-placement");
    let store = FileStateStore::new(dir.0.clone());
    let start = Placement {
        x: 0,
        y: 0,
        width: 1100,
        height: 780,
        maximized: false,
    };
    cx.update(|app| {
        set_window_system_override(app, Some(WindowSystem::X11));
        let tracker = PlacementTracker::new_with_mode(start, PlacementMode::PositionAndSize)
            .with_preserve_normal_bounds(true);
        app.set_global(AppRuntime::new(
            None::<raktar_app::shell_runner::ShellHandle>,
            tracker,
            Some(store),
            Instant::now(),
        ));
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    visual.simulate_resize(size(px(940.0), px(620.0)));
    // Poll outside a window borrow so live_main_window_bounds reads the window directly.
    let main = visual
        .update_window(window, |root, _, _| {
            root.downcast::<MainWindow>().expect("main window entity")
        })
        .expect("read main window entity");
    cx.update(|app| {
        main.update(app, |view, cx| {
            view.poll_at(Duration::from_secs(5), cx);
        });
    });
    let after_poll = FileStateStore::new(dir.0.clone())
        .load_saved_window_placement()
        .expect("saved after poll");
    assert_eq!((after_poll.width, after_poll.height), (940, 620));

    // A second real resize followed by an immediate close within 500 ms saves the new size.
    visual.simulate_resize(size(px(880.0), px(590.0)));
    assert!(visual.simulate_close());
    let after_close = FileStateStore::new(dir.0.clone())
        .load_saved_window_placement()
        .expect("saved after close");
    assert_eq!((after_close.width, after_close.height), (880, 590));
}

#[gpui::test]
fn b8_x11_deferred_maximize_rule_options_and_early_close_guard(cx: &mut TestAppContext) {
    let saved_max = Placement {
        x: 36,
        y: 21,
        width: 1000,
        height: 700,
        maximized: true,
    };
    let (defer_x11_max, defer_x11_normal, defer_wl_max) = cx.update(|app| {
        set_window_system_override(app, Some(WindowSystem::X11));
        let x11_max = defer_x11_maximize_for_app(app, true);
        let x11_normal = defer_x11_maximize_for_app(app, false);
        set_window_system_override(app, Some(WindowSystem::Wayland));
        let wl_max = defer_x11_maximize_for_app(app, true);
        (x11_max, x11_normal, wl_max)
    });
    assert!(defer_x11_max);
    assert!(!defer_x11_normal);
    assert!(!defer_wl_max);

    let normal_bounds = bounds_from_placement(saved_max);
    let x11_opts = main_window_options(saved_max, "Raktar Code".to_string(), defer_x11_max);
    assert_eq!(
        x11_opts.window_bounds,
        Some(WindowBounds::Windowed(normal_bounds))
    );
    let wl_opts = main_window_options(saved_max, "Raktar Code".to_string(), defer_wl_max);
    assert_eq!(
        wl_opts.window_bounds,
        Some(WindowBounds::Maximized(normal_bounds))
    );

    let mut tracker = PlacementTracker::new_with_mode(saved_max, PlacementMode::PositionAndSize)
        .with_preserve_normal_bounds(true)
        .with_pending_initial_maximize(defer_x11_max);
    assert_eq!(
        tracker.close_record_live(saved_max.rect(), WindowBoundsKind::Normal),
        saved_max
    );
}

#[test]
fn f5_saved_size_without_place_falls_back_to_b6_with_larger_second_display() {
    let main = Rect {
        x: 0,
        y: 0,
        width: 1280,
        height: 800,
    };
    let free = Rect {
        x: 0,
        y: 0,
        width: 1280,
        height: 760,
    };
    let second = Rect {
        x: 1280,
        y: 0,
        width: 2560,
        height: 1440,
    };
    let saved = SavedPlacement {
        x: None,
        y: None,
        width: 1800,
        height: 1000,
        maximized: false,
    };
    let placed = initial_placement_for_mode(
        PlacementMode::PositionAndSize,
        Some(free),
        Some(main),
        Some(saved),
        &[main, second],
    );
    assert_eq!(
        placed,
        Placement {
            x: 90,
            y: 0,
            width: 1100,
            height: 760,
            maximized: false,
        }
    );
}

struct TopBarDragProbe {
    minimize: FocusHandle,
    maximize: FocusHandle,
    close: FocusHandle,
    overlay_open: Rc<Cell<bool>>,
    drag_state: Rc<Cell<TopBarDragState>>,
    drag_count: Rc<Cell<usize>>,
    double_clicks: Rc<RefCell<Vec<TopBarDoubleClickAction>>>,
}

impl Render for TopBarDragProbe {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::light();
        let focus = TopBarFocus {
            minimize: &self.minimize,
            maximize: &self.maximize,
            close: &self.close,
            origin: FocusOrigin::Pointer,
        };
        let drag_count = Rc::clone(&self.drag_count);
        let move_count = Rc::clone(&self.drag_count);
        let double_clicks = Rc::clone(&self.double_clicks);
        let overlay = Rc::clone(&self.overlay_open);
        let overlay_open = overlay.get();
        if overlay_open {
            self.drag_state.set(TopBarDragState::new());
        }
        let actions = TopBarActions {
            overlay_open,
            drag_state: Some(Rc::clone(&self.drag_state)),
            drag_press: move |_: &mut Window| drag_count.set(drag_count.get() + 1),
            double_click: move |action, _: &mut Window| double_clicks.borrow_mut().push(action),
        };
        let content = TopBarContent {
            project_title: None,
            thread_title: None,
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(top_bar_drag_watcher(
                Rc::clone(&self.drag_state),
                move |_| overlay.get(),
                move |_: &mut Window| move_count.set(move_count.get() + 1),
            ))
            .child(render_top_bar_for_platform(
                TopBarPlatform::Linux,
                &theme,
                true,
                &focus,
                div()
                    .id("probe-control")
                    .debug_selector(|| "probe-control".to_string())
                    .w(px(40.0))
                    .h_full()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
                TopBarMiddle {
                    content: &content,
                    title_slot: None,
                },
                actions,
            ))
            .child(
                div()
                    .id("probe-content")
                    .debug_selector(|| "probe-content".to_string())
                    .flex_1()
                    .w_full(),
            )
    }
}

#[gpui::test]
fn f2_top_bar_drag_clears_on_content_release_dialog_open_and_handles_fast_downward_drag(
    cx: &mut TestAppContext,
) {
    let drag_count = Rc::new(Cell::new(0));
    let drag_ref = Rc::clone(&drag_count);
    let overlay_open = Rc::new(Cell::new(false));
    let overlay_ref = Rc::clone(&overlay_open);
    let (_view, visual) = cx.add_window_view(move |_w, cx| TopBarDragProbe {
        minimize: cx.focus_handle(),
        maximize: cx.focus_handle(),
        close: cx.focus_handle(),
        overlay_open: overlay_ref,
        drag_state: Rc::new(Cell::new(TopBarDragState::new())),
        drag_count: drag_ref,
        double_clicks: Rc::new(RefCell::new(Vec::new())),
    });
    support::draw(visual);
    let bar = visual.debug_bounds(TOP_BAR_FREE_DRAG_ID).expect("bar");
    let control = visual.debug_bounds("probe-control").expect("control");
    let content = visual.debug_bounds("probe-content").expect("content");

    // Press on bar, release in content, then drag from a control across the bar: must not move.
    let down = |p| {
        PlatformInput::MouseDown(MouseDownEvent {
            position: p,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        })
    };
    let up = |p| {
        PlatformInput::MouseUp(MouseUpEvent {
            position: p,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count: 1,
        })
    };
    let _ = visual.update(|w, cx| w.dispatch_event(down(bar.center()), cx));
    let _ = visual.update(|w, cx| w.dispatch_event(up(content.center()), cx));
    let _ = visual.update(|w, cx| w.dispatch_event(down(control.center()), cx));
    visual.simulate_mouse_move(
        point(bar.center().x + px(12.0), bar.center().y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    assert_eq!(drag_count.get(), 0, "stale drag must not fire");

    // Fast downward drag out of the bar into content must start window move.
    let _ = visual.update(|w, cx| w.dispatch_event(down(bar.center()), cx));
    visual.simulate_mouse_move(
        point(bar.center().x, content.center().y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    assert_eq!(drag_count.get(), 1, "fast downward drag must move");

    // A dialog opening during the press cancels it so dragging later does not move.
    let _ = visual.update(|w, cx| w.dispatch_event(down(bar.center()), cx));
    overlay_open.set(true);
    visual.simulate_mouse_move(
        point(bar.center().x + px(8.0), bar.center().y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    overlay_open.set(false);
    visual.simulate_mouse_move(
        point(bar.center().x + px(24.0), bar.center().y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    assert_eq!(drag_count.get(), 1, "dialog during press must cancel drag");
}
