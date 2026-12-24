use super::*;
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_STATUS_COMPLETED, ACTIVITY_ITEM_TYPE_MESSAGE,
    ATTEMPT_CREATED_EVENT, ATTEMPT_STATUS_PENDING, RUN_CREATED_EVENT, START_TURN_ACTION_KIND,
    THREAD_CREATED_EVENT, THREAD_STATUS_PREPARING, THREAD_STATUS_STARTING, read_attempt_record,
};
use raktar_messages::{Value, record_field};

fn action_body_field<'a>(action: &'a raktar_messages::ActionRequest, name: &str) -> &'a str {
    match record_field(&action.request_body, name) {
        Ok(Value::Text(text)) => text.as_str(),
        other => panic!("missing text field {name}: {other:?}"),
    }
}

fn item_body_field<'a>(item: &'a raktar_messages::ActivityItemRecord, name: &str) -> &'a str {
    match record_field(&item.body, name) {
        Ok(Value::Text(text)) => text.as_str(),
        other => panic!("missing text field {name}: {other:?}"),
    }
}

fn create_with_text(state: &DecisionState, text: String) -> Result<RunDecision, CoreError> {
    let mut command = create_first_message_command("cmd-first", "evt-first", THREAD_ID);
    command.message_text = text;
    decide_create_thread_with_first_message(state, &command)
}

fn create_conflicting_message(thread_id: &str, message_id: &str) -> CreateThreadWithFirstMessage {
    let mut command = create_first_message_command("cmd-first-new", "evt-first-new", thread_id);
    command.message_id = message_id.to_string();
    command.run_id = "run-new".to_string();
    command.attempt_id = "attempt-new".to_string();
    command
}

#[test]
fn a2_b4_create_thread_with_first_message_commits_preparing_state() {
    let state = ready_state();
    let command = create_first_message_command("cmd-first", "evt-first", THREAD_ID);
    let decision =
        decide_create_thread_with_first_message(&state, &command).expect("first message");
    let RunReply::ThreadCreatedWithFirstMessage {
        thread,
        run,
        attempt,
    } = &decision.reply
    else {
        panic!("expected first message reply, got {:?}", decision.reply);
    };
    assert_eq!(thread.thread_id, THREAD_ID);
    assert_eq!(thread.status, THREAD_STATUS_PREPARING);
    assert_eq!(run.status, THREAD_STATUS_PREPARING);
    assert_eq!(run.ordinal, 1);
    assert_eq!(run.current_attempt.as_deref(), Some(ATTEMPT_ID));
    assert_eq!(run.user_message_id, MESSAGE_ID);
    assert_eq!(run.started_at, None);
    assert_eq!(attempt.status, ATTEMPT_STATUS_PENDING);
    assert_eq!(attempt.ordinal, 1);
    assert_eq!(attempt.reason, raktar_core::ATTEMPT_REASON_INITIAL);
    let event_types: Vec<&str> = decision
        .events
        .iter()
        .map(|event| event.event_type.as_str())
        .collect();
    assert_eq!(
        event_types,
        vec![
            THREAD_CREATED_EVENT,
            ACTIVITY_ITEM_CHANGED_EVENT,
            RUN_CREATED_EVENT,
            ATTEMPT_CREATED_EVENT,
        ]
    );
    let recorded_thread = thread_from_changes(&decision.read_model_changes).expect("thread record");
    assert_eq!(recorded_thread.status, THREAD_STATUS_PREPARING);
    let recorded_run = run_from_changes(&decision.read_model_changes, RUN_ID).expect("run record");
    assert_eq!(recorded_run.status, THREAD_STATUS_PREPARING);
    let attempt_text = read_model_text(
        &decision.read_model_changes,
        raktar_core::ATTEMPT_RECORD_KIND,
        ATTEMPT_ID,
    )
    .expect("attempt record");
    let recorded_attempt = read_attempt_record(&attempt_text).expect("decode attempt");
    assert_eq!(recorded_attempt.status, ATTEMPT_STATUS_PENDING);
    let next = apply_run(state, &decision);
    assert_eq!(thread_status(&next), THREAD_STATUS_PREPARING);
    assert_eq!(
        next.run(RUN_ID).expect("run").status,
        THREAD_STATUS_PREPARING
    );
    let item_text = read_model_text(
        &decision.read_model_changes,
        raktar_core::ACTIVITY_ITEM_RECORD_KIND,
        MESSAGE_ID,
    )
    .expect("message item record");
    let item = raktar_core::read_activity_item_record(&item_text).expect("decode message item");
    assert_eq!(item.item_id, MESSAGE_ID);
    assert_eq!(item.thread_id, THREAD_ID);
    assert_eq!(item.run_id.as_deref(), Some(RUN_ID));
    assert_eq!(item.item_type, ACTIVITY_ITEM_TYPE_MESSAGE);
    assert_eq!(item.status, ACTIVITY_ITEM_STATUS_COMPLETED);
    assert_eq!(item_body_field(&item, "role"), "user");
    assert_eq!(item_body_field(&item, "maker"), "user");
    assert_eq!(item_body_field(&item, "text"), "Hello world");
    assert_eq!(item_body_field(&item, "created_at"), TIME);
    assert!(decision.queued_actions.is_empty());
}

#[test]
fn a2_b4_workspace_ready_moves_preparing_to_starting_and_queues_start_turn() {
    let state = create_first_message_state(THREAD_ID);
    let input = WorkspaceReady {
        command_id: "cmd-ready".to_string(),
        event_id: "evt-ready".to_string(),
        occurred_at: TIME_2.to_string(),
        run_id: RUN_ID.to_string(),
    };
    let decision = decide_workspace_ready(&state, &input).expect("workspace ready");
    assert_eq!(
        decision.reply,
        RunReply::RunReady {
            run_id: RUN_ID.to_string()
        }
    );
    assert_eq!(decision.queued_actions.len(), 1);
    let action = &decision.queued_actions[0];
    assert_eq!(action.kind, START_TURN_ACTION_KIND);
    assert_eq!(action.thread_id, THREAD_ID);
    assert_eq!(action_body_field(action, "thread_id"), THREAD_ID);
    assert_eq!(action_body_field(action, "run_id"), RUN_ID);
    assert_eq!(action_body_field(action, "attempt_id"), ATTEMPT_ID);
    assert_eq!(action_body_field(action, "user_message_id"), MESSAGE_ID);
    for field in [
        "message_text",
        "provider",
        "model",
        "permission_mode",
        "work_style",
        "folder",
    ] {
        assert!(
            record_field(&action.request_body, field).is_err(),
            "start action must not hold {field}"
        );
    }
    let next = apply_run(state, &decision);
    assert_eq!(thread_status(&next), THREAD_STATUS_STARTING);
    assert_eq!(
        next.run(RUN_ID).expect("run").status,
        THREAD_STATUS_STARTING
    );
    let recorded_run = run_from_changes(&decision.read_model_changes, RUN_ID).expect("run record");
    assert_eq!(recorded_run.status, THREAD_STATUS_STARTING);
    let recorded_thread = thread_from_changes(&decision.read_model_changes).expect("thread record");
    assert_eq!(recorded_thread.status, THREAD_STATUS_STARTING);
}

#[test]
fn a2_b6_create_with_first_message_reply_reports_no_provider_completion() {
    let state = ready_state();
    let command = create_first_message_command("cmd-first", "evt-first", THREAD_ID);
    let decision =
        decide_create_thread_with_first_message(&state, &command).expect("first message");
    let RunReply::ThreadCreatedWithFirstMessage { run, .. } = &decision.reply else {
        panic!("expected first message reply");
    };
    assert_eq!(run.status, THREAD_STATUS_PREPARING);
    assert_eq!(run.completed_at, None);
    assert_eq!(run.started_at, None);
    assert!(decision.queued_actions.is_empty());
}

#[test]
fn b36_a8_create_with_first_message_sets_last_visit_time_one_millisecond_before() {
    let state = ready_state();
    let command = create_first_message_command("cmd-first", "evt-first", THREAD_ID);
    let decision =
        decide_create_thread_with_first_message(&state, &command).expect("first message");
    let RunReply::ThreadCreatedWithFirstMessage { thread, .. } = &decision.reply else {
        panic!("expected first message reply");
    };
    let expected = "2026-12-21T15:59:59.999Z";
    assert_eq!(thread.last_visited_at.as_deref(), Some(expected));
    let recorded = thread_from_changes(&decision.read_model_changes).expect("thread record");
    assert_eq!(recorded.last_visited_at.as_deref(), Some(expected));
}

#[test]
fn a2_e2_e3_create_with_first_message_validates_thread_fields() {
    let state = ready_state();
    let mut command = create_first_message_command("cmd-first", "evt-first", THREAD_ID);
    command.title = "   ".to_string();
    let error = decide_create_thread_with_first_message(&state, &command).expect_err("blank title");
    assert_eq!(
        error,
        CoreError::Thread(raktar_core::ThreadError::InvalidTitle {
            units: 0,
            limit: raktar_core::THREAD_TITLE_MAX_CHARS,
        })
    );
    let mut command = create_first_message_command("cmd-first", "evt-first", THREAD_ID);
    command.project_id = "missing".to_string();
    assert_eq!(
        decide_create_thread_with_first_message(&state, &command).expect_err("bad project"),
        CoreError::Thread(raktar_core::ThreadError::ProjectNotFound)
    );
    let state = create_first_message_state(THREAD_ID);
    let command = create_first_message_command("cmd-again", "evt-again", THREAD_ID);
    assert_eq!(
        decide_create_thread_with_first_message(&state, &command).expect_err("duplicate"),
        CoreError::Thread(raktar_core::ThreadError::ThreadExists)
    );
}

#[test]
fn e2_create_thread_with_first_message_rejects_deleted_thread_id() {
    let state = create_first_message_state(THREAD_ID);
    let delete = Command::DeleteThread(raktar_core::DeleteThread {
        command_id: "cmd-delete".to_string(),
        event_id: "evt-delete".to_string(),
        occurred_at: TIME.to_string(),
        thread_id: THREAD_ID.to_string(),
        open_items: Vec::new(),
    });
    let decision = decide(&state, &delete).expect("delete thread");
    let mut deleted = state;
    for event in &decision.events {
        deleted = apply(deleted, event).expect("apply delete");
    }
    assert!(
        deleted
            .thread(THREAD_ID)
            .and_then(|thread| thread.deleted_at.as_deref())
            .is_some()
    );
    let command = create_conflicting_message(THREAD_ID, "message-deleted");
    let error =
        decide_create_thread_with_first_message(&deleted, &command).expect_err("deleted thread id");
    assert_eq!(
        error,
        CoreError::Thread(raktar_core::ThreadError::ThreadExists)
    );
}

#[test]
fn a2_b4_b7_b126_message_id_conflict_create_first_message_refuses_in_flight_and_queued_runs() {
    let state = create_first_message_state(THREAD_ID);
    let error = decide_create_thread_with_first_message(
        &state,
        &create_conflicting_message("thread-2", MESSAGE_ID),
    )
    .expect_err("in flight run message id");
    assert_eq!(error, CoreError::Run(RunError::MessageIdExists));
    assert!(state.thread("thread-2").is_none());
    assert!(state.run("run-new").is_none());
    let state = idle_thread_state();
    let (state, _) = send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let (state, _) = send_message_state(state, "cmd-send-2", "run-2", DeliveryChoice::Queue);
    let error = decide_create_thread_with_first_message(
        &state,
        &create_conflicting_message("thread-2", "message-run-2"),
    )
    .expect_err("queued run message id");
    assert_eq!(error, CoreError::Run(RunError::MessageIdExists));
    assert!(state.thread("thread-2").is_none());
    assert!(state.run("run-new").is_none());
}

#[test]
fn a2_a3_b4_b8_e6_first_message_limit_counts_utf16_code_units_without_trim() {
    let state = ready_state();
    assert!(create_with_text(&state, "a".repeat(120_000)).is_ok());
    let error = create_with_text(&state, "a".repeat(120_001)).expect_err("over limit");
    assert_eq!(
        error,
        CoreError::Run(RunError::MessageTooLong {
            units: 120_001,
            limit: 120_000,
        })
    );
    let padded = format!(" {} ", "a".repeat(119_999));
    let error = create_with_text(&state, padded).expect_err("spaces count");
    assert_eq!(
        error,
        CoreError::Run(RunError::MessageTooLong {
            units: 120_001,
            limit: 120_000,
        })
    );
    let edge_ok = format!("{}\u{1F600}", "a".repeat(119_998));
    assert!(create_with_text(&state, edge_ok).is_ok());
    let edge_over = format!("{}\u{1F600}", "a".repeat(119_999));
    let error = create_with_text(&state, edge_over).expect_err("two-unit char at edge");
    assert_eq!(
        error,
        CoreError::Run(RunError::MessageTooLong {
            units: 120_001,
            limit: 120_000,
        })
    );
    assert!(create_with_text(&state, String::new()).is_ok());
    assert!(state.thread(THREAD_ID).is_none());
    assert!(state.run(RUN_ID).is_none());
}
