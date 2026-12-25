use super::*;
use raktar_core::{
    ACTIVITY_ITEM_STATUS_CANCELLED, ACTIVITY_ITEM_STATUS_COMPLETED, ACTIVITY_ITEM_STATUS_FAILED,
    ACTIVITY_ITEM_STATUS_WAITING, ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, ANSWER_REQUEST_ACTION_KIND,
    APPROVAL_REQUEST_ENDED_EVENT, APPROVAL_REQUEST_RECORD_KIND, AnswerApprovalRequest,
    ApprovalRequestEndReason, PENDING_REQUEST_MARK_RECORD_KIND, RUN_UPDATED_EVENT,
    THREAD_STATUS_RUNNING, decide_answer_approval_request, read_approval_request_record,
    read_pending_request_mark, thread_stream,
};
use raktar_messages::{
    ActivityItemChanged, ApprovalDecision, ApprovalRequestEnd, ApprovalRequestOutcome,
    ApprovalRequestRecord, Event, FromValue, ToValue, Value, record_field,
};

#[test]
fn a4_b17_b18_e18_pending_request_mark_is_separate_and_clears_with_last_request() {
    let state = running_state();
    let first = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending-1", RUN_ID, "request-1", TIME_2),
    )
    .expect("first pending");
    let mark_text = read_model_text(
        &first.read_model_changes,
        PENDING_REQUEST_MARK_RECORD_KIND,
        THREAD_ID,
    )
    .expect("pending mark put");
    let mark = read_pending_request_mark(&mark_text).expect("decode mark");
    assert_eq!(mark.request_id, "request-1");
    assert_eq!(mark.kind, "command");
    assert_eq!(mark.created_at, TIME_2);
    assert_eq!(
        read_model_placement(
            &first.read_model_changes,
            PENDING_REQUEST_MARK_RECORD_KIND,
            THREAD_ID,
        ),
        Some((Some(THREAD_ID.to_string()), Some(0)))
    );
    let state = apply_run(state, &first);
    let mark = state.pending_request_mark(THREAD_ID).expect("mark present");
    assert_eq!(mark.request_id, "request-1");
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_RUNNING
    );
    assert_eq!(
        state.run(RUN_ID).expect("run").status,
        THREAD_STATUS_RUNNING
    );
    let second = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending-2", RUN_ID, "request-2", TIME_3),
    )
    .expect("second pending");
    let state = apply_run(state, &second);
    let mark = state.pending_request_mark(THREAD_ID).expect("newest mark");
    assert_eq!(mark.request_id, "request-2");
    assert_eq!(state.pending_request_count(THREAD_ID), 2);
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_RUNNING
    );
    let end_first = decide_approval_request_ended(
        &state,
        &ended_command("cmd-end-1", "request-1", ApprovalRequestEndReason::Approved),
    )
    .expect("end first");
    let state = apply_run(state, &end_first);
    assert_eq!(
        state
            .pending_request_mark(THREAD_ID)
            .expect("mark stays")
            .request_id,
        "request-2"
    );
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_RUNNING
    );
    let end_second = decide_approval_request_ended(
        &state,
        &ended_command("cmd-end-2", "request-2", ApprovalRequestEndReason::Approved),
    )
    .expect("end second");
    assert!(end_second.read_model_changes.iter().any(|change| matches!(
        change,
        ReadModelChange::Delete { kind, key }
            if kind == PENDING_REQUEST_MARK_RECORD_KIND && key == THREAD_ID
    )));
    let state = apply_run(state, &end_second);
    assert!(state.pending_request_mark(THREAD_ID).is_none());
    assert_eq!(state.pending_request_count(THREAD_ID), 0);
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_RUNNING
    );
    assert_eq!(
        state.run(RUN_ID).expect("run").status,
        THREAD_STATUS_RUNNING
    );
}

#[test]
fn decision_state_drops_request_text_after_one_thousand_ended_requests() {
    let mut state = running_state();
    let detail = format!("request detail {}", "x".repeat(10_000));
    for index in 0..1_000_u64 {
        let request_id = format!("request-ended-{index}");
        let pending = decide_approval_request_pending(
            &state,
            &ApprovalRequestPending {
                command_id: format!("cmd-pending-{index}"),
                event_id: format!("evt-pending-{index}"),
                occurred_at: TIME_2.to_string(),
                run_id: RUN_ID.to_string(),
                request_id: request_id.clone(),
                kind: "command".to_string(),
                detail: detail.clone(),
                paths_unknown: false,
                reason: None,
                tool_item_id: None,
            },
        )
        .expect("pending request");
        state = apply_run(state, &pending);
        let ended = decide_approval_request_ended(
            &state,
            &ApprovalRequestEnded {
                command_id: format!("cmd-ended-{index}"),
                event_id: format!("evt-ended-{index}"),
                occurred_at: TIME_3.to_string(),
                thread_id: THREAD_ID.to_string(),
                request_id,
                reason: ApprovalRequestEndReason::AgentExit,
                previous_row: None,
            },
        )
        .expect("ended request");
        state = apply_run(state, &ended);
    }
    let debug = format!("{state:?}");
    assert!(!debug.contains("request detail"));
}

const END_REASON_CASES: [(
    ApprovalRequestEndReason,
    ApprovalRequestOutcome,
    Option<&str>,
); 7] = [
    (
        ApprovalRequestEndReason::Approved,
        ApprovalRequestOutcome::Resolved,
        Some("approve"),
    ),
    (
        ApprovalRequestEndReason::Declined,
        ApprovalRequestOutcome::Resolved,
        Some("decline"),
    ),
    (
        ApprovalRequestEndReason::Stop,
        ApprovalRequestOutcome::Cancelled,
        None,
    ),
    (
        ApprovalRequestEndReason::AgentExit,
        ApprovalRequestOutcome::Cancelled,
        None,
    ),
    (
        ApprovalRequestEndReason::OrderlyClose,
        ApprovalRequestOutcome::Cancelled,
        None,
    ),
    (
        ApprovalRequestEndReason::FailedConnection,
        ApprovalRequestOutcome::Expired,
        None,
    ),
    (
        ApprovalRequestEndReason::StartAfterCrash,
        ApprovalRequestOutcome::Expired,
        None,
    ),
];

fn ended_payload(reason: ApprovalRequestEndReason) -> ApprovalRequestEnd {
    let state = running_state();
    let pending = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending", RUN_ID, "request-1", TIME_2),
    )
    .expect("pending request");
    let state = apply_run(state, &pending);
    let decision = decide_approval_request_ended(
        &state,
        &ApprovalRequestEnded {
            command_id: "cmd-end".to_string(),
            event_id: "evt-end".to_string(),
            occurred_at: TIME_3.to_string(),
            thread_id: THREAD_ID.to_string(),
            request_id: "request-1".to_string(),
            reason,
            previous_row: None,
        },
    )
    .expect("ended request");
    let event = decision
        .events
        .iter()
        .find(|event| event.event_type == APPROVAL_REQUEST_ENDED_EVENT)
        .expect("ended event");
    ApprovalRequestEnd::from_value(event.payload.clone()).expect("end payload")
}

#[test]
fn approval_request_end_takes_its_outcome_from_the_required_reason() {
    for (reason, expected_outcome, expected_decision) in END_REASON_CASES {
        let end = ended_payload(reason);
        assert_eq!(end.outcome, expected_outcome);
        assert_eq!(end.approval_decision.as_deref(), expected_decision);
        assert!(
            end.approval_decision.as_deref() != Some("approve")
                || reason == ApprovalRequestEndReason::Approved
        );
    }
}

#[test]
fn a4_b18_e18_stop_clears_pending_mark_and_keeps_running_status() {
    let state = running_state();
    let pending = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending", RUN_ID, "request-1", TIME_2),
    )
    .expect("pending");
    let state = apply_run(state, &pending);
    assert!(state.pending_request_mark(THREAD_ID).is_some());
    let stop = stop_command("cmd-stop", TIME_3);
    let decision = decide_stop_thread(&state, &stop).expect("stop");
    let next = apply_run(state, &decision);
    assert!(next.pending_request_mark(THREAD_ID).is_none());
    assert_eq!(
        next.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_RUNNING
    );
    assert!(decision.read_model_changes.iter().any(|change| matches!(
        change,
        ReadModelChange::Delete { kind, key }
            if kind == PENDING_REQUEST_MARK_RECORD_KIND && key == THREAD_ID
    )));
}

fn request_row_event(decision: &RunDecision) -> ActivityItemChanged {
    let event = decision
        .events
        .iter()
        .find(|event| event.event_type == raktar_core::ACTIVITY_ITEM_CHANGED_EVENT)
        .expect("request row event");
    ActivityItemChanged::from_value(event.payload.clone()).expect("row payload")
}

fn answer_command(
    command_id: &str,
    request_id: &str,
    decision: ApprovalDecision,
) -> AnswerApprovalRequest {
    AnswerApprovalRequest {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        request_id: request_id.to_string(),
        decision,
    }
}

#[test]
fn approval_pending_writes_full_record_and_request_row_with_thread_and_place() {
    let state = running_state();
    let decision = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending-1", RUN_ID, "request-1", TIME_2),
    )
    .expect("pending");
    let pending_event = decision
        .events
        .iter()
        .find(|event| event.event_type == raktar_core::APPROVAL_REQUEST_PENDING_EVENT)
        .expect("pending event");
    let record = ApprovalRequestRecord::from_value(pending_event.payload.clone())
        .expect("approval request record");
    assert_eq!(record.request_id, "request-1");
    assert_eq!(record.kind, "command");
    assert_eq!(record.state, "pending");
    assert_eq!(record.answer_state, "live");
    assert_eq!(record.approval_decision, None);
    assert_eq!(record.created_at, TIME_2);
    assert_eq!(record.resolved_at, None);
    let row = request_row_event(&decision);
    assert_eq!(row.item.item_type, ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST);
    assert_eq!(row.item.status, ACTIVITY_ITEM_STATUS_WAITING);
    assert_eq!(
        record_field(&row.item.body, "request_id").expect("request id"),
        &Value::Text("request-1".to_string())
    );
    assert_eq!(
        record_field(&row.item.body, "kind").expect("kind"),
        &Value::Text("command".to_string())
    );
    assert_eq!(
        record_field(&row.item.body, "detail").expect("detail"),
        &Value::Text("Run the tests".to_string())
    );
    let stored_text = read_model_text(
        &decision.read_model_changes,
        APPROVAL_REQUEST_RECORD_KIND,
        "request-1",
    )
    .expect("approval request row");
    let stored = read_approval_request_record(&stored_text).expect("decode request record");
    assert_eq!(stored, record);
    assert_eq!(
        read_model_placement(
            &decision.read_model_changes,
            APPROVAL_REQUEST_RECORD_KIND,
            "request-1",
        ),
        Some((Some(THREAD_ID.to_string()), Some(row.item.ordinal)))
    );
}

#[test]
fn answer_approve_resolves_request_row_and_queues_provider_action() {
    let state = running_state();
    let pending = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending-1", RUN_ID, "request-1", TIME_2),
    )
    .expect("pending");
    let state = apply_run(state, &pending);
    let decision = decide_answer_approval_request(
        &state,
        &answer_command("cmd-answer", "request-1", ApprovalDecision::Approve),
    )
    .expect("answer");
    assert_eq!(
        decision.reply,
        RunReply::ApprovalRequestAnswered {
            request_id: "request-1".to_string()
        }
    );
    let ended = decision
        .events
        .iter()
        .find(|event| event.event_type == APPROVAL_REQUEST_ENDED_EVENT)
        .expect("ended event");
    let payload = ApprovalRequestEnd::from_value(ended.payload.clone()).expect("ended payload");
    assert_eq!(payload.request_id, "request-1");
    assert_eq!(payload.outcome, ApprovalRequestOutcome::Resolved);
    assert_eq!(payload.approval_decision.as_deref(), Some("approve"));
    let row = request_row_event(&decision);
    assert_eq!(row.item.status, ACTIVITY_ITEM_STATUS_COMPLETED);
    assert_eq!(
        record_field(&row.item.body, "completed_at").expect("completed at"),
        &Value::Text(TIME_3.to_string())
    );
    let stored_text = read_model_text(
        &decision.read_model_changes,
        APPROVAL_REQUEST_RECORD_KIND,
        "request-1",
    )
    .expect("resolved request row");
    let stored = read_approval_request_record(&stored_text).expect("decode resolved record");
    assert_eq!(stored.state, "resolved");
    assert_eq!(stored.approval_decision.as_deref(), Some("approve"));
    assert_eq!(stored.answer_state, "live");
    assert_eq!(stored.resolved_at.as_deref(), Some(TIME_3));
    assert_eq!(decision.queued_actions.len(), 1);
    let action = &decision.queued_actions[0];
    assert_eq!(action.kind, ANSWER_REQUEST_ACTION_KIND);
    assert_eq!(action.thread_id, THREAD_ID);
    assert_eq!(
        record_field(&action.request_body, "request_id").expect("action request id"),
        &Value::Text("request-1".to_string())
    );
    assert_eq!(
        record_field(&action.request_body, "decision").expect("action decision"),
        &Value::Text("approve".to_string())
    );
    let next = apply_run(state, &decision);
    assert_eq!(next.pending_request_count(THREAD_ID), 0);
    assert!(next.pending_request_mark(THREAD_ID).is_none());
}

#[test]
fn answer_decline_marks_row_cancelled_and_answers_second_time_fail() {
    let state = running_state();
    let pending = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending-1", RUN_ID, "request-1", TIME_2),
    )
    .expect("pending");
    let state = apply_run(state, &pending);
    let decision = decide_answer_approval_request(
        &state,
        &answer_command("cmd-answer", "request-1", ApprovalDecision::Decline),
    )
    .expect("decline");
    let row = request_row_event(&decision);
    assert_eq!(row.item.status, ACTIVITY_ITEM_STATUS_CANCELLED);
    let stored_text = read_model_text(
        &decision.read_model_changes,
        APPROVAL_REQUEST_RECORD_KIND,
        "request-1",
    )
    .expect("declined request row");
    let stored = read_approval_request_record(&stored_text).expect("decode declined record");
    assert_eq!(stored.state, "resolved");
    assert_eq!(stored.approval_decision.as_deref(), Some("decline"));
    let state = apply_run(state, &decision);
    let error = decide_answer_approval_request(
        &state,
        &answer_command("cmd-answer-2", "request-1", ApprovalDecision::Approve),
    )
    .expect_err("second answer");
    assert_eq!(error, CoreError::Run(RunError::RequestEnded));
}

#[test]
fn answer_rejects_unknown_unavailable_and_bad_ids() {
    let state = running_state();
    let error = decide_answer_approval_request(
        &state,
        &answer_command("cmd-unknown", "request-missing", ApprovalDecision::Approve),
    )
    .expect_err("unknown");
    assert_eq!(error, CoreError::Run(RunError::RequestNotFound));
    let pending = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending-1", RUN_ID, "request-1", TIME_2),
    )
    .expect("pending");
    let state = apply_run(state, &pending);
    let position = pending
        .events
        .last()
        .expect("pending events")
        .stream_position
        .saturating_add(1);
    let unavailable = ApprovalRequestRecord {
        request_id: "request-1".to_string(),
        kind: "command".to_string(),
        state: "pending".to_string(),
        approval_decision: None,
        answer_state: "unavailable".to_string(),
        reason: None,
        created_at: TIME_2.to_string(),
        resolved_at: None,
    };
    let event = Event {
        event_sequence: 0,
        event_id: "evt-unavailable".to_string(),
        command_id: None,
        stream: thread_stream(THREAD_ID),
        stream_position: position,
        event_type: raktar_core::APPROVAL_REQUEST_PENDING_EVENT.to_string(),
        occurred_at: TIME_2.to_string(),
        run_id: Some(RUN_ID.to_string()),
        turn_step_id: None,
        payload: unavailable.to_value(),
    };
    let state = apply(state, &event).expect("apply unavailable");
    let error = decide_answer_approval_request(
        &state,
        &answer_command("cmd-unavailable", "request-1", ApprovalDecision::Approve),
    )
    .expect_err("unavailable");
    assert_eq!(error, CoreError::Run(RunError::RequestUnavailable));
    let long_id = "x".repeat(300);
    let error = decide_answer_approval_request(
        &state,
        &answer_command("cmd-long", &long_id, ApprovalDecision::Approve),
    )
    .expect_err("long request id");
    assert_eq!(
        error,
        CoreError::Thread(raktar_core::ThreadError::InvalidId)
    );
}

#[test]
fn failed_connection_expires_and_marks_row_failed() {
    let state = running_state();
    let pending = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending-1", RUN_ID, "request-1", TIME_2),
    )
    .expect("pending");
    let state = apply_run(state, &pending);
    let decision = decide_approval_request_ended(
        &state,
        &ApprovalRequestEnded {
            command_id: "cmd-failed".to_string(),
            event_id: "evt-failed".to_string(),
            occurred_at: TIME_3.to_string(),
            thread_id: THREAD_ID.to_string(),
            request_id: "request-1".to_string(),
            reason: ApprovalRequestEndReason::FailedConnection,
            previous_row: None,
        },
    )
    .expect("failed end");
    let row = request_row_event(&decision);
    assert_eq!(row.item.status, ACTIVITY_ITEM_STATUS_FAILED);
    let stored_text = read_model_text(
        &decision.read_model_changes,
        APPROVAL_REQUEST_RECORD_KIND,
        "request-1",
    )
    .expect("expired request row");
    let stored = read_approval_request_record(&stored_text).expect("decode expired record");
    assert_eq!(stored.state, "expired");
    assert_eq!(stored.answer_state, "unavailable");
    assert_eq!(stored.resolved_at.as_deref(), Some(TIME_3));
}

#[test]
fn turn_end_cancels_request_before_run_update() {
    let state = running_state();
    let pending = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending-1", RUN_ID, "request-1", TIME_2),
    )
    .expect("pending");
    let state = apply_run(state, &pending);
    let (next, decision) = turn_ended(
        state,
        "cmd-end",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Completed,
    );
    let ended_index = decision
        .events
        .iter()
        .position(|event| event.event_type == APPROVAL_REQUEST_ENDED_EVENT)
        .expect("ended event");
    let run_index = decision
        .events
        .iter()
        .position(|event| event.event_type == RUN_UPDATED_EVENT)
        .expect("run update");
    assert!(ended_index < run_index);
    assert_eq!(next.pending_request_count(THREAD_ID), 0);
    assert_eq!(
        next.thread(THREAD_ID).expect("thread").status,
        raktar_core::THREAD_STATUS_COMPLETED
    );
}
