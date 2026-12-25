mod support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerError, ApprovalAnswerPort};
use raktar_app::approval_decline_texts;
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ThreadRow};
use raktar_app::chooser_texts;
use raktar_app::composer_texts;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::permission_mode_view::SetPermissionModeCall;
use raktar_app::route_view::ThreadData;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::stop_host::StopCall;
use raktar_app::stop_texts;
use raktar_app::tool_row_texts;
use raktar_client::{
    ApprovalDecision, ClientError, EmergencyStopInput, FailureReason, SetThreadPermissionModeInput,
    SetThreadPermissionModeReply, StopThreadInput, ThreadPhase,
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

#[derive(Default)]
struct RecordingStopCall {
    stops: Mutex<Vec<(String, StopThreadInput)>>,
    emergencies: Mutex<Vec<(String, EmergencyStopInput)>>,
}

impl RecordingStopCall {
    fn stops(&self) -> Vec<(String, StopThreadInput)> {
        self.stops.lock().expect("stops").clone()
    }

    fn emergencies(&self) -> Vec<(String, EmergencyStopInput)> {
        self.emergencies.lock().expect("emergencies").clone()
    }
}

impl StopCall for RecordingStopCall {
    fn start_stop(&self, command_id: String, input: StopThreadInput) {
        self.stops.lock().expect("stops").push((command_id, input));
    }

    fn start_emergency_stop(&self, command_id: String, input: EmergencyStopInput) {
        self.emergencies
            .lock()
            .expect("emergencies")
            .push((command_id, input));
    }
}

fn pending_entry(request_id: &str) -> Value {
    json!({"request_id": request_id, "kind": "command", "state": "pending", "answer_state": "live", "created_at": "2026-12-24T12:00:00Z"})
}

fn approval_item(request_id: &str, detail: &str, ordinal: u64) -> Value {
    json!({
        "item_id": format!("request:{request_id}"), "thread_id": THREAD_ID, "run_id": "r1",
        "ordinal": ordinal, "type": "approval_request", "status": "waiting",
        "body": {"request_id": request_id, "kind": "command", "detail": detail, "reason": "Need permission.", "paths_unknown": false, "started_at": "2026-12-24T12:00:00Z"},
        "updated_at": "2026-12-24T12:00:00Z"
    })
}

fn running_tool_item(item_id: &str, title: &str, ordinal: u64) -> Value {
    json!({
        "item_id": item_id, "thread_id": THREAD_ID, "run_id": "r1", "ordinal": ordinal,
        "type": "command", "status": "running",
        "body": {"title": title, "created_at": "2026-12-24T12:00:00Z"},
        "updated_at": "2026-12-24T12:00:00Z"
    })
}

fn projection(
    thread_id: &str,
    mode: &str,
    run_status: &str,
    pending: Vec<Value>,
    items: Vec<Value>,
    position: u64,
) -> Value {
    json!({
        "thread": {"thread_id": thread_id, "provider": "local", "model": "m1", "permission_mode": mode},
        "runs": [{"run_id": "r1", "ordinal": 1, "status": run_status}],
        "pending_requests": pending, "items": items, "position": position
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

fn running_catalog() -> CatalogData {
    let mut data = live_catalog(&[THREAD_ID, OTHER_THREAD_ID]);
    let mut first = ThreadRow::plain(THREAD_ID, PROJECT_ID, "Release plan");
    first.presented_run = Some(PresentedRunRow {
        run_id: "r1".to_string(),
        status: "running".to_string(),
        ..PresentedRunRow::default()
    });
    let second = ThreadRow::plain(OTHER_THREAD_ID, PROJECT_ID, "Other thread");
    data.threads = vec![first, second].into();
    data
}

fn install_ports(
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

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect(selector);
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
    support::draw(visual);
}

fn apply_rev(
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

fn one_card_projection() -> Value {
    projection(
        THREAD_ID,
        "ask_first",
        "running",
        vec![pending_entry("req-1")],
        vec![approval_item("req-1", "echo one", 1)],
        1,
    )
}

fn two_cards_projection() -> Value {
    projection(
        THREAD_ID,
        "ask_first",
        "running",
        vec![pending_entry("req-1"), pending_entry("req-2")],
        vec![
            approval_item("req-1", "echo one", 1),
            approval_item("req-2", "echo two", 2),
        ],
        1,
    )
}

fn run_s1_case(
    cx: &mut TestAppContext,
    name: &str,
    approve_result: Result<(), ApprovalAnswerError>,
) {
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    let (mode_call, answers, send_call) =
        install_ports(&mut visual, window, &dir, one_card_projection());
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    click(&mut visual, "permission-mode-row-2");
    click(&mut visual, "timeline-approval-approve-req-1");
    assert_eq!(answers.borrow().len(), 1);
    assert_eq!(
        answers.borrow()[0].input.decision,
        ApprovalDecision::Approve
    );

    set_composer_text(&mut visual, window, "Blocked by approve");
    click(&mut visual, "composer-send");
    assert!(mode_call.calls().is_empty());
    assert_eq!(answers.borrow().len(), 1);
    assert!(send_call.requests().is_empty());
    assert!(
        support::a11y_tree(&mut visual).contains(approval_decline_texts::DECLINE_OTHER_ANSWER_TEXT)
    );

    let approve_cmd = answers.borrow()[0].command_id.clone();
    let approved_ok = approve_result.is_ok();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&approve_cmd, approve_result, cx);
    });
    if approved_ok {
        let cleared = projection(THREAD_ID, "ask_first", "running", Vec::new(), Vec::new(), 2);
        apply_rev(&mut visual, window, THREAD_ID, 2, cleared);
    }
    settle_poll(&mut visual, window);
    assert!(mode_call.calls().is_empty());
    assert_eq!(answers.borrow().len(), 1);
    assert!(send_call.requests().is_empty());
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("Blocked by approve")
    );
}

#[gpui::test]
fn s1_approve_in_flight_at_press_blocks_mode_command_when_approve_ends(cx: &mut TestAppContext) {
    run_s1_case(cx, "s1-approve-ok", Ok(()));
}

#[gpui::test]
fn s1_approve_in_flight_at_press_blocks_mode_command_when_approve_fails(cx: &mut TestAppContext) {
    run_s1_case(
        cx,
        "s1-approve-fail",
        Err(ApprovalAnswerError::Message("refused".to_string())),
    );
}

fn assert_aria_desc(tree: &str, pred: impl Fn(&str) -> bool, expected: &str) {
    let root: Value = serde_json::from_str(tree).expect("parse a11y");
    let found = root
        .get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|map| map.values())
        .find(|n| {
            n.pointer("/aria/label")
                .and_then(Value::as_str)
                .is_some_and(&pred)
        })
        .expect("matching control");
    let desc = found
        .pointer("/aria/description")
        .and_then(Value::as_str)
        .unwrap_or("");
    assert!(
        desc.contains(raktar_app::shared_texts::DISABLED_DESCRIPTION) && desc.contains(expected),
        "expected disabled description containing {expected:?}, got {desc:?}"
    );
}

#[gpui::test]
fn s2_send_locks_mode_and_chooser_closes_popup_and_announces_reason(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "s2-locks-controls", |_| {});
    let (_mode_call, answers, _send_call) =
        install_ports(&mut visual, window, &dir, one_card_projection());
    set_composer_text(&mut visual, window, "Lock during decline");
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_some());

    with_main_view(&mut visual, window, |view, _window, cx| {
        let composer = view.composer_view().expect("composer");
        composer.update(cx, |_, cx| {
            cx.emit(raktar_app::composer_view::ComposerEvent::Send)
        });
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert_eq!(answers.borrow().len(), 1);
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_none());

    let tree = support::a11y_tree(&mut visual);
    assert_aria_desc(
        &tree,
        |l| l == "Ask first",
        composer_texts::SEND_DISABLED_PENDING,
    );
    assert_aria_desc(
        &tree,
        |l| l.starts_with(chooser_texts::CHOOSER_ARIA_PREFIX),
        composer_texts::SEND_DISABLED_PENDING,
    );
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_none());
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_none()
    );

    let cmd = answers.borrow()[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&cmd, Err(ApprovalAnswerError::RequestEnded), cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_some());
}

#[gpui::test]
fn s3_leave_a_to_b_and_return_to_a_during_mode_command_drops_send_and_re_enables(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = open_window(cx, "s3-aba-mode", |_| {});
    let initial = projection(THREAD_ID, "ask_first", "running", Vec::new(), Vec::new(), 1);
    let (mode_call, _answers, send_call) = install_ports(&mut visual, window, &dir, initial);
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    click(&mut visual, "permission-mode-row-2");
    set_composer_text(&mut visual, window, "A to B to A");
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let first_cmd = mode_call.calls()[0].0.clone();

    let other = projection(
        OTHER_THREAD_ID,
        "ask_first",
        "running",
        Vec::new(),
        Vec::new(),
        1,
    );
    open_thread(&mut visual, window, OTHER_THREAD_ID, other);
    let back = projection(
        THREAD_ID,
        "accept_edits",
        "running",
        Vec::new(),
        Vec::new(),
        6,
    );
    open_thread(&mut visual, window, THREAD_ID, back);

    reply_mode(
        &mut visual,
        window,
        first_cmd,
        Ok(SetThreadPermissionModeReply { cursor: 3 }),
    );
    assert_eq!(mode_call.calls().len(), 1);
    assert!(send_call.requests().is_empty());
    assert!(support::a11y_tree(&mut visual).contains(chooser_texts::MODE_OTHER_THREAD_REASON));

    // Send works again right after the reply arrives.
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let second_calls = mode_call.calls();
    assert_eq!(second_calls.len(), 2);
    reply_mode(
        &mut visual,
        window,
        second_calls[1].0.clone(),
        Ok(SetThreadPermissionModeReply { cursor: 7 }),
    );
    let sends = wait_send_calls(&mut visual, window, &send_call, 1);
    assert_eq!(sends[0].1.text, "A to B to A");
}

#[gpui::test]
fn s4_stop_during_declines_stops_send_and_shows_notice(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "s4-stop-declines", |_| {});
    let (_mode, answers, send_call) =
        install_ports(&mut visual, window, &dir, two_cards_projection());
    let stop_call = Arc::new(RecordingStopCall::default());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.set_stop_call(stop_call.clone());
        view.apply_catalog_data(running_catalog(), cx);
    });
    support::draw(&mut visual);

    set_composer_text(&mut visual, window, "Stop during decline");
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(answers.borrow().len(), 1);

    with_main_view(&mut visual, window, |view, _window, cx| {
        view.press_stop_current(cx);
    });
    support::draw(&mut visual);
    assert_eq!(stop_call.stops().len(), 1);
    assert!(
        support::a11y_tree(&mut visual).contains(approval_decline_texts::DECLINE_RUN_STOPPED_TEXT)
    );

    let cmd = answers.borrow()[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&cmd, Ok(()), cx);
    });
    settle_poll(&mut visual, window);
    assert_eq!(answers.borrow().len(), 1);
    assert!(send_call.requests().is_empty());
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("Stop during decline")
    );
}

#[gpui::test]
fn s4_emergency_stop_during_declines_stops_send_and_shows_notice(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "s4-emergency-stop", |_| {});
    let (_mode, answers, send_call) =
        install_ports(&mut visual, window, &dir, two_cards_projection());
    let stop_call = Arc::new(RecordingStopCall::default());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.set_stop_call(stop_call.clone());
        view.apply_catalog_data(running_catalog(), cx);
        view.press_stop_current(cx);
    });
    visual.executor().advance_clock(Duration::from_secs(11));
    visual.run_until_parked();
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds(stop_texts::STOP_LINE_EMERGENCY_ID)
            .is_some()
    );

    set_composer_text(&mut visual, window, "Emergency stop text");
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(answers.borrow().len(), 1);

    click(&mut visual, stop_texts::STOP_LINE_EMERGENCY_ID);
    assert_eq!(stop_call.emergencies().len(), 1);
    assert!(
        support::a11y_tree(&mut visual).contains(approval_decline_texts::DECLINE_RUN_STOPPED_TEXT)
    );
    assert!(send_call.requests().is_empty());
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("Emergency stop text")
    );
}

#[gpui::test]
fn v2_no_reply_ends_at_time_limit_frees_send_and_mode_control_and_shows_notice(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = open_window(cx, "v2-limit-frees", |_| {});
    let (_mode, answers, send_call) =
        install_ports(&mut visual, window, &dir, one_card_projection());
    set_composer_text(&mut visual, window, "Wait for time limit");
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let cmd = answers.borrow()[0].command_id.clone();

    let exited = projection(THREAD_ID, "ask_first", "failed", Vec::new(), Vec::new(), 2);
    apply_rev(&mut visual, window, THREAD_ID, 2, exited);
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_none());

    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::ApprovalAnswer {
                command_id: cmd,
                result: Err(ClientError::transport(
                    FailureReason::TimeLimit,
                    "time limit",
                )),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(send_call.requests().is_empty());
    assert!(
        support::a11y_tree(&mut visual).contains(approval_decline_texts::DECLINE_TIME_LIMIT_TEXT)
    );
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("Wait for time limit")
    );
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    click(&mut visual, "composer-send");
    let sends = wait_send_calls(&mut visual, window, &send_call, 1);
    assert_eq!(sends[0].1.text, "Wait for time limit");
}

#[gpui::test]
fn s6_thread_data_without_content_keeps_shown_card_visible(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "s6-no-content", |_| {});
    let initial = one_card_projection();
    setup_thread(&mut visual, window, initial.clone());
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_some()
    );

    let empty = ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: 2,
        phase: ThreadPhase::Synchronizing,
        has_projection: false,
        failure: None,
        absent: false,
        title: Some("Release plan".to_string()),
        note: None,
        projection: None,
        item_overrides: None,
    };
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(empty), cx);
    });
    support::draw(&mut visual);
    visual.simulate_input("typing");
    support::draw(&mut visual);
    apply_rev(&mut visual, window, THREAD_ID, 3, initial);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_some()
    );
}

#[gpui::test]
fn s7_inactive_window_focus_and_text_change_never_hold_new_card(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "s7-inactive-focus", |_| {});
    let empty = projection(THREAD_ID, "ask_first", "running", Vec::new(), Vec::new(), 1);
    setup_thread(&mut visual, window, empty);
    visual.deactivate_window();
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        let composer = view.composer_view().expect("composer");
        composer.update(cx, |composer, cx| {
            composer.focus(window, cx);
            composer.append_text("inactive edit", window, cx);
        });
    });
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("inactive edit")
    );
    let with_card = projection(
        THREAD_ID,
        "ask_first",
        "running",
        vec![pending_entry("req-1")],
        vec![approval_item("req-1", "echo one", 1)],
        2,
    );
    apply_rev(&mut visual, window, THREAD_ID, 2, with_card);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_some()
    );
}

#[gpui::test]
fn s8_held_request_hides_waiting_mark_on_tool_row_and_keeps_thinking_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "s8-held-tool-thinking", |_| {});
    let running_only = projection(
        THREAD_ID,
        "ask_first",
        "running",
        Vec::new(),
        vec![running_tool_item("tool-1", "cargo check", 1)],
        1,
    );
    setup_thread(&mut visual, window, running_only);
    visual.simulate_input("typing");
    support::draw(&mut visual);

    let with_held = projection(
        THREAD_ID,
        "ask_first",
        "running",
        vec![pending_entry("req-1")],
        vec![
            running_tool_item("tool-1", "cargo check", 1),
            approval_item("req-1", "echo one", 2),
        ],
        2,
    );
    apply_rev(&mut visual, window, THREAD_ID, 2, with_held);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_none()
    );
    let held_tree = support::a11y_tree(&mut visual);
    assert!(!held_tree.contains(tool_row_texts::STATE_WAITING));

    visual
        .executor()
        .advance_clock(Duration::from_millis(1_500));
    visual.run_until_parked();
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_some()
    );
    assert!(support::a11y_tree(&mut visual).contains(tool_row_texts::STATE_WAITING));

    // Also verify the thinking row stays while a request is held without a running tool item.
    let thinking_only = projection(
        OTHER_THREAD_ID,
        "ask_first",
        "running",
        Vec::new(),
        Vec::new(),
        1,
    );
    open_thread(&mut visual, window, OTHER_THREAD_ID, thinking_only);
    assert!(support::a11y_tree(&mut visual).contains(tool_row_texts::THINKING_WORKING));
    visual.simulate_input("a");
    support::draw(&mut visual);
    let mut item_two = approval_item("req-two", "echo two", 1);
    item_two["thread_id"] = json!(OTHER_THREAD_ID);
    let with_held_thinking = projection(
        OTHER_THREAD_ID,
        "ask_first",
        "running",
        vec![pending_entry("req-two")],
        vec![item_two],
        2,
    );
    apply_rev(&mut visual, window, OTHER_THREAD_ID, 2, with_held_thinking);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-two")
            .is_none()
    );
    assert!(support::a11y_tree(&mut visual).contains(tool_row_texts::THINKING_WORKING));

    visual
        .executor()
        .advance_clock(Duration::from_millis(1_500));
    visual.run_until_parked();
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-two")
            .is_some()
    );
    assert!(!support::a11y_tree(&mut visual).contains(tool_row_texts::THINKING_WORKING));
}

#[gpui::test]
fn s9_leave_thread_during_declines_ends_machine_at_once_and_card_keeps_running(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = open_window(cx, "s9-leave-during-decline", |_| {});
    let two_cards = two_cards_projection();
    let (_mode, answers, send_call) = install_ports(&mut visual, window, &dir, two_cards.clone());
    set_composer_text(&mut visual, window, "Leave then return");
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(answers.borrow().len(), 1);

    let other = projection(
        OTHER_THREAD_ID,
        "ask_first",
        "running",
        Vec::new(),
        Vec::new(),
        1,
    );
    open_thread(&mut visual, window, OTHER_THREAD_ID, other);
    open_thread(&mut visual, window, THREAD_ID, two_cards);

    // Card 1 still knows its answer is in flight, so clicking Approve does nothing.
    click(&mut visual, "timeline-approval-approve-req-1");
    assert_eq!(answers.borrow().len(), 1);

    // Late reply from the stopped decline finishes the card without sending req-2 or the message.
    let first_cmd = answers.borrow()[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(&first_cmd, Ok(()), cx);
    });
    settle_poll(&mut visual, window);
    assert_eq!(answers.borrow().len(), 1);
    assert!(send_call.requests().is_empty());
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("Leave then return")
    );
}
