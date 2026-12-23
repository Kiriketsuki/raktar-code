use gpui::{TestAppContext, VisualTestContext, px};
use raktar_client::ThreadPhase;
use serde_json::{Value, json};

use super::*;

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

fn open_view<'a>(cx: &'a mut TestAppContext) -> (Entity<TimelineView>, &'a mut VisualTestContext) {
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
        .map(|index| format!("answer block {index}"))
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
    let first = simple_thread("t1", 4);
    set_thread(&view, cx, "t1", first);
    set_thread(&view, cx, "t2", simple_thread("t2", 1));
    let updated = simple_thread("t1", 7);
    set_thread(&view, cx, "t1", updated);
    draw(cx);
    let (top, count, following) = view.read_with(cx, |view, _| {
        (
            view.list.logical_scroll_top(),
            view.entry_count,
            view.model.follow().is_following(),
        )
    });
    assert!(following);
    assert_eq!(top.item_ix, count);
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
