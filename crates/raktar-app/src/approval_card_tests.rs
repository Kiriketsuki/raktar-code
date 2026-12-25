use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    Entity, KeyUpEvent, Keystroke, ListOffset, Modifiers, MouseButton, Pixels, Point, ScrollDelta,
    ScrollEvent, TestAppContext, VisualTestContext, point, px, size,
};
use raktar_client::ThreadPhase;
use serde_json::{Value, json};

use crate::approval_card::{ApprovalAnswerCall, ApprovalAnswerError, ApprovalAnswerPort};
use crate::route_view::ThreadData;
use crate::scroll_bar_view::ScrollBarView;
use crate::timeline_view::TimelineView;

type Calls = Rc<RefCell<Vec<ApprovalAnswerCall>>>;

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

struct RecordingPort {
    calls: Calls,
}

impl RecordingPort {
    fn new() -> (Self, Calls) {
        let calls = Rc::new(RefCell::new(Vec::new()));
        (
            Self {
                calls: Rc::clone(&calls),
            },
            calls,
        )
    }
}

impl ApprovalAnswerPort for RecordingPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.calls.borrow_mut().push(call);
        Ok(())
    }
}

fn install_port(view: &Entity<TimelineView>, visual: &mut VisualTestContext) -> Calls {
    let (port, calls) = RecordingPort::new();
    view.update(visual, |view, cx| {
        view.set_answer_port(Box::new(port));
        cx.notify();
    });
    calls
}

fn approval_item(
    request_id: &str,
    kind: &str,
    detail: &str,
    reason: Option<&str>,
    paths_unknown: bool,
    status: &str,
    ordinal: u64,
) -> Value {
    json!({"item_id": format!("request:{request_id}"), "thread_id": "t1", "run_id": "r1", "ordinal": ordinal, "type": "approval_request", "status": status, "body": {"request_id": request_id, "kind": kind, "detail": detail, "reason": reason, "paths_unknown": paths_unknown, "started_at": "t"}, "updated_at": "t"})
}

fn pending_request(request_id: &str, kind: &str) -> Value {
    json!({"request_id": request_id, "kind": kind, "state": "pending", "answer_state": "live", "created_at": "t"})
}

fn build_thread(
    thread_id: &str,
    revision: u64,
    pending: Vec<Value>,
    items: Vec<Value>,
) -> ThreadData {
    let projection = json!({"thread": {"thread_id": thread_id, "title": "Alpha"}, "runs": [], "pending_requests": pending, "items": items});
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

fn command_card(revision: u64, detail: &str, reason: Option<&str>) -> ThreadData {
    build_thread(
        "t1",
        revision,
        vec![pending_request("req-1", "command")],
        vec![approval_item(
            "req-1", "command", detail, reason, false, "waiting", 1,
        )],
    )
}

fn answered_command_card(detail: &str) -> ThreadData {
    build_thread(
        "t1",
        2,
        Vec::new(),
        vec![approval_item(
            "req-1",
            "command",
            detail,
            None,
            false,
            "completed",
            1,
        )],
    )
}

fn file_change_card(revision: u64, detail: &str) -> ThreadData {
    build_thread(
        "t1",
        revision,
        vec![pending_request("req-2", "file change")],
        vec![approval_item(
            "req-2",
            "file change",
            detail,
            None,
            true,
            "waiting",
            1,
        )],
    )
}

fn message(id: &str, ordinal: u64) -> Value {
    json!({"item_id": id, "thread_id": "t1", "run_id": "r1", "ordinal": ordinal, "type": "message", "status": "completed", "body": {"role": "user", "maker": "user", "text": "row", "created_at": "t"}, "updated_at": "t"})
}

fn a11y_tree(visual: &mut VisualTestContext) -> String {
    visual.simulate_accessibility_activation();
    draw(visual);
    visual
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default()
}

fn long_command() -> String {
    let mut text = String::from("echo ok \u{202E}run\u{200B}\n");
    for line in 2..=50 {
        text.push_str(&format!("line {line}\n"));
    }
    text
}

fn click_at(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("click target");
    visual.simulate_click(bounds.center(), Modifiers::default());
    draw(visual);
}

fn press_key(visual: &mut VisualTestContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).expect("keystroke");
    visual.simulate_keystrokes(key);
    visual.simulate_event(KeyUpEvent { keystroke });
    draw(visual);
}

fn command_calls(calls: &Calls) -> Vec<ApprovalAnswerCall> {
    calls.borrow().clone()
}

#[gpui::test]
fn b66_b67_a35_long_command_box_is_a_tab_stop_and_scrolls_by_keys(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    set_thread(&view, visual, "t1", command_card(1, &long_command(), None));
    assert!(
        visual
            .debug_bounds("scroll-bar-approval-detail-request:req-1")
            .is_some()
    );
    let focus = view
        .read_with(visual, |view, _| {
            view.approval_focus_handle("scroll-detail:request:req-1")
        })
        .expect("box focus");
    assert!(focus.tab_stop);
    visual.update(|window, cx| window.focus(&focus, cx));
    let offset = |visual: &mut VisualTestContext| {
        view.read_with(visual, |view, _| {
            view.approval
                .scroll
                .borrow()
                .get("request:req-1")
                .map_or(0.0, |handles| -handles.detail.offset().y.as_f32())
        })
    };
    press_key(visual, "pagedown");
    let paged = offset(visual);
    assert!(paged > 0.0);
    press_key(visual, "end");
    let named = view.read_with(visual, |view, _| {
        view.approval
            .scroll
            .borrow()
            .get("request:req-1")
            .map_or(0.0, |handles| handles.detail.max_offset().y.as_f32())
    });
    assert!(offset(visual) >= named - 1.0);
    set_thread(&view, visual, "t1", command_card(2, "cargo test", None));
    assert!(
        visual
            .debug_bounds("scroll-bar-approval-detail-request:req-1")
            .is_none()
    );
    assert!(
        view.read_with(visual, |view, _| {
            view.approval_focus_handle("scroll-detail:request:req-1")
        })
        .is_none()
    );
}

#[gpui::test]
fn b2_b3_b4_b29_b30_b31_b34_a1_a16_command_card_shows_box_hint_names(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    let _ = install_port(&view, visual);
    set_thread(
        &view,
        visual,
        "t1",
        command_card(
            1,
            &long_command(),
            Some("keep \u{202E}words\u{200B} in order"),
        ),
    );
    let text_bounds = visual
        .debug_bounds("timeline-approval-text-req-1")
        .expect("approval text box");
    assert!(text_bounds.size.height.as_f32() <= 161.0);
    assert!(
        visual
            .debug_bounds("timeline-approval-hint-req-1")
            .is_some()
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-reason-req-1")
            .is_some()
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-approve-req-1")
            .is_some()
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-decline-req-1")
            .is_some()
    );
    let tree = a11y_tree(visual);
    assert!(tree.contains("Command approval request"));
    assert!(tree.contains("Approve command request"));
    assert!(tree.contains("Decline command request"));
    assert!(tree.contains("U+202E"));
    assert!(tree.contains("U+200B"));
    assert!(tree.contains("Scroll to read the full text."));
}

#[gpui::test]
fn b3_a1_file_change_card_shows_three_paths_and_unknown_paths_note(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    set_thread(
        &view,
        visual,
        "t1",
        file_change_card(1, "/work/a.txt\n/work/b.txt\n/work/c.txt"),
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-paths-note-req-2")
            .is_some()
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-text-req-2")
            .is_some()
    );
    let tree = a11y_tree(visual);
    assert!(tree.contains("/work/a.txt"));
    assert!(tree.contains("/work/b.txt"));
    assert!(tree.contains("/work/c.txt"));
    assert!(tree.contains("File change approval request"));
    assert!(tree.contains("The server could not read one or more paths of this change."));
}

#[gpui::test]
fn b6_b8_b12_b35_a2_a19_click_answers_once_disables_and_failure_gives_actions_back(
    cx: &mut TestAppContext,
) {
    let (view, visual) = open_view(cx);
    let calls = install_port(&view, visual);
    set_thread(&view, visual, "t1", command_card(1, "cargo test", None));
    click_at(visual, "timeline-approval-approve-req-1");
    assert_eq!(command_calls(&calls).len(), 1);
    let command_id = command_calls(&calls)
        .first()
        .map(|call| call.command_id.clone())
        .expect("command id");
    click_at(visual, "timeline-approval-decline-req-1");
    assert_eq!(command_calls(&calls).len(), 1);
    view.update(visual, |view, cx| {
        view.answer_finished(
            &command_id,
            Err(ApprovalAnswerError::Message("server refused".to_string())),
            cx,
        );
    });
    draw(visual);
    assert!(
        visual
            .debug_bounds("timeline-approval-error-req-1")
            .is_some()
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-approve-req-1")
            .is_some()
    );
    assert!(a11y_tree(visual).contains("server refused"));
    click_at(visual, "timeline-approval-approve-req-1");
    assert_eq!(command_calls(&calls).len(), 2);
}

#[gpui::test]
fn b11_b18_a6_card_leaves_on_end_and_late_reply_error_shows_no_notice(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    let calls = install_port(&view, visual);
    set_thread(&view, visual, "t1", command_card(1, "cargo test", None));
    click_at(visual, "timeline-approval-approve-req-1");
    let command_id = command_calls(&calls)
        .first()
        .map(|call| call.command_id.clone())
        .expect("command id");
    let ended = build_thread(
        "t1",
        2,
        Vec::new(),
        vec![approval_item(
            "req-1",
            "command",
            "cargo test",
            None,
            false,
            "cancelled",
            1,
        )],
    );
    set_thread(&view, visual, "t1", ended.clone());
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_none()
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-done-req-1")
            .is_some()
    );
    view.update(visual, |view, cx| {
        view.answer_finished(&command_id, Err(ApprovalAnswerError::RequestEnded), cx);
    });
    draw(visual);
    assert!(
        visual
            .debug_bounds("timeline-approval-error-req-1")
            .is_none()
    );
}

#[gpui::test]
fn b32_a16_card_does_not_take_focus_and_no_key_from_root_answers(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    let before = visual.update(|window, cx| window.focused(cx).map(|handle| format!("{handle:?}")));
    let calls = install_port(&view, visual);
    set_thread(&view, visual, "t1", command_card(1, "cargo test", None));
    press_key(visual, "enter");
    assert_eq!(command_calls(&calls).len(), 0);
    let after = visual.update(|window, cx| window.focused(cx).map(|handle| format!("{handle:?}")));
    assert_eq!(before, after);
}

#[gpui::test]
fn b32_a16_enter_and_space_on_focused_button_answer(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    let calls = install_port(&view, visual);
    set_thread(&view, visual, "t1", command_card(1, "cargo test", None));
    let handle = view
        .read_with(visual, |view, _| {
            view.approval_focus_handle("approve:request:req-1")
        })
        .expect("approve focus handle");
    visual.update(|window, cx| window.focus(&handle, cx));
    draw(visual);
    press_key(visual, "enter");
    assert_eq!(command_calls(&calls).len(), 1);
    let second = build_thread(
        "t1",
        2,
        vec![pending_request("req-2", "command")],
        vec![approval_item(
            "req-2",
            "command",
            "cargo test",
            None,
            false,
            "waiting",
            1,
        )],
    );
    set_thread(&view, visual, "t1", second);
    let handle = view
        .read_with(visual, |view, _| {
            view.approval_focus_handle("approve:request:req-2")
        })
        .expect("second approve focus handle");
    visual.update(|window, cx| window.focus(&handle, cx));
    draw(visual);
    press_key(visual, "space");
    assert_eq!(command_calls(&calls).len(), 2);
}

#[gpui::test]
fn b27_card_above_reader_keeps_the_view_place(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    let items: Vec<Value> = (1..=30)
        .map(|index| message(&format!("u{index}"), index))
        .collect();
    set_thread(
        &view,
        visual,
        "t1",
        build_thread("t1", 1, Vec::new(), items.clone()),
    );
    wait_for_entries(&view, visual, 30);
    view.update(visual, |view, cx| {
        view.model.person_scrolled(200.0);
        view.list.scroll_to(ListOffset {
            item_ix: 2,
            offset_in_item: px(0.0),
        });
        cx.notify();
    });
    draw(visual);
    let top_before = view.read_with(visual, |view, _| view.list.logical_scroll_top());
    let mut next_items = items;
    next_items.push(approval_item(
        "req-1",
        "command",
        "cargo test",
        None,
        false,
        "waiting",
        31,
    ));
    set_thread(
        &view,
        visual,
        "t1",
        build_thread(
            "t1",
            2,
            vec![pending_request("req-1", "command")],
            next_items,
        ),
    );
    draw(visual);
    let top_after = view.read_with(visual, |view, _| view.list.logical_scroll_top());
    assert_eq!(top_before.item_ix, top_after.item_ix);
    assert!((top_before.offset_in_item.as_f32() - top_after.offset_in_item.as_f32()).abs() < 0.1);
    assert!(!view.read_with(visual, |view, _| view.model.follow().is_following()));
}

fn wait_for_entries(view: &Entity<TimelineView>, visual: &mut VisualTestContext, count: usize) {
    for _ in 0..8 {
        draw(visual);
        if view.read_with(visual, |view, _| view.entry_count) == count {
            return;
        }
    }
}

#[gpui::test]
fn b29_b31_a16_long_reason_gets_bounded_box_and_hint(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    let _ = install_port(&view, visual);
    let reason = long_command();
    set_thread(
        &view,
        visual,
        "t1",
        command_card(1, "cargo test", Some(&reason)),
    );
    let bounds = visual
        .debug_bounds("timeline-approval-reason-req-1")
        .expect("reason box");
    assert!(bounds.size.height.as_f32() <= 161.0);
    assert!(
        visual
            .debug_bounds("timeline-approval-reason-hint-req-1")
            .is_some()
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-approve-req-1")
            .is_some()
    );
}

#[gpui::test]
fn a6_a16_ended_row_keeps_bounded_text_box_and_hint(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    let detail = long_command();
    let ended = build_thread(
        "t1",
        1,
        Vec::new(),
        vec![approval_item(
            "req-1",
            "command",
            &detail,
            None,
            false,
            "cancelled",
            1,
        )],
    );
    set_thread(&view, visual, "t1", ended);
    let bounds = visual
        .debug_bounds("timeline-approval-done-text-req-1")
        .expect("ended text box");
    assert!(bounds.size.height.as_f32() <= 161.0);
    assert!(
        visual
            .debug_bounds("timeline-approval-done-hint-req-1")
            .is_some()
    );
}

#[gpui::test]
fn b30_two_draws_of_one_card_parse_the_text_once(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    let _ = install_port(&view, visual);
    crate::approval_text::reset_parse_count();
    set_thread(&view, visual, "t1", command_card(1, "cargo test", None));
    draw(visual);
    assert_eq!(crate::approval_text::parse_count(), 1);
}

#[gpui::test]
fn a16_tab_focus_reaches_both_actions(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    let _ = install_port(&view, visual);
    set_thread(&view, visual, "t1", command_card(1, "cargo test", None));
    let approve = view
        .read_with(visual, |view, _| {
            view.approval_focus_handle("approve:request:req-1")
        })
        .expect("approve focus");
    let decline = view
        .read_with(visual, |view, _| {
            view.approval_focus_handle("decline:request:req-1")
        })
        .expect("decline focus");
    let first = visual.update(|window, cx| {
        window.focus_next(cx);
        (approve.is_focused(window), decline.is_focused(window))
    });
    draw(visual);
    let second = visual.update(|window, cx| {
        window.focus_next(cx);
        (approve.is_focused(window), decline.is_focused(window))
    });
    assert!(first.0 || first.1);
    assert!(second.0 || second.1);
    assert_ne!(first, second);
}

#[gpui::test]
fn b66_card_answer_during_a_drag_ends_the_bar_drag(cx: &mut TestAppContext) {
    let (view, visual) = open_view(cx);
    set_thread(&view, visual, "t1", command_card(1, &long_command(), None));
    let weak = view.read_with(visual, |view, _| {
        let map = view.approval.scroll.borrow();
        let handles = map.get("request:req-1").expect("handles");
        handles.detail_bar.as_ref().expect("detail bar").downgrade()
    });
    let thumb = visual
        .debug_bounds("scroll-bar-approval-detail-request:req-1-thumb")
        .expect("thumb");
    visual.simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    draw(visual);
    let dragging = view.read_with(visual, |view, cx| {
        view.approval
            .scroll
            .borrow()
            .get("request:req-1")
            .and_then(|handles| handles.detail_bar.clone())
            .is_some_and(|bar| bar.read(cx).is_dragging())
    });
    assert!(dragging);
    set_thread(&view, visual, "t1", answered_command_card(&long_command()));
    assert!(weak.upgrade().is_none());
    assert!(
        visual
            .debug_bounds("scroll-bar-approval-detail-request:req-1")
            .is_none()
    );
    let done_bar: Entity<ScrollBarView> = view
        .read_with(visual, |view, _| {
            view.approval
                .scroll
                .borrow()
                .get("request:req-1")
                .and_then(|handles| handles.done_bar.clone())
        })
        .expect("done bar");
    assert!(!done_bar.read_with(visual, |bar, _| bar.is_dragging()));
    let target = point(thumb.center().x, thumb.center().y + px(60.0));
    visual.simulate_mouse_move(target, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
    draw(visual);
    assert!(!done_bar.read_with(visual, |bar, _| bar.is_dragging()));
}

fn thread_with_card_in_middle() -> ThreadData {
    let mut items: Vec<Value> = (1..=20)
        .map(|index| message(&format!("u{index}"), index))
        .collect();
    items.push(approval_item(
        "req-1",
        "command",
        &long_command(),
        None,
        false,
        "waiting",
        21,
    ));
    for index in 22..=41 {
        items.push(message(&format!("u{index}"), index));
    }
    build_thread("t1", 1, vec![pending_request("req-1", "command")], items)
}

fn detail_offset(view: &Entity<TimelineView>, visual: &VisualTestContext) -> f32 {
    view.read_with(visual, |view, _| {
        view.approval
            .scroll
            .borrow()
            .get("request:req-1")
            .map_or(0.0, |handles| -handles.detail.offset().y.as_f32())
    })
}

fn wheel_down(visual: &mut VisualTestContext, position: Point<Pixels>) {
    visual.simulate_mouse_move(position, None, Modifiers::none());
    visual.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-80.0))),
        ..Default::default()
    });
    draw(visual);
}

fn timeline_scroll_place(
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

fn open_card_in_middle(cx: &mut TestAppContext) -> (Entity<TimelineView>, &mut VisualTestContext) {
    let (view, visual) = open_view(cx);
    visual.simulate_resize(size(px(800.0), px(500.0)));
    draw(visual);
    set_thread(&view, visual, "t1", thread_with_card_in_middle());
    wait_for_entries(&view, visual, 41);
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

#[gpui::test]
fn b66_wheel_over_card_bar_scrolls_box_and_not_timeline(cx: &mut TestAppContext) {
    let (view, visual) = open_card_in_middle(cx);
    let max = view.read_with(visual, |view, _| view.list.max_offset_for_scrollbar().y);
    assert!(max > px(0.0), "timeline max offset {:?}", max);
    let timeline_before = timeline_scroll_place(&view, visual);
    let box_before = detail_offset(&view, visual);
    let hit = visual
        .debug_bounds("scroll-bar-approval-detail-request:req-1")
        .expect("card bar");
    let thumb = visual
        .debug_bounds("scroll-bar-approval-detail-request:req-1-thumb")
        .expect("card thumb");
    wheel_down(visual, thumb.center());
    let box_after_thumb = detail_offset(&view, visual);
    assert!(
        box_after_thumb > box_before,
        "box thumb offset {box_after_thumb} before {box_before}"
    );
    assert_eq!(timeline_scroll_place(&view, visual), timeline_before);
    let moved = visual
        .debug_bounds("scroll-bar-approval-detail-request:req-1-thumb")
        .expect("moved card thumb");
    let on_track = point(hit.center().x, hit.bottom() - px(4.0));
    assert!(
        on_track.y > moved.bottom(),
        "card track {:?} thumb bottom {:?}",
        on_track.y,
        moved.bottom()
    );
    wheel_down(visual, on_track);
    let box_after_track = detail_offset(&view, visual);
    assert!(
        box_after_track > box_after_thumb,
        "box track offset {box_after_track} after_thumb {box_after_thumb}"
    );
    assert_eq!(timeline_scroll_place(&view, visual), timeline_before);
}
