use gpui::{KeyUpEvent, Keystroke, ListOffset, TestAppContext, VisualTestContext, px, size};
use raktar_client::ThreadPhase;
use serde_json::{Value, json};

use super::*;
use crate::route_view::{ItemOverride, ItemOverrides};

pub(super) fn message(
    id: &str,
    role: &str,
    ordinal: u64,
    status: &str,
    text: &str,
    updated: &str,
) -> Value {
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

pub(super) fn thread_data(
    thread_id: &str,
    revision: u64,
    runs: Vec<Value>,
    items: Vec<Value>,
) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": thread_id, "title": "Alpha"},
        "runs": runs,
        "pending_requests": [],
        "items": items
    });
    ThreadData {
        environment_id: None,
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

pub(super) fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }
}

pub(super) fn tool_item(id: &str, kind: &str, status: &str, body: Value) -> Value {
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

pub(super) fn press_key(visual: &mut VisualTestContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).expect("keystroke");
    visual.simulate_keystrokes(key);
    visual.simulate_event(KeyUpEvent { keystroke });
    draw(visual);
}

pub(super) fn open_view(cx: &mut TestAppContext) -> (Entity<TimelineView>, &mut VisualTestContext) {
    let (view, visual) = cx.add_window_view(|_, cx| TimelineView::new(cx));
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    draw(visual);
    (view, visual)
}

pub(super) fn set_thread(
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

pub(super) fn entries_until(
    view: &Entity<TimelineView>,
    cx: &mut VisualTestContext,
    expected: usize,
) {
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

fn mixed_long_thread(thread_id: &str, count: usize) -> ThreadData {
    let long_user: String = (1..=60)
        .map(|line| format!("Folded line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let wrapped_reply =
        "Wrapped sentence across multiple lines in a long timeline thread. ".repeat(6);
    let mut runs = Vec::new();
    let mut items = Vec::new();
    for index in 1..=count {
        let ordinal = index as u64;
        let run_id = format!("r{index}");
        runs.push(json!({"run_id": run_id, "ordinal": ordinal, "status": "completed"}));
        let item = if index <= count.saturating_sub(2) && index % 25 == 0 {
            json!({
                "item_id": format!("u{index}"),
                "thread_id": thread_id,
                "run_id": run_id,
                "ordinal": ordinal,
                "type": "message",
                "status": "completed",
                "body": {"role": "user", "maker": "user", "text": long_user, "created_at": "t"},
                "updated_at": "t"
            })
        } else if index <= count.saturating_sub(2) && index % 10 == 0 {
            json!({
                "item_id": format!("u{index}"),
                "thread_id": thread_id,
                "run_id": run_id,
                "ordinal": ordinal,
                "type": "message",
                "status": "completed",
                "body": {"role": "assistant", "maker": "agent", "text": wrapped_reply, "created_at": "t"},
                "updated_at": "t"
            })
        } else {
            json!({
                "item_id": format!("u{index}"),
                "thread_id": thread_id,
                "run_id": run_id,
                "ordinal": ordinal,
                "type": "message",
                "status": "completed",
                "body": {"role": "user", "maker": "user", "text": format!("row {index}"), "created_at": "t"},
                "updated_at": "t"
            })
        };
        items.push(item);
    }
    thread_data(thread_id, 1, runs, items)
}

#[gpui::test]
fn b62_a14_11_a14_07_long_thread_drag_does_not_rebuild_or_remeasure_every_row(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open_view(cx);
    cx.simulate_resize(size(px(1000.0), px(700.0)));
    draw(cx);
    set_thread(&view, cx, "t-long", mixed_long_thread("t-long", 250));
    entries_until(&view, cx, 250);
    settle_sources(&view, cx, 250);
    draw(cx);
    view.update(cx, |view, _| view.remeasure_log.borrow_mut().clear());
    crate::timeline_row_view::reset_measure_count();
    let (sync_before, flush_before) =
        view.read_with(cx, |view, _| (view.full_sync_count, view.flush_batches));
    let upper = cx
        .debug_bounds("timeline-user-text-u249")
        .expect("u249 visible");
    let lower = cx
        .debug_bounds("timeline-user-text-u250")
        .expect("u250 visible");
    let start = gpui::point(upper.origin.x + px(4.0), upper.center().y);
    let mid = gpui::point(upper.right() - px(4.0), upper.center().y);
    let end = gpui::point(lower.right() - px(4.0), lower.center().y);
    cx.simulate_mouse_down(start, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(mid, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx);
    cx.simulate_mouse_move(end, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(end, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx);
    let (sync_after, flush_after, remeasures, selected) = view.read_with(cx, |view, app| {
        (
            view.full_sync_count,
            view.flush_batches,
            view.remeasure_log.borrow().clone(),
            view.selected_text_for_copy(app),
        )
    });
    assert_eq!(sync_after, sync_before);
    assert_eq!(flush_after, flush_before);
    assert!(remeasures.is_empty(), "drag must not remeasure rows");
    assert_eq!(
        crate::timeline_row_view::measure_count(),
        0,
        "drag pointer moves must not trigger text height re-measurement"
    );
    let text = selected.expect("selected text across u249 and u250");
    assert!(text.contains(crate::timeline_selection::BLOCK_SEPARATOR));
}
