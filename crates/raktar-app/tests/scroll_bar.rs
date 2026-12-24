mod support;

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Context, Entity, ListAlignment, ListState, Modifiers, MouseButton, MouseDownEvent, ScrollDelta,
    ScrollEvent, ScrollHandle, TestAppContext, VisualTestContext, div, list, point, px, size,
};
use raktar_app::scroll_bar_view::{ScrollBarView, ScrollSource};

struct Harness {
    scroll: ScrollHandle,
    bar: Entity<ScrollBarView>,
    clicks: Rc<Cell<usize>>,
    frames: Rc<Cell<usize>>,
    height: f32,
}

impl Harness {
    fn new(cx: &mut Context<Self>, height: f32) -> Self {
        let scroll = ScrollHandle::new();
        let bar = ScrollBarView::spawn(
            ScrollSource::Handle(scroll.clone()),
            "scroll-bar-test",
            cx.entity_id(),
            cx,
        );
        Self {
            scroll,
            bar,
            clicks: Rc::new(Cell::new(0)),
            frames: Rc::new(Cell::new(0)),
            height,
        }
    }
}

impl Render for Harness {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        let clicks = self.clicks.clone();
        let frames = self.frames.clone();
        frames.set(frames.get() + 1);
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("bar-content-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, _, _| {
                        clicks.set(clicks.get() + 1);
                    })
                    .child(div().w_full().h(px(self.height))),
            )
            .child(self.bar.clone())
    }
}

fn settle(cx: &mut VisualTestContext) -> usize {
    support::draw(cx);
    let mut draws = 1;
    for _ in 0..8 {
        cx.run_until_parked();
        let next = cx.update(|window, cx| window.simulate_next_frame(cx));
        if next == 0 {
            break;
        }
        support::draw(cx);
        draws += 1;
    }
    cx.run_until_parked();
    draws
}

fn active_bar(cx: &mut TestAppContext, height: f32) -> (Entity<Harness>, &mut VisualTestContext) {
    let (view, visual) = cx.add_window_view(|_, cx| Harness::new(cx, height));
    visual.simulate_resize(size(px(240.0), px(300.0)));
    visual.update(|window, _| window.activate_window());
    settle(visual);
    (view, visual)
}

#[gpui::test]
fn b66_bar_shows_only_with_more_content_and_has_role(cx: &mut TestAppContext) {
    let (view, visual) = active_bar(cx, 150.0);
    assert!(visual.debug_bounds("scroll-bar-test").is_none());
    view.update(visual, |view, cx| {
        view.height = 10_000.0;
        cx.notify();
    });
    settle(visual);
    let hit = visual.debug_bounds("scroll-bar-test").expect("bar");
    let thumb = visual.debug_bounds("scroll-bar-test-thumb").expect("thumb");
    assert_eq!(
        (hit.size.width.as_f32(), thumb.size.width.as_f32()),
        (16.0, 6.0)
    );
    assert!(thumb.size.height.as_f32() >= 24.0);
    let tree = support::a11y_tree(visual);
    assert!(tree.contains("\"role\": \"ScrollBar\""));
    let focused = visual.update(|window, cx| {
        window.focus_next(cx);
        window.focused(cx)
    });
    assert!(focused.is_none());
}

#[gpui::test]
fn b66_first_frame_shows_bar_without_another_manual_draw(cx: &mut TestAppContext) {
    let (view, visual) = cx.add_window_view(|_, cx| Harness::new(cx, 10_000.0));
    visual.simulate_resize(size(px(240.0), px(300.0)));
    visual.update(|window, _| window.activate_window());
    let draws = settle(visual);
    assert!(visual.debug_bounds("scroll-bar-test").is_some());
    assert!(draws >= 2);
    assert!(view.read_with(visual, |view, _| view.frames.get()) >= 2);
}

#[gpui::test]
fn b66_content_growth_and_shorter_content_update_the_bar(cx: &mut TestAppContext) {
    let (view, visual) = active_bar(cx, 1_000.0);
    let before = visual.debug_bounds("scroll-bar-test-thumb").expect("thumb");
    view.update(visual, |view, cx| {
        view.height = 10_000.0;
        cx.notify();
    });
    settle(visual);
    let grown = visual.debug_bounds("scroll-bar-test-thumb").expect("thumb");
    assert!(grown.size.height < before.size.height);
    view.update(visual, |view, cx| {
        view.height = 150.0;
        cx.notify();
    });
    settle(visual);
    assert!(visual.debug_bounds("scroll-bar-test").is_none());
}

#[gpui::test]
fn b66_lower_window_updates_the_bar(cx: &mut TestAppContext) {
    let (_view, visual) = active_bar(cx, 1_000.0);
    let hit = visual.debug_bounds("scroll-bar-test").expect("bar");
    let thumb = visual.debug_bounds("scroll-bar-test-thumb").expect("thumb");
    visual.simulate_resize(size(px(240.0), px(120.0)));
    settle(visual);
    let lower = visual.debug_bounds("scroll-bar-test").expect("bar");
    let lower_thumb = visual.debug_bounds("scroll-bar-test-thumb").expect("thumb");
    assert!(lower.size.height < hit.size.height);
    assert!(lower_thumb.size.height < thumb.size.height);
}

#[gpui::test]
fn b66_view_at_rest_draws_no_more_frames(cx: &mut TestAppContext) {
    let (view, visual) = active_bar(cx, 1_000.0);
    view.update(visual, |view, _| view.frames.set(0));
    let draws = settle(visual);
    assert_eq!(draws, 1);
    assert!(view.read_with(visual, |view, _| view.frames.get()) <= 1);
}

#[gpui::test]
fn b66_drag_moves_the_thumb_and_does_not_press_content(cx: &mut TestAppContext) {
    let (view, visual) = active_bar(cx, 10_000.0);
    let thumb = visual.debug_bounds("scroll-bar-test-thumb").expect("thumb");
    let start = view.read_with(visual, |view, _| view.scroll.offset());
    visual.simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(visual);
    assert_eq!(
        start,
        view.read_with(visual, |view, _| view.scroll.offset())
    );
    let target = point(thumb.center().x, thumb.center().y + px(60.0));
    visual.simulate_mouse_move(target, Some(MouseButton::Left), Modifiers::none());
    settle(visual);
    assert!(view.read_with(visual, |view, _| view.scroll.offset()).y < start.y);
    let moved = visual.debug_bounds("scroll-bar-test-thumb").expect("thumb");
    assert!(moved.origin.y > thumb.origin.y);
    visual.simulate_mouse_up(
        point(px(600.0), px(600.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(visual);
    assert!(!view.read_with(visual, |view, cx| view.bar.read(cx).is_dragging()));
    assert_eq!(view.read_with(visual, |view, _| view.clicks.get()), 0);
}

#[gpui::test]
fn b66_track_press_and_focus_loss_leave_no_drag_state(cx: &mut TestAppContext) {
    let (view, visual) = active_bar(cx, 10_000.0);
    let hit = visual.debug_bounds("scroll-bar-test").expect("bar");
    visual.simulate_mouse_down(
        point(hit.center().x, hit.bottom() - px(2.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(visual);
    assert!(view.read_with(visual, |view, cx| view.bar.read(cx).is_dragging()));
    assert!(view.read_with(visual, |view, _| view.scroll.offset()).y < px(-100.0));
    visual.deactivate_window();
    settle(visual);
    assert!(!view.read_with(visual, |view, cx| view.bar.read(cx).is_dragging()));
    visual.simulate_mouse_up(hit.center(), MouseButton::Left, Modifiers::none());
    settle(visual);
    assert!(!view.read_with(visual, |view, cx| view.bar.read(cx).is_dragging()));
    assert_eq!(view.read_with(visual, |view, _| view.clicks.get()), 0);
}

#[gpui::test]
fn b66_wheel_over_thumb_and_track_scrolls_the_part(cx: &mut TestAppContext) {
    let (view, visual) = active_bar(cx, 10_000.0);
    let hit = visual.debug_bounds("scroll-bar-test").expect("bar");
    let thumb = visual.debug_bounds("scroll-bar-test-thumb").expect("thumb");
    let start = view.read_with(visual, |view, _| view.scroll.offset());
    let on_thumb = thumb.center();
    visual.simulate_mouse_move(on_thumb, None, Modifiers::none());
    visual.simulate_event(ScrollEvent {
        position: on_thumb,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
        ..Default::default()
    });
    settle(visual);
    let after_thumb = view.read_with(visual, |view, _| view.scroll.offset());
    assert!(
        after_thumb.y < start.y,
        "thumb wheel offset {:?} start {:?}",
        after_thumb,
        start
    );
    let moved_thumb = visual.debug_bounds("scroll-bar-test-thumb").expect("thumb");
    let on_track = point(hit.center().x, hit.bottom() - px(8.0));
    assert!(
        on_track.y > moved_thumb.bottom(),
        "track point {:?} thumb bottom {:?}",
        on_track.y,
        moved_thumb.bottom()
    );
    visual.simulate_mouse_move(on_track, None, Modifiers::none());
    visual.simulate_event(ScrollEvent {
        position: on_track,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
        ..Default::default()
    });
    settle(visual);
    let after_track = view.read_with(visual, |view, _| view.scroll.offset());
    assert!(
        after_track.y < after_thumb.y,
        "track wheel offset {:?} after_thumb {:?}",
        after_track,
        after_thumb
    );
}

struct ListHarness {
    list: ListState,
    bar: Entity<ScrollBarView>,
}

impl Render for ListHarness {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .w(px(240.0))
            .h(px(200.0))
            .child(
                list(self.list.clone(), |index, _, _| {
                    div()
                        .w_full()
                        .h(px(20.0 + (index % 5) as f32 * 17.0))
                        .into_any_element()
                })
                .size_full(),
            )
            .child(self.bar.clone())
    }
}

#[gpui::test]
fn b66_list_of_10000_rows_keeps_its_thumb_during_a_drag(cx: &mut TestAppContext) {
    let state =
        ListState::new(10_000, ListAlignment::Top, px(0.0)).with_uniform_item_height(px(40.0));
    let list_state = state.clone();
    let (view, visual) = cx.add_window_view(move |_, cx| {
        let bar = ScrollBarView::spawn(
            ScrollSource::List(list_state.clone()),
            "scroll-bar-list-test",
            cx.entity_id(),
            cx,
        );
        ListHarness {
            list: list_state,
            bar,
        }
    });
    visual.update(|window, _| window.activate_window());
    settle(visual);
    let thumb = visual
        .debug_bounds("scroll-bar-list-test-thumb")
        .expect("list thumb");
    assert!(thumb.size.height.as_f32() >= 24.0);
    let frozen = state.max_offset_for_scrollbar().y;
    visual.simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(visual);
    assert!(state.is_scrollbar_dragging());
    let target = point(thumb.center().x, thumb.center().y + px(50.0));
    visual.simulate_mouse_move(target, Some(MouseButton::Left), Modifiers::none());
    settle(visual);
    assert_eq!(state.max_offset_for_scrollbar().y, frozen);
    assert!(state.scroll_px_offset_for_scrollbar().y < px(0.0));
    visual.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
    settle(visual);
    assert!(!state.is_scrollbar_dragging());
    assert!(!view.read_with(visual, |view, cx| view.bar.read(cx).is_dragging()));
}
