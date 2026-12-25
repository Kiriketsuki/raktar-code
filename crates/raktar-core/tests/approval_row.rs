use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_CANCELLED,
    ACTIVITY_ITEM_STATUS_COMPLETED, ACTIVITY_ITEM_STATUS_FAILED, ACTIVITY_ITEM_STATUS_INTERRUPTED,
    ACTIVITY_ITEM_STATUS_WAITING, ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, ACTIVITY_ITEM_TYPE_MESSAGE,
    APPROVAL_REQUEST_PENDING_EVENT, APPROVAL_REQUEST_RECORD_KIND, ActivityItemUpdate,
    AnswerApprovalRequest, ApprovalRequestEndReason, ApprovalRequestEnded, ApprovalRequestPending,
    Command, CreateProject, CreateThreadWithFirstMessage, DecisionState, ID_MAX_LENGTH,
    LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult, RecordProviderCheck,
    RunDecision, RunReply, TurnStarted, WORK_STYLE_NORMAL, WorkspaceReady, apply,
    approval_request_row_id, decide, decide_activity_item_changed, decide_answer_approval_request,
    decide_approval_request_ended, decide_approval_request_pending,
    decide_create_thread_with_first_message, decide_turn_started, decide_workspace_ready,
    read_activity_item_record, read_approval_request_record, record_provider_check,
    record_request_row, thread_stream, utf16_length,
};
use raktar_messages::{
    APPROVAL_DECISION_APPROVE, APPROVAL_DECISION_DECLINE, ActivityItemChanged, ActivityItemRecord,
    ApprovalDecision, ApprovalRequestRecord, ErrorKind, Event, FromValue, ReadModelChange, ToValue,
    Value, record_field, to_text,
};

const TIME_1: &str = "2026-12-21T16:00:00Z";
const TIME_2: &str = "2026-12-21T17:00:00Z";
const TIME_3: &str = "2026-12-21T18:00:00Z";
const MODEL: &str = "default";
const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const RUN_ID: &str = "run-1";
const ATTEMPT_ID: &str = "attempt-1";
const MESSAGE_ID: &str = "message-1";
const REQUEST_ID: &str = "request-1";
const TOOL_ITEM_ID: &str = "turn-1:tool-1";
const FIELD_REQUEST_ID: &str = "request_id";
const FIELD_KIND: &str = "kind";
const FIELD_DETAIL: &str = "detail";
const FIELD_REASON: &str = "reason";
const FIELD_STARTED_AT: &str = "started_at";
const FIELD_COMPLETED_AT: &str = "completed_at";
const FIELD_TOOL_ITEM_ID: &str = "tool_item_id";
const FIELD_APPROVAL_DECISION: &str = "approval_decision";
const LONG_TOOL_ID_REPEAT: usize = 300;
const STATUS_RUNNING: &str = "running";
const KIND_COMMAND: &str = "command";
const DETAIL_RUN_TESTS: &str = "Run the tests";
const WHITESPACE_TOOL_ID: &str = " \t\n\u{00A0}\u{3000} ";

fn apply_run(state: DecisionState, decision: &RunDecision) -> DecisionState {
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event).expect("apply run event");
    }
    next
}

fn ready_state() -> DecisionState {
    let state = DecisionState::default();
    let project = Command::CreateProject(CreateProject {
        command_id: "cmd-project".to_string(),
        event_id: "evt-project".to_string(),
        stream: format!("project:{PROJECT_ID}"),
        occurred_at: TIME_1.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: "Project".to_string(),
        workspace_root: "/work/project".to_string(),
    });
    let decision = decide(&state, &project).expect("create project");
    let state = apply(state, &decision.events[0]).expect("apply project");
    let provider = RecordProviderCheck {
        command_id: "cmd-provider".to_string(),
        event_id: "evt-provider".to_string(),
        stream: "environment:env-1".to_string(),
        occurred_at: TIME_1.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: TIME_1.to_string(),
        result: ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    };
    let decision = record_provider_check(&state, &provider).expect("record provider");
    apply(state, &decision.event).expect("apply provider")
}

fn running_state() -> DecisionState {
    let state = ready_state();
    let first = CreateThreadWithFirstMessage {
        command_id: "cmd-first".to_string(),
        event_id: "evt-first".to_string(),
        occurred_at: TIME_1.to_string(),
        thread_id: THREAD_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: "First thread".to_string(),
        provider: LOCAL_PROVIDER_ID.to_string(),
        model: MODEL.to_string(),
        permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: WORK_STYLE_NORMAL.to_string(),
        message_id: MESSAGE_ID.to_string(),
        message_text: "Hello world".to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: ATTEMPT_ID.to_string(),
        message_id_exists: false,
    };
    let decision = decide_create_thread_with_first_message(&state, &first).expect("first message");
    let state = apply_run(state, &decision);
    let ready = WorkspaceReady {
        command_id: "cmd-ready".to_string(),
        event_id: "evt-ready".to_string(),
        occurred_at: TIME_2.to_string(),
        run_id: RUN_ID.to_string(),
    };
    let decision = decide_workspace_ready(&state, &ready).expect("workspace ready");
    let state = apply_run(state, &decision);
    let started = TurnStarted {
        command_id: "cmd-start".to_string(),
        event_id: "evt-start".to_string(),
        occurred_at: TIME_2.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: ATTEMPT_ID.to_string(),
        provider_conversation_id: Some("conversation-1".to_string()),
        steer_attempt_id: None,
        open_items: Vec::new(),
    };
    let decision = decide_turn_started(&state, &started).expect("turn started");
    apply_run(state, &decision)
}

fn pending_input(command_id: &str, tool_item_id: Option<&str>) -> ApprovalRequestPending {
    ApprovalRequestPending {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_2.to_string(),
        run_id: RUN_ID.to_string(),
        request_id: REQUEST_ID.to_string(),
        kind: KIND_COMMAND.to_string(),
        detail: DETAIL_RUN_TESTS.to_string(),
        paths_unknown: false,
        reason: None,
        tool_item_id: tool_item_id.map(str::to_string),
    }
}

fn request_row_from_event(decision: &RunDecision) -> ActivityItemRecord {
    let event = decision
        .events
        .iter()
        .find(|event| event.event_type == ACTIVITY_ITEM_CHANGED_EVENT)
        .expect("activity item event");
    ActivityItemChanged::from_value(event.payload.clone())
        .expect("activity item payload")
        .item
}

fn request_row_from_changes(decision: &RunDecision, item_id: &str) -> ActivityItemRecord {
    let text = decision
        .read_model_changes
        .iter()
        .find_map(|change| match change {
            ReadModelChange::Put {
                kind,
                key,
                record_text,
                ..
            } if kind == ACTIVITY_ITEM_RECORD_KIND && key == item_id => Some(record_text.as_str()),
            _ => None,
        })
        .expect("activity item read model change");
    read_activity_item_record(text).expect("decode activity item")
}

fn assert_field_missing(body: &Value, name: &str) {
    let error = record_field(body, name).expect_err("field must be absent");
    assert_eq!(error.kind, ErrorKind::MissingField);
}

fn assert_text_field(body: &Value, name: &str, expected: &str) {
    assert_eq!(
        record_field(body, name).expect("field must exist"),
        &Value::Text(expected.to_string())
    );
}

fn answer_input(command_id: &str, decision: ApprovalDecision) -> AnswerApprovalRequest {
    AnswerApprovalRequest {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        request_id: REQUEST_ID.to_string(),
        decision,
    }
}

fn ended_input(command_id: &str, reason: ApprovalRequestEndReason) -> ApprovalRequestEnded {
    ApprovalRequestEnded {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        request_id: REQUEST_ID.to_string(),
        reason,
        previous_row: None,
    }
}

fn old_request_row(ordinal: u64) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: approval_request_row_id(REQUEST_ID),
        thread_id: THREAD_ID.to_string(),
        run_id: Some(RUN_ID.to_string()),
        attempt_id: Some(ATTEMPT_ID.to_string()),
        ordinal,
        item_type: ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST.to_string(),
        status: ACTIVITY_ITEM_STATUS_WAITING.to_string(),
        body: Value::Record(vec![
            (
                FIELD_REQUEST_ID.to_string(),
                Value::Text(REQUEST_ID.to_string()),
            ),
            (
                FIELD_KIND.to_string(),
                Value::Text(KIND_COMMAND.to_string()),
            ),
            (
                FIELD_DETAIL.to_string(),
                Value::Text(DETAIL_RUN_TESTS.to_string()),
            ),
            (
                FIELD_STARTED_AT.to_string(),
                Value::Text(TIME_2.to_string()),
            ),
        ]),
        updated_at: TIME_2.to_string(),
    }
}

#[test]
fn pending_row_stores_trimmed_tool_item_id_and_no_decision() {
    let state = running_state();
    let padded = format!("  {TOOL_ITEM_ID}  ");
    let decision =
        decide_approval_request_pending(&state, &pending_input("cmd-pending", Some(&padded)))
            .expect("pending decision");
    let row = request_row_from_event(&decision);
    assert_eq!(row.status, ACTIVITY_ITEM_STATUS_WAITING);
    assert_text_field(&row.body, FIELD_TOOL_ITEM_ID, TOOL_ITEM_ID);
    assert_field_missing(&row.body, FIELD_APPROVAL_DECISION);
    let stored = request_row_from_changes(&decision, &row.item_id);
    assert_eq!(stored, row);
}

#[test]
fn pending_row_omits_tool_item_id_when_missing_or_blank() {
    let state = running_state();
    let cases = [None, Some(""), Some(WHITESPACE_TOOL_ID)];
    for (index, tool_item_id) in cases.iter().enumerate() {
        let command_id = format!("cmd-pending-{index}");
        let decision =
            decide_approval_request_pending(&state, &pending_input(&command_id, *tool_item_id))
                .expect("pending decision");
        let row = request_row_from_event(&decision);
        assert_field_missing(&row.body, FIELD_TOOL_ITEM_ID);
        assert_field_missing(&row.body, FIELD_APPROVAL_DECISION);
        let stored = request_row_from_changes(&decision, &row.item_id);
        assert_field_missing(&stored.body, FIELD_TOOL_ITEM_ID);
        assert_field_missing(&stored.body, FIELD_APPROVAL_DECISION);
    }
}

#[test]
fn answered_row_records_decision_and_keeps_tool_item_id() {
    let cases = [
        (
            ApprovalDecision::Approve,
            APPROVAL_DECISION_APPROVE,
            ACTIVITY_ITEM_STATUS_COMPLETED,
        ),
        (
            ApprovalDecision::Decline,
            APPROVAL_DECISION_DECLINE,
            ACTIVITY_ITEM_STATUS_CANCELLED,
        ),
    ];
    for (index, (answer, expected_decision, expected_status)) in cases.iter().enumerate() {
        let state = running_state();
        let pending = decide_approval_request_pending(
            &state,
            &pending_input(&format!("cmd-pending-{index}"), Some(TOOL_ITEM_ID)),
        )
        .expect("pending decision");
        let state = apply_run(state, &pending);
        let decision = decide_answer_approval_request(
            &state,
            &answer_input(&format!("cmd-answer-{index}"), *answer),
        )
        .expect("answer decision");
        let row = request_row_from_event(&decision);
        assert_eq!(row.status, *expected_status);
        assert_text_field(&row.body, FIELD_TOOL_ITEM_ID, TOOL_ITEM_ID);
        assert_text_field(&row.body, FIELD_APPROVAL_DECISION, expected_decision);
        assert_text_field(&row.body, FIELD_COMPLETED_AT, TIME_3);
    }
}

#[test]
fn ended_row_without_answer_omits_decision_and_keeps_tool_item_id() {
    let cases = [
        (
            ApprovalRequestEndReason::Stop,
            ACTIVITY_ITEM_STATUS_INTERRUPTED,
        ),
        (
            ApprovalRequestEndReason::SteerRestart,
            ACTIVITY_ITEM_STATUS_CANCELLED,
        ),
        (
            ApprovalRequestEndReason::AgentExit,
            ACTIVITY_ITEM_STATUS_CANCELLED,
        ),
        (
            ApprovalRequestEndReason::OrderlyClose,
            ACTIVITY_ITEM_STATUS_CANCELLED,
        ),
        (
            ApprovalRequestEndReason::FailedConnection,
            ACTIVITY_ITEM_STATUS_FAILED,
        ),
        (
            ApprovalRequestEndReason::StartAfterCrash,
            ACTIVITY_ITEM_STATUS_CANCELLED,
        ),
    ];
    for (index, (reason, expected_status)) in cases.iter().enumerate() {
        let state = running_state();
        let pending = decide_approval_request_pending(
            &state,
            &pending_input(&format!("cmd-pending-{index}"), Some(TOOL_ITEM_ID)),
        )
        .expect("pending decision");
        let state = apply_run(state, &pending);
        let decision = decide_approval_request_ended(
            &state,
            &ended_input(&format!("cmd-end-{index}"), *reason),
        )
        .expect("end decision");
        let row = request_row_from_event(&decision);
        assert_eq!(row.status, *expected_status);
        assert_text_field(&row.body, FIELD_TOOL_ITEM_ID, TOOL_ITEM_ID);
        assert_field_missing(&row.body, FIELD_APPROVAL_DECISION);
        assert_text_field(&row.body, FIELD_COMPLETED_AT, TIME_3);
    }
}

fn replay_old_request_row(state: &DecisionState) -> DecisionState {
    let pending =
        decide_approval_request_pending(state, &pending_input("cmd-pending", Some(TOOL_ITEM_ID)))
            .expect("pending decision");
    let pending_event = pending
        .events
        .iter()
        .find(|event| event.event_type == APPROVAL_REQUEST_PENDING_EVENT)
        .expect("pending event");
    let emitted_row = request_row_from_event(&pending);
    let old_text = to_text(&old_request_row(emitted_row.ordinal)).expect("encode old row");
    let decoded = read_activity_item_record(&old_text).expect("decode old row");
    assert_field_missing(&decoded.body, FIELD_TOOL_ITEM_ID);
    assert_field_missing(&decoded.body, FIELD_APPROVAL_DECISION);
    let replayed = apply(state.clone(), pending_event).expect("apply pending event");
    let item_event = Event {
        event_sequence: 0,
        event_id: "evt-old-row".to_string(),
        command_id: None,
        stream: thread_stream(THREAD_ID),
        stream_position: pending_event.stream_position.saturating_add(1),
        event_type: ACTIVITY_ITEM_CHANGED_EVENT.to_string(),
        occurred_at: TIME_2.to_string(),
        run_id: Some(RUN_ID.to_string()),
        turn_step_id: None,
        payload: ActivityItemChanged {
            item: decoded.clone(),
            continues_from: None,
        }
        .to_value(),
    };
    let mut after_apply = apply(replayed, &item_event).expect("apply old item event");
    record_request_row(&mut after_apply, &decoded);
    after_apply
}

#[test]
fn old_request_row_replays_and_ends_without_new_fields() {
    let state = running_state();
    let after_apply = replay_old_request_row(&state);

    let ended = decide_approval_request_ended(
        &after_apply,
        &ended_input("cmd-end-old", ApprovalRequestEndReason::Stop),
    )
    .expect("end old row");
    let ended_row = request_row_from_event(&ended);
    assert_eq!(ended_row.status, ACTIVITY_ITEM_STATUS_INTERRUPTED);
    assert_field_missing(&ended_row.body, FIELD_TOOL_ITEM_ID);
    assert_field_missing(&ended_row.body, FIELD_APPROVAL_DECISION);
    assert_text_field(&ended_row.body, FIELD_COMPLETED_AT, TIME_3);

    let answered = decide_answer_approval_request(
        &after_apply,
        &answer_input("cmd-answer-old", ApprovalDecision::Decline),
    )
    .expect("answer old row");
    let answered_row = request_row_from_event(&answered);
    assert_eq!(answered_row.status, ACTIVITY_ITEM_STATUS_CANCELLED);
    assert_field_missing(&answered_row.body, FIELD_TOOL_ITEM_ID);
    assert_text_field(
        &answered_row.body,
        FIELD_APPROVAL_DECISION,
        APPROVAL_DECISION_DECLINE,
    );
    assert_text_field(&answered_row.body, FIELD_COMPLETED_AT, TIME_3);
}

#[test]
fn long_tool_item_id_matches_activity_item_changed_id() {
    let state = running_state();
    let long_id = format!("turn-1:{}", "a".repeat(LONG_TOOL_ID_REPEAT));
    assert!(utf16_length(&long_id) > ID_MAX_LENGTH);
    let activity = decide_activity_item_changed(
        &state,
        &ActivityItemUpdate {
            command_id: "cmd-activity".to_string(),
            event_id: "evt-activity".to_string(),
            occurred_at: TIME_2.to_string(),
            thread_id: THREAD_ID.to_string(),
            run_id: RUN_ID.to_string(),
            attempt_id: Some(ATTEMPT_ID.to_string()),
            item_id: long_id.clone(),
            item_type: ACTIVITY_ITEM_TYPE_MESSAGE.to_string(),
            status: STATUS_RUNNING.to_string(),
            body: Value::Record(vec![(
                "text".to_string(),
                Value::Text("Working".to_string()),
            )]),
            previous: None,
        },
    )
    .expect("activity decision");
    let RunReply::ActivityItemChanged {
        item_id: expected_id,
    } = activity.reply
    else {
        panic!("expected activity item reply");
    };
    let pending =
        decide_approval_request_pending(&state, &pending_input("cmd-pending", Some(&long_id)))
            .expect("pending decision");
    let row = request_row_from_event(&pending);
    assert_text_field(&row.body, FIELD_TOOL_ITEM_ID, &expected_id);
}

fn pending_record_from_event(decision: &RunDecision) -> ApprovalRequestRecord {
    let event = decision
        .events
        .iter()
        .find(|event| event.event_type == APPROVAL_REQUEST_PENDING_EVENT)
        .expect("pending event");
    ApprovalRequestRecord::from_value(event.payload.clone()).expect("decode pending record")
}

fn stored_request_record(decision: &RunDecision) -> ApprovalRequestRecord {
    let text = decision
        .read_model_changes
        .iter()
        .find_map(|change| match change {
            ReadModelChange::Put {
                kind,
                key,
                record_text,
                ..
            } if kind == APPROVAL_REQUEST_RECORD_KIND && key == REQUEST_ID => {
                Some(record_text.as_str())
            }
            _ => None,
        })
        .expect("approval request read model change");
    read_approval_request_record(text).expect("decode approval request record")
}

#[test]
// Spec 12 B1, B4, B19 and B21: pending record and row carry a reason and omit blank values.
fn spec12_b1_b4_b19_b21_pending_record_and_row_carry_or_omit_reason() {
    let state = running_state();
    let mut with_reason = pending_input("cmd-reason", None);
    with_reason.reason = Some("Need to run tests.".to_string());
    let decision = decide_approval_request_pending(&state, &with_reason).expect("pending");
    let record = pending_record_from_event(&decision);
    assert_eq!(record.reason.as_deref(), Some("Need to run tests."));
    assert_eq!(stored_request_record(&decision), record);
    let row = request_row_from_event(&decision);
    assert_text_field(&row.body, FIELD_REASON, "Need to run tests.");
    assert_eq!(request_row_from_changes(&decision, &row.item_id), row);

    for (index, raw) in [None, Some(""), Some(WHITESPACE_TOOL_ID)]
        .into_iter()
        .enumerate()
    {
        let mut absent = pending_input(&format!("cmd-blank-{index}"), None);
        absent.reason = raw.map(str::to_string);
        let decision = decide_approval_request_pending(&state, &absent).expect("pending blank");
        let record = pending_record_from_event(&decision);
        assert_eq!(record.reason, None);
        assert!(record_field(&record.to_value(), FIELD_REASON).is_err());
        let row = request_row_from_event(&decision);
        assert_field_missing(&row.body, FIELD_REASON);
    }
}

#[test]
// Spec 12 B4 and B11: ended row keeps the reason while decision state drops the text.
fn spec12_b4_b11_ended_request_keeps_row_reason_and_drops_from_state() {
    let state = running_state();
    let mut input = pending_input("cmd-reason-end", None);
    input.reason = Some("secret-free reason marker".to_string());
    let pending = decide_approval_request_pending(&state, &input).expect("pending");
    let state = apply_run(state, &pending);
    let answered = decide_answer_approval_request(
        &state,
        &answer_input("cmd-answer-reason", ApprovalDecision::Approve),
    )
    .expect("answer");
    let row = request_row_from_event(&answered);
    assert_text_field(&row.body, FIELD_REASON, "secret-free reason marker");
    let after = apply_run(state, &answered);
    assert!(!format!("{after:?}").contains("secret-free reason marker"));
}
