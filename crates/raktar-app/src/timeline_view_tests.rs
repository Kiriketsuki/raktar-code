use gpui::{
    KeyUpEvent, Keystroke, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
    point, px, size,
};
use raktar_client::ThreadPhase;
use serde_json::{Value, json};

use super::*;
use crate::route_view::{ItemOverride, ItemOverrides};

fn message(id: &str, role: &str, ordinal: u64, status: &str, text: &str, updated: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "message",
        "status": status,
        "body": {"role": role, "maker": "user", "text": text, "created_at": "t"},
        "updated_at": updated
    })
}

fn thread_data(thread_id: &str, revision: u64, runs: Vec<Value>, items: Vec<Value>) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": thread_id, "title": "Alpha"},
        "runs": runs,
        "pending_requests": [],
        "items": items
    });
    ThreadData {
        thread_id: thread_id.to_string(),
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

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }
}

fn tool_item(id: &str, kind: &str, status: &str, body: Value) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": 1,
        "type": kind,
        "status": status,
        "body": body,
        "updated_at": "t"
    })
}

fn press_key(visual: &mut VisualTestContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).expect("keystroke");
    visual.simulate_keystrokes(key);
    visual.simulate_event(KeyUpEvent { keystroke });
    draw(visual);
}

fn open_view(cx: &mut TestAppContext) -> (Entity<TimelineView>, &mut VisualTestContext) {
    let (view, visual) = cx.add_window_view(|_, cx| TimelineView::new(cx));
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    draw(visual);
    (view, visual)
}

fn set_thread(
    view: &Entity<TimelineView>,
    cx: &mut VisualTestContext,
    thread_id: &str,
    data: ThreadData,
) {
    view.update(cx, |view, cx| {
        view.set_thread_route(Some(thread_id.to_string()), cx);
        view.apply_thread_data(Some(data), cx);
    });
    draw(cx);
}

fn entries_until(view: &Entity<TimelineView>, cx: &mut VisualTestContext, expected: usize) {
    for _ in 0..8 {
        draw(cx);
        if view.read_with(cx, |view, _| view.entry_count) == expected {
            return;
        }
    }
}

fn long_answer() -> String {
    (0..40)
        .map(|index| format!("answer block {index} ").repeat(30))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn answer_thread(revision: u64, text: String) -> ThreadData {
    thread_data(
        "t1",
        revision,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})],
        vec![message("a1", "assistant", 1, "completed", &text, "t2")],
    )
}

fn simple_thread(thread_id: &str, count: usize) -> ThreadData {
    let items = (1..=count)
        .map(|index| {
            message(
                &format!("u{index}"),
                "user",
                index as u64,
                "completed",
                "row",
                "t",
            )
        })
        .collect();
    thread_data(thread_id, 1, vec![], items)
}

fn tall_thread(thread_id: &str, count: usize) -> ThreadData {
    let items = (1..=count)
        .map(|index| {
            message(
                &format!("u{index}"),
                "user",
                index as u64,
                "completed",
                "row\nrow\nrow\nrow\nrow\nrow",
                "t",
            )
        })
        .collect();
    thread_data(thread_id, 1, vec![], items)
}

fn short_answer() -> String {
    (0..2)
        .map(|index| format!("answer block {index} ").repeat(400))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn set_thread_without_draw(
    view: &Entity<TimelineView>,
    cx: &mut VisualTestContext,
    thread_id: &str,
    data: ThreadData,
) {
    view.update(cx, |view, cx| {
        view.set_thread_route(Some(thread_id.to_string()), cx);
        view.apply_thread_data(Some(data), cx);
    });
}

fn scroll_to_block(
    view: &Entity<TimelineView>,
    cx: &mut VisualTestContext,
    item_ix: usize,
    offset: f32,
) {
    view.update(cx, |view, cx| {
        view.model.person_scrolled(200.0);
        view.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(offset),
        });
        cx.notify();
    });
    draw(cx);
}

fn stream_thread(count: usize) -> ThreadData {
    let mut items: Vec<Value> = (1..count)
        .map(|index| {
            message(
                &format!("u{index}"),
                "user",
                index as u64,
                "completed",
                "row",
                "t",
            )
        })
        .collect();
    items.push(message(
        "a-last",
        "assistant",
        count as u64,
        "running",
        "",
        "t",
    ));
    thread_data(
        "t1",
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "running"})],
        items,
    )
}

fn stream_step(base: &ThreadData, revision: u64, ordinal: u64, text: &str) -> ThreadData {
    let item = message("a-last", "assistant", ordinal, "running", text, "t2");
    let mut overrides = ItemOverrides::new();
    overrides.insert(Arc::new(ItemOverride {
        item_id: "a-last".to_string(),
        item,
    }));
    let mut next = base.clone();
    next.revision = revision;
    next.item_overrides = Some(Arc::new(overrides));
    next
}

fn settle_sources(view: &Entity<TimelineView>, cx: &mut VisualTestContext, count: usize) {
    for _ in 0..8 {
        draw(cx);
        let parsed = view.read_with(cx, |view, _| {
            view.text_sources.len() == count
                && view
                    .text_sources
                    .values()
                    .all(|state| state.block_count == 1)
        });
        if parsed {
            return;
        }
    }
}

fn stream_cost(
    cx: &mut TestAppContext,
    count: usize,
) -> (usize, Vec<(usize, usize)>, usize, usize) {
    let (view, cx) = open_view(cx);
    let base = stream_thread(count);
    set_thread(&view, cx, "t1", base.clone());
    entries_until(&view, cx, count);
    settle_sources(&view, cx, count.saturating_sub(1));
    view.update(cx, |view, _| {
        view.remeasure_log.borrow_mut().clear();
        view.full_sync_count = 0;
        view.flush_batches = 0;
    });
    crate::timeline_rows::reset_copied_text_bytes();
    for part in 1..=200u64 {
        let text = "x".repeat(part as usize);
        let next = stream_step(&base, 1 + part, count as u64, &text);
        view.update(cx, |view, cx| {
            view.apply_thread_data(Some(next), cx);
        });
    }
    let result = view.read_with(cx, |view, _| {
        (
            crate::timeline_rows::copied_text_bytes(),
            view.remeasure_log.borrow().clone(),
            view.full_sync_count,
            view.flush_batches,
        )
    });
    cx.run_until_parked();
    result
}

#[gpui::test]
fn z1_kept_place_restores_the_same_block_and_offset(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let data = answer_thread(1, long_answer());
    set_thread(&view, cx, "t1", data.clone());
    entries_until(&view, cx, 40);
    view.update(cx, |view, cx| {
        view.model.person_scrolled(200.0);
        view.list.scroll_to(ListOffset {
            item_ix: 30,
            offset_in_item: px(12.0),
        });
        cx.notify();
    });
    draw(cx);
    set_thread(&view, cx, "t2", simple_thread("t2", 1));
    set_thread(&view, cx, "t1", data);
    entries_until(&view, cx, 40);
    draw(cx);
    let top = view.read_with(cx, |view, _| view.list.logical_scroll_top());
    assert_eq!(top.item_ix, 30);
    assert!((top.offset_in_item.as_f32() - 12.0).abs() < 0.1);
}

#[gpui::test]
fn z1_follow_on_returns_to_the_live_end_after_new_rows(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let first = tall_thread("t1", 4);
    set_thread(&view, cx, "t1", first);
    set_thread(&view, cx, "t2", simple_thread("t2", 1));
    let updated = tall_thread("t1", 7);
    set_thread(&view, cx, "t1", updated);
    draw(cx);
    let (distance, count, following) = view.read_with(cx, |view, _| {
        (
            distance_from_end(&view.list, view.entry_count),
            view.entry_count,
            view.model.follow().is_following(),
        )
    });
    assert!(following);
    assert_eq!(count, 7);
    assert!(distance <= crate::timeline_follow::END_BAND + 1.0);
}

#[gpui::test]
fn z2_open_thread_keeps_the_folded_row_open(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let data = thread_data(
        "t1",
        1,
        vec![],
        vec![message(
            "u1",
            "user",
            1,
            "completed",
            &"line\n".repeat(60),
            "t",
        )],
    );
    set_thread(&view, cx, "t1", data.clone());
    view.update(cx, |view, cx| view.toggle_fold("u1", cx));
    draw(cx);
    assert!(view.read_with(cx, |view, _| view.model.is_expanded("u1")));
    set_thread(&view, cx, "t2", simple_thread("t2", 1));
    set_thread(&view, cx, "t1", data);
    draw(cx);
    let expanded = view.read_with(cx, |view, _| {
        view.model.is_expanded("u1") && view.expanded.contains("u1")
    });
    assert!(expanded);
}

#[gpui::test]
fn r1_person_scroll_drops_the_waiting_place(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let data = answer_thread(1, long_answer());
    set_thread(&view, cx, "t1", data.clone());
    entries_until(&view, cx, 40);
    scroll_to_block(&view, cx, 30, 12.0);
    set_thread(&view, cx, "t2", simple_thread("t2", 1));
    set_thread_without_draw(&view, cx, "t1", data);
    assert!(view.read_with(cx, |view, _| view.pending_place.is_some()));
    view.update(cx, |view, cx| {
        let list = view.list.clone();
        view.on_list_scrolled(&list, cx);
    });
    assert!(view.read_with(cx, |view, _| view.pending_place.is_none()));
    draw(cx);
    let top = view.read_with(cx, |view, _| view.list.logical_scroll_top());
    assert!(top.item_ix != 30 || (top.offset_in_item.as_f32() - 12.0).abs() > 0.1);
}

#[gpui::test]
fn r1_jump_to_end_drops_the_waiting_place(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let data = answer_thread(1, long_answer());
    set_thread(&view, cx, "t1", data.clone());
    entries_until(&view, cx, 40);
    scroll_to_block(&view, cx, 30, 12.0);
    set_thread(&view, cx, "t2", simple_thread("t2", 1));
    set_thread_without_draw(&view, cx, "t1", data);
    view.update(cx, |view, cx| view.jump_to_end(cx));
    assert!(view.read_with(cx, |view, _| view.pending_place.is_none()));
    draw(cx);
    let following = view.read_with(cx, |view, _| view.model.follow().is_following());
    assert!(following);
}

#[gpui::test]
fn r1_second_leave_keeps_the_waiting_place(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let data = answer_thread(1, long_answer());
    set_thread(&view, cx, "t1", data.clone());
    entries_until(&view, cx, 40);
    scroll_to_block(&view, cx, 30, 12.0);
    set_thread(&view, cx, "t2", simple_thread("t2", 1));
    set_thread_without_draw(&view, cx, "t1", data.clone());
    assert!(view.read_with(cx, |view, _| view.pending_place.is_some()));
    view.update(cx, |view, cx| {
        view.set_thread_route(Some("t2".to_string()), cx);
    });
    set_thread_without_draw(&view, cx, "t1", data);
    entries_until(&view, cx, 40);
    draw(cx);
    let top = view.read_with(cx, |view, _| view.list.logical_scroll_top());
    assert_eq!(top.item_ix, 30);
    assert!((top.offset_in_item.as_f32() - 12.0).abs() < 0.1);
}

#[gpui::test]
fn r1_missing_block_goes_to_last_block_and_ends_wait(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let data = answer_thread(1, long_answer());
    set_thread(&view, cx, "t1", data);
    entries_until(&view, cx, 40);
    scroll_to_block(&view, cx, 30, 12.0);
    set_thread(&view, cx, "t2", simple_thread("t2", 1));
    set_thread_without_draw(&view, cx, "t1", answer_thread(2, short_answer()));
    assert!(view.read_with(cx, |view, _| view.pending_place.is_some()));
    entries_until(&view, cx, 2);
    draw(cx);
    let (pending, top) = view.read_with(cx, |view, _| {
        (view.pending_place.is_some(), view.list.logical_scroll_top())
    });
    assert!(!pending);
    assert_eq!(top.item_ix, 1);
}

#[gpui::test]
fn z5_opening_500_messages_batches_parse_updates(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    set_thread(&view, cx, "t1", simple_thread("t1", 500));
    entries_until(&view, cx, 500);
    settle_sources(&view, cx, 500);
    let (full, flushes, log, entries) = view.read_with(cx, |view, _| {
        (
            view.full_sync_count,
            view.flush_batches,
            view.remeasure_log.borrow().clone(),
            view.entry_count,
        )
    });
    assert_eq!(entries, 500);
    assert_eq!(full, 1);
    assert!(flushes >= 1);
    assert!(!log.is_empty());
    assert!(
        log.iter()
            .all(|(start, end)| end.saturating_sub(*start) == 1 && *end <= 500)
    );
    let ids: Vec<String> = view.read_with(cx, |view, _| {
        view.text_sources.keys().take(12).cloned().collect()
    });
    let batches_before = view.read_with(cx, |view, _| view.flush_batches);
    view.update(cx, |view, cx| {
        for id in &ids {
            view.on_text_source_changed(id, cx);
        }
        view.remeasure_log.borrow_mut().clear();
        view.flush_dirty_sources(cx);
    });
    let (batches_after, last_batch, remeasured) = view.read_with(cx, |view, _| {
        (
            view.flush_batches,
            view.last_flush_batch,
            view.remeasure_log.borrow().clone(),
        )
    });
    assert_eq!(batches_after, batches_before + 1);
    assert_eq!(last_batch, ids.len());
    assert_eq!(remeasured.len(), ids.len());
}

#[gpui::test]
fn z5_stream_cost_does_not_grow_with_the_thread(cx: &mut TestAppContext) {
    let small = stream_cost(cx, 10);
    let large = stream_cost(cx, 500);
    assert_eq!(small.0, large.0);
    assert!(small.0 > 0);
    assert_eq!(small.2, 0);
    assert_eq!(large.2, 0);
    assert_eq!(small.3, 0);
    assert_eq!(large.3, 0);
    assert!(!small.1.is_empty() && !large.1.is_empty());
    assert!(small.1.iter().all(|range| *range == (10, 11)));
    assert!(large.1.iter().all(|range| *range == (500, 501)));
}

#[gpui::test]
fn z7_focus_handles_follow_drawn_rows_and_drop_gone_rows(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    set_thread(&view, cx, "t1", simple_thread("t1", 100));
    draw(cx);
    let first = view.read_with(cx, |view, _| {
        view.focus.borrow().keys().cloned().collect::<Vec<_>>()
    });
    assert!(!first.is_empty());
    assert!(first.len() < 100);
    draw(cx);
    let second = view.read_with(cx, |view, _| {
        view.focus.borrow().keys().cloned().collect::<Vec<_>>()
    });
    assert_eq!(first.len(), second.len());
    let t2 = thread_data(
        "t2",
        1,
        vec![],
        vec![message("v1", "user", 1, "completed", "row", "t")],
    );
    set_thread(&view, cx, "t2", t2);
    draw(cx);
    let after = view.read_with(cx, |view, _| {
        view.focus.borrow().keys().cloned().collect::<Vec<_>>()
    });
    assert!(after.iter().any(|key| key.contains("v1")));
    assert!(after.iter().all(|key| !key.contains(":u")));
}

#[gpui::test]
fn z3_column_width_uses_the_laid_out_area_and_measures_once(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    set_thread(&view, cx, "t1", simple_thread("t1", 3));
    cx.simulate_resize(size(px(1000.0), px(700.0)));
    for _ in 0..4 {
        draw(cx);
    }
    let baseline = view.read_with(cx, |view, _| {
        (view.area_width, view.area_notifies, view.entry_count)
    });
    assert!((baseline.0 - 1000.0).abs() < 1.0);
    assert_eq!(baseline.2, 3);
    view.update(cx, |view, _| view.remeasure_log.borrow_mut().clear());
    cx.simulate_resize(size(px(800.0), px(700.0)));
    for _ in 0..4 {
        draw(cx);
    }
    let resized = view.read_with(cx, |view, _| {
        (
            view.area_width,
            view.area_notifies,
            view.remeasure_log.borrow().clone(),
        )
    });
    assert!((resized.0 - 800.0).abs() < 1.0);
    assert_eq!(resized.1, baseline.1 + 1);
    assert_eq!(resized.2, vec![(0, 3)]);
    draw(cx);
    let still = view.read_with(cx, |view, _| {
        (view.area_notifies, view.remeasure_log.borrow().clone())
    });
    assert_eq!(still.0, resized.1);
    assert_eq!(still.1, vec![(0, 3)]);
}

#[gpui::test]
fn b16_b17_a6_tool_row_keyboard_toggles_detail_and_box_has_its_limit(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let output = "line\n".repeat(40);
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "Run tests", "output": output}),
    );
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})],
            vec![item],
        ),
    );
    let handle = view.read_with(cx, |view, _| {
        view.focus.borrow().get("tool:c1").cloned().expect("focus")
    });
    assert!(view.read_with(cx, |view, _| view.model.tool_detail("c1").is_none()));
    cx.update(|window, cx| window.focus(&handle, cx));
    draw(cx);
    press_key(cx, "enter");
    assert!(view.read_with(cx, |view, _| view.model.is_row_open("c1")));
    let bounds = cx
        .debug_bounds("timeline-tool-detail-c1")
        .expect("detail box");
    assert!(bounds.size.height.as_f32() <= 161.0);
    assert!(view.read_with(cx, |view, _| view.model.tool_detail("c1").is_some()));
    press_key(cx, "space");
    assert!(!view.read_with(cx, |view, _| view.model.is_row_open("c1")));
    assert!(cx.debug_bounds("timeline-tool-detail-c1").is_none());
}

#[gpui::test]
fn b17_b178_a6_closed_row_copies_no_output_and_open_row_builds_detail(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let output = "x".repeat(200_000);
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "output": output}),
    );
    crate::timeline_rows::reset_copied_text_bytes();
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})],
            vec![item],
        ),
    );
    assert_eq!(crate::timeline_rows::copied_text_bytes(), 0);
    view.update(cx, |view, cx| view.toggle_tool_row("c1", cx));
    draw(cx);
    assert!(crate::timeline_rows::copied_text_bytes() > 0);
}

#[gpui::test]
fn b17_a6_row_opening_above_reading_place_keeps_the_text_place(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let mut items = vec![tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "output": "line\n".repeat(40)}),
    )];
    for index in 2..=30u64 {
        items.push(message(
            &format!("u{index}"),
            "user",
            index,
            "completed",
            "row\ntext",
            "t",
        ));
    }
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})],
            items,
        ),
    );
    entries_until(&view, cx, 30);
    view.update(cx, |view, cx| {
        view.model.person_scrolled(200.0);
        view.list.scroll_to(ListOffset {
            item_ix: 5,
            offset_in_item: px(0.0),
        });
        cx.notify();
    });
    draw(cx);
    let before = cx.debug_bounds("timeline-row-u6").expect("u6 before");
    view.update(cx, |view, cx| view.toggle_tool_row("c1", cx));
    draw(cx);
    let after = cx.debug_bounds("timeline-row-u6").expect("u6 after");
    let moved = before.origin.y.as_f32() - after.origin.y.as_f32();
    assert!(moved.abs() < 0.5);
    assert!(!view.read_with(cx, |view, _| view.model.follow().is_following()));
}

#[gpui::test]
fn b17_a6_open_row_height_counts_for_follow(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "output": "line\n".repeat(40)}),
    );
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})],
            vec![item],
        ),
    );
    view.update(cx, |view, cx| view.toggle_tool_row("c1", cx));
    draw(cx);
    let distance = view.read_with(cx, |view, _| {
        crate::timeline_view_parts::distance_from_end(&view.list, view.entry_count)
    });
    assert!(distance <= crate::timeline_follow::END_BAND + 1.0);
    assert!(view.read_with(cx, |view, _| view.model.follow().is_following()));
}

#[gpui::test]
fn b21_a6_status_timer_ticks_only_while_status_row_shows(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let running = thread_data(
        "t1",
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "running",
            "started_at": "2026-01-15T17:00:00Z"})],
        vec![message("u1", "user", 1, "completed", "hi", "t")],
    );
    set_thread(&view, cx, "t1", running);
    assert!(view.read_with(cx, |view, _| view.tool_views.timer_active));
    let before = view.read_with(cx, |view, _| view.tool_views.ticks);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    draw(cx);
    let after = view.read_with(cx, |view, _| view.tool_views.ticks);
    assert_eq!(after, before + 1);
    let ended = thread_data(
        "t1",
        2,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})],
        vec![message("u1", "user", 1, "completed", "hi", "t")],
    );
    set_thread(&view, cx, "t1", ended);
    assert!(!view.read_with(cx, |view, _| view.tool_views.timer_active));
    let stopped = view.read_with(cx, |view, _| view.tool_views.ticks);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    draw(cx);
    assert_eq!(view.read_with(cx, |view, _| view.tool_views.ticks), stopped);
}

#[gpui::test]
fn b14_b17_a6_reasoning_row_opens_its_markdown_detail(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let item = tool_item("r1", "reasoning", "completed", json!({"text": "**bold**"}));
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})],
            vec![item],
        ),
    );
    view.update(cx, |view, cx| view.toggle_tool_row("r1", cx));
    draw(cx);
    assert!(view.read_with(cx, |view, _| {
        view.tool_views.reasoning.contains_key("r1")
    }));
    assert!(cx.debug_bounds("timeline-tool-detail-r1").is_some());
}

#[gpui::test]
fn g1_open_detail_height_comes_from_the_cache_on_a_second_drawing(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "output": "line\n".repeat(40)}),
    );
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})],
            vec![item],
        ),
    );
    view.update(cx, |view, cx| view.toggle_tool_row("c1", cx));
    draw(cx);
    crate::timeline_row_view::reset_measure_count();
    draw(cx);
    assert_eq!(crate::timeline_row_view::measure_count(), 0);
}

#[gpui::test]
fn g2_status_tick_uses_the_app_clock_not_a_fixed_step(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let started = "2026-01-15T17:00:00Z";
    let data = thread_data(
        "t1",
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "running",
            "started_at": started})],
        vec![message("u1", "user", 1, "completed", "hi", "t")],
    );
    view.update(cx, |view, _| {
        view.test_present = Some(crate::local_time::PresentTime::from_unix_seconds(
            1_768_496_412,
        ));
    });
    set_thread(&view, cx, "t1", data);
    view.update(cx, |view, _| {
        view.test_present = Some(crate::local_time::PresentTime::from_unix_seconds(
            1_768_496_417,
        ));
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    draw(cx);
    let label = view.read_with(cx, |view, _| {
        view.model
            .rows()
            .iter()
            .find_map(|row| match row {
                TimelineRow::Tool(tool) if tool.kind == crate::tool_rows::ToolRowKind::Status => {
                    Some(tool.label.clone())
                }
                _ => None,
            })
            .expect("status row")
    });
    assert_eq!(label, "Working for 17s");
    let present = view.read_with(cx, |view, _| view.model.present().unix_seconds());
    assert_eq!(present, 1_768_496_417);
}

#[gpui::test]
fn b21_h7_start_label_shows_after_the_one_second_wait(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let base = 1_768_496_400;
    let data = thread_data(
        "t1",
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "starting",
            "requested_at": "2026-01-15T17:00:00Z"})],
        vec![message("u1", "user", 1, "completed", "hi", "t")],
    );
    view.update(cx, |view, _| {
        view.test_present = Some(crate::local_time::PresentTime::from_unix_seconds(base));
    });
    set_thread(&view, cx, "t1", data);
    let thinking_label = |view: &Entity<TimelineView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.model
                .rows()
                .iter()
                .find_map(|row| match row {
                    TimelineRow::Tool(tool)
                        if tool.kind == crate::tool_rows::ToolRowKind::Thinking =>
                    {
                        Some(tool.label.clone())
                    }
                    _ => None,
                })
                .expect("thinking row")
        })
    };
    assert_eq!(thinking_label(&view, cx), "The agent is working");
    view.update(cx, |view, _| {
        view.test_present = Some(crate::local_time::PresentTime::from_unix_seconds(base + 1));
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    draw(cx);
    assert_eq!(thinking_label(&view, cx), "Starting the agent");
}

#[gpui::test]
fn g8_long_detail_shows_its_last_line_after_a_scroll(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let mut output: String = (0..300).map(|line| format!("line {line}\n")).collect();
    output.push_str("last line");
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "output": output}),
    );
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})],
            vec![item],
        ),
    );
    view.update(cx, |view, cx| view.toggle_tool_row("c1", cx));
    draw(cx);
    let box_before = cx.debug_bounds("timeline-tool-detail-c1").expect("box");
    let text_before = cx
        .debug_bounds("timeline-tool-detail-text-c1")
        .expect("text");
    assert!(box_before.size.height.as_f32() <= 161.0);
    let content_height = text_before.size.height.as_f32();
    assert!(content_height > box_before.size.height.as_f32() * 20.0);
    let inside = point(box_before.left() + px(20.0), box_before.top() + px(20.0));
    cx.simulate_mouse_move(inside, None::<gpui::MouseButton>, Modifiers::default());
    cx.simulate_event(ScrollEvent {
        position: inside,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-content_height * 10.0))),
        ..Default::default()
    });
    draw(cx);
    let handle = view.read_with(cx, |view, _| {
        view.tool_views.scroll.borrow().get("c1").cloned()
    });
    let handle = handle.expect("scroll handle");
    let offset = handle.offset();
    assert!(offset.y <= px(0.0));
    assert!(offset.y < px(0.0));
    assert!(
        (offset.y.as_f32() + handle.max_offset().y.as_f32()).abs() < 1.0,
        "offset {:?} max {:?}",
        offset.y,
        handle.max_offset().y
    );
    let box_after = cx.debug_bounds("timeline-tool-detail-c1").expect("box");
    let text_after = cx
        .debug_bounds("timeline-tool-detail-text-c1")
        .expect("text");
    assert!(text_after.bottom().as_f32() <= box_after.bottom().as_f32() + 1.0);
    assert!(text_after.bottom().as_f32() >= box_after.bottom().as_f32() - 24.0);
}

#[gpui::test]
fn h5_status_row_removal_keeps_the_reading_place(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let items: Vec<Value> = (1..=30u64)
        .map(|index| {
            message(
                &format!("u{index}"),
                "user",
                index,
                "completed",
                "row\ntext",
                "t",
            )
        })
        .collect();
    let running = thread_data(
        "t1",
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "running",
            "user_message_id": "u1"})],
        items.clone(),
    );
    set_thread(&view, cx, "t1", running);
    entries_until(&view, cx, 32);
    view.update(cx, |view, cx| {
        view.model.person_scrolled(200.0);
        view.list.scroll_to(ListOffset {
            item_ix: 6,
            offset_in_item: px(0.0),
        });
        cx.notify();
    });
    draw(cx);
    let before = cx.debug_bounds("timeline-row-u6").expect("u6 before");
    let ended = thread_data(
        "t1",
        2,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed",
            "user_message_id": "u1"})],
        items,
    );
    set_thread(&view, cx, "t1", ended);
    let after = cx.debug_bounds("timeline-row-u6").expect("u6 after");
    let moved = before.origin.y.as_f32() - after.origin.y.as_f32();
    assert!(moved.abs() < 0.5, "u6 moved by {moved}");
}
