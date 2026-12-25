//! In-memory turn seed for provider worker tests under test support.

use raktar_core::{
    APPROVAL_REQUEST_PENDING_EVENT, ATTEMPT_CREATED_EVENT, ATTEMPT_REASON_INITIAL,
    ATTEMPT_STATUS_PENDING, DecisionState, LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED,
    RUN_CREATED_EVENT, THREAD_CREATED_EVENT, THREAD_STATUS_IDLE, THREAD_STATUS_STARTING,
    TurnEndState, TurnEnded, WORK_STYLE_NORMAL, apply, decide_turn_ended, thread_stream,
};
use raktar_messages::{
    APPROVAL_ANSWER_STATE_UNAVAILABLE, APPROVAL_REQUEST_STATE_PENDING, ApprovalRequestRecord,
    AttemptRecord, Event, RunRecord, ThreadRecord, ToValue,
};

const TEST_TIME: &str = "2027-01-01T00:00:00Z";
const TEST_PROJECT_ID: &str = "project-1";
const TEST_TITLE: &str = "Thread";
const TEST_MODEL: &str = "default";
const FIRST_STREAM_POSITION: u64 = 1;
const SECOND_STREAM_POSITION: u64 = 2;
const THIRD_STREAM_POSITION: u64 = 3;
const UNAVAILABLE_REQUEST_STREAM_POSITION: u64 = 10_000;
const FIRST_ORDINAL: u64 = 1;

pub(super) fn seed_test_turn(
    state: DecisionState,
    thread_id: &str,
    run_id: &str,
    attempt_id: &str,
) -> Result<DecisionState, raktar_core::CoreError> {
    let thread = ThreadRecord {
        thread_id: thread_id.to_string(),
        project_id: TEST_PROJECT_ID.to_string(),
        title: TEST_TITLE.to_string(),
        status: THREAD_STATUS_IDLE.to_string(),
        provider: LOCAL_PROVIDER_ID.to_string(),
        model: TEST_MODEL.to_string(),
        permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: WORK_STYLE_NORMAL.to_string(),
        retired: false,
        retired_at: None,
        created_at: TEST_TIME.to_string(),
        updated_at: TEST_TIME.to_string(),
        last_visited_at: None,
        deleted_at: None,
    };
    let run = RunRecord {
        run_id: run_id.to_string(),
        thread_id: thread_id.to_string(),
        ordinal: FIRST_ORDINAL,
        user_message_id: format!("message-{run_id}"),
        status: THREAD_STATUS_STARTING.to_string(),
        current_attempt: Some(attempt_id.to_string()),
        provider: LOCAL_PROVIDER_ID.to_string(),
        model: TEST_MODEL.to_string(),
        requested_at: TEST_TIME.to_string(),
        started_at: None,
        completed_at: None,
        on_hold: false,
        stop_requested_at: None,
        queued_message: None,
        steer_when_running: false,
    };
    let attempt = AttemptRecord {
        attempt_id: attempt_id.to_string(),
        run_id: run_id.to_string(),
        ordinal: FIRST_ORDINAL,
        status: ATTEMPT_STATUS_PENDING.to_string(),
        reason: ATTEMPT_REASON_INITIAL.to_string(),
        provider_conversation_id: String::new(),
        started_at: None,
        completed_at: None,
    };
    let events = [
        test_event(
            thread_id,
            None,
            "test-thread",
            FIRST_STREAM_POSITION,
            THREAD_CREATED_EVENT,
            thread.to_value(),
        ),
        test_event(
            thread_id,
            Some(run_id),
            "test-run",
            SECOND_STREAM_POSITION,
            RUN_CREATED_EVENT,
            run.to_value(),
        ),
        test_event(
            thread_id,
            Some(run_id),
            "test-attempt",
            THIRD_STREAM_POSITION,
            ATTEMPT_CREATED_EVENT,
            attempt.to_value(),
        ),
    ];
    let mut next = state;
    for event in &events {
        next = apply(next, event)?;
    }
    Ok(next)
}

pub(super) fn finish_test_turn(
    state: DecisionState,
    run_id: &str,
    attempt_id: &str,
) -> Result<DecisionState, raktar_core::CoreError> {
    let input = TurnEnded {
        command_id: "test-end-turn".to_string(),
        event_id: "evt-test-end-turn".to_string(),
        occurred_at: TEST_TIME.to_string(),
        run_id: run_id.to_string(),
        attempt_id: attempt_id.to_string(),
        state: TurnEndState::Completed,
    };
    let decision = decide_turn_ended(&state, &input)?;
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event)?;
    }
    Ok(next)
}

pub(super) fn seed_test_unavailable_request(
    state: DecisionState,
    thread_id: &str,
    request_id: &str,
) -> Result<DecisionState, raktar_core::CoreError> {
    let record = ApprovalRequestRecord {
        request_id: request_id.to_string(),
        kind: "command".to_string(),
        state: APPROVAL_REQUEST_STATE_PENDING.to_string(),
        approval_decision: None,
        answer_state: APPROVAL_ANSWER_STATE_UNAVAILABLE.to_string(),
        reason: None,
        created_at: TEST_TIME.to_string(),
        resolved_at: None,
    };
    let event = test_event(
        thread_id,
        None,
        "test-unavailable-request",
        UNAVAILABLE_REQUEST_STREAM_POSITION,
        APPROVAL_REQUEST_PENDING_EVENT,
        record.to_value(),
    );
    apply(state, &event)
}

fn test_event(
    thread_id: &str,
    run_id: Option<&str>,
    identity: &str,
    stream_position: u64,
    event_type: &str,
    payload: raktar_messages::Value,
) -> Event {
    Event {
        event_sequence: 0,
        event_id: format!("{identity}-{thread_id}"),
        command_id: None,
        stream: thread_stream(thread_id),
        stream_position,
        event_type: event_type.to_string(),
        occurred_at: TEST_TIME.to_string(),
        run_id: run_id.map(str::to_string),
        turn_step_id: None,
        payload,
    }
}
