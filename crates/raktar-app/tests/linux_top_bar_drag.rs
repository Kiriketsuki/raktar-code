mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Context, FocusHandle, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput,
    TestAppContext, Window, div, point, px,
};
use raktar_app::control_look_rule::FocusOrigin;
use raktar_app::route_view::TopBarContent;
use raktar_app::theme::Theme;
use raktar_app::top_bar::{
    TOP_BAR_FREE_DRAG_ID, TopBarActions, TopBarFocus, TopBarMiddle, render_top_bar_for_platform,
    top_bar_drag_watcher,
};
use raktar_app::top_bar_rule::{TopBarDoubleClickAction, TopBarDragState, TopBarPlatform};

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
