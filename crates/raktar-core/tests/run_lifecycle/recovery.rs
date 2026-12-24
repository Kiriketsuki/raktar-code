use super::*;
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_NOTICE,
    APPROVAL_REQUEST_ENDED_EVENT, APPROVAL_REQUEST_PENDING_EVENT, ATTEMPT_STATUS_CANCELLED,
    ATTEMPT_STATUS_PENDING, EditQueuedMessage, FIRST_ITEM_NUMBER, FIRST_RUN_ORDINAL,
    NOTICE_MARK_WARNING, PENDING_REQUEST_MARK_RECORD_KIND, RESTART_NOTICE_TEXT, RUN_ORDINAL_STRIDE,
    RemoveQueuedMessage, START_TURN_ACTION_KIND, StartupRecovery, THREAD_STATUS_CANCELLED,
    THREAD_STATUS_COMPLETED, THREAD_STATUS_IDLE, THREAD_STATUS_PREPARING, THREAD_STATUS_QUEUED,
    THREAD_STATUS_STARTING, decide_edit_queued_message, decide_remove_queued_message,
    decide_startup_recovery, read_activity_item_record, recovery_notice_item_id,
};
use raktar_messages::{
    ActivityItemChanged, ApprovalRequestEnd, ApprovalRequestOutcome, FromValue, QueuedMessage,
    Value, record_field,
};

fn recovery_input(occurred_at: &str) -> StartupRecovery {
    StartupRecovery {
        command_id: "cmd-recovery".to_string(),
        event_id: "evt-recovery".to_string(),
        occurred_at: occurred_at.to_string(),
        begun_start_run_ids: Vec::new(),
        queued_messages: Vec::new(),
        open_items: Vec::new(),
    }
}

fn item_events(decision: &RunDecision) -> Vec<raktar_messages::ActivityItemRecord> {
    decision
        .events
        .iter()
        .filter(|event| event.event_type == ACTIVITY_ITEM_CHANGED_EVENT)
        .map(|event| {
            ActivityItemChanged::from_value(event.payload.clone())
                .expect("item payload")
                .item
        })
        .collect()
}

fn body_text(item: &raktar_messages::ActivityItemRecord) -> Option<String> {
    match record_field(&item.body, "text") {
        Ok(Value::Text(text)) => Some(text.clone()),
        _ => None,
    }
}

fn body_field(item: &raktar_messages::ActivityItemRecord, name: &str) -> Option<String> {
    match record_field(&item.body, name) {
        Ok(Value::Text(text)) => Some(text.clone()),
        _ => None,
    }
}

fn item_ordinal(run_ordinal: u64, item_number: u64) -> u64 {
    run_ordinal * RUN_ORDINAL_STRIDE + item_number
}

fn starting_item_state() -> (DecisionState, RunDecision) {
    let state = idle_thread_state();
    send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic)
}

fn assert_recovery_writes_nothing(state: &DecisionState) {
    let decision =
        decide_startup_recovery(state, &recovery_input(TIME_3)).expect("startup recovery");
    assert!(decision.events.is_empty());
    assert!(decision.read_model_changes.is_empty());
    assert!(decision.queued_actions.is_empty());
    assert!(decision.cancelled_action_ids.is_empty());
    assert_eq!(&apply_run(state.clone(), &decision), state);
}

#[test]
fn b34_b35_b36_b37_idle_and_completed_threads_get_no_recovery_change() {
    assert_recovery_writes_nothing(&idle_thread_state());
    let (completed, _) = turn_ended(
        running_state(),
        "cmd-end",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Completed,
    );
    assert_eq!(
        completed.run(RUN_ID).expect("run").status,
        THREAD_STATUS_COMPLETED
    );
    assert_recovery_writes_nothing(&completed);
}

#[test]
fn a9_b34_b35_b36_b37_restart_recovery_cancels_run_expires_request_holds_queue() {
    let state = running_state();
    let pending = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending", RUN_ID, "request-1", TIME_2),
    )
    .expect("pending request");
    let state = apply_run(state, &pending);
    let (state, _) = send_message_state(state, "cmd-queued", "run-2", DeliveryChoice::Queue);
    let decision =
        decide_startup_recovery(&state, &recovery_input(TIME_3)).expect("startup recovery");
    assert_eq!(decision.reply, RunReply::ServerRecovered);
    let items = item_events(&decision);
    let notices: Vec<&ActivityItemRecord> = items
        .iter()
        .filter(|item| item.item_type == ACTIVITY_ITEM_TYPE_NOTICE)
        .collect();
    assert_eq!(notices.len(), 1, "only the cancelled run gets a notice");
    let notice = notices[0];
    assert_eq!(notice.item_id, recovery_notice_item_id(RUN_ID));
    assert_eq!(notice.item_type, ACTIVITY_ITEM_TYPE_NOTICE);
    assert_eq!(notice.ordinal, item_ordinal(FIRST_RUN_ORDINAL, 3));
    assert_eq!(body_text(notice).as_deref(), Some(RESTART_NOTICE_TEXT));
    assert_eq!(
        body_field(notice, "mark").as_deref(),
        Some(NOTICE_MARK_WARNING)
    );
    let expired: Vec<ApprovalRequestEnd> = decision
        .events
        .iter()
        .filter(|event| event.event_type == APPROVAL_REQUEST_ENDED_EVENT)
        .map(|event| ApprovalRequestEnd::from_value(event.payload.clone()).expect("request end"))
        .collect();
    assert_eq!(expired.len(), 1);
    assert_eq!(expired[0].outcome, ApprovalRequestOutcome::Expired);
    assert!(
        !decision
            .events
            .iter()
            .any(|event| event.event_type == APPROVAL_REQUEST_PENDING_EVENT)
    );
    let next = apply_run(state, &decision);
    assert_eq!(
        next.run(RUN_ID).expect("run 1").status,
        THREAD_STATUS_CANCELLED
    );
    assert_eq!(
        next.run(RUN_ID).expect("run 1").completed_at.as_deref(),
        Some(TIME_3)
    );
    assert_eq!(
        next.attempt(ATTEMPT_ID).expect("attempt 1").status,
        ATTEMPT_STATUS_CANCELLED
    );
    assert_eq!(
        next.attempt(ATTEMPT_ID)
            .expect("attempt 1")
            .completed_at
            .as_deref(),
        Some(TIME_3)
    );
    let queued = next.run("run-2").expect("queued run");
    assert_eq!(queued.status, THREAD_STATUS_QUEUED);
    assert!(queued.on_hold);
    assert_eq!(
        queued.queued_message.as_ref().expect("queued message").text,
        "Text for run-2"
    );
    assert_eq!(
        next.attempt("attempt-run-2").expect("attempt 2").status,
        ATTEMPT_STATUS_PENDING
    );
    assert_eq!(next.pending_request_count(THREAD_ID), 0);
    assert!(next.pending_request_mark(THREAD_ID).is_none());
    assert_eq!(thread_status(&next), THREAD_STATUS_CANCELLED);
    let notice_row = read_model_text(
        &decision.read_model_changes,
        ACTIVITY_ITEM_RECORD_KIND,
        &recovery_notice_item_id(RUN_ID),
    )
    .expect("notice item row");
    assert_eq!(
        read_activity_item_record(&notice_row)
            .expect("notice item")
            .ordinal,
        item_ordinal(FIRST_RUN_ORDINAL, 3)
    );
    assert!(decision.read_model_changes.iter().any(|change| matches!(
        change,
        ReadModelChange::Delete { kind, key }
            if kind == PENDING_REQUEST_MARK_RECORD_KIND && key == THREAD_ID
    )));
}

#[test]
fn e16_server_restart_cuts_in_flight_run_and_pending_request_keeps_queue_held() {
    let state = running_state();
    let pending = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending", RUN_ID, "request-1", TIME_2),
    )
    .expect("pending request");
    let state = apply_run(state, &pending);
    let (state, _) = send_message_state(state, "cmd-queued", "run-2", DeliveryChoice::Queue);
    let decision =
        decide_startup_recovery(&state, &recovery_input(TIME_3)).expect("startup recovery");
    let next = apply_run(state, &decision);
    assert_eq!(
        next.run(RUN_ID).expect("run").status,
        THREAD_STATUS_CANCELLED
    );
    assert_eq!(
        next.attempt(ATTEMPT_ID).expect("attempt").status,
        ATTEMPT_STATUS_CANCELLED
    );
    assert_eq!(next.pending_request_count(THREAD_ID), 0);
    assert!(next.pending_request_mark(THREAD_ID).is_none());
    let queued = next.run("run-2").expect("queued run");
    assert_eq!(queued.status, THREAD_STATUS_QUEUED);
    assert!(queued.on_hold);
    assert!(next.run("run-2").expect("run").queued_message.is_some());
}

#[test]
fn b34_recovery_leaves_begun_start_run_for_turn_start_clear() {
    let (state, _) = starting_item_state();
    let mut input = recovery_input(TIME_3);
    input.begun_start_run_ids = vec![RUN_ID.to_string()];
    let decision = decide_startup_recovery(&state, &input).expect("startup recovery");
    assert!(decision.events.is_empty());
    assert!(decision.read_model_changes.is_empty());
    assert!(decision.cancelled_action_ids.is_empty());
    assert_eq!(decision.reply, RunReply::ServerRecovered);
}

#[test]
fn b34_b120_preparing_run_is_cancelled_with_notice_at_its_end() {
    let state = create_first_message_state(THREAD_ID);
    assert_eq!(
        state.run(RUN_ID).expect("run").status,
        THREAD_STATUS_PREPARING
    );
    let decision =
        decide_startup_recovery(&state, &recovery_input(TIME_3)).expect("startup recovery");
    let next = apply_run(state, &decision);
    assert_eq!(
        next.run(RUN_ID).expect("run").status,
        THREAD_STATUS_CANCELLED
    );
    assert_eq!(
        next.attempt(ATTEMPT_ID).expect("attempt").status,
        ATTEMPT_STATUS_CANCELLED
    );
    let items = item_events(&decision);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].item_type, ACTIVITY_ITEM_TYPE_NOTICE);
    assert_eq!(items[0].ordinal, item_ordinal(FIRST_RUN_ORDINAL, 2));
    assert_eq!(thread_status(&next), THREAD_STATUS_CANCELLED);
}

#[test]
fn b35_b118_requeued_starting_run_keeps_item_fills_queue_and_edit_updates_item() {
    let (state, _first) = starting_item_state();
    let mut input = recovery_input(TIME_3);
    input.queued_messages = vec![QueuedMessage {
        message_id: "message-run-1".to_string(),
        maker: "user".to_string(),
        text: "Text for run-1".to_string(),
        created_at: TIME_2.to_string(),
    }];
    let decision = decide_startup_recovery(&state, &input).expect("startup recovery");
    assert_eq!(decision.cancelled_action_ids, vec!["turn-start:attempt-1"]);
    assert!(
        item_events(&decision).is_empty(),
        "the requeued run emits no notice"
    );
    assert!(!decision.read_model_changes.iter().any(|change| matches!(
        change,
        ReadModelChange::Put { kind, key, .. } | ReadModelChange::Delete { kind, key }
            if kind == ACTIVITY_ITEM_RECORD_KIND && key == "message-run-1"
    )));
    let next = apply_run(state, &decision);
    let run = next.run(RUN_ID).expect("requeued run");
    assert_eq!(run.status, THREAD_STATUS_QUEUED);
    assert!(run.on_hold);
    assert_eq!(
        run.queued_message.as_ref().expect("queued message").text,
        "Text for run-1"
    );
    assert_eq!(thread_status(&next), THREAD_STATUS_IDLE);
    let edit = EditQueuedMessage {
        command_id: "cmd-edit".to_string(),
        event_id: "evt-edit".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: RUN_ID.to_string(),
        text: "Edited text".to_string(),
    };
    let edited = decide_edit_queued_message(&next, &edit).expect("edit queued message");
    let item = item_events(&edited)
        .into_iter()
        .find(|item| item.item_id == "message-run-1")
        .expect("item edit event");
    assert_eq!(
        item.ordinal,
        item_ordinal(FIRST_RUN_ORDINAL, FIRST_ITEM_NUMBER)
    );
    assert_eq!(body_text(&item).as_deref(), Some("Edited text"));
    assert_eq!(item.updated_at, TIME_3);
    let state = apply_run(next, &edited);
    let (state, _) = send_message_state(state, "cmd-send-2", "run-2", DeliveryChoice::Automatic);
    assert_eq!(state.run("run-2").expect("run 2").ordinal, 2);
    assert_eq!(
        state.run("run-2").expect("run 2").status,
        THREAD_STATUS_STARTING
    );
    assert!(!state.run(RUN_ID).expect("run 1").on_hold);
    let (state, _) = turn_started(state, "cmd-start-2", "run-2", "attempt-run-2");
    let (state, ended) = turn_ended(
        state,
        "cmd-end-2",
        "run-2",
        "attempt-run-2",
        TurnEndState::Completed,
    );
    assert_eq!(ended.queued_actions.len(), 1);
    assert_eq!(ended.queued_actions[0].kind, START_TURN_ACTION_KIND);
    assert_eq!(ended.queued_actions[0].action_id, "turn-start:attempt-1:3");
    let restarted_item = item_events(&ended)
        .into_iter()
        .find(|item| item.item_id == "message-run-1")
        .expect("restarted item event");
    assert_eq!(restarted_item.ordinal, item_ordinal(3, FIRST_ITEM_NUMBER));
    assert_eq!(body_text(&restarted_item).as_deref(), Some("Edited text"));
    let run = state.run(RUN_ID).expect("run 1");
    assert_eq!(run.status, THREAD_STATUS_STARTING);
    assert_eq!(run.ordinal, 3);
    assert!(run.queued_message.is_none());
}

#[test]
fn b118_spec13_b32_removed_requeued_message_cancels_run_without_item_event() {
    let (state, _) = starting_item_state();
    let mut input = recovery_input(TIME_3);
    input.queued_messages = vec![QueuedMessage {
        message_id: "message-run-1".to_string(),
        maker: "user".to_string(),
        text: "Text for run-1".to_string(),
        created_at: TIME_2.to_string(),
    }];
    let requeued = decide_startup_recovery(&state, &input).expect("startup recovery");
    let state = apply_run(state, &requeued);
    let remove = RemoveQueuedMessage {
        command_id: "cmd-remove".to_string(),
        event_id: "evt-remove".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: RUN_ID.to_string(),
    };
    let decision = decide_remove_queued_message(&state, &remove).expect("remove queued message");
    assert!(item_events(&decision).is_empty());
    let next = apply_run(state, &decision);
    let run = next.run(RUN_ID).expect("cancelled run");
    assert_eq!(run.status, THREAD_STATUS_CANCELLED);
    assert!(run.queued_message.is_none());
}

#[test]
fn a2_a9_recovery_rebuild_from_event_text_equals_incremental_state() {
    let (mut state, mut texts) = recorded_base_state();
    let create = create_first_message_command("cmd-first", "evt-first", THREAD_ID);
    let decision = decide_create_thread_with_first_message(&state, &create).expect("create");
    state = apply_run_recorded(state, &decision, &mut texts);
    let ready = WorkspaceReady {
        command_id: "cmd-ready".to_string(),
        event_id: "evt-ready".to_string(),
        occurred_at: TIME_2.to_string(),
        run_id: RUN_ID.to_string(),
    };
    let decision = decide_workspace_ready(&state, &ready).expect("ready");
    state = apply_run_recorded(state, &decision, &mut texts);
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
    let decision = decide_turn_started(&state, &started).expect("started");
    state = apply_run_recorded(state, &decision, &mut texts);
    let pending_input = pending_command("cmd-pending", RUN_ID, "request-1", TIME_2);
    let decision = decide_approval_request_pending(&state, &pending_input).expect("pending");
    state = apply_run_recorded(state, &decision, &mut texts);
    let queued = send_command(
        "cmd-queued",
        "run-2",
        "attempt-run-2",
        DeliveryChoice::Queue,
    );
    let decision = decide_send_message(&state, &queued).expect("queued");
    state = apply_run_recorded(state, &decision, &mut texts);
    let recovery =
        decide_startup_recovery(&state, &recovery_input(TIME_3)).expect("startup recovery");
    state = apply_run_recorded(state, &recovery, &mut texts);
    let rebuilt = rebuild(&texts).expect("rebuild");
    assert_eq!(rebuilt, state);
    assert_eq!(
        state.run(RUN_ID).expect("run").status,
        THREAD_STATUS_CANCELLED
    );
    assert_eq!(
        state.run("run-2").expect("run 2").status,
        THREAD_STATUS_QUEUED
    );
    assert!(state.run("run-2").expect("run 2").on_hold);
    assert_eq!(state.pending_request_count(THREAD_ID), 0);
    for text in texts {
        let event: raktar_messages::Event =
            raktar_messages::from_text(&text).expect("decode event");
        if event.stream.starts_with(raktar_core::THREAD_STREAM_PREFIX) {
            assert!(
                raktar_core::THREAD_EVENT_TYPES.contains(&event.event_type.as_str()),
                "missing event type {}",
                event.event_type
            );
        }
    }
}
