mod support;

use support::composer::*;
use support::stop::*;

use gpui::{
    Bounds, Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px,
};

#[gpui::test]
fn b47_failed_notice_keeps_first_visible_row_when_closed_by_person_and_next_run(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-keeps-place", long_items());
    let scroll_at = point(px(600.0), px(300.0));
    visual.simulate_mouse_move(scroll_at, None::<MouseButton>, Modifiers::default());
    support::draw(&mut visual);
    visual.simulate_event(ScrollEvent {
        position: scroll_at,
        delta: ScrollDelta::Lines(point(0.0, 20.0)),
        ..Default::default()
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection(
        &mut visual,
        window,
        projection(RUN_ID, "failed", long_items()),
    );
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let with_notice = visual.debug_bounds(selector).expect("row with notice");
    assert!((with_notice.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
    click_selector(&mut visual, "run-failure-notice-close");
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_none());
    let without_notice = visual.debug_bounds(selector).expect("row after notice");
    assert!((without_notice.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
    apply_catalog(&mut visual, window, catalog("r2", "failed"));
    apply_projection(
        &mut visual,
        window,
        projection("r2", "failed", long_items()),
    );
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let second_notice = visual
        .debug_bounds(selector)
        .expect("row with second notice");
    assert!((second_notice.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
    apply_catalog(&mut visual, window, catalog("r3", "preparing"));
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_none());
    let after_new_run = visual.debug_bounds(selector).expect("row after next run");
    assert!((after_new_run.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
}

#[gpui::test]
fn b47_notice_at_upper_end_close_cannot_scroll_back_and_rows_move(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-upper-end", long_items());
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection(
        &mut visual,
        window,
        projection(RUN_ID, "failed", long_items()),
    );
    draw_settled(&mut visual);
    let notice = visual
        .debug_bounds("run-failure-notice")
        .expect("notice at live end");
    let scroll_at = point(px(600.0), px(300.0));
    visual.simulate_mouse_move(scroll_at, None::<MouseButton>, Modifiers::default());
    support::draw(&mut visual);
    visual.simulate_event(ScrollEvent {
        position: scroll_at,
        delta: ScrollDelta::Lines(point(0.0, 300.0)),
        ..Default::default()
    });
    draw_settled(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    click_selector(&mut visual, "run-failure-notice-close");
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_none());
    let after = visual
        .debug_bounds(selector)
        .expect("row at upper end after close");
    let moved = before.origin.y.as_f32() - after.origin.y.as_f32();
    // At the upper end the list cannot scroll back, so the rows move up.
    assert!(
        (moved - notice.size.height.as_f32()).abs() < 1.0,
        "rows move by the notice height at the upper end: moved={moved} notice={:?}",
        notice.size.height
    );
}

#[gpui::test]
fn b47_notice_at_live_end_keeps_last_row_above_composer(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-live-end", long_items());
    assert!(visual.debug_bounds("timeline-row-m20").is_some());
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection(
        &mut visual,
        window,
        projection(RUN_ID, "failed", long_items()),
    );
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let field = visual.debug_bounds("text-field").expect("composer field");
    let last = visual
        .debug_bounds("timeline-row-m20")
        .expect("last row with notice");
    assert!(last.origin.y.as_f32() + last.size.height.as_f32() <= field.origin.y.as_f32() + 0.5);
    click_selector(&mut visual, "run-failure-notice-close");
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_none());
    let last = visual
        .debug_bounds("timeline-row-m20")
        .expect("last row after notice");
    assert!(last.origin.y.as_f32() + last.size.height.as_f32() <= field.origin.y.as_f32() + 0.5);
}

/// The height of the notice has a half pixel and the kept offset is a whole
/// pixel, so the first return can move a row by half a pixel.
const PLACE_TOLERANCE: f32 = 1.0;
/// Returns after the first one keep the same whole offset, so nothing adds up.
const DRIFT_TOLERANCE: f32 = 0.1;
const VISIT_ROUNDS: usize = 10;
const SWITCH_ROUNDS: usize = 3;

/// Checks one return against the first place and against the first return.
fn assert_kept_place(
    visual: &mut VisualTestContext,
    selector: &'static str,
    before: Bounds<Pixels>,
    first_return: &mut Option<f32>,
    values: &str,
) {
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let now = place_values(visual, selector);
    let after = visual.debug_bounds(selector).expect("row after return");
    let after = after.origin.y.as_f32();
    assert!(
        (after - before.origin.y.as_f32()).abs() <= PLACE_TOLERANCE,
        "the row left its place: {selector} {values}, after: {now}"
    );
    let first = *first_return.get_or_insert(after);
    assert!(
        (after - first).abs() < DRIFT_TOLERANCE,
        "the row drifts: {selector} first return: {first}, {values}, after: {now}"
    );
}

/// The values of one kept place check, so that a red run tells more.
fn place_values(visual: &mut VisualTestContext, selector: &'static str) -> String {
    let notice = visual
        .debug_bounds("run-failure-notice")
        .map(|bounds| (bounds.origin.y, bounds.size.height));
    let field = visual
        .debug_bounds("text-field")
        .map(|bounds| bounds.origin.y);
    let row = visual.debug_bounds(selector).map(|bounds| bounds.origin.y);
    format!("row={row:?} notice={notice:?} field={field:?}")
}

#[gpui::test]
fn y2_failed_notice_keeps_place_after_ten_visits(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-visit-place", long_items());
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection(
        &mut visual,
        window,
        projection(RUN_ID, "failed", long_items()),
    );
    draw_settled(&mut visual);
    scroll_to_middle(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    let values_before = place_values(&mut visual, selector);
    let mut first_return = None;
    for round in 0..VISIT_ROUNDS {
        open_route_only(&mut visual, window, OTHER_THREAD_ID);
        draw_settled(&mut visual);
        open_route_only(&mut visual, window, THREAD_ID);
        let values_no_data = place_values(&mut visual, selector);
        apply_projection(
            &mut visual,
            window,
            projection(RUN_ID, "failed", long_items()),
        );
        draw_settled(&mut visual);
        let values = format!("round={round} before: {values_before}, no data: {values_no_data}");
        assert_kept_place(&mut visual, selector, before, &mut first_return, &values);
    }
}

#[gpui::test]
fn y2_failed_thread_to_failed_thread_and_back_keeps_place(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-switch-place", long_items());
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection(
        &mut visual,
        window,
        projection(RUN_ID, "failed", long_items()),
    );
    draw_settled(&mut visual);
    scroll_to_middle(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    let values_before = place_values(&mut visual, selector);
    apply_catalog(&mut visual, window, failed_threads_catalog());
    draw_settled(&mut visual);
    let mut first_return = None;
    for round in 0..SWITCH_ROUNDS {
        open_route_only(&mut visual, window, OTHER_THREAD_ID);
        draw_settled(&mut visual);
        assert!(visual.debug_bounds("run-failure-notice").is_some());
        open_route_only(&mut visual, window, THREAD_ID);
        let values_no_data = place_values(&mut visual, selector);
        apply_projection(
            &mut visual,
            window,
            projection(RUN_ID, "failed", long_items()),
        );
        draw_settled(&mut visual);
        let values = format!("round={round} before: {values_before}, no data: {values_no_data}");
        assert_kept_place(&mut visual, selector, before, &mut first_return, &values);
    }
}

#[gpui::test]
fn y2_thread_fails_while_open_keeps_first_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-fails-open", long_items());
    scroll_to_middle(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection(
        &mut visual,
        window,
        projection(RUN_ID, "failed", long_items()),
    );
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let after = visual.debug_bounds(selector).expect("row after failure");
    assert!((after.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
}

#[gpui::test]
fn y4_notice_catalog_then_thread_no_draw_keeps_first_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-no-draw-catalog", long_items());
    scroll_to_middle(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    apply_catalog_now(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection_now(&mut visual, window, failure_projection());
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let after = visual
        .debug_bounds(selector)
        .expect("row after no-draw catalog order");
    assert!((after.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
}

#[gpui::test]
fn y4_notice_thread_then_catalog_no_draw_keeps_first_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-no-draw-thread", long_items());
    scroll_to_middle(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    apply_projection_now(&mut visual, window, failure_projection());
    apply_catalog_now(&mut visual, window, catalog(RUN_ID, "failed"));
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let after = visual
        .debug_bounds(selector)
        .expect("row after no-draw thread order");
    assert!((after.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
}

#[gpui::test]
fn y4_notice_third_update_before_draw_keeps_first_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-no-draw-third", long_items());
    scroll_to_middle(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    apply_catalog_now(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection_now(&mut visual, window, failure_projection());
    apply_catalog_now(&mut visual, window, catalog(RUN_ID, "failed"));
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let after = visual
        .debug_bounds(selector)
        .expect("row after no-draw third update");
    assert!((after.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
}
