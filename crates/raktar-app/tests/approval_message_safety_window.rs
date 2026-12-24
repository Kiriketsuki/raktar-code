mod support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::approval_decline_texts;
use raktar_app::chooser_texts;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::permission_mode_view::SetPermissionModeCall;
use raktar_app::shell_runner::ShellEvent;
use raktar_client::{
    ApprovalDecision, ClientError, PermissionMode, SetThreadPermissionModeInput,
    SetThreadPermissionModeReply,
};
use serde_json::{Value, json};
use support::composer::*;

type AnswerCalls = Rc<RefCell<Vec<ApprovalAnswerCall>>>;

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

fn pending_entry(request_id: &str) -> Value {
    json!({
        "request_id": request_id,
        "kind": "command",
        "state": "pending",
        "answer_state": "live",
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

fn projection(
    thread_id: &str,
    mode: &str,
    pending: Vec<Value>,
    items: Vec<Value>,
    position: u64,
) -> Value {
    json!({
        "thread": {
            "thread_id": thread_id,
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

fn install_mode_setup(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    dir: &TempDir,
    initial: Value,
) -> (Arc<RecordingModeCall>, AnswerCalls, Arc<RecordingSendCall>) {
    setup_thread(visual, window, initial);
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_environment_data(live_environment(), cx);
    });
    support::draw(visual);
    let mode_call = Arc::new(RecordingModeCall::default());
    let (port, answers) = RecordingAnswerPort::new();
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(visual, window, |view, _window, cx| {
        view.set_set_permission_mode_call(mode_call.clone());
        view.set_timeline_answer_port(Box::new(port), cx);
        view.set_send_call(send_call.clone());
    });
    (mode_call, answers, send_call)
}

fn choose_unrestricted_mode(visual: &mut VisualTestContext) {
    let mode_bounds = visual
        .debug_bounds(chooser_texts::MODE_CONTROL_ID)
        .expect("mode control");
    visual.simulate_click(mode_bounds.center(), Modifiers::none());
    support::draw(visual);
    support::draw(visual);
    let row_bounds = visual
        .debug_bounds("permission-mode-row-2")
        .expect("unrestricted row");
    visual.simulate_click(row_bounds.center(), Modifiers::none());
    support::draw(visual);
    support::draw(visual);
}

fn apply_revision(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    thread_id: &str,
    revision: u64,
    value: Value,
) {
    let mut data = thread_data(thread_id, value);
    data.revision = revision;
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(data), cx);
    });
    support::draw(visual);
    support::draw(visual);
}

fn reply_mode(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    command_id: String,
    result: Result<SetThreadPermissionModeReply, ClientError>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::SetThreadPermissionMode { command_id, result },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(visual);
    support::draw(visual);
}

#[gpui::test]
fn d1_mode_command_new_request_during_command_declines_nothing_and_stops(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "d1-new-req", |_| {});
    let initial = projection(
        THREAD_ID,
        "ask_first",
        vec![pending_entry("req-1")],
        vec![approval_item("req-1", "echo one", 1)],
        1,
    );
    let (mode_call, answers, send_call) = install_mode_setup(&mut visual, window, &dir, initial);
    choose_unrestricted_mode(&mut visual);

    visual.simulate_input("Mode then send");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let mode_calls = mode_call.calls();
    assert_eq!(mode_calls.len(), 1);
    assert!(answers.borrow().is_empty());

    let with_second = projection(
        THREAD_ID,
        "ask_first",
        vec![pending_entry("req-1"), pending_entry("req-2")],
        vec![
            approval_item("req-1", "echo one", 1),
            approval_item("req-2", "echo two", 2),
        ],
        2,
    );
    apply_revision(&mut visual, window, THREAD_ID, 2, with_second);
    reply_mode(
        &mut visual,
        window,
        mode_calls[0].0.clone(),
        Ok(SetThreadPermissionModeReply { cursor: 5 }),
    );
    settle_poll(&mut visual, window);

    assert!(answers.borrow().is_empty());
    assert!(send_call.requests().is_empty());
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("Mode then send")
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(approval_decline_texts::DECLINE_NEW_REQUEST_TEXT));
}

#[gpui::test]
fn d1_mode_command_held_card_at_press_shows_and_gets_no_decline(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "d1-held-card", |_| {});
    let initial = projection(
        THREAD_ID,
        "ask_first",
        vec![pending_entry("req-1")],
        vec![approval_item("req-1", "echo one", 1)],
        1,
    );
    let (mode_call, answers, send_call) = install_mode_setup(&mut visual, window, &dir, initial);
    choose_unrestricted_mode(&mut visual);

    visual.simulate_input("typing");
    support::draw(&mut visual);
    let with_held = projection(
        THREAD_ID,
        "ask_first",
        vec![pending_entry("req-1"), pending_entry("req-held")],
        vec![
            approval_item("req-1", "echo one", 1),
            approval_item("req-held", "echo held", 2),
        ],
        2,
    );
    apply_revision(&mut visual, window, THREAD_ID, 2, with_held);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_some()
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-held")
            .is_none()
    );

    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-held")
            .is_some()
    );
    let mode_calls = mode_call.calls();
    assert_eq!(mode_calls.len(), 1);
    assert!(answers.borrow().is_empty());

    reply_mode(
        &mut visual,
        window,
        mode_calls[0].0.clone(),
        Ok(SetThreadPermissionModeReply { cursor: 5 }),
    );
    assert_eq!(answers.borrow().len(), 1);
    assert_eq!(answers.borrow()[0].input.request_id, "req-1");
    let cmd = answers.borrow()[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&cmd, Ok(()), cx);
    });
    let sends = wait_send_calls(&mut visual, window, &send_call, 1);
    assert_eq!(answers.borrow().len(), 1);
    assert_eq!(sends[0].1.text, "typing");
}

#[gpui::test]
fn d1_mode_command_request_ended_during_command_gets_no_decline_and_message_goes(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = open_window(cx, "d1-req-ended", |_| {});
    let initial = projection(
        THREAD_ID,
        "ask_first",
        vec![pending_entry("req-1")],
        vec![approval_item("req-1", "echo one", 1)],
        1,
    );
    let (mode_call, answers, send_call) = install_mode_setup(&mut visual, window, &dir, initial);
    choose_unrestricted_mode(&mut visual);

    visual.simulate_input("Go after ended");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let mode_calls = mode_call.calls();
    assert_eq!(mode_calls.len(), 1);

    let cleared = projection(THREAD_ID, "ask_first", Vec::new(), Vec::new(), 2);
    apply_revision(&mut visual, window, THREAD_ID, 2, cleared);
    reply_mode(
        &mut visual,
        window,
        mode_calls[0].0.clone(),
        Ok(SetThreadPermissionModeReply { cursor: 5 }),
    );
    let sends = wait_send_calls(&mut visual, window, &send_call, 1);
    assert!(answers.borrow().is_empty());
    assert_eq!(sends[0].1.text, "Go after ended");
}

#[gpui::test]
fn d1_mode_command_failed_clears_list_and_second_send_uses_current_cards(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "d1-mode-failed", |_| {});
    let initial = projection(
        THREAD_ID,
        "ask_first",
        vec![pending_entry("req-1")],
        vec![approval_item("req-1", "echo one", 1)],
        1,
    );
    let (mode_call, answers, send_call) = install_mode_setup(&mut visual, window, &dir, initial);
    choose_unrestricted_mode(&mut visual);

    visual.simulate_input("Retry after mode fail");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let first_mode_cmd = mode_call.calls()[0].0.clone();
    reply_mode(
        &mut visual,
        window,
        first_mode_cmd,
        Err(ClientError::runtime("mode refused")),
    );
    assert!(answers.borrow().is_empty());
    assert!(send_call.requests().is_empty());

    let updated = projection(
        THREAD_ID,
        "ask_first",
        vec![pending_entry("req-2")],
        vec![approval_item("req-2", "echo two", 2)],
        2,
    );
    apply_revision(&mut visual, window, THREAD_ID, 2, updated);

    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let mode_calls = mode_call.calls();
    assert_eq!(mode_calls.len(), 2);
    assert_eq!(
        mode_calls[1].1.permission_mode,
        PermissionMode::Unrestricted
    );
    reply_mode(
        &mut visual,
        window,
        mode_calls[1].0.clone(),
        Ok(SetThreadPermissionModeReply { cursor: 6 }),
    );
    assert_eq!(answers.borrow().len(), 1);
    assert_eq!(answers.borrow()[0].input.request_id, "req-2");
    let decline_cmd = answers.borrow()[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&decline_cmd, Ok(()), cx);
    });
    let sends = wait_send_calls(&mut visual, window, &send_call, 1);
    assert_eq!(sends[0].1.text, "Retry after mode fail");
}

#[gpui::test]
fn d2_typing_hold_uses_real_focus_on_first_open_and_after_thread_switch(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "d2-real-focus", |_| {});
    setup_thread(
        &mut visual,
        window,
        projection(THREAD_ID, "ask_first", Vec::new(), Vec::new(), 1),
    );
    assert!(composer_focused(&mut visual, window));
    visual.simulate_input("a");
    support::draw(&mut visual);
    apply_revision(
        &mut visual,
        window,
        THREAD_ID,
        2,
        projection(
            THREAD_ID,
            "ask_first",
            vec![pending_entry("req-one")],
            vec![approval_item("req-one", "echo one", 1)],
            2,
        ),
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-one")
            .is_none()
    );

    open_thread(
        &mut visual,
        window,
        OTHER_THREAD_ID,
        projection(OTHER_THREAD_ID, "ask_first", Vec::new(), Vec::new(), 1),
    );
    assert!(composer_focused(&mut visual, window));
    visual.simulate_input("b");
    support::draw(&mut visual);
    let mut item = approval_item("req-two", "echo two", 1);
    item["thread_id"] = json!(OTHER_THREAD_ID);
    apply_revision(
        &mut visual,
        window,
        OTHER_THREAD_ID,
        2,
        projection(
            OTHER_THREAD_ID,
            "ask_first",
            vec![pending_entry("req-two")],
            vec![item.clone()],
            2,
        ),
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-two")
            .is_none()
    );

    visual.executor().advance_clock(Duration::from_millis(1500));
    visual.run_until_parked();
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-two")
            .is_some()
    );

    visual.simulate_input("c");
    support::draw(&mut visual);
    let mut item_three = approval_item("req-three", "echo three", 2);
    item_three["thread_id"] = json!(OTHER_THREAD_ID);
    apply_revision(
        &mut visual,
        window,
        OTHER_THREAD_ID,
        3,
        projection(
            OTHER_THREAD_ID,
            "ask_first",
            vec![pending_entry("req-two"), pending_entry("req-three")],
            vec![item.clone(), item_three.clone()],
            3,
        ),
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-three")
            .is_none()
    );

    visual.deactivate_window();
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-three")
            .is_some()
    );

    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    support::draw(&mut visual);
    visual.simulate_input("d");
    support::draw(&mut visual);
    let mut item_four = approval_item("req-four", "echo four", 3);
    item_four["thread_id"] = json!(OTHER_THREAD_ID);
    apply_revision(
        &mut visual,
        window,
        OTHER_THREAD_ID,
        4,
        projection(
            OTHER_THREAD_ID,
            "ask_first",
            vec![
                pending_entry("req-two"),
                pending_entry("req-three"),
                pending_entry("req-four"),
            ],
            vec![item, item_three, item_four],
            4,
        ),
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-four")
            .is_none()
    );
}

#[gpui::test]
fn d3_person_clicks_approve_on_second_card_during_first_decline_stops_message(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = open_window(cx, "d3-person-approve-second", |_| {});
    let two_cards = projection(
        THREAD_ID,
        "ask_first",
        vec![pending_entry("req-1"), pending_entry("req-2")],
        vec![
            approval_item("req-1", "echo one", 1),
            approval_item("req-2", "echo two", 2),
        ],
        1,
    );
    setup_thread(&mut visual, window, two_cards);
    let (port, answers) = RecordingAnswerPort::new();
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.set_timeline_answer_port(Box::new(port), cx);
        view.set_send_call(send_call.clone());
    });

    visual.simulate_input("Keep text when second answered");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(answers.borrow().len(), 1);
    assert_eq!(answers.borrow()[0].input.request_id, "req-1");
    assert_eq!(
        answers.borrow()[0].input.decision,
        ApprovalDecision::Decline
    );

    let approve_two = visual
        .debug_bounds("timeline-approval-approve-req-2")
        .expect("approve second card");
    visual.simulate_click(approve_two.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(answers.borrow().len(), 2);
    assert_eq!(answers.borrow()[1].input.request_id, "req-2");
    assert_eq!(
        answers.borrow()[1].input.decision,
        ApprovalDecision::Approve
    );

    let first_cmd = answers.borrow()[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&first_cmd, Ok(()), cx);
    });
    settle_poll(&mut visual, window);

    assert_eq!(answers.borrow().len(), 2);
    assert!(send_call.requests().is_empty());
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("Keep text when second answered")
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(approval_decline_texts::DECLINE_OTHER_ANSWER_TEXT));
}
