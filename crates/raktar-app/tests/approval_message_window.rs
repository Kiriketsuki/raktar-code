mod support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerError, ApprovalAnswerPort};
use raktar_app::approval_decline::DeclineOutcome;
use raktar_app::approval_decline_texts;
use raktar_app::approval_hold::APPROVAL_HOLD_DELAY;
use raktar_app::chooser_texts;
use raktar_app::composer_texts;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::permission_mode_view::SetPermissionModeCall;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_client::{
    ApprovalDecision, MessageDelivery, PermissionMode, SendMessageReply,
    SetThreadPermissionModeInput, SetThreadPermissionModeReply,
};
use serde_json::{Value, json};
use support::composer::*;

type AnswerCalls = Rc<RefCell<Vec<ApprovalAnswerCall>>>;

const PLACE_TOLERANCE: f32 = 1.0;

struct RecordingAnswerPort {
    calls: AnswerCalls,
}

impl RecordingAnswerPort {
    fn new() -> (Self, AnswerCalls) {
        let calls = Rc::new(RefCell::new(Vec::new()));
        (
            Self {
                calls: Rc::clone(&calls),
            },
            calls,
        )
    }
}

impl ApprovalAnswerPort for RecordingAnswerPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.calls.borrow_mut().push(call);
        Ok(())
    }
}

#[derive(Default)]
struct RecordingModeCall {
    calls: Mutex<Vec<(String, SetThreadPermissionModeInput)>>,
}

impl RecordingModeCall {
    fn calls(&self) -> Vec<(String, SetThreadPermissionModeInput)> {
        self.calls.lock().expect("mode calls").clone()
    }
}

impl SetPermissionModeCall for RecordingModeCall {
    fn start_set_permission_mode(&self, command_id: String, input: SetThreadPermissionModeInput) {
        self.calls
            .lock()
            .expect("mode calls")
            .push((command_id, input));
    }
}

fn pending_entry(request_id: &str, answer_state: &str) -> Value {
    json!({
        "request_id": request_id,
        "kind": "command",
        "state": "pending",
        "answer_state": answer_state,
        "created_at": "2026-12-24T12:00:00Z"
    })
}

fn approval_item(request_id: &str, detail: &str, ordinal: u64) -> Value {
    json!({
        "item_id": format!("request:{request_id}"),
        "thread_id": THREAD_ID,
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "approval_request",
        "status": "waiting",
        "body": {
            "request_id": request_id,
            "kind": "command",
            "detail": detail,
            "reason": "Need permission to run this command.",
            "paths_unknown": false,
            "started_at": "2026-12-24T12:00:00Z"
        },
        "updated_at": "2026-12-24T12:00:00Z"
    })
}

fn projection_with_cards(
    mode: &str,
    pending: Vec<Value>,
    items: Vec<Value>,
    position: u64,
) -> Value {
    json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m1",
            "permission_mode": mode
        },
        "runs": [{"run_id": "r1", "ordinal": 1, "status": "running"}],
        "pending_requests": pending,
        "items": items,
        "position": position
    })
}

fn two_cards_projection() -> Value {
    projection_with_cards(
        "ask_first",
        vec![
            pending_entry("req-1", "live"),
            pending_entry("req-2", "live"),
        ],
        vec![
            approval_item("req-1", "echo one", 1),
            approval_item("req-2", "echo two", 2),
        ],
        1,
    )
}

fn one_card_projection(request_id: &str, answer_state: &str) -> Value {
    projection_with_cards(
        "ask_first",
        vec![pending_entry(request_id, answer_state)],
        vec![approval_item(request_id, "echo one", 1)],
        1,
    )
}

fn live_environment() -> EnvironmentViewData {
    let record = json!({
        "provider_id": "local",
        "status": "ready",
        "found": true,
        "version": null,
        "sign_in_status": "unknown",
        "message": null,
        "checked_at": "2026-12-24T12:00:00Z",
        "models": [{"id": "m1", "name": "Model 1", "default_flag": true}],
        "permission_modes": ["ask_first", "accept_edits", "unrestricted"]
    });
    let settings = LocalAgentSettings {
        provider_id: "local".to_string(),
        enabled: true,
        display_name: Some("Local agent".to_string()),
        executable: String::new(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    };
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({})),
        server_settings: Arc::new(json!({})),
        keyboard_bindings: Arc::new(Default::default()),
        provider_records: Arc::new(Value::Array(vec![record])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(None),
    }))
}

fn install_ports(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    dir: &TempDir,
) -> (AnswerCalls, Arc<RecordingSendCall>) {
    let (port, answers) = RecordingAnswerPort::new();
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(visual, window, |view, _window, cx| {
        view.set_timeline_answer_port(Box::new(port), cx);
        view.set_send_call(send_call.clone());
    });
    (answers, send_call)
}

fn apply_revision(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    revision: u64,
    projection: Value,
) {
    let mut data = thread_data(THREAD_ID, projection);
    data.revision = revision;
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(data), cx);
    });
    support::draw(visual);
    support::draw(visual);
}

#[gpui::test]
fn b23_a12_composer_note_shows_for_visible_live_cards_and_hides_for_stale(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "b23-note", |_| {});
    setup_thread(
        &mut visual,
        window,
        projection_with_cards("ask_first", Vec::new(), Vec::new(), 1),
    );
    assert!(
        visual
            .debug_bounds(approval_decline_texts::COMPOSER_APPROVAL_NOTE_ID)
            .is_none()
    );

    apply_revision(&mut visual, window, 2, one_card_projection("req-1", "live"));
    assert!(
        visual
            .debug_bounds(approval_decline_texts::COMPOSER_APPROVAL_NOTE_ID)
            .is_some()
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(approval_decline_texts::COMPOSER_APPROVAL_NOTE_ONE));

    apply_revision(&mut visual, window, 3, two_cards_projection());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(approval_decline_texts::COMPOSER_APPROVAL_NOTE_MANY));

    apply_revision(
        &mut visual,
        window,
        4,
        one_card_projection("req-stale", "gone"),
    );
    assert!(
        visual
            .debug_bounds(approval_decline_texts::COMPOSER_APPROVAL_NOTE_ID)
            .is_none()
    );
}

#[gpui::test]
fn b24_b25_a12_two_visible_cards_decline_in_order_then_send_message(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "a12-two-cards", |_| {});
    setup_thread(&mut visual, window, two_cards_projection());
    let (answers, send_call) = install_ports(&mut visual, window, &dir);

    visual.simulate_input("Use plan B");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);

    assert_eq!(answers.borrow().len(), 1);
    assert_eq!(answers.borrow()[0].input.request_id, "req-1");
    assert_eq!(
        answers.borrow()[0].input.decision,
        ApprovalDecision::Decline
    );
    assert!(send_call.requests().is_empty());
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("Use plan B")
    );

    let first_cmd = answers.borrow()[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&first_cmd, Ok(()), cx);
    });
    support::draw(&mut visual);

    assert_eq!(answers.borrow().len(), 2);
    assert_eq!(answers.borrow()[1].input.request_id, "req-2");
    assert_eq!(
        answers.borrow()[1].input.decision,
        ApprovalDecision::Decline
    );
    assert!(send_call.requests().is_empty());

    let second_cmd = answers.borrow()[1].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&second_cmd, Ok(()), cx);
    });
    let sends = wait_send_calls(&mut visual, window, &send_call, 1);
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].1.text, "Use plan B");
    assert_eq!(sends[0].1.delivery, MessageDelivery::Steer);
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
}

#[gpui::test]
fn b24_b26_e12_a13_second_answer_refused_stops_message_and_keeps_text(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "a13-second-refused", |_| {});
    setup_thread(&mut visual, window, two_cards_projection());
    let (answers, send_call) = install_ports(&mut visual, window, &dir);

    visual.simulate_input("Keep this text");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let first_cmd = answers.borrow()[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&first_cmd, Ok(()), cx);
    });
    support::draw(&mut visual);
    let second_cmd = answers.borrow()[1].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&second_cmd, Err(ApprovalAnswerError::RequestEnded), cx);
    });
    settle_poll(&mut visual, window);

    assert!(send_call.requests().is_empty());
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("Keep this text")
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(approval_decline_texts::DECLINE_ANOTHER_CLIENT_TEXT));
}

#[gpui::test]
fn b26_a13_new_request_during_declines_stops_message_and_shows_notice(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "a13-new-request", |_| {});
    setup_thread(&mut visual, window, two_cards_projection());
    let (answers, send_call) = install_ports(&mut visual, window, &dir);

    visual.simulate_input("New direction");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(answers.borrow().len(), 1);

    let with_third = projection_with_cards(
        "ask_first",
        vec![
            pending_entry("req-1", "live"),
            pending_entry("req-2", "live"),
            pending_entry("req-3", "live"),
        ],
        vec![
            approval_item("req-1", "echo one", 1),
            approval_item("req-2", "echo two", 2),
            approval_item("req-3", "echo three", 3),
        ],
        2,
    );
    apply_revision(&mut visual, window, 2, with_third);

    let first_cmd = answers.borrow()[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&first_cmd, Ok(()), cx);
    });
    settle_poll(&mut visual, window);

    assert_eq!(answers.borrow().len(), 1);
    assert!(send_call.requests().is_empty());
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("New direction")
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(approval_decline_texts::DECLINE_NEW_REQUEST_TEXT));
}

#[gpui::test]
fn b26_text_changed_during_declines_stops_message_and_shows_notice(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "b26-text-changed", |_| {});
    setup_thread(&mut visual, window, two_cards_projection());
    let (answers, send_call) = install_ports(&mut visual, window, &dir);

    visual.simulate_input("First draft");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    visual.simulate_input(" edited");
    support::draw(&mut visual);

    let first_cmd = answers.borrow()[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&first_cmd, Ok(()), cx);
    });
    settle_poll(&mut visual, window);

    assert_eq!(answers.borrow().len(), 1);
    assert!(send_call.requests().is_empty());
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("First draft edited")
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(approval_decline_texts::DECLINE_TEXT_CHANGED_TEXT));
}

#[gpui::test]
fn b26_a13_open_other_thread_during_declines_stops_silently_and_keeps_draft(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = open_window(cx, "a13-switch-during", |_| {});
    setup_thread(&mut visual, window, two_cards_projection());
    let (answers, send_call) = install_ports(&mut visual, window, &dir);

    visual.simulate_input("Stay in thread one");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(answers.borrow().len(), 1);

    open_thread(
        &mut visual,
        window,
        OTHER_THREAD_ID,
        json!({"runs": [], "items": []}),
    );
    let first_cmd = answers.borrow()[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&first_cmd, Ok(()), cx);
    });
    settle_poll(&mut visual, window);

    assert_eq!(answers.borrow().len(), 1);
    assert!(send_call.requests().is_empty());
    let notice_ids = with_main_view(&mut visual, window, |view, _window, cx| view.notice_ids(cx));
    assert!(
        !notice_ids
            .iter()
            .any(|id| id == approval_decline_texts::DECLINE_STOPPED_NOTICE_ID)
    );

    open_thread(&mut visual, window, THREAD_ID, two_cards_projection());
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("Stay in thread one")
    );
}

#[gpui::test]
fn b26_open_other_thread_before_first_decline_sends_message_to_first_thread(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = open_window(cx, "b26-switch-before", |_| {});
    setup_thread(&mut visual, window, two_cards_projection());
    let (answers, send_call) = install_ports(&mut visual, window, &dir);
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.pause_decline_flush_for_test(true);
    });

    visual.simulate_input("Go to first thread");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert!(answers.borrow().is_empty());

    open_thread(
        &mut visual,
        window,
        OTHER_THREAD_ID,
        json!({"runs": [], "items": []}),
    );
    let sends = wait_send_calls(&mut visual, window, &send_call, 1);
    assert!(answers.borrow().is_empty());
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].1.thread_id, THREAD_ID);
    assert_eq!(sends[0].1.text, "Go to first thread");
}

#[gpui::test]
fn b166_restart_in_middle_of_declines_finds_text_in_saved_draft(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "b166-restart-draft", |_| {});
    setup_thread(&mut visual, window, one_card_projection("req-1", "live"));
    let (answers, _send_call) = install_ports(&mut visual, window, &dir);

    visual.simulate_input("Survive restart during decline");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(answers.borrow().len(), 1);

    let saved = FileStateStore::new(dir.path()).load_state();
    let key = raktar_app::local_state::ThreadTextKey::new(ENVIRONMENT_ID, THREAD_ID);
    assert_eq!(
        saved.thread_texts.unsent_text(&key),
        Some("Survive restart during decline")
    );
}

#[gpui::test]
fn b28_a15_typing_hold_hides_new_card_reveals_on_timer_blur_and_send_without_declining(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = open_window(cx, "b28-a15-hold", |_| {});
    setup_thread(
        &mut visual,
        window,
        projection_with_cards("ask_first", Vec::new(), Vec::new(), 1),
    );
    let (answers, send_call) = install_ports(&mut visual, window, &dir);

    visual.simulate_input("a");
    support::draw(&mut visual);
    apply_revision(&mut visual, window, 2, one_card_projection("req-1", "live"));
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_none()
    );
    assert!(
        visual
            .debug_bounds(approval_decline_texts::COMPOSER_APPROVAL_NOTE_ID)
            .is_none()
    );

    visual.executor().advance_clock(Duration::from_millis(1000));
    visual.simulate_input("b");
    support::draw(&mut visual);
    visual.executor().advance_clock(Duration::from_millis(1000));
    visual.run_until_parked();
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_none()
    );

    visual.executor().advance_clock(Duration::from_millis(500));
    visual.run_until_parked();
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_some()
    );
    assert!(
        visual
            .debug_bounds(approval_decline_texts::COMPOSER_APPROVAL_NOTE_ID)
            .is_some()
    );

    visual.simulate_input("c");
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_some()
    );

    apply_revision(&mut visual, window, 3, two_cards_projection());
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_some()
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-2")
            .is_none()
    );

    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-2")
            .is_some()
    );
    assert_eq!(answers.borrow().len(), 1);
    assert_eq!(answers.borrow()[0].input.request_id, "req-1");

    let first_cmd = answers.borrow()[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&first_cmd, Ok(()), cx);
    });
    let sends = wait_send_calls(&mut visual, window, &send_call, 1);
    assert_eq!(answers.borrow().len(), 1);
    assert_eq!(sends[0].1.text, "abc");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&sends[0].0, Ok(SendMessageReply { cursor: 1 }), cx);
    });

    visual.simulate_input("blur");
    support::draw(&mut visual);
    apply_revision(&mut visual, window, 4, one_card_projection("req-3", "live"));
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-3")
            .is_none()
    );
    focus_root(&mut visual, window);
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-3")
            .is_some()
    );
    let _ = APPROVAL_HOLD_DELAY;
}

#[gpui::test]
fn b36_a19_second_press_of_send_with_and_without_text(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "b36-second-send", |_| {});
    setup_thread(&mut visual, window, one_card_projection("req-1", "live"));
    let (answers, send_call) = install_ports(&mut visual, window, &dir);

    visual.simulate_input("first");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(answers.borrow().len(), 1);

    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(answers.borrow().len(), 1);
    assert!(send_call.requests().is_empty());
    let notice_ids = with_main_view(&mut visual, window, |view, _window, cx| view.notice_ids(cx));
    assert!(
        notice_ids
            .iter()
            .any(|id| id == composer_texts::SEND_PENDING_NOTICE_ID)
    );

    let send_bounds = visual.debug_bounds("composer-send").expect("send button");
    visual.simulate_click(send_bounds.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(answers.borrow().len(), 1);
    assert!(send_call.requests().is_empty());

    // Clear composer text and verify a second press without text shows no new notice.
    set_composer_text(&mut visual, window, "");
    visual.executor().advance_clock(Duration::from_secs(6));
    visual.run_until_parked();
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(answers.borrow().len(), 1);
    let notice_ids_empty =
        with_main_view(&mut visual, window, |view, _window, cx| view.notice_ids(cx));
    assert!(
        !notice_ids_empty
            .iter()
            .any(|id| id == composer_texts::SEND_PENDING_NOTICE_ID)
    );

    let cmd = answers.borrow()[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_decline_answer(&cmd, DeclineOutcome::TimeLimit, cx);
    });
    settle_poll(&mut visual, window);
    assert!(send_call.requests().is_empty());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(approval_decline_texts::DECLINE_TIME_LIMIT_TEXT));
}

#[gpui::test]
fn b15_b24_mode_command_runs_before_declines_and_message(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "mode-decline-send-order", |_| {});
    setup_thread(&mut visual, window, one_card_projection("req-1", "live"));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_environment_data(live_environment(), cx);
    });
    support::draw(&mut visual);
    let mode_call = Arc::new(RecordingModeCall::default());
    let (answers, send_call) = install_ports(&mut visual, window, &dir);
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_set_permission_mode_call(mode_call.clone());
    });

    let mode_bounds = visual
        .debug_bounds(chooser_texts::MODE_CONTROL_ID)
        .expect("mode control");
    visual.simulate_click(mode_bounds.center(), Modifiers::none());
    support::draw(&mut visual);
    support::draw(&mut visual);
    let row_bounds = visual
        .debug_bounds("permission-mode-row-2")
        .expect("unrestricted row");
    visual.simulate_click(row_bounds.center(), Modifiers::none());
    support::draw(&mut visual);
    support::draw(&mut visual);

    visual.simulate_input("Ordered send");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);

    let mode_calls = mode_call.calls();
    assert_eq!(mode_calls.len(), 1);
    assert_eq!(
        mode_calls[0].1.permission_mode,
        PermissionMode::Unrestricted
    );
    assert!(answers.borrow().is_empty());
    assert!(send_call.requests().is_empty());

    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::SetThreadPermissionMode {
                command_id: mode_calls[0].0.clone(),
                result: Ok(SetThreadPermissionModeReply { cursor: 5 }),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    assert_eq!(answers.borrow().len(), 1);
    assert_eq!(answers.borrow()[0].input.request_id, "req-1");
    assert!(send_call.requests().is_empty());

    let decline_cmd = answers.borrow()[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&decline_cmd, Ok(()), cx);
    });
    let sends = wait_send_calls(&mut visual, window, &send_call, 1);
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].1.text, "Ordered send");
}

#[gpui::test]
fn overflow_more_content_than_window_keeps_composer_note_and_send_visible(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "approval-overflow", |_| {});
    let mut items = Vec::new();
    for index in 1..=20u64 {
        items.push(json!({
            "item_id": format!("msg-{index}"),
            "thread_id": THREAD_ID,
            "run_id": "r1",
            "ordinal": index,
            "type": "message",
            "status": "completed",
            "body": {
                "role": if index % 2 == 1 { "user" } else { "assistant" },
                "maker": if index % 2 == 1 { "user" } else { "agent" },
                "text": format!("Line {index} with enough text to overflow the window height."),
                "created_at": "2026-12-24T12:00:00Z"
            },
            "updated_at": "2026-12-24T12:00:00Z"
        }));
    }
    items.push(approval_item("req-1", "cargo test --workspace", 21));
    items.push(approval_item("req-2", "git status", 22));
    let projection = projection_with_cards(
        "ask_first",
        vec![
            pending_entry("req-1", "live"),
            pending_entry("req-2", "live"),
        ],
        items,
        1,
    );
    setup_thread(&mut visual, window, projection);
    let long_draft = (1..=10)
        .map(|line| format!("Draft line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    set_composer_text(&mut visual, window, &long_draft);
    support::draw(&mut visual);
    support::draw(&mut visual);

    let viewport = visual.update(|window, _| window.viewport_size());
    let note = visual
        .debug_bounds(approval_decline_texts::COMPOSER_APPROVAL_NOTE_ID)
        .expect("composer approval note");
    let send = visual.debug_bounds("composer-send").expect("composer send");
    let note_top = note.origin.y.as_f32();
    let note_bottom = (note.origin.y + note.size.height).as_f32();
    let send_top = send.origin.y.as_f32();
    let send_bottom = (send.origin.y + send.size.height).as_f32();
    let view_height = viewport.height.as_f32();
    assert!(
        note_top >= -PLACE_TOLERANCE && note_bottom <= send_top + PLACE_TOLERANCE,
        "approval note out of place: note_top={note_top} note_bottom={note_bottom} send_top={send_top}"
    );
    assert!(
        send_bottom <= view_height + PLACE_TOLERANCE,
        "send button clipped: send_bottom={send_bottom} view_height={view_height}"
    );
}
