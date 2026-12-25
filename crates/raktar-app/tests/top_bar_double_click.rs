mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Context, FocusHandle, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadRow};
use raktar_app::control_look_rule::FocusOrigin;
use raktar_app::route_view::TopBarContent;
use raktar_app::theme::Theme;
use raktar_app::top_bar::{
    TOP_BAR_FREE_DRAG_ID, TOP_BAR_PROJECT_DRAG_ID, TOP_BAR_THREAD_TITLE_ID, TopBarActions,
    TopBarFocus, TopBarMiddle, apply_top_bar_double_click, main_window_top_bar_actions,
    render_top_bar_content, render_top_bar_for_platform, top_bar_drag_watcher,
};
use raktar_app::top_bar_rule::{
    TOP_BAR_DOUBLE_CLICK_COUNT, TopBarDoubleClickAction, TopBarDragState, TopBarPlatform,
};
use raktar_client::CatalogPhase;
use support::composer::*;

const TOP_BAR_DRAG_ID: &str = "top-bar-drag";
const SIDEBAR_TOGGLE_ID: &str = "sidebar-toggle";
const WINDOW_MAXIMIZE_ID: &str = "window-maximize";
const TOGGLE_WIDTH: f32 = 36.0;
const FREE_SPACE_INSET: f32 = 8.0;
const SINGLE_CLICK_COUNT: usize = 1;

struct Harness {
    platform: TopBarPlatform,
    overlay_open: bool,
    minimize: FocusHandle,
    maximize: FocusHandle,
    close: FocusHandle,
    drag_state: Rc<Cell<TopBarDragState>>,
    drag_count: Rc<Cell<usize>>,
    double_clicks: Rc<RefCell<Vec<TopBarDoubleClickAction>>>,
}

impl Render for Harness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::light();
        let focus = TopBarFocus {
            minimize: &self.minimize,
            maximize: &self.maximize,
            close: &self.close,
            origin: FocusOrigin::Pointer,
        };
        let leading = div()
            .id(SIDEBAR_TOGGLE_ID)
            .debug_selector(|| SIDEBAR_TOGGLE_ID.to_string())
            .occlude()
            .w(px(TOGGLE_WIDTH))
            .h_full()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let content = TopBarContent {
            project_title: Some("Alpha".to_string()),
            thread_title: Some("Fix header".to_string()),
        };
        let drag_count = Rc::clone(&self.drag_count);
        let move_count = Rc::clone(&self.drag_count);
        let double_clicks = Rc::clone(&self.double_clicks);
        let overlay_open = self.overlay_open;
        let actions = TopBarActions {
            overlay_open,
            drag_state: Some(Rc::clone(&self.drag_state)),
            drag_press: move |_: &mut Window| drag_count.set(drag_count.get().saturating_add(1)),
            double_click: move |action, _: &mut Window| double_clicks.borrow_mut().push(action),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(top_bar_drag_watcher(
                Rc::clone(&self.drag_state),
                move |_| overlay_open,
                move |_: &mut Window| move_count.set(move_count.get().saturating_add(1)),
            ))
            .child(render_top_bar_for_platform(
                self.platform,
                &theme,
                true,
                &focus,
                leading,
                TopBarMiddle {
                    content: &content,
                    title_slot: None,
                },
                actions,
            ))
    }
}

struct Fixture {
    drag_count: Rc<Cell<usize>>,
    double_clicks: Rc<RefCell<Vec<TopBarDoubleClickAction>>>,
}

fn setup(
    cx: &mut TestAppContext,
    platform: TopBarPlatform,
    overlay_open: bool,
) -> (Fixture, &mut VisualTestContext) {
    let minimize = cx.update(|cx| cx.focus_handle().tab_stop(true));
    let maximize = cx.update(|cx| cx.focus_handle().tab_stop(true));
    let close = cx.update(|cx| cx.focus_handle().tab_stop(true));
    let drag_count = Rc::new(Cell::new(0));
    let double_clicks = Rc::new(RefCell::new(Vec::new()));
    let drag_root = Rc::clone(&drag_count);
    let clicks_root = Rc::clone(&double_clicks);
    let (_root, window) = cx.add_window_view(move |_window, _cx| Harness {
        platform,
        overlay_open,
        minimize,
        maximize,
        close,
        drag_state: Rc::new(Cell::new(TopBarDragState::new())),
        drag_count: drag_root,
        double_clicks: clicks_root,
    });
    support::activate(window);
    support::draw(window);
    (
        Fixture {
            drag_count,
            double_clicks,
        },
        window,
    )
}

fn mouse_down(cx: &mut VisualTestContext, position: Point<Pixels>, click_count: usize) -> bool {
    let event = MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count,
        first_mouse: false,
    };
    let result = cx.update(|window, cx| window.dispatch_event(PlatformInput::MouseDown(event), cx));
    cx.run_until_parked();
    result.propagate
}

fn free_space_point(cx: &mut VisualTestContext) -> Point<Pixels> {
    let drag = cx
        .debug_bounds(TOP_BAR_DRAG_ID)
        .expect("top bar drag bounds");
    let title = cx
        .debug_bounds(TOP_BAR_THREAD_TITLE_ID)
        .expect("thread title bounds");
    let candidate = point(drag.right() - px(FREE_SPACE_INSET), drag.center().y);
    assert!(
        candidate.x > title.right(),
        "need free space right of title"
    );
    candidate
}

#[gpui::test]
fn b71_a37_double_click_on_free_space_dispatches_per_platform(cx: &mut TestAppContext) {
    let cases = [
        (TopBarPlatform::Windows, true, Vec::new()),
        (
            TopBarPlatform::MacOs,
            false,
            vec![TopBarDoubleClickAction::MacOsTitlebarAction],
        ),
        (
            TopBarPlatform::Linux,
            false,
            vec![TopBarDoubleClickAction::ZoomWindow],
        ),
    ];
    for (platform, expected_propagate, expected_actions) in cases {
        let (fixture, visual) = setup(cx, platform, false);
        let free = free_space_point(visual);
        let propagate = mouse_down(visual, free, TOP_BAR_DOUBLE_CLICK_COUNT);
        assert_eq!(propagate, expected_propagate, "{platform:?}");
        assert_eq!(fixture.drag_count.get(), 0, "{platform:?}");
        assert_eq!(
            *fixture.double_clicks.borrow(),
            expected_actions,
            "{platform:?}"
        );
    }
}

#[gpui::test]
fn b71_single_click_on_free_space_calls_drag_only(cx: &mut TestAppContext) {
    for platform in [TopBarPlatform::Windows, TopBarPlatform::MacOs] {
        let (fixture, visual) = setup(cx, platform, false);
        let free = free_space_point(visual);
        let propagate = mouse_down(visual, free, SINGLE_CLICK_COUNT);
        assert!(propagate, "{platform:?}");
        assert_eq!(fixture.drag_count.get(), 1, "{platform:?}");
        assert!(fixture.double_clicks.borrow().is_empty(), "{platform:?}");
    }

    // Linux starts native window move only once the pointer drags so double click stays intact.
    let (fixture, visual) = setup(cx, TopBarPlatform::Linux, false);
    let free = free_space_point(visual);
    assert!(mouse_down(visual, free, SINGLE_CLICK_COUNT));
    assert_eq!(fixture.drag_count.get(), 0);
    visual.simulate_mouse_move(
        point(free.x - px(4.0), free.y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    assert_eq!(fixture.drag_count.get(), 1);
    assert!(fixture.double_clicks.borrow().is_empty());
}

#[gpui::test]
fn b71_linux_full_double_click_maximizes_without_starting_move(cx: &mut TestAppContext) {
    let (fixture, visual) = setup(cx, TopBarPlatform::Linux, false);
    let free = free_space_point(visual);
    assert!(!double_click_full(visual, free));
    assert_eq!(fixture.drag_count.get(), 0);
    assert_eq!(
        *fixture.double_clicks.borrow(),
        vec![TopBarDoubleClickAction::ZoomWindow]
    );
}

#[gpui::test]
fn b71_b2_double_click_on_thread_title_does_not_drag_or_maximize(cx: &mut TestAppContext) {
    for platform in [
        TopBarPlatform::Windows,
        TopBarPlatform::MacOs,
        TopBarPlatform::Linux,
    ] {
        let (fixture, visual) = setup(cx, platform, false);
        let title = visual
            .debug_bounds(TOP_BAR_THREAD_TITLE_ID)
            .expect("thread title bounds");
        mouse_down(visual, title.center(), TOP_BAR_DOUBLE_CLICK_COUNT);
        assert_eq!(fixture.drag_count.get(), 0, "{platform:?}");
        assert!(fixture.double_clicks.borrow().is_empty(), "{platform:?}");
    }
}

#[gpui::test]
fn b71_double_click_on_controls_does_not_drag_or_maximize(cx: &mut TestAppContext) {
    for platform in [TopBarPlatform::MacOs, TopBarPlatform::Linux] {
        for id in [SIDEBAR_TOGGLE_ID, WINDOW_MAXIMIZE_ID] {
            let (fixture, visual) = setup(cx, platform, false);
            let bounds = visual.debug_bounds(id).expect("control bounds");
            mouse_down(visual, bounds.center(), TOP_BAR_DOUBLE_CLICK_COUNT);
            assert_eq!(fixture.drag_count.get(), 0, "{platform:?} {id}");
            assert!(
                fixture.double_clicks.borrow().is_empty(),
                "{platform:?} {id}"
            );
        }
    }
}

#[gpui::test]
fn b71_double_click_with_overlay_open_does_not_dispatch_or_block(cx: &mut TestAppContext) {
    for platform in [
        TopBarPlatform::Windows,
        TopBarPlatform::MacOs,
        TopBarPlatform::Linux,
    ] {
        let (fixture, visual) = setup(cx, platform, true);
        let free = free_space_point(visual);
        let propagate = mouse_down(visual, free, TOP_BAR_DOUBLE_CLICK_COUNT);
        assert!(propagate, "{platform:?}");
        assert_eq!(fixture.drag_count.get(), 0, "{platform:?}");
        assert!(fixture.double_clicks.borrow().is_empty(), "{platform:?}");
    }
}

struct OccludeProbe {
    overlay_open: bool,
    drag_hovered: Rc<Cell<bool>>,
}

impl Render for OccludeProbe {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::light();
        let hovered = Rc::clone(&self.drag_hovered);
        let content = render_top_bar_content(
            &theme,
            &TopBarContent {
                project_title: Some("Alpha".to_string()),
                thread_title: Some("Fix header".to_string()),
            },
            self.overlay_open,
        );
        div()
            .id("drag-probe")
            .debug_selector(|| "drag-probe".to_string())
            .w_full()
            .h(px(36.0))
            .on_hover(move |is_hovered, _, _| hovered.set(*is_hovered))
            .child(content)
    }
}

#[gpui::test]
fn g8_thread_title_occludes_drag_area_only_when_overlay_is_closed(cx: &mut TestAppContext) {
    let drag_hovered = Rc::new(Cell::new(false));
    let probe_hovered = Rc::clone(&drag_hovered);
    let (_view, visual) = cx.add_window_view(move |_w, _cx| OccludeProbe {
        overlay_open: false,
        drag_hovered: probe_hovered,
    });
    support::activate(visual);
    support::draw(visual);
    let title = visual
        .debug_bounds(TOP_BAR_THREAD_TITLE_ID)
        .expect("thread title bounds");
    let drag = visual.debug_bounds("drag-probe").expect("drag probe");
    let free = point(drag.right() - px(FREE_SPACE_INSET), drag.center().y);
    visual.simulate_mouse_move(free, None::<MouseButton>, Modifiers::none());
    support::draw(visual);
    assert!(drag_hovered.get(), "free space must hover drag area");
    visual.simulate_mouse_move(title.center(), None::<MouseButton>, Modifiers::none());
    support::draw(visual);
    assert!(
        !drag_hovered.get(),
        "thread title must occlude drag area when overlay is closed"
    );
}

#[gpui::test]
fn g4_press_on_thread_title_closes_open_sidebar_overlay(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "top-bar-overlay-title", |_| {});
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow::plain(THREAD_ID, PROJECT_ID, "Release plan")].into(),
    };
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
        view.apply_catalog_data(catalog, cx);
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    visual.simulate_resize(size(px(500.0), px(640.0)));
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.toggle_sidebar(window, cx);
    });
    support::draw(&mut visual);
    assert!(with_main_view(&mut visual, window, |view, _, _| {
        view.sidebar_frame().overlay_open()
    }));
    let title = visual
        .debug_bounds(TOP_BAR_THREAD_TITLE_ID)
        .expect("thread title");
    visual.simulate_click(title.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(!with_main_view(&mut visual, window, |view, _, _| {
        view.sidebar_frame().overlay_open()
    }));
    // With overlay closed, double-clicking the title must stop propagation and never zoom.
    let propagate = mouse_down(&mut visual, title.center(), TOP_BAR_DOUBLE_CLICK_COUNT);
    assert!(!propagate);
}

#[gpui::test]
#[should_panic(expected = "not implemented")]
fn g8_apply_top_bar_double_click_invokes_zoom_on_linux_action(cx: &mut TestAppContext) {
    let (_fixture, visual) = setup(cx, TopBarPlatform::Linux, false);
    visual.update(|window, _| {
        apply_top_bar_double_click(TopBarDoubleClickAction::SystemHandled, window);
        apply_top_bar_double_click(TopBarDoubleClickAction::MacOsTitlebarAction, window);
        apply_top_bar_double_click(TopBarDoubleClickAction::ZoomWindow, window);
    });
}

struct MainActionsHarness {
    minimize: FocusHandle,
    maximize: FocusHandle,
    close: FocusHandle,
}

impl Render for MainActionsHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::light();
        let focus = TopBarFocus {
            minimize: &self.minimize,
            maximize: &self.maximize,
            close: &self.close,
            origin: FocusOrigin::Pointer,
        };
        let content = TopBarContent {
            project_title: Some("Alpha".to_string()),
            thread_title: Some("Fix header".to_string()),
        };
        div().size_full().child(render_top_bar_for_platform(
            TopBarPlatform::Linux,
            &theme,
            true,
            &focus,
            div().w(px(TOGGLE_WIDTH)).h_full(),
            TopBarMiddle {
                content: &content,
                title_slot: None,
            },
            main_window_top_bar_actions(false, Rc::new(Cell::new(TopBarDragState::new()))),
        ))
    }
}

#[gpui::test]
#[should_panic(expected = "not implemented")]
fn h3c_main_window_actions_double_click_press_reaches_zoom(cx: &mut TestAppContext) {
    let minimize = cx.update(|cx| cx.focus_handle().tab_stop(true));
    let maximize = cx.update(|cx| cx.focus_handle().tab_stop(true));
    let close = cx.update(|cx| cx.focus_handle().tab_stop(true));
    let (_view, visual) = cx.add_window_view(move |_w, _cx| MainActionsHarness {
        minimize,
        maximize,
        close,
    });
    support::activate(visual);
    support::draw(visual);
    let free = free_space_point(visual);
    let _ = mouse_down(visual, free, TOP_BAR_DOUBLE_CLICK_COUNT);
}

#[gpui::test]
#[cfg_attr(target_os = "linux", should_panic(expected = "not implemented"))]
fn h3c_main_window_free_space_double_click_routes_to_platform_action(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "top-bar-main-dblclick", |_| {});
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow::plain(THREAD_ID, PROJECT_ID, "Release plan")].into(),
    };
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
        view.apply_catalog_data(catalog, cx);
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    support::draw(&mut visual);
    let free = free_space_point(&mut visual);
    let propagate = mouse_down(&mut visual, free, TOP_BAR_DOUBLE_CLICK_COUNT);
    assert_eq!(propagate, cfg!(target_os = "windows"));
}

fn double_click_full(cx: &mut VisualTestContext, position: Point<Pixels>) -> bool {
    for count in [SINGLE_CLICK_COUNT, TOP_BAR_DOUBLE_CLICK_COUNT] {
        let down = MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count: count,
            first_mouse: false,
        };
        let propagate = cx
            .update(|window, cx| window.dispatch_event(PlatformInput::MouseDown(down), cx))
            .propagate;
        let up = MouseUpEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count: count,
        };
        let _ = cx.update(|window, cx| window.dispatch_event(PlatformInput::MouseUp(up), cx));
        cx.run_until_parked();
        if count == TOP_BAR_DOUBLE_CLICK_COUNT {
            return propagate;
        }
    }
    true
}

#[gpui::test]
fn b71_both_drag_strips_double_click_dispatch_maximize(cx: &mut TestAppContext) {
    let (fixture, visual) = setup(cx, TopBarPlatform::Linux, false);
    let project_drag = visual
        .debug_bounds(TOP_BAR_PROJECT_DRAG_ID)
        .expect("project drag strip");
    let free_drag = visual
        .debug_bounds(TOP_BAR_FREE_DRAG_ID)
        .expect("free drag strip");
    assert!(!mouse_down(
        visual,
        project_drag.center(),
        TOP_BAR_DOUBLE_CLICK_COUNT
    ));
    assert!(!mouse_down(
        visual,
        free_drag.center(),
        TOP_BAR_DOUBLE_CLICK_COUNT
    ));
    assert_eq!(
        *fixture.double_clicks.borrow(),
        vec![
            TopBarDoubleClickAction::ZoomWindow,
            TopBarDoubleClickAction::ZoomWindow,
        ]
    );
}

#[gpui::test]
fn b71_b2_title_double_click_renames_without_maximizing(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "top-bar-title-rename-no-zoom", |_| {});
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow::plain(THREAD_ID, PROJECT_ID, "Release plan")].into(),
    };
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
        view.apply_catalog_data(catalog, cx);
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    support::draw(&mut visual);
    let title = visual
        .debug_bounds(TOP_BAR_THREAD_TITLE_ID)
        .expect("thread title");
    let propagate = double_click_full(&mut visual, title.center());
    support::draw(&mut visual);
    assert!(!propagate, "title double click must stop propagation");
    assert!(with_main_view(&mut visual, window, |view, _, _| {
        view.is_thread_rename_open()
    }));
}
