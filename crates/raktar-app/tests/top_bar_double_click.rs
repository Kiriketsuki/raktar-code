mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Context, FocusHandle, Modifiers, MouseButton, MouseDownEvent, Pixels, PlatformInput, Point,
    TestAppContext, VisualTestContext, Window, div, point, px,
};
use raktar_app::control_look_rule::FocusOrigin;
use raktar_app::route_view::TopBarContent;
use raktar_app::theme::Theme;
use raktar_app::top_bar::{
    TOP_BAR_THREAD_TITLE_ID, TopBarActions, TopBarFocus, render_top_bar_content,
    render_top_bar_for_platform,
};
use raktar_app::top_bar_rule::{
    TOP_BAR_DOUBLE_CLICK_COUNT, TopBarDoubleClickAction, TopBarPlatform,
};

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
        let content = render_top_bar_content(
            &theme,
            &TopBarContent {
                project_title: Some("Alpha".to_string()),
                thread_title: Some("Fix header".to_string()),
            },
        );
        let drag_count = Rc::clone(&self.drag_count);
        let double_clicks = Rc::clone(&self.double_clicks);
        let actions = TopBarActions {
            overlay_open: self.overlay_open,
            drag_press: move |_: &mut Window| drag_count.set(drag_count.get().saturating_add(1)),
            double_click: move |action, _: &mut Window| double_clicks.borrow_mut().push(action),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(render_top_bar_for_platform(
                self.platform,
                &theme,
                true,
                &focus,
                leading,
                content,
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
    for platform in [
        TopBarPlatform::Windows,
        TopBarPlatform::MacOs,
        TopBarPlatform::Linux,
    ] {
        let (fixture, visual) = setup(cx, platform, false);
        let free = free_space_point(visual);
        let propagate = mouse_down(visual, free, SINGLE_CLICK_COUNT);
        assert!(propagate, "{platform:?}");
        assert_eq!(fixture.drag_count.get(), 1, "{platform:?}");
        assert!(fixture.double_clicks.borrow().is_empty(), "{platform:?}");
    }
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
