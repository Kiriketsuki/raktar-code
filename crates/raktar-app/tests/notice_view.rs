mod support;
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};
use raktar_app::notice_view::{NoticeHost, StandingNoticeView};
use raktar_app::notices::{Notice, NoticeKind};
use raktar_app::theme::{NOTICE_MAX_WIDTH, TOP_BAR_HEIGHT};
use std::time::Duration;
fn push(host: &Entity<NoticeHost>, cx: &mut VisualTestContext, notice: Notice) {
    host.update_in(cx, |host, window, cx| host.push(notice, window, cx));
}
fn count(host: &Entity<NoticeHost>, cx: &VisualTestContext) -> usize {
    host.read_with(cx, |host, _| host.notices().len())
}
fn advance(cx: &mut VisualTestContext, seconds: u64) {
    cx.executor().advance_clock(Duration::from_secs(seconds));
    cx.run_until_parked();
}
#[gpui::test]
fn b49_notice_view_places_three_newest_and_close_control_closes(cx: &mut TestAppContext) {
    let (host, cx) = cx.add_window_view(|window, cx| NoticeHost::new(window, cx));
    support::activate(cx);
    for (id, text) in [
        ("n1", "one"),
        ("n2", "two"),
        ("n3", "three"),
        ("n4", "four"),
    ] {
        push(&host, cx, Notice::timed(id, NoticeKind::Info, text));
    }
    support::draw(cx);
    let bounds = cx.debug_bounds("notice-host").expect("notice host");
    assert!(bounds.size.width <= px(NOTICE_MAX_WIDTH));
    assert!(bounds.origin.y >= px(TOP_BAR_HEIGHT) && bounds.right() > px(1800.0));
    let first = cx.debug_bounds("notice-item-0").expect("first notice");
    let second = cx.debug_bounds("notice-item-1").expect("second notice");
    let third = cx.debug_bounds("notice-item-2").expect("third notice");
    assert!(first.origin.y < second.origin.y && second.origin.y < third.origin.y);
    assert!(cx.debug_bounds("notice-item-3").is_none());
    let tree = support::a11y_tree(cx);
    assert!(tree.contains("\"label\": \"four\"") && tree.contains("\"label\": \"Close notice\""));
    let close = cx.debug_bounds("notice-close-0").expect("close control");
    cx.simulate_click(close.center(), Modifiers::none());
    assert_eq!(count(&host, cx), 2);
}
#[gpui::test]
fn b50_notice_view_pauses_under_pointer_focus_and_inactive_window(cx: &mut TestAppContext) {
    let (host, cx) = cx.add_window_view(|window, cx| NoticeHost::new(window, cx));
    support::activate(cx);
    push(&host, cx, Notice::timed("n1", NoticeKind::Info, "first"));
    support::draw(cx);
    let bounds = cx.debug_bounds("notice-item-0").expect("notice");
    cx.simulate_mouse_move(bounds.center(), None::<MouseButton>, Modifiers::none());
    advance(cx, 10);
    assert_eq!(count(&host, cx), 1);
    cx.simulate_mouse_move(
        point(px(1.0), px(1.0)),
        None::<MouseButton>,
        Modifiers::none(),
    );
    advance(cx, 5);
    assert_eq!(count(&host, cx), 0);
    push(&host, cx, Notice::timed("n2", NoticeKind::Info, "second"));
    support::draw(cx);
    cx.update(|window, cx| window.focus_next(cx));
    support::draw(cx);
    advance(cx, 10);
    assert_eq!(count(&host, cx), 1);
    cx.update(|window, cx| window.blur(cx));
    support::draw(cx);
    advance(cx, 5);
    assert_eq!(count(&host, cx), 0);
    push(&host, cx, Notice::timed("n3", NoticeKind::Info, "third"));
    support::draw(cx);
    cx.deactivate_window();
    advance(cx, 10);
    assert_eq!(count(&host, cx), 1);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    advance(cx, 5);
    assert_eq!(count(&host, cx), 0);
}
#[gpui::test]
fn b54_standing_notice_has_no_time_limit_or_close_control(cx: &mut TestAppContext) {
    let (_view, cx) =
        cx.add_window_view(|_window, _cx| StandingNoticeView::new(NoticeKind::Error, "still here"));
    support::activate(cx);
    let tree = support::a11y_tree(cx);
    assert!(tree.contains("\"label\": \"still here\""));
    assert!(tree.contains("\"role\": \"Alert\"") && !tree.contains("Close notice"));
    advance(cx, 10);
    assert!(support::a11y_tree(cx).contains("\"label\": \"still here\""));
}
