use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use raktar_app::approval_card::{
    ApprovalAnswerCall, ApprovalAnswerError, ApprovalAnswerPort, ApprovalCard, ApprovalCardInputs,
    ApprovalPressOutcome, LOCAL_SESSION_CAN_OPERATE,
};
use raktar_app::approval_texts::APPROVAL_PATHS_UNKNOWN_NOTE;
use raktar_app::route_view::ThreadData;
use raktar_app::timeline_model::TimelineModel;
use raktar_app::timeline_rows::TimelineRow;
use raktar_client::{ApprovalDecision, ThreadPhase};
use serde_json::{Value, json};

type Calls = Rc<RefCell<Vec<ApprovalAnswerCall>>>;

struct TestPort {
    calls: Calls,
    result: Result<(), String>,
}

impl TestPort {
    fn new() -> (Self, Calls) {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let port = Self {
            calls: Rc::clone(&calls),
            result: Ok(()),
        };
        (port, calls)
    }
}

impl ApprovalAnswerPort for TestPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.calls.borrow_mut().push(call);
        self.result.clone()
    }
}

fn message(id: &str, ordinal: u64) -> Value {
    json!({"item_id": id, "thread_id": "t1", "run_id": "r1", "ordinal": ordinal, "type": "message", "status": "completed", "body": {"role": "user", "maker": "user", "text": "hello", "created_at": "t"}, "updated_at": "t"})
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

fn pending(request_id: &str, kind: &str, answer_state: &str) -> Value {
    json!({"request_id": request_id, "kind": kind, "state": "pending", "answer_state": answer_state, "created_at": "t"})
}

fn thread_data(revision: u64, pending_requests: Vec<Value>, items: Vec<Value>) -> ThreadData {
    let projection = json!({"thread": {"thread_id": "t1", "title": "Alpha"}, "runs": [{"run_id": "r1", "ordinal": 1, "status": "running"}], "pending_requests": pending_requests, "items": items});
    ThreadData {
        environment_id: None,
        thread_id: "t1".to_string(),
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

fn two_cards_data(
    revision: u64,
    r1_status: &str,
    r2_status: &str,
    pending_requests: Vec<Value>,
) -> ThreadData {
    let items = vec![
        message("u1", 1),
        approval_item(
            "r1",
            "command",
            "cargo test",
            Some("Run the checks"),
            false,
            r1_status,
            2,
        ),
        message("a1", 3),
        approval_item(
            "r2",
            "file change",
            "/work/a.txt\n/work/b.txt",
            None,
            true,
            r2_status,
            4,
        ),
    ];
    thread_data(revision, pending_requests, items)
}

fn live_cards() -> Vec<Value> {
    vec![
        pending("r1", "command", "live"),
        pending("r2", "file change", "live"),
    ]
}

fn one_card_thread(revision: u64, status: &str, waiting: bool) -> ThreadData {
    let pending_requests = if waiting {
        vec![pending("r1", "command", "live")]
    } else {
        Vec::new()
    };
    thread_data(
        revision,
        pending_requests,
        vec![approval_item(
            "r1",
            "command",
            "cargo test",
            None,
            false,
            status,
            1,
        )],
    )
}

fn model_with(data: ThreadData) -> TimelineModel {
    let mut model = TimelineModel::new();
    let _ = model.open_thread(Some("t1".to_string()));
    let _ = model.apply_thread_data(Some(&data));
    model
}

fn approval_row(model: &TimelineModel, request_id: &str) -> raktar_app::approval_card::ApprovalRow {
    model
        .rows()
        .iter()
        .find_map(|row| match row {
            TimelineRow::Approval(approval) if approval.request_id == request_id => {
                Some(approval.clone())
            }
            _ => None,
        })
        .expect("approval row")
}

fn card_for(model: &TimelineModel, request_id: &str) -> ApprovalCard {
    let row = approval_row(model, request_id);
    let record = row.pending.as_ref().expect("pending record");
    let answers = model.approval_answers();
    ApprovalCard::build(ApprovalCardInputs {
        row: &row,
        record,
        has_state_operate: LOCAL_SESSION_CAN_OPERATE,
        connection_ready: model.connection_ready(),
        answer_unavailable: answers.answer_unavailable(request_id),
        running_answer: answers.running(request_id),
        failed_answer: answers.failed_reason(request_id),
    })
}

fn press(
    model: &mut TimelineModel,
    port: &mut TestPort,
    request_id: &str,
    decision: ApprovalDecision,
    command_id: &str,
) -> ApprovalPressOutcome {
    model.press_approval(request_id, decision, 1, || Ok(command_id.to_string()), port)
}

#[test]
fn b2_b3_b4_b7_b12_a1_a3_cards_order_one_answer_and_plain_row_after_end() {
    let mut model = model_with(two_cards_data(1, "waiting", "waiting", live_cards()));
    assert_two_card_order_and_text(&model);
    let (mut port, calls) = TestPort::new();
    assert_eq!(
        press(
            &mut model,
            &mut port,
            "r1",
            ApprovalDecision::Approve,
            "command-1"
        ),
        ApprovalPressOutcome::Started(ApprovalDecision::Approve)
    );
    let call = calls.borrow().first().cloned().expect("call");
    assert_eq!(call.input.thread_id, "t1");
    assert_eq!(call.input.request_id, "r1");
    assert_eq!(call.input.decision, ApprovalDecision::Approve);
    assert!(!card_for(&model, "r1").approve_enabled);
    assert!(card_for(&model, "r2").approve_enabled);
    assert_eq!(
        press(
            &mut model,
            &mut port,
            "r2",
            ApprovalDecision::Decline,
            "command-2"
        ),
        ApprovalPressOutcome::Started(ApprovalDecision::Decline)
    );
    assert_eq!(calls.borrow().len(), 2);
    assert!(model.answer_finished("command-1", Ok(())));
    assert!(!card_for(&model, "r1").approve_enabled);
    assert!(!card_for(&model, "r1").decline_enabled);
    let rev2 = two_cards_data(
        2,
        "completed",
        "waiting",
        vec![pending("r2", "file change", "live")],
    );
    let _ = model.apply_thread_data(Some(&rev2));
    assert!(!approval_row(&model, "r1").shows_card());
    assert_eq!(approval_row(&model, "r1").status, "completed");
    assert_eq!(approval_row(&model, "r1").detail, "cargo test");
    assert!(approval_row(&model, "r2").shows_card());
}

fn assert_two_card_order_and_text(model: &TimelineModel) {
    let ids: Vec<&str> = model
        .rows()
        .iter()
        .map(TimelineRow::item_id)
        .filter(|id| !id.starts_with("run-"))
        .collect();
    assert_eq!(ids, vec!["u1", "request:r1", "a1", "request:r2"]);
    let card = card_for(model, "r1");
    assert_eq!(card.kind_word, "Command");
    assert_eq!(card.detail.plain_text(), "cargo test");
    assert_eq!(
        card.reason.as_ref().map(|text| text.plain_text()),
        Some("Run the checks".to_string())
    );
    assert_eq!(
        card_for(model, "r2").paths_note,
        Some(APPROVAL_PATHS_UNKNOWN_NOTE)
    );
}

#[test]
fn b11_b16_b18_a6_end_before_reply_and_reply_error_before_end() {
    let mut model = model_with(two_cards_data(1, "waiting", "waiting", live_cards()));
    let (mut port, _calls) = TestPort::new();
    let _ = press(
        &mut model,
        &mut port,
        "r1",
        ApprovalDecision::Approve,
        "command-1",
    );
    let ended = two_cards_data(
        2,
        "cancelled",
        "waiting",
        vec![pending("r2", "file change", "live")],
    );
    let _ = model.apply_thread_data(Some(&ended));
    assert!(!model.answer_finished("command-1", Err(ApprovalAnswerError::RequestEnded)));
    assert_eq!(model.approval_answers().failed_reason("r1"), None);
    assert!(!approval_row(&model, "r1").shows_card());
    assert_eq!(approval_row(&model, "r1").status, "cancelled");
    let _ = press(
        &mut model,
        &mut port,
        "r2",
        ApprovalDecision::Decline,
        "command-2",
    );
    assert!(model.answer_finished(
        "command-2",
        Err(ApprovalAnswerError::Message("server refused".to_string()))
    ));
    assert_eq!(
        model.approval_answers().failed_reason("r2"),
        Some("server refused")
    );
    assert!(approval_row(&model, "r2").shows_card());
    let finished = two_cards_data(3, "cancelled", "cancelled", Vec::new());
    let _ = model.apply_thread_data(Some(&finished));
    assert!(!approval_row(&model, "r2").shows_card());
    assert_eq!(model.approval_answers().failed_reason("r2"), None);
    assert_eq!(
        approval_row(&model, "r2").detail,
        "/work/a.txt\n/work/b.txt"
    );
}

#[test]
fn e2_request_ended_before_and_after_thread_update() {
    let mut model = model_with(one_card_thread(1, "waiting", true));
    let mut port = TestPort::new().0;
    assert_eq!(
        press(
            &mut model,
            &mut port,
            "r1",
            ApprovalDecision::Approve,
            "command-1"
        ),
        ApprovalPressOutcome::Started(ApprovalDecision::Approve)
    );
    assert!(model.answer_finished("command-1", Err(ApprovalAnswerError::RequestEnded)));
    assert!(!card_for(&model, "r1").approve_enabled);
    assert!(card_for(&model, "r1").answer_error.is_none());
    assert!(model.apply_thread_data(Some(&one_card_thread(2, "cancelled", false))));
    assert!(!model.approval_answers().is_running("r1"));

    let mut model = model_with(one_card_thread(1, "waiting", true));
    let mut port = TestPort::new().0;
    assert_eq!(
        press(
            &mut model,
            &mut port,
            "r1",
            ApprovalDecision::Approve,
            "command-2"
        ),
        ApprovalPressOutcome::Started(ApprovalDecision::Approve)
    );
    assert!(model.apply_thread_data(Some(&one_card_thread(2, "cancelled", false))));
    assert!(!model.answer_finished("command-2", Err(ApprovalAnswerError::RequestEnded)));
    assert_eq!(model.approval_answers().failed_reason("r1"), None);
}

#[test]
fn b7_a3_accepted_answer_update_first_ignores_reply() {
    let mut model = model_with(one_card_thread(1, "waiting", true));
    let mut port = TestPort::new().0;
    assert_eq!(
        press(
            &mut model,
            &mut port,
            "r1",
            ApprovalDecision::Approve,
            "command-1"
        ),
        ApprovalPressOutcome::Started(ApprovalDecision::Approve)
    );
    assert!(model.apply_thread_data(Some(&one_card_thread(2, "completed", false))));
    assert!(!model.answer_finished("command-1", Ok(())));
    assert_eq!(model.approval_answers().failed_reason("r1"), None);
    assert!(!approval_row(&model, "r1").shows_card());
}
