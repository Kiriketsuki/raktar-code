use std::sync::Arc;

use gpui::{
    Entity, KeyUpEvent, Keystroke, ListOffset, Modifiers, Pixels, Point, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, point, px, size,
};
use raktar_client::ThreadPhase;
use serde_json::{Value, json};

use crate::route_view::ThreadData;
use crate::timeline_view::TimelineView;

const PIXEL_TOLERANCE: f32 = 1.0;
const SCROLL_OFFSET_EPSILON: f32 = 0.1;
const REASON_BOX_MAX_HEIGHT: f32 = 160.0;
const DRAW_PASSES: usize = 3;
const MAX_WAIT_PASSES: usize = 8;
const WINDOW_WIDTH: f32 = 800.0;
const WINDOW_HEIGHT: f32 = 500.0;
const THREAD_ID: &str = "t1";
const RUN_ID: &str = "r1";
const REQUEST_ID: &str = "req-1";
const ITEM_ID: &str = "request:req-1";
const KIND_COMMAND: &str = "command";
const STATUS_WAITING: &str = "waiting";
const SAMPLE_DETAIL: &str = "cargo test";
const SAMPLE_TIME: &str = "t";
const LATE_REASON_TEXT: &str = "Late reason from change event";
const BLANK_REASON_TEXT: &str = "   \n\t ";
const REASON_LINES: usize = 50;
const MESSAGES_BEFORE_CARD: usize = 20;
const CARD_INDEX: usize = 20;
const CARD_ORDINAL: u64 = 21;
const LAST_MESSAGE_ORDINAL: u64 = 41;
const TOTAL_MIDDLE_ENTRIES: usize = 41;
const TAIL_MESSAGES: u64 = 30;
const TAIL_CARD_ORDINAL: u64 = 31;
const TAIL_CARD_INDEX: usize = 30;
const TOTAL_TAIL_ENTRIES: usize = 31;
const SCROLLED_UP_ITEM_IX: usize = 2;
const SCROLLED_DISTANCE: f32 = 200.0;
const WHEEL_INSET_X: f32 = 24.0;
const WHEEL_STEP_DOWN: f32 = -80.0;
const FIRST_REVISION: u64 = 1;
const SECOND_REVISION: u64 = 2;
const THIRD_REVISION: u64 = 3;
const EIGHT_LINES: usize = 8;
const INITIAL_OFFSET_ZERO: f32 = 0.0;

const SELECTOR_REASON_BOX: &str = "timeline-approval-reason-req-1";
const SELECTOR_REASON_LABEL: &str = "timeline-approval-reason-label-req-1";
const SELECTOR_REASON_HINT: &str = "timeline-approval-reason-hint-req-1";
const SELECTOR_REASON_BAR: &str = "scroll-bar-approval-reason-request:req-1";
const SELECTOR_APPROVE: &str = "timeline-approval-approve-req-1";
const SELECTOR_DECLINE: &str = "timeline-approval-decline-req-1";
const FOCUS_KEY_REASON: &str = "scroll-reason:request:req-1";
const KEY_HOME: &str = "home";
const KEY_PAGE_DOWN: &str = "pagedown";
const KEY_END: &str = "end";

fn open_view(cx: &mut TestAppContext) -> (Entity<TimelineView>, &mut VisualTestContext) {
    let (view, visual) = cx.add_window_view(|_, cx| TimelineView::new(cx));
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    draw(visual);
    (view, visual)
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }
}

fn set_thread(view: &Entity<TimelineView>, cx: &mut VisualTestContext, data: ThreadData) {
    view.update(cx, |view, cx| {
        view.set_thread_route(Some(THREAD_ID.to_string()), cx);
        view.apply_thread_data(Some(data), cx);
    });
    draw(cx);
}

fn apply_update(view: &Entity<TimelineView>, cx: &mut VisualTestContext, data: ThreadData) {
    view.update(cx, |view, cx| {
        view.apply_thread_data(Some(data), cx);
    });
    draw(cx);
}

fn wait_for_entries(view: &Entity<TimelineView>, visual: &mut VisualTestContext, count: usize) {
    for _ in 0..MAX_WAIT_PASSES {
        draw(visual);
        if view.read_with(visual, |view, _| view.entry_count) == count {
            return;
        }
    }
}

fn message_item(id: &str, ordinal: u64) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {"role": "user", "maker": "user", "text": "row", "created_at": SAMPLE_TIME},
        "updated_at": SAMPLE_TIME,
    })
}

fn approval_item(reason: Option<&str>, ordinal: u64) -> Value {
    json!({
        "item_id": ITEM_ID,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": "approval_request",
        "status": STATUS_WAITING,
        "body": {
            "request_id": REQUEST_ID,
            "kind": KIND_COMMAND,
            "detail": SAMPLE_DETAIL,
            "reason": reason,
            "paths_unknown": false,
            "started_at": SAMPLE_TIME,
        },
        "updated_at": SAMPLE_TIME,
    })
}

fn pending_request_with_reason(reason: Option<&str>) -> Value {
    let mut entry = json!({
        "request_id": REQUEST_ID,
        "kind": KIND_COMMAND,
        "state": "pending",
        "answer_state": "live",
        "created_at": SAMPLE_TIME,
    });
    if let (Some(text), Some(map)) = (reason, entry.as_object_mut()) {
        map.insert("reason".to_string(), json!(text));
    }
    entry
}

fn build_thread_with_pending(
    revision: u64,
    pending_reason: Option<&str>,
    items: Vec<Value>,
) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": THREAD_ID, "title": "Alpha"},
        "runs": [],
        "pending_requests": [pending_request_with_reason(pending_reason)],
        "items": items,
    });
    ThreadData {
        environment_id: None,
        thread_id: THREAD_ID.to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Alpha".to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn build_thread(revision: u64, items: Vec<Value>) -> ThreadData {
    build_thread_with_pending(revision, None, items)
}

fn single_card_thread(
    revision: u64,
    pending_reason: Option<&str>,
    body_reason: Option<&str>,
) -> ThreadData {
    build_thread_with_pending(
        revision,
        pending_reason,
        vec![approval_item(body_reason, 1)],
    )
}

fn reason_with_lines(count: usize) -> String {
    (1..=count)
        .map(|line| format!("Reason line {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn long_reason() -> String {
    reason_with_lines(REASON_LINES)
}

fn thread_with_card_in_middle(reason: &str) -> ThreadData {
    let mut items: Vec<Value> = (1..=MESSAGES_BEFORE_CARD as u64)
        .map(|index| message_item(&format!("u{index}"), index))
        .collect();
    items.push(approval_item(Some(reason), CARD_ORDINAL));
    for index in (CARD_ORDINAL + 1)..=LAST_MESSAGE_ORDINAL {
        items.push(message_item(&format!("u{index}"), index));
    }
    build_thread(FIRST_REVISION, items)
}

fn thread_with_tail_card(revision: u64, reason: Option<&str>) -> ThreadData {
    let mut items: Vec<Value> = (1..=TAIL_MESSAGES)
        .map(|index| message_item(&format!("u{index}"), index))
        .collect();
    items.push(approval_item(reason, TAIL_CARD_ORDINAL));
    build_thread(revision, items)
}

fn scroll_to_item(view: &Entity<TimelineView>, visual: &mut VisualTestContext, item_ix: usize) {
    view.update(visual, |view, cx| {
        view.model.person_scrolled(SCROLLED_DISTANCE);
        view.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(INITIAL_OFFSET_ZERO),
        });
        cx.notify();
    });
    draw(visual);
}

fn reason_metrics(view: &Entity<TimelineView>, visual: &VisualTestContext) -> (f32, f32) {
    view.read_with(visual, |view, _| {
        view.approval
            .scroll
            .borrow()
            .get(ITEM_ID)
            .and_then(|handles| handles.reason.as_ref())
            .map_or((0.0, 0.0), |handle| {
                (-handle.offset().y.as_f32(), handle.max_offset().y.as_f32())
            })
    })
}

fn timeline_place(
    view: &Entity<TimelineView>,
    visual: &VisualTestContext,
) -> (Point<Pixels>, usize, Pixels) {
    view.read_with(visual, |view, _| {
        let top = view.list.logical_scroll_top();
        (
            view.list.scroll_px_offset_for_scrollbar(),
            top.item_ix,
            top.offset_in_item,
        )
    })
}

fn wheel_over(visual: &mut VisualTestContext, position: Point<Pixels>, delta_y: f32) {
    visual.simulate_mouse_move(position, None, Modifiers::none());
    visual.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.0), px(delta_y))),
        ..Default::default()
    });
    draw(visual);
}

fn press_key(visual: &mut VisualTestContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).expect("keystroke");
    visual.simulate_keystrokes(key);
    visual.simulate_event(KeyUpEvent { keystroke });
    draw(visual);
}

fn a11y_tree(visual: &mut VisualTestContext) -> String {
    visual.simulate_accessibility_activation();
    draw(visual);
    visual
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default()
}

fn assert_logical_top_unchanged(before: ListOffset, after: ListOffset) {
    assert_eq!(
        before.item_ix, after.item_ix,
        "timeline item_ix jumped from {} to {}",
        before.item_ix, after.item_ix
    );
    let diff = (before.offset_in_item.as_f32() - after.offset_in_item.as_f32()).abs();
    assert!(
        diff < SCROLL_OFFSET_EPSILON,
        "timeline offset_in_item jumped from {} to {} (diff {diff})",
        before.offset_in_item.as_f32(),
        after.offset_in_item.as_f32()
    );
}

fn assert_reason_box_controls(visual: &mut VisualTestContext) -> gpui::Bounds<Pixels> {
    let box_bounds = visual
        .debug_bounds(SELECTOR_REASON_BOX)
        .expect("reason box bounds");
    let height = box_bounds.size.height.as_f32();
    assert!(
        height <= REASON_BOX_MAX_HEIGHT + PIXEL_TOLERANCE,
        "reason box height {height} exceeded {}",
        REASON_BOX_MAX_HEIGHT + PIXEL_TOLERANCE
    );
    assert!(
        visual.debug_bounds(SELECTOR_REASON_HINT).is_some(),
        "missing reason scroll hint"
    );
    assert!(
        visual.debug_bounds(SELECTOR_REASON_BAR).is_some(),
        "missing reason scroll bar"
    );
    assert!(
        visual.debug_bounds(SELECTOR_APPROVE).is_some(),
        "missing approve button"
    );
    assert!(
        visual.debug_bounds(SELECTOR_DECLINE).is_some(),
        "missing decline button"
    );
    box_bounds
}

fn assert_reason_keys_scroll(view: &Entity<TimelineView>, visual: &mut VisualTestContext) {
    let focus = view
        .read_with(visual, |view, _| {
            view.approval_focus_handle(FOCUS_KEY_REASON)
        })
        .expect("reason focus handle");
    assert!(focus.tab_stop, "reason box must be a tab stop");
    visual.update(|window, cx| window.focus(&focus, cx));
    draw(visual);
    press_key(visual, KEY_HOME);
    press_key(visual, KEY_PAGE_DOWN);
    let (paged, max_after_page) = reason_metrics(view, visual);
    assert!(
        paged > 0.0,
        "pagedown offset {paged} did not advance (max {max_after_page})"
    );
    press_key(visual, KEY_END);
    let (ended, max_after_end) = reason_metrics(view, visual);
    assert!(
        ended >= max_after_end - PIXEL_TOLERANCE,
        "end offset {ended} did not reach max {max_after_end}"
    );
}

#[gpui::test]
fn b4_b29_long_reason_wheel_and_keys_scroll_reason_box_not_timeline(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    visual.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    draw(visual);
    set_thread(&view, visual, thread_with_card_in_middle(&long_reason()));
    wait_for_entries(&view, visual, TOTAL_MIDDLE_ENTRIES);
    scroll_to_item(&view, visual, CARD_INDEX);
    let box_bounds = assert_reason_box_controls(visual);
    let timeline_before = timeline_place(&view, visual);
    let (reason_before, max_before) = reason_metrics(&view, visual);
    let over_reason = point(box_bounds.left() + px(WHEEL_INSET_X), box_bounds.center().y);
    wheel_over(visual, over_reason, WHEEL_STEP_DOWN);
    let (reason_after, max_after) = reason_metrics(&view, visual);
    assert!(
        reason_after > reason_before,
        "reason offset {reason_after} did not increase from {reason_before} (max {max_before} -> {max_after})"
    );
    let timeline_after = timeline_place(&view, visual);
    assert_eq!(
        timeline_after, timeline_before,
        "timeline scrolled from {timeline_before:?} to {timeline_after:?}"
    );
    assert_reason_keys_scroll(&view, visual);
}

#[gpui::test]
fn b1_b4_late_reason_by_projection_update_shows_without_timeline_jump(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    visual.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    draw(visual);
    set_thread(&view, visual, thread_with_tail_card(FIRST_REVISION, None));
    wait_for_entries(&view, visual, TOTAL_TAIL_ENTRIES);
    scroll_to_item(&view, visual, SCROLLED_UP_ITEM_IX);
    let top_before = view.read_with(visual, |view, _| view.list.logical_scroll_top());
    apply_update(
        &view,
        visual,
        thread_with_tail_card(SECOND_REVISION, Some(LATE_REASON_TEXT)),
    );
    let top_after = view.read_with(visual, |view, _| view.list.logical_scroll_top());
    assert_logical_top_unchanged(top_before, top_after);
    assert!(
        !view.read_with(visual, |view, _| view.model.follow().is_following()),
        "timeline re-enabled follow on late reason update"
    );
    scroll_to_item(&view, visual, TAIL_CARD_INDEX);
    assert!(
        visual.debug_bounds(SELECTOR_REASON_BOX).is_some(),
        "late reason box missing after scrolling to card"
    );
    let tree = a11y_tree(visual);
    assert!(
        tree.contains(LATE_REASON_TEXT),
        "late reason text missing from accessibility tree"
    );
}

fn assert_reason_box_cleared(view: &Entity<TimelineView>, visual: &mut VisualTestContext) {
    assert!(
        visual.debug_bounds(SELECTOR_REASON_BOX).is_none(),
        "blank reason must hide reason box"
    );
    assert!(
        visual.debug_bounds(SELECTOR_REASON_LABEL).is_none(),
        "blank reason must hide reason label"
    );
    assert!(
        visual.debug_bounds(SELECTOR_REASON_BAR).is_none(),
        "blank reason must remove reason scroll bar"
    );
    assert!(
        view.read_with(visual, |view, _| {
            view.approval_focus_handle(FOCUS_KEY_REASON)
        })
        .is_none(),
        "blank reason must remove reason focus stop"
    );
}

#[gpui::test]
fn b4_clearing_overflowing_reason_removes_scroll_bar_and_focus_stop(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    visual.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    draw(visual);
    let initial = long_reason();
    set_thread(
        &view,
        visual,
        single_card_thread(FIRST_REVISION, Some(&initial), Some(&initial)),
    );
    let box_bounds = visual
        .debug_bounds(SELECTOR_REASON_BOX)
        .expect("reason box bounds");
    wheel_over(
        visual,
        point(box_bounds.left() + px(WHEEL_INSET_X), box_bounds.center().y),
        WHEEL_STEP_DOWN,
    );
    assert!(reason_metrics(&view, visual).0 > 0.0);
    apply_update(
        &view,
        visual,
        single_card_thread(SECOND_REVISION, Some(&initial), Some(BLANK_REASON_TEXT)),
    );
    assert_reason_box_cleared(&view, visual);
    let replacement = format!("Fresh\n{}", long_reason());
    apply_update(
        &view,
        visual,
        single_card_thread(THIRD_REVISION, Some(&replacement), Some(&replacement)),
    );
    let (offset_after, max_after) = reason_metrics(&view, visual);
    assert!(
        offset_after.abs() <= SCROLL_OFFSET_EPSILON,
        "new reason opened at stale scroll offset {offset_after} (max {max_after})"
    );
}

#[gpui::test]
fn b4_b29_eight_line_reason_stays_within_160_px_and_scrolls(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    visual.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    draw(visual);
    let reason = reason_with_lines(EIGHT_LINES);
    set_thread(
        &view,
        visual,
        single_card_thread(FIRST_REVISION, Some(&reason), Some(&reason)),
    );
    let box_bounds = visual
        .debug_bounds(SELECTOR_REASON_BOX)
        .expect("eight-line reason box");
    let height = box_bounds.size.height.as_f32();
    assert!(
        height <= REASON_BOX_MAX_HEIGHT + PIXEL_TOLERANCE,
        "eight-line reason box height {height} exceeded {}",
        REASON_BOX_MAX_HEIGHT + PIXEL_TOLERANCE
    );
    assert!(
        visual.debug_bounds(SELECTOR_REASON_HINT).is_some(),
        "eight-line reason must show scroll hint"
    );
}
