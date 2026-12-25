use raktar_messages::{
    APPROVAL_ANSWER_STATE_LIVE, APPROVAL_REQUEST_STATE_PENDING, ApprovalRequestEnd,
    ApprovalRequestOutcome, ApprovalRequestRecord, AttemptRecord, ErrorKind, FromValue,
    MessageError, PendingRequestSummary, QueuedMessage, REQUEST_KIND_COMMAND, RunRecord, ToValue,
    VALUE_VERSION, Value, from_text, record_field, to_text, write,
};

const TIME_1: &str = "2026-12-21T16:00:00Z";
const TIME_2: &str = "2026-12-21T16:05:00Z";

fn assert_round_trip<T>(value: &T)
where
    T: ToValue + FromValue + PartialEq + std::fmt::Debug,
{
    let text = to_text(value).expect("write message");
    assert!(
        text.starts_with(&format!("rkm1 {VALUE_VERSION} ")),
        "text must carry the value version: {text}"
    );
    let decoded: T = from_text(&text).expect("read message");
    assert_eq!(decoded, *value);
}

fn sample_run(started: bool, completed: bool, held: bool) -> RunRecord {
    RunRecord {
        run_id: "run-1".to_string(),
        thread_id: "thread-1".to_string(),
        ordinal: 2,
        user_message_id: "message-1".to_string(),
        status: "running".to_string(),
        current_attempt: Some("attempt-1".to_string()),
        provider: "local-acp".to_string(),
        model: "default".to_string(),
        requested_at: TIME_1.to_string(),
        started_at: started.then(|| TIME_1.to_string()),
        completed_at: completed.then(|| TIME_2.to_string()),
        on_hold: held,
        steer_when_running: false,
        stop_requested_at: completed.then(|| TIME_2.to_string()),
        queued_message: None,
    }
}

fn sample_attempt(started: bool, completed: bool) -> AttemptRecord {
    AttemptRecord {
        attempt_id: "attempt-1".to_string(),
        run_id: "run-1".to_string(),
        ordinal: 1,
        status: "running".to_string(),
        reason: "initial".to_string(),
        provider_conversation_id: "conversation-1".to_string(),
        started_at: started.then(|| TIME_1.to_string()),
        completed_at: completed.then(|| TIME_2.to_string()),
    }
}

fn remove_field<T: ToValue>(value: &T, field: &str) -> String {
    let mut encoded = value.to_value();
    let Value::Record(fields) = &mut encoded else {
        panic!("value must be a record");
    };
    fields.retain(|(name, _)| name != field);
    write(&encoded, VALUE_VERSION).expect("write record")
}

#[test]
fn run_record_round_trips_queued_preparing_running_and_ended_values() {
    assert_round_trip(&sample_run(false, false, false));
    assert_round_trip(&sample_run(false, false, true));
    assert_round_trip(&sample_run(true, false, false));
    assert_round_trip(&sample_run(true, true, false));
}

#[test]
fn run_record_round_trips_queued_message_and_accepts_its_absence() {
    let mut run = sample_run(false, false, false);
    run.queued_message = Some(QueuedMessage {
        message_id: "message-1".to_string(),
        maker: "user".to_string(),
        text: "first line\nsecond line".to_string(),
        created_at: TIME_1.to_string(),
    });
    assert_round_trip(&run);
    let text = remove_field(&run, "queued_message");
    let decoded: RunRecord = from_text(&text).expect("decode run without queued_message");
    assert_eq!(decoded.queued_message, None);
}

#[test]
fn attempt_record_round_trips_each_optional_time_case() {
    assert_round_trip(&sample_attempt(false, false));
    assert_round_trip(&sample_attempt(true, false));
    assert_round_trip(&sample_attempt(true, true));
}

#[test]
fn pending_request_summary_round_trips() {
    let summary = PendingRequestSummary {
        request_id: "request-1".to_string(),
        kind: "command".to_string(),
        created_at: TIME_1.to_string(),
    };
    assert_round_trip(&summary);
}

#[test]
fn approval_request_end_round_trips_each_outcome() {
    for outcome in [
        ApprovalRequestOutcome::Resolved,
        ApprovalRequestOutcome::Cancelled,
        ApprovalRequestOutcome::Expired,
    ] {
        let end = ApprovalRequestEnd {
            request_id: "request-1".to_string(),
            outcome,
            approval_decision: None,
        };
        assert_round_trip(&end);
    }
}

#[test]
fn run_and_attempt_decode_accept_missing_optional_fields() {
    let run_text = remove_field(&sample_run(false, false, false), "on_hold");
    let run: RunRecord = from_text(&run_text).expect("decode run without on_hold");
    assert!(!run.on_hold);
    assert_eq!(run.stop_requested_at, None);
    let run_text = remove_field(&sample_run(true, false, false), "stop_requested_at");
    let run: RunRecord = from_text(&run_text).expect("decode run without stop_requested_at");
    assert_eq!(run.stop_requested_at, None);
    let started_missing = remove_field(&sample_attempt(true, false), "started_at");
    let attempt: AttemptRecord = from_text(&started_missing).expect("decode attempt");
    assert_eq!(attempt, sample_attempt(false, false));
    let completed_missing = remove_field(&sample_attempt(true, false), "completed_at");
    let attempt: AttemptRecord = from_text(&completed_missing).expect("decode attempt");
    assert_eq!(attempt, sample_attempt(true, false));
}

#[test]
fn run_records_reject_missing_required_fields() {
    for field in [
        "run_id",
        "thread_id",
        "ordinal",
        "user_message_id",
        "status",
        "provider",
        "model",
        "requested_at",
    ] {
        let text = remove_field(&sample_run(false, false, false), field);
        let error = from_text::<RunRecord>(&text).expect_err("missing field must fail");
        let MessageError::Value(value_error) = error else {
            panic!("missing field must be a value error");
        };
        assert_eq!(value_error.kind, ErrorKind::MissingField, "field {field}");
    }
}

#[test]
fn approval_request_outcome_rejects_unknown_text() {
    let text = format!("rkm1 {VALUE_VERSION} \"unknown\"");
    let error = from_text::<ApprovalRequestOutcome>(&text).expect_err("unknown outcome");
    let MessageError::Value(value_error) = error else {
        panic!("unknown outcome must be a value error");
    };
    assert_eq!(value_error.kind, ErrorKind::UnknownTag);
}

#[test]
fn b21_run_record_round_trips_steer_when_running() {
    let mut run = sample_run(false, false, false);
    run.steer_when_running = true;
    assert_round_trip(&run);
    assert_eq!(
        record_field(&run.to_value(), "steer_when_running"),
        Ok(&Value::Bool(true))
    );

    let without_flag = sample_run(false, false, false);
    assert_round_trip(&without_flag);
    assert!(record_field(&without_flag.to_value(), "steer_when_running").is_err());

    let legacy_text = remove_field(&run, "steer_when_running");
    let decoded: RunRecord =
        from_text(&legacy_text).expect("decode run without steer_when_running");
    assert!(!decoded.steer_when_running);
}

fn sample_approval_request(reason: Option<&str>) -> ApprovalRequestRecord {
    ApprovalRequestRecord {
        request_id: "request-1".to_string(),
        kind: REQUEST_KIND_COMMAND.to_string(),
        state: APPROVAL_REQUEST_STATE_PENDING.to_string(),
        approval_decision: None,
        answer_state: APPROVAL_ANSWER_STATE_LIVE.to_string(),
        reason: reason.map(str::to_string),
        created_at: TIME_1.to_string(),
        resolved_at: None,
    }
}

#[test]
// Spec 12 B1, B4, B19 and B21: approval request record codec round trip for reason.
fn spec12_b1_b4_approval_request_record_round_trips_reason_and_omits_when_none() {
    let with_reason = sample_approval_request(Some("Need to run tests."));
    assert_round_trip(&with_reason);
    assert_eq!(
        record_field(&with_reason.to_value(), "reason"),
        Ok(&Value::Text("Need to run tests.".to_string()))
    );

    let without_reason = sample_approval_request(None);
    assert_round_trip(&without_reason);
    assert!(record_field(&without_reason.to_value(), "reason").is_err());

    let legacy_text = remove_field(&with_reason, "reason");
    let decoded: ApprovalRequestRecord =
        from_text(&legacy_text).expect("decode approval request without reason");
    assert_eq!(decoded, without_reason);
}
