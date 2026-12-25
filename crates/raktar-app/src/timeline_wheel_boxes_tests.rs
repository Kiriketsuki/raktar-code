use std::sync::{Arc, Mutex};

use gpui::{
    Bounds, Entity, ListOffset, Modifiers, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext,
    TouchPhase, VisualTestContext, point, px, size,
};
use raktar_client::ThreadPhase;
use serde_json::{Value, json};

use super::TimelineView;
use super::tests::{draw, message, open_view, set_thread};
use crate::route_view::ThreadData;
use crate::timeline_history::{HistoryLoadPort, HistoryLoadRequest};

const WINDOW_WIDTH: f32 = 800.0;
const WINDOW_HEIGHT: f32 = 500.0;
const PIXEL_TOLERANCE: f32 = 1.0;
const SETTLE_PASSES: usize = 12;
const WHEEL_STEP_PX: f32 = 80.0;
const WHEEL_PAST_END_EXTRA_PX: f32 = 500.0;
const POINTER_INSET_X: f32 = 24.0;
const LONG_LINE_COUNT: usize = 50;
const BEFORE_ROW_COUNT: u64 = 20;
const AFTER_ROW_COUNT: u64 = 20;
const TARGET_ORDINAL: u64 = BEFORE_ROW_COUNT + 1;

#[derive(Clone, Default)]
struct RecordingHistoryPort {
    requests: Arc<Mutex<Vec<HistoryLoadRequest>>>,
}

impl RecordingHistoryPort {
    fn count(&self) -> usize {
        self.requests.lock().expect("requests lock").len()
    }
}

impl HistoryLoadPort for RecordingHistoryPort {
    fn start_history_load(&mut self, request: HistoryLoadRequest) -> Result<(), String> {
        self.requests.lock().expect("requests lock").push(request);
        Ok(())
    }
}

fn long_lines(prefix: &str) -> String {
    (1..=LONG_LINE_COUNT)
        .map(|index| format!("{prefix} line {index}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn long_paragraphs(prefix: &str) -> String {
    (1..=LONG_LINE_COUNT)
        .map(|index| format!("{prefix} paragraph {index}"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn running_run() -> Value {
    json!({"run_id": "r1", "ordinal": 1, "status": "running"})
}

fn tool_command(id: &str, ordinal: u64, output: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "command",
        "status": "completed",
        "body": {"title": "Run check", "output": output},
        "updated_at": "t"
    })
}

fn thought_item(id: &str, ordinal: u64, text: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "reasoning",
        "status": "completed",
        "body": {"text": text},
        "updated_at": "t"
    })
}

fn approval_item(ordinal: u64, detail: &str) -> Value {
    json!({
        "item_id": "request:req-1",
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "approval_request",
        "status": "waiting",
        "body": {
            "request_id": "req-1",
            "kind": "command",
            "detail": detail,
            "reason": null,
            "paths_unknown": false,
            "started_at": "t"
        },
        "updated_at": "t"
    })
}

fn pending_approval() -> Value {
    json!({
        "request_id": "req-1",
        "kind": "command",
        "state": "pending",
        "answer_state": "live",
        "created_at": "t"
    })
}

fn build_thread(
    runs: Vec<Value>,
    pending: Vec<Value>,
    items: Vec<Value>,
    has_older: bool,
) -> ThreadData {
    let older_token = has_older.then_some("older-page-1");
    let projection = json!({
        "thread": {"thread_id": "t1", "title": "Alpha"},
        "runs": runs,
        "pending_requests": pending,
        "items": items,
        "has_older_items": has_older,
        "older_page_token": older_token,
    });
    ThreadData {
        thread_id: "t1".to_string(),
        revision: 1,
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

fn items_with_middle_target(target: Value) -> Vec<Value> {
    let mut items: Vec<Value> = (1..=BEFORE_ROW_COUNT)
        .map(|index| message(&format!("u{index}"), "user", index, "completed", "row", "t"))
        .collect();
    items.push(target);
    for offset in 1..=AFTER_ROW_COUNT {
        let ordinal = TARGET_ORDINAL + offset;
        items.push(message(
            &format!("u{ordinal}"),
            "user",
            ordinal,
            "completed",
            "row",
            "t",
        ));
    }
    items
}

fn open_resized(cx: &mut TestAppContext) -> (Entity<TimelineView>, &mut VisualTestContext) {
    let (view, visual) = open_view(cx);
    visual.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    draw(visual);
    (view, visual)
}

fn wait_for_selector(visual: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    for _ in 0..SETTLE_PASSES {
        draw(visual);
        if let Some(bounds) = visual.debug_bounds(selector) {
            return bounds;
        }
    }
    panic!("selector {selector} did not appear after {SETTLE_PASSES} passes");
}

fn row_top_y(visual: &VisualTestContext, selector: &'static str) -> f32 {
    visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing timeline row {selector}"))
        .origin
        .y
        .as_f32()
}

fn assert_row_stayed(label: &str, before: f32, after: f32) {
    assert!(
        (after - before).abs() <= PIXEL_TOLERANCE,
        "{label}: row moved from {before} to {after} (tolerance {PIXEL_TOLERANCE})"
    );
}

fn assert_row_moved_up(label: &str, before: f32, after: f32) {
    assert!(
        after < before - PIXEL_TOLERANCE,
        "{label}: expected row to move up from {before}, got {after}"
    );
}

fn send_wheel_px(visual: &mut VisualTestContext, position: Point<Pixels>, dx: f32, dy: f32) {
    visual.simulate_mouse_move(position, None, Modifiers::none());
    visual.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
        touch_phase: TouchPhase::Started,
        ..Default::default()
    });
    visual.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.0), px(0.0))),
        touch_phase: TouchPhase::Ended,
        ..Default::default()
    });
    draw(visual);
}

fn tool_metrics(view: &Entity<TimelineView>, visual: &VisualTestContext, id: &str) -> (f32, f32) {
    view.read_with(visual, |view, _| {
        view.tool_views
            .scroll
            .borrow()
            .get(id)
            .map_or((0.0, 0.0), |handle| {
                (-handle.offset().y.as_f32(), handle.max_offset().y.as_f32())
            })
    })
}

fn approval_metrics(view: &Entity<TimelineView>, visual: &VisualTestContext) -> (f32, f32) {
    view.read_with(visual, |view, _| {
        view.approval
            .scroll
            .borrow()
            .get("request:req-1")
            .map_or((0.0, 0.0), |handles| {
                (
                    -handles.detail.offset().y.as_f32(),
                    handles.detail.max_offset().y.as_f32(),
                )
            })
    })
}

fn scroll_to_anchor(view: &Entity<TimelineView>, visual: &mut VisualTestContext, anchor: &str) {
    view.update(visual, |view, cx| {
        view.model.person_scrolled(200.0);
        assert!(view.test_scroll_to_row(anchor, 0));
        cx.notify();
    });
    draw(visual);
}

fn assert_vertical_box_ends_and_middle(
    visual: &mut VisualTestContext,
    box_selector: &'static str,
    row_selector: &'static str,
    mut metrics: impl FnMut(&VisualTestContext) -> (f32, f32),
) {
    let bounds = wait_for_selector(visual, box_selector);
    let pointer = point(bounds.left() + px(POINTER_INSET_X), bounds.center().y);
    let row_before = row_top_y(visual, row_selector);
    let (start_y, max_y) = metrics(visual);
    assert!(
        max_y > 0.0,
        "{box_selector}: expected overflow, max={max_y}"
    );
    assert!(start_y <= PIXEL_TOLERANCE, "start offset={start_y}");
    send_wheel_px(visual, pointer, 0.0, WHEEL_STEP_PX);
    assert!(
        metrics(visual).0 <= PIXEL_TOLERANCE,
        "upper end offset={}",
        metrics(visual).0
    );
    assert_row_stayed("upper end", row_before, row_top_y(visual, row_selector));
    send_wheel_px(visual, pointer, -WHEEL_STEP_PX, 0.0);
    assert!(
        metrics(visual).0 <= PIXEL_TOLERANCE,
        "sideways offset={}",
        metrics(visual).0
    );
    assert_row_stayed("sideways", row_before, row_top_y(visual, row_selector));
    assert_vertical_box_middle_and_lower(visual, pointer, row_selector, row_before, max_y, metrics);
}

fn assert_vertical_box_middle_and_lower(
    visual: &mut VisualTestContext,
    pointer: Point<Pixels>,
    row_selector: &'static str,
    row_before: f32,
    max_y: f32,
    mut metrics: impl FnMut(&VisualTestContext) -> (f32, f32),
) {
    send_wheel_px(visual, pointer, 0.0, -WHEEL_STEP_PX);
    let (mid_y, _) = metrics(visual);
    assert!(
        mid_y > PIXEL_TOLERANCE,
        "middle down offset={mid_y} max={max_y}"
    );
    assert_row_stayed("middle down", row_before, row_top_y(visual, row_selector));
    send_wheel_px(visual, pointer, 0.0, WHEEL_STEP_PX / 2.0);
    let (back_y, _) = metrics(visual);
    assert!(back_y < mid_y, "middle up back={back_y} mid={mid_y}");
    assert_row_stayed("middle up", row_before, row_top_y(visual, row_selector));
    send_wheel_px(visual, pointer, 0.0, -(max_y + WHEEL_PAST_END_EXTRA_PX));
    let (end_y, end_max) = metrics(visual);
    assert!(
        end_y >= end_max - PIXEL_TOLERANCE,
        "lower end offset={end_y} max={end_max}"
    );
    assert_row_stayed("lower end", row_before, row_top_y(visual, row_selector));
    send_wheel_px(visual, pointer, 0.0, -WHEEL_STEP_PX);
    let (past_y, _) = metrics(visual);
    assert!(
        (past_y - end_y).abs() <= PIXEL_TOLERANCE,
        "past end offset={past_y} end={end_y}"
    );
    assert_row_stayed(
        "past lower end",
        row_before,
        row_top_y(visual, row_selector),
    );
}

#[gpui::test]
fn b66_tool_result_box_scrolls_only_box_at_middle_and_ends(cx: &mut TestAppContext) {
    let (view, visual) = open_resized(cx);
    let items = items_with_middle_target(tool_command("c1", TARGET_ORDINAL, &long_lines("out")));
    set_thread(
        &view,
        visual,
        "t1",
        build_thread(vec![running_run()], vec![], items, false),
    );
    view.update(visual, |view, cx| view.toggle_tool_row("c1", cx));
    draw(visual);
    scroll_to_anchor(&view, visual, "u20");
    assert_vertical_box_ends_and_middle(
        visual,
        "timeline-tool-detail-c1",
        "timeline-row-u20",
        |visual| tool_metrics(&view, visual, "c1"),
    );
}

#[gpui::test]
fn b66_short_tool_result_box_lets_wheel_scroll_timeline(cx: &mut TestAppContext) {
    let (view, visual) = open_resized(cx);
    let items = items_with_middle_target(tool_command("c1", TARGET_ORDINAL, "ok"));
    set_thread(
        &view,
        visual,
        "t1",
        build_thread(vec![running_run()], vec![], items, false),
    );
    view.update(visual, |view, cx| view.toggle_tool_row("c1", cx));
    draw(visual);
    scroll_to_anchor(&view, visual, "u20");
    let bounds = wait_for_selector(visual, "timeline-tool-detail-c1");
    let row_before = row_top_y(visual, "timeline-row-u20");
    send_wheel_px(visual, bounds.center(), 0.0, -WHEEL_STEP_PX);
    assert_row_moved_up(
        "short tool",
        row_before,
        row_top_y(visual, "timeline-row-u20"),
    );
}

#[gpui::test]
fn b66_thought_box_scrolls_only_box_at_middle_and_ends(cx: &mut TestAppContext) {
    let (view, visual) = open_resized(cx);
    let items = items_with_middle_target(thought_item(
        "th1",
        TARGET_ORDINAL,
        &long_paragraphs("think"),
    ));
    set_thread(
        &view,
        visual,
        "t1",
        build_thread(vec![running_run()], vec![], items, false),
    );
    view.update(visual, |view, cx| view.toggle_tool_row("th1", cx));
    draw(visual);
    scroll_to_anchor(&view, visual, "u20");
    let _ = wait_for_selector(visual, "scroll-bar-tool-detail-th1");
    assert_vertical_box_ends_and_middle(
        visual,
        "timeline-tool-detail-th1",
        "timeline-row-u20",
        |visual| tool_metrics(&view, visual, "th1"),
    );
}

#[gpui::test]
fn b66_short_thought_box_lets_wheel_scroll_timeline(cx: &mut TestAppContext) {
    let (view, visual) = open_resized(cx);
    let items = items_with_middle_target(thought_item("th1", TARGET_ORDINAL, "short thought"));
    set_thread(
        &view,
        visual,
        "t1",
        build_thread(vec![running_run()], vec![], items, false),
    );
    view.update(visual, |view, cx| view.toggle_tool_row("th1", cx));
    draw(visual);
    scroll_to_anchor(&view, visual, "u20");
    let bounds = wait_for_selector(visual, "timeline-tool-detail-th1");
    let row_before = row_top_y(visual, "timeline-row-u20");
    send_wheel_px(visual, bounds.center(), 0.0, -WHEEL_STEP_PX);
    assert_row_moved_up(
        "short thought",
        row_before,
        row_top_y(visual, "timeline-row-u20"),
    );
}

#[gpui::test]
fn b66_approval_box_keeps_timeline_row_pixels_at_middle_and_ends(cx: &mut TestAppContext) {
    let (view, visual) = open_resized(cx);
    let items = items_with_middle_target(approval_item(TARGET_ORDINAL, &long_lines("cmd")));
    set_thread(
        &view,
        visual,
        "t1",
        build_thread(vec![], vec![pending_approval()], items, false),
    );
    scroll_to_anchor(&view, visual, "u20");
    assert_vertical_box_ends_and_middle(
        visual,
        "timeline-approval-text-req-1",
        "timeline-row-u20",
        |visual| approval_metrics(&view, visual),
    );
}

#[gpui::test]
fn b66_wheel_over_overflowing_box_at_end_keeps_timeline_follow(cx: &mut TestAppContext) {
    let (view, visual) = open_resized(cx);
    let mut items: Vec<Value> = (1..=BEFORE_ROW_COUNT)
        .map(|index| message(&format!("u{index}"), "user", index, "completed", "row", "t"))
        .collect();
    items.push(tool_command("c1", TARGET_ORDINAL, &long_lines("tail")));
    set_thread(
        &view,
        visual,
        "t1",
        build_thread(vec![running_run()], vec![], items, false),
    );
    view.update(visual, |view, cx| view.toggle_tool_row("c1", cx));
    draw(visual);
    assert!(view.read_with(visual, |view, _| view.model.follow().is_following()));
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_none());
    let bounds = wait_for_selector(visual, "timeline-tool-detail-c1");
    let row_before = row_top_y(visual, "timeline-tool-row-c1");
    let pointer = point(bounds.left() + px(POINTER_INSET_X), bounds.center().y);
    send_wheel_px(visual, pointer, 0.0, WHEEL_STEP_PX);
    assert!(view.read_with(visual, |view, _| view.model.follow().is_following()));
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_none());
    assert_row_stayed(
        "follow at end",
        row_before,
        row_top_y(visual, "timeline-tool-row-c1"),
    );
}

#[gpui::test]
fn b66_wheel_over_overflowing_box_near_top_does_not_load_older_history(cx: &mut TestAppContext) {
    let (view, visual) = open_resized(cx);
    let port = RecordingHistoryPort::default();
    let installed = port.clone();
    view.update(visual, |view, _| view.set_history_port(Box::new(installed)));
    let mut items = vec![tool_command("c1", 1, &long_lines("top"))];
    for index in 2..=30_u64 {
        items.push(message(
            &format!("u{index}"),
            "user",
            index,
            "completed",
            "row",
            "t",
        ));
    }
    set_thread(
        &view,
        visual,
        "t1",
        build_thread(vec![running_run()], vec![], items, true),
    );
    view.update(visual, |view, cx| view.toggle_tool_row("c1", cx));
    draw(visual);
    view.update(visual, |view, cx| {
        view.model.person_scrolled(200.0);
        view.list.scroll_to(ListOffset {
            item_ix: 1,
            offset_in_item: px(0.0),
        });
        cx.notify();
    });
    draw(visual);
    assert_eq!(port.count(), 0);
    let bounds = wait_for_selector(visual, "timeline-tool-detail-c1");
    let pointer = point(bounds.left() + px(POINTER_INSET_X), bounds.center().y);
    send_wheel_px(visual, pointer, 0.0, WHEEL_STEP_PX);
    assert_eq!(
        port.count(),
        0,
        "wheel over tool box triggered older history"
    );
    let plain_row = wait_for_selector(visual, "timeline-row-u2");
    send_wheel_px(visual, plain_row.center(), 0.0, WHEEL_STEP_PX);
    assert_eq!(
        port.count(),
        1,
        "wheel over timeline row should load older history"
    );
}
