use std::sync::Arc;

use gpui::{
    Entity, ListOffset, Modifiers, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px, size,
};
use raktar_client::ThreadPhase;
use serde_json::{Value, json};

use crate::route_view::ThreadData;
use crate::timeline_view::TimelineView;

fn open_view(cx: &mut TestAppContext) -> (Entity<TimelineView>, &mut VisualTestContext) {
    let (view, visual) = cx.add_window_view(|_, cx| TimelineView::new(cx));
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    draw(visual);
    (view, visual)
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }
}

fn message(id: &str, ordinal: u64) -> Value {
    json!({"item_id": id, "thread_id": "t1", "run_id": "r1", "ordinal": ordinal, "type": "message", "status": "completed", "body": {"role": "user", "maker": "user", "text": "row", "created_at": "t"}, "updated_at": "t"})
}

fn approval_item(detail: &str, ordinal: u64) -> Value {
    json!({"item_id": "request:req-1", "thread_id": "t1", "run_id": "r1", "ordinal": ordinal, "type": "approval_request", "status": "waiting", "body": {"request_id": "req-1", "kind": "command", "detail": detail, "reason": null, "paths_unknown": false, "started_at": "t"}, "updated_at": "t"})
}

fn long_command() -> String {
    let mut text = String::from("echo ok\n");
    for line in 2..=50 {
        text.push_str(&format!("line {line}\n"));
    }
    text
}

fn thread_with_card(detail: &str) -> ThreadData {
    let mut items: Vec<Value> = (1..=20)
        .map(|index| message(&format!("u{index}"), index))
        .collect();
    items.push(approval_item(detail, 21));
    for index in 22..=41 {
        items.push(message(&format!("u{index}"), index));
    }
    let pending = vec![
        json!({"request_id": "req-1", "kind": "command", "state": "pending", "answer_state": "live", "created_at": "t"}),
    ];
    let projection = json!({"thread": {"thread_id": "t1", "title": "Alpha"}, "runs": [], "pending_requests": pending, "items": items});
    ThreadData {
        environment_id: None,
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

fn open_card_in_middle<'a>(
    cx: &'a mut TestAppContext,
    detail: &str,
) -> (Entity<TimelineView>, &'a mut VisualTestContext) {
    let (view, visual) = open_view(cx);
    visual.simulate_resize(size(px(800.0), px(500.0)));
    draw(visual);
    view.update(visual, |view, cx| {
        view.set_thread_route(Some("t1".to_string()), cx);
        view.apply_thread_data(Some(thread_with_card(detail)), cx);
    });
    for _ in 0..8 {
        draw(visual);
        if view.read_with(visual, |view, _| view.entry_count) == 41 {
            break;
        }
    }
    view.update(visual, |view, cx| {
        view.model.person_scrolled(200.0);
        view.list.scroll_to(ListOffset {
            item_ix: 20,
            offset_in_item: px(0.0),
        });
        cx.notify();
    });
    draw(visual);
    (view, visual)
}

fn detail_metrics(view: &Entity<TimelineView>, visual: &VisualTestContext) -> (f32, f32) {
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

fn wheel(visual: &mut VisualTestContext, position: Point<Pixels>, delta_y: f32) {
    visual.simulate_mouse_move(position, None, Modifiers::none());
    visual.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.0), px(delta_y))),
        ..Default::default()
    });
    draw(visual);
}

#[gpui::test]
fn b66_wheel_over_card_text_and_ends_scrolls_box_only(cx: &mut TestAppContext) {
    let (view, visual) = open_card_in_middle(cx, &long_command());
    let timeline_before = timeline_place(&view, visual);
    let box_bounds = visual
        .debug_bounds("timeline-approval-text-req-1")
        .expect("card box");
    let over_text = point(box_bounds.left() + px(24.0), box_bounds.center().y);
    wheel(visual, over_text, 80.0);
    assert_eq!(detail_metrics(&view, visual).0, 0.0);
    assert_eq!(timeline_place(&view, visual), timeline_before);
    wheel(visual, over_text, -80.0);
    let (offset_mid, max) = detail_metrics(&view, visual);
    assert!(offset_mid > 0.0, "box text offset {offset_mid} max {max}");
    assert_eq!(timeline_place(&view, visual), timeline_before);
    wheel(visual, over_text, -(max + 500.0));
    let (offset_end, max_end) = detail_metrics(&view, visual);
    assert!(
        offset_end >= max_end - 1.0,
        "box end offset {offset_end} max {max_end}"
    );
    assert_eq!(timeline_place(&view, visual), timeline_before);
    wheel(visual, over_text, -80.0);
    let (offset_past_end, _) = detail_metrics(&view, visual);
    assert!(
        (offset_past_end - offset_end).abs() <= 1.0,
        "box past end {offset_past_end} end {offset_end}"
    );
    assert_eq!(timeline_place(&view, visual), timeline_before);
}

#[gpui::test]
fn b66_wheel_over_short_card_box_scrolls_timeline(cx: &mut TestAppContext) {
    let (view, visual) = open_card_in_middle(cx, "cargo test");
    assert!(
        visual
            .debug_bounds("scroll-bar-approval-detail-request:req-1")
            .is_none()
    );
    let timeline_before = timeline_place(&view, visual);
    let box_bounds = visual
        .debug_bounds("timeline-approval-text-req-1")
        .expect("short card box");
    wheel(visual, box_bounds.center(), -80.0);
    let timeline_after = timeline_place(&view, visual);
    assert!(
        timeline_after.0.y < timeline_before.0.y,
        "short box timeline {:?} before {:?}",
        timeline_after,
        timeline_before
    );
}

#[gpui::test]
fn b66_wheel_over_card_outside_box_scrolls_timeline(cx: &mut TestAppContext) {
    let (view, visual) = open_card_in_middle(cx, &long_command());
    let timeline_before = timeline_place(&view, visual);
    let kind_bounds = visual
        .debug_bounds("timeline-approval-kind-req-1")
        .expect("card kind line");
    wheel(visual, kind_bounds.center(), -80.0);
    let timeline_after = timeline_place(&view, visual);
    assert!(
        timeline_after.0.y < timeline_before.0.y,
        "card body timeline {:?} before {:?}",
        timeline_after,
        timeline_before
    );
    assert_eq!(detail_metrics(&view, visual).0, 0.0);
}
