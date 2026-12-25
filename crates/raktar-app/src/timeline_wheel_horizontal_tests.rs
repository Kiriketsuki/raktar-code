use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui::prelude::*;
use gpui::{
    Bounds, Context, Entity, ListOffset, Modifiers, Pixels, Point, ScrollDelta, ScrollEvent,
    TestAppContext, TouchPhase, VisualTestContext, Window, div, point, px, size,
};
use raktar_client::ThreadPhase;
use serde_json::{Value, json};

use super::TimelineView;
use super::tests::{draw, message, open_view, set_thread};
use crate::message_text_view::MessageTextView;
use crate::route_view::ThreadData;
use crate::timeline_history::{HistoryLoadPort, HistoryLoadRequest};

const WINDOW_WIDTH: f32 = 800.0;
const WINDOW_HEIGHT: f32 = 500.0;
const PIXEL_TOLERANCE: f32 = 1.0;
const SETTLE_PASSES: usize = 16;
const WHEEL_STEP_PX: f32 = 80.0;
const SMALL_STEP_PX: f32 = 24.0;
const SLANT_MAJOR_PX: f32 = 50.0;
const SLANT_MINOR_PX: f32 = 10.0;
const SLANT_NO_OVERFLOW_X: f32 = 40.0;
const SLANT_NO_OVERFLOW_Y: f32 = 20.0;
const WHEEL_PAST_END_EXTRA_PX: f32 = 500.0;
const POINTER_INSET_X: f32 = 24.0;
const INNER_EDGE_INSET_Y: f32 = 4.0;
const BEFORE_ROW_COUNT: u64 = 20;
const AFTER_ROW_COUNT: u64 = 20;
const TARGET_ORDINAL: u64 = BEFORE_ROW_COUNT + 1;
const THOUGHT_PARAGRAPH_COUNT: usize = 35;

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

struct ParentScrollHarness {
    child: Entity<MessageTextView>,
    parent_scrolls: Rc<Cell<usize>>,
}

impl Render for ParentScrollHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let counter = self.parent_scrolls.clone();
        div()
            .id("parent-scroll-harness")
            .size_full()
            .on_scroll(move |_event: &ScrollEvent, _window, _cx| {
                counter.set(counter.get().saturating_add(1));
            })
            .child(self.child.clone())
    }
}

fn wide_code_markdown() -> String {
    let segment = "alpha_beta_gamma_delta_".repeat(12);
    format!(
        "```rust\nlet line_one = \"{segment}\";\nlet line_two = \"{segment}\";\nlet line_three = \"{segment}\";\n```"
    )
}

fn short_code_markdown() -> String {
    "```rust\nlet x = 1;\n```".to_string()
}

fn wide_table_markdown() -> String {
    let cell = "wide_column_value_".repeat(12);
    format!(
        "| ColA | ColB | ColC |\n| --- | --- | --- |\n| {cell} | {cell} | {cell} |\n| r2a | r2b | r2c |"
    )
}

fn short_table_markdown() -> String {
    "| A | B |\n| - | - |\n| 1 | 2 |".to_string()
}

fn thought_with_block(block: &str) -> String {
    let tail = (1..=THOUGHT_PARAGRAPH_COUNT)
        .map(|index| format!("Thought detail paragraph {index}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    format!("{block}\n\n{tail}")
}

fn running_run() -> Value {
    json!({"run_id": "r1", "ordinal": 1, "status": "running"})
}

fn assistant_message(id: &str, ordinal: u64, text: &str) -> Value {
    message(id, "assistant", ordinal, "completed", text, "t")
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

fn build_thread(runs: Vec<Value>, items: Vec<Value>, has_older: bool) -> ThreadData {
    let older_token = has_older.then_some("older-page-1");
    let projection = json!({
        "thread": {"thread_id": "t1", "title": "Alpha"},
        "runs": runs,
        "pending_requests": [],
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

fn row_top_y(visual: &mut VisualTestContext, selector: &'static str) -> f32 {
    visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing timeline row {selector}"))
        .origin
        .y
        .as_f32()
}

fn assert_close(label: &str, actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() <= PIXEL_TOLERANCE,
        "{label}: actual={actual}, expected={expected}, tolerance={PIXEL_TOLERANCE}"
    );
}

fn assert_moved_up(label: &str, before: f32, after: f32) {
    assert!(
        after < before - PIXEL_TOLERANCE,
        "{label}: expected move up from {before}, got {after}"
    );
}

fn assert_moved_down(label: &str, before: f32, after: f32) {
    assert!(
        after > before + PIXEL_TOLERANCE,
        "{label}: expected move down from {before}, got {after}"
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

fn scroll_to_anchor(view: &Entity<TimelineView>, visual: &mut VisualTestContext, anchor: &str) {
    view.update(visual, |view, cx| {
        view.model.person_scrolled(200.0);
        assert!(view.test_scroll_to_row(anchor, 0));
        cx.notify();
    });
    draw(visual);
}

fn message_code_metrics(
    view: &Entity<TimelineView>,
    visual: &VisualTestContext,
    item_id: &str,
) -> (f32, f32) {
    view.read_with(visual, |view, cx| {
        view.text_sources
            .get(item_id)
            .and_then(|source| source.source.read(cx).code_scroll_metrics(0))
            .unwrap_or((0.0, 0.0))
    })
}

fn message_table_metrics(
    view: &Entity<TimelineView>,
    visual: &VisualTestContext,
    item_id: &str,
) -> (f32, f32) {
    view.read_with(visual, |view, cx| {
        view.text_sources
            .get(item_id)
            .and_then(|source| source.source.read(cx).table_scroll_metrics(0))
            .unwrap_or((0.0, 0.0))
    })
}

fn thought_y_metrics(view: &Entity<TimelineView>, visual: &VisualTestContext) -> (f32, f32) {
    view.read_with(visual, |view, _| {
        view.tool_views
            .scroll
            .borrow()
            .get("th1")
            .map_or((0.0, 0.0), |handle| {
                (-handle.offset().y.as_f32(), handle.max_offset().y.as_f32())
            })
    })
}

fn thought_block_metrics(
    view: &Entity<TimelineView>,
    visual: &VisualTestContext,
    is_table: bool,
) -> (f32, f32) {
    view.read_with(visual, |view, cx| {
        let Some(reasoning) = view.tool_views.reasoning.get("th1") else {
            return (0.0, 0.0);
        };
        let text_view = reasoning.entity.read(cx);
        if is_table {
            text_view.table_scroll_metrics(0).unwrap_or((0.0, 0.0))
        } else {
            text_view.code_scroll_metrics(0).unwrap_or((0.0, 0.0))
        }
    })
}

fn pointer_in(visual: &mut VisualTestContext, selector: &'static str) -> Point<Pixels> {
    let bounds = wait_for_selector(visual, selector);
    point(bounds.left() + px(POINTER_INSET_X), bounds.center().y)
}

fn assert_horizontal_vertical_and_slanted(
    visual: &mut VisualTestContext,
    block_selector: &'static str,
    row_selector: &'static str,
    mut metrics: impl FnMut(&VisualTestContext) -> (f32, f32),
) {
    let (_, max_x) = metrics(visual);
    assert!(
        max_x > 0.0,
        "{block_selector}: expected horizontal overflow, max={max_x}"
    );
    let before_down = row_top_y(visual, row_selector);
    let ptr = pointer_in(visual, block_selector);
    send_wheel_px(visual, ptr, 0.0, -WHEEL_STEP_PX);
    assert_moved_up("pure down", before_down, row_top_y(visual, row_selector));
    assert_close("pure down block x", metrics(visual).0, 0.0);
    let before_up = row_top_y(visual, row_selector);
    let ptr = pointer_in(visual, block_selector);
    send_wheel_px(visual, ptr, 0.0, WHEEL_STEP_PX);
    assert_moved_down("pure up", before_up, row_top_y(visual, row_selector));
    assert_close("pure up block x", metrics(visual).0, 0.0);
    let before_sv = row_top_y(visual, row_selector);
    let ptr = pointer_in(visual, block_selector);
    send_wheel_px(visual, ptr, -SLANT_MINOR_PX, -SLANT_MAJOR_PX);
    assert_moved_up(
        "slanted vertical",
        before_sv,
        row_top_y(visual, row_selector),
    );
    assert_close("slanted vertical block x", metrics(visual).0, 0.0);
    let before_sh = row_top_y(visual, row_selector);
    let ptr = pointer_in(visual, block_selector);
    send_wheel_px(visual, ptr, -SLANT_MAJOR_PX, -SLANT_MINOR_PX);
    assert_close(
        "slanted horizontal row",
        row_top_y(visual, row_selector),
        before_sh,
    );
    let (after_sh, _) = metrics(visual);
    assert!(
        after_sh > PIXEL_TOLERANCE,
        "slanted horizontal x={after_sh}"
    );
}

fn assert_horizontal_ends_and_middle(
    visual: &mut VisualTestContext,
    block_selector: &'static str,
    row_selector: &'static str,
    mut metrics: impl FnMut(&VisualTestContext) -> (f32, f32),
) {
    let row_before = row_top_y(visual, row_selector);
    let ptr = pointer_in(visual, block_selector);
    let (_, max_x) = metrics(visual);
    send_wheel_px(visual, ptr, max_x + WHEEL_PAST_END_EXTRA_PX, 0.0);
    assert_close("left end x", metrics(visual).0, 0.0);
    assert_close("left end row", row_top_y(visual, row_selector), row_before);
    send_wheel_px(visual, ptr, WHEEL_STEP_PX, 0.0);
    assert_close("past left end x", metrics(visual).0, 0.0);
    assert_close(
        "past left end row",
        row_top_y(visual, row_selector),
        row_before,
    );
    send_wheel_px(visual, ptr, -WHEEL_STEP_PX, 0.0);
    let (mid_x, _) = metrics(visual);
    assert!(mid_x > PIXEL_TOLERANCE, "middle right x={mid_x}");
    assert_close(
        "middle right row",
        row_top_y(visual, row_selector),
        row_before,
    );
    send_wheel_px(visual, ptr, WHEEL_STEP_PX / 2.0, 0.0);
    let (back_x, _) = metrics(visual);
    assert!(back_x < mid_x, "middle left back={back_x} mid={mid_x}");
    assert_close(
        "middle left row",
        row_top_y(visual, row_selector),
        row_before,
    );
    send_wheel_px(visual, ptr, -(max_x + WHEEL_PAST_END_EXTRA_PX), 0.0);
    let (end_x, end_max) = metrics(visual);
    assert!(
        end_x >= end_max - PIXEL_TOLERANCE,
        "right end x={end_x} max={end_max}"
    );
    assert_close("right end row", row_top_y(visual, row_selector), row_before);
    send_wheel_px(visual, ptr, -WHEEL_STEP_PX, 0.0);
    assert_close("past right end x", metrics(visual).0, end_x);
    assert_close(
        "past right end row",
        row_top_y(visual, row_selector),
        row_before,
    );
}

fn assert_non_overflowing_timeline_passes_through(
    cx: &mut TestAppContext,
    markdown: &str,
    selector: &'static str,
    is_table: bool,
) {
    let (view, visual) = open_resized(cx);
    let items = items_with_middle_target(assistant_message("a21", TARGET_ORDINAL, markdown));
    set_thread(&view, visual, "t1", build_thread(vec![], items, false));
    scroll_to_anchor(&view, visual, "u20");
    let _ = wait_for_selector(visual, selector);
    let (_, max_x) = if is_table {
        message_table_metrics(&view, visual, "a21")
    } else {
        message_code_metrics(&view, visual, "a21")
    };
    assert_close("no overflow max_x", max_x, 0.0);
    let before_v = row_top_y(visual, "timeline-row-u20");
    let ptr = pointer_in(visual, selector);
    send_wheel_px(visual, ptr, 0.0, -WHEEL_STEP_PX);
    assert_moved_up(
        "no overflow vertical",
        before_v,
        row_top_y(visual, "timeline-row-u20"),
    );
    let before_sh = row_top_y(visual, "timeline-row-u20");
    let ptr = pointer_in(visual, selector);
    send_wheel_px(visual, ptr, -SLANT_NO_OVERFLOW_X, -SLANT_NO_OVERFLOW_Y);
    assert_moved_up(
        "no overflow slanted horizontal",
        before_sh,
        row_top_y(visual, "timeline-row-u20"),
    );
}

fn assert_parent_receives_pure_sideways(
    cx: &mut TestAppContext,
    markdown: String,
    selector: &'static str,
    expected_parent_scrolls: usize,
) {
    let parent_scrolls = Rc::new(Cell::new(0));
    let counter = parent_scrolls.clone();
    let (_harness, visual) = cx.add_window_view(move |_window, cx| {
        let child = cx.new(|cx| MessageTextView::new(markdown, false, cx));
        ParentScrollHarness {
            child,
            parent_scrolls: counter,
        }
    });
    visual.update(|window, _| window.activate_window());
    visual.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    draw(visual);
    let ptr = pointer_in(visual, selector);
    send_wheel_px(visual, ptr, -WHEEL_STEP_PX, 0.0);
    assert_eq!(
        parent_scrolls.get(),
        expected_parent_scrolls,
        "{selector}: parent_scrolls={} expected={expected_parent_scrolls}",
        parent_scrolls.get()
    );
}

fn assert_block_inside_thought(
    cx: &mut TestAppContext,
    block_markdown: &str,
    block_selector: &'static str,
    is_table: bool,
) {
    let (view, visual) = open_resized(cx);
    let items = items_with_middle_target(thought_item(
        "th1",
        TARGET_ORDINAL,
        &thought_with_block(block_markdown),
    ));
    set_thread(
        &view,
        visual,
        "t1",
        build_thread(vec![running_run()], items, false),
    );
    view.update(visual, |view, cx| view.toggle_tool_row("th1", cx));
    draw(visual);
    scroll_to_anchor(&view, visual, "u20");
    let _ = wait_for_selector(visual, "scroll-bar-tool-detail-th1");
    let _ = wait_for_selector(visual, block_selector);
    let (_, max_y) = thought_y_metrics(&view, visual);
    let (_, max_x) = thought_block_metrics(&view, visual, is_table);
    assert!(
        max_y > 0.0,
        "thought must overflow vertically, max_y={max_y}"
    );
    assert!(
        max_x > 0.0,
        "{block_selector} inside thought must overflow sideways, max_x={max_x}"
    );
    let row_before = row_top_y(visual, "timeline-row-u20");
    let ptr = pointer_in(visual, block_selector);
    send_wheel_px(visual, ptr, -WHEEL_STEP_PX, 0.0);
    let (block_x, _) = thought_block_metrics(&view, visual, is_table);
    assert!(block_x > PIXEL_TOLERANCE, "nested sideways x={block_x}");
    assert_close(
        "nested sideways thought y",
        thought_y_metrics(&view, visual).0,
        0.0,
    );
    assert_close(
        "nested sideways row",
        row_top_y(visual, "timeline-row-u20"),
        row_before,
    );
    let ptr = pointer_in(visual, block_selector);
    send_wheel_px(visual, ptr, 0.0, -SMALL_STEP_PX);
    let (thought_y, _) = thought_y_metrics(&view, visual);
    assert!(
        thought_y > PIXEL_TOLERANCE,
        "nested down thought y={thought_y}"
    );
    assert_close(
        "nested down block x",
        thought_block_metrics(&view, visual, is_table).0,
        block_x,
    );
    assert_close(
        "nested down row",
        row_top_y(visual, "timeline-row-u20"),
        row_before,
    );
    let thought_bounds = wait_for_selector(visual, "timeline-tool-detail-th1");
    let block_bounds = wait_for_selector(visual, block_selector);
    let inside_both = point(
        block_bounds.left() + px(POINTER_INSET_X),
        block_bounds.bottom().min(thought_bounds.bottom()) - px(INNER_EDGE_INSET_Y),
    );
    send_wheel_px(visual, inside_both, 0.0, WHEEL_STEP_PX);
    assert_close(
        "nested up thought y",
        thought_y_metrics(&view, visual).0,
        0.0,
    );
    assert_close(
        "nested up block x",
        thought_block_metrics(&view, visual, is_table).0,
        block_x,
    );
    assert_close(
        "nested up row",
        row_top_y(visual, "timeline-row-u20"),
        row_before,
    );
}

fn assert_horizontal_block_at_end_keeps_follow(
    cx: &mut TestAppContext,
    markdown: &str,
    selector: &'static str,
) {
    let (view, visual) = open_resized(cx);
    let mut items: Vec<Value> = (1..=BEFORE_ROW_COUNT)
        .map(|index| message(&format!("u{index}"), "user", index, "completed", "row", "t"))
        .collect();
    items.push(assistant_message("a21", TARGET_ORDINAL, markdown));
    set_thread(&view, visual, "t1", build_thread(vec![], items, false));
    let _ = wait_for_selector(visual, selector);
    assert!(view.read_with(visual, |view, _| view.model.follow().is_following()));
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_none());
    let row_before = row_top_y(visual, "timeline-row-a21");
    let ptr = pointer_in(visual, selector);
    send_wheel_px(visual, ptr, -SLANT_MAJOR_PX, SLANT_MINOR_PX);
    assert!(view.read_with(visual, |view, _| view.model.follow().is_following()));
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_none());
    assert_close(
        "follow at end row",
        row_top_y(visual, "timeline-row-a21"),
        row_before,
    );
}

#[gpui::test]
fn b66_overflowing_code_block_routes_vertical_sideways_slanted_and_ends(cx: &mut TestAppContext) {
    let (view, visual) = open_resized(cx);
    let items = items_with_middle_target(assistant_message(
        "a21",
        TARGET_ORDINAL,
        &wide_code_markdown(),
    ));
    set_thread(&view, visual, "t1", build_thread(vec![], items, false));
    scroll_to_anchor(&view, visual, "u20");
    let _ = wait_for_selector(visual, "message-text-code-body-0");
    assert_horizontal_vertical_and_slanted(
        visual,
        "message-text-code-body-0",
        "timeline-row-u20",
        |visual| message_code_metrics(&view, visual, "a21"),
    );
    assert_horizontal_ends_and_middle(
        visual,
        "message-text-code-body-0",
        "timeline-row-u20",
        |visual| message_code_metrics(&view, visual, "a21"),
    );
}

#[gpui::test]
fn b66_overflowing_table_routes_vertical_sideways_slanted_and_ends(cx: &mut TestAppContext) {
    let (view, visual) = open_resized(cx);
    let items = items_with_middle_target(assistant_message(
        "a21",
        TARGET_ORDINAL,
        &wide_table_markdown(),
    ));
    set_thread(&view, visual, "t1", build_thread(vec![], items, false));
    scroll_to_anchor(&view, visual, "u20");
    let _ = wait_for_selector(visual, "message-text-table-scroll-0");
    assert_horizontal_vertical_and_slanted(
        visual,
        "message-text-table-scroll-0",
        "timeline-row-u20",
        |visual| message_table_metrics(&view, visual, "a21"),
    );
    assert_horizontal_ends_and_middle(
        visual,
        "message-text-table-scroll-0",
        "timeline-row-u20",
        |visual| message_table_metrics(&view, visual, "a21"),
    );
}

#[gpui::test]
fn b66_non_overflowing_code_block_lets_wheels_through(cx: &mut TestAppContext) {
    assert_non_overflowing_timeline_passes_through(
        cx,
        &short_code_markdown(),
        "message-text-code-body-0",
        false,
    );
}

#[gpui::test]
fn b66_non_overflowing_table_lets_wheels_through(cx: &mut TestAppContext) {
    assert_non_overflowing_timeline_passes_through(
        cx,
        &short_table_markdown(),
        "message-text-table-scroll-0",
        true,
    );
}

#[gpui::test]
fn b66_short_code_block_passes_pure_sideways_to_parent(cx: &mut TestAppContext) {
    assert_parent_receives_pure_sideways(cx, short_code_markdown(), "message-text-code-body-0", 1);
}

#[gpui::test]
fn b66_wide_code_block_stops_pure_sideways_before_parent(cx: &mut TestAppContext) {
    assert_parent_receives_pure_sideways(cx, wide_code_markdown(), "message-text-code-body-0", 0);
}

#[gpui::test]
fn b66_short_table_passes_pure_sideways_to_parent(cx: &mut TestAppContext) {
    assert_parent_receives_pure_sideways(
        cx,
        short_table_markdown(),
        "message-text-table-scroll-0",
        1,
    );
}

#[gpui::test]
fn b66_wide_table_stops_pure_sideways_before_parent(cx: &mut TestAppContext) {
    assert_parent_receives_pure_sideways(
        cx,
        wide_table_markdown(),
        "message-text-table-scroll-0",
        0,
    );
}

#[gpui::test]
fn b66_code_block_inside_thought_routes_both_axes(cx: &mut TestAppContext) {
    assert_block_inside_thought(cx, &wide_code_markdown(), "message-text-code-body-0", false);
}

#[gpui::test]
fn b66_table_inside_thought_routes_both_axes(cx: &mut TestAppContext) {
    assert_block_inside_thought(
        cx,
        &wide_table_markdown(),
        "message-text-table-scroll-0",
        true,
    );
}

#[gpui::test]
fn b66_sideways_wheel_over_code_block_at_end_keeps_follow(cx: &mut TestAppContext) {
    assert_horizontal_block_at_end_keeps_follow(
        cx,
        &wide_code_markdown(),
        "message-text-code-body-0",
    );
}

#[gpui::test]
fn b66_sideways_wheel_over_table_at_end_keeps_follow(cx: &mut TestAppContext) {
    assert_horizontal_block_at_end_keeps_follow(
        cx,
        &wide_table_markdown(),
        "message-text-table-scroll-0",
    );
}

#[gpui::test]
fn b66_sideways_wheel_over_code_block_near_top_skips_older_history(cx: &mut TestAppContext) {
    let (view, visual) = open_resized(cx);
    let port = RecordingHistoryPort::default();
    let installed = port.clone();
    view.update(visual, |view, _| view.set_history_port(Box::new(installed)));
    let mut items = vec![assistant_message("a1", 1, &wide_code_markdown())];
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
    set_thread(&view, visual, "t1", build_thread(vec![], items, true));
    view.update(visual, |view, cx| {
        view.model.person_scrolled(200.0);
        view.list.scroll_to(ListOffset {
            item_ix: 1,
            offset_in_item: px(0.0),
        });
        cx.notify();
    });
    draw(visual);
    let ptr = pointer_in(visual, "message-text-code-body-0");
    send_wheel_px(visual, ptr, -SLANT_MAJOR_PX, SLANT_MINOR_PX);
    assert_eq!(
        port.count(),
        0,
        "sideways wheel over code block loaded older history"
    );
}
