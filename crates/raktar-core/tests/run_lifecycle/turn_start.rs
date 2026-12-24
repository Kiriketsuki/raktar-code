use super::*;
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ATTEMPT_CREATED_EVENT, DeleteThread, PERMISSION_MODE_ASK_FIRST,
    PERMISSION_MODE_ROUTINE_ACTIONS, RUN_CREATED_EVENT, RunError, START_TURN_ACTION_KIND,
    ThreadError, WORK_STYLE_NORMAL, decode_start_turn_ids, read_activity_item_record,
    turn_start_request,
};
use raktar_messages::{PermissionMode, ProviderRecordChanged, ToValue, WorkStyle};

const OTHER_PROVIDER: &str = "other-provider";

fn state_with_provider_modes(provider: &str, permission_modes: Vec<String>) -> DecisionState {
    let source = idle_thread_state();
    let record = source
        .provider_record(PROVIDER)
        .expect("provider record")
        .clone();
    let state = base_state();
    let changed = ProviderRecordChanged {
        provider_id: provider.to_string(),
        record: raktar_messages::ProviderRecord {
            permission_modes,
            ..record
        },
    };
    let event = raktar_messages::Event {
        event_sequence: 0,
        event_id: "evt-provider-modes".to_string(),
        command_id: None,
        stream: "environment:env-1".to_string(),
        stream_position: state.environment_stream_position() + 1,
        event_type: raktar_core::PROVIDER_RECORD_SAVED_EVENT.to_string(),
        occurred_at: TIME_3.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: changed.to_value(),
    };
    let state = apply(state, &event).expect("apply provider record");
    let command = Command::CreateThread(CreateThread {
        command_id: "cmd-thread".to_string(),
        event_id: "evt-thread".to_string(),
        occurred_at: TIME.to_string(),
        thread_id: THREAD_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: "Thread".to_string(),
        provider: provider.to_string(),
        model: MODEL.to_string(),
        permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: WORK_STYLE_NORMAL.to_string(),
    });
    let decision = decide(&state, &command).expect("create thread");
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event).expect("apply thread");
    }
    next
}

fn state_without_provider_record() -> DecisionState {
    let (state, mut texts) = recorded_base_state();
    let command = Command::CreateThread(CreateThread {
        command_id: "cmd-thread".to_string(),
        event_id: "evt-thread".to_string(),
        occurred_at: TIME.to_string(),
        thread_id: THREAD_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: "Thread".to_string(),
        provider: PROVIDER.to_string(),
        model: MODEL.to_string(),
        permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: WORK_STYLE_NORMAL.to_string(),
    });
    let decision = decide(&state, &command).expect("create thread");
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event).expect("apply thread");
        texts.push(to_text(event).expect("encode thread"));
    }
    let without_provider: Vec<String> = texts
        .into_iter()
        .filter(|text| {
            let event: raktar_messages::Event =
                raktar_messages::from_text(text).expect("decode event");
            event.event_type != raktar_core::PROVIDER_RECORD_SAVED_EVENT
        })
        .collect();
    let rebuilt = rebuild(&without_provider).expect("rebuild without provider");
    assert!(rebuilt.provider_record(PROVIDER).is_none());
    rebuilt
}

fn message_item(decision: &RunDecision, message_id: &str) -> raktar_messages::ActivityItemRecord {
    let text = read_model_text(
        &decision.read_model_changes,
        ACTIVITY_ITEM_RECORD_KIND,
        message_id,
    )
    .expect("message item row");
    read_activity_item_record(&text).expect("decode message item")
}

fn change_permission_mode(state: DecisionState, mode: &str, stream_position: u64) -> DecisionState {
    let _ = stream_position;
    let command = Command::SetThreadPermissionMode(raktar_core::SetThreadPermissionMode {
        command_id: "cmd-mode".to_string(),
        event_id: "evt-mode".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        permission_mode: mode.to_string(),
    });
    let decision = decide(&state, &command).expect("set permission mode");
    let mut next = state;
    for event in decision.events {
        next = apply(next, &event).expect("apply permission mode");
    }
    next
}

#[test]
fn b125_permission_mode_change_after_start_action_queued_before_turn_starts() {
    let state = idle_thread_state();
    let (state, decision) =
        send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    assert_eq!(decision.queued_actions.len(), 1);
    let action = &decision.queued_actions[0];
    assert_eq!(action.kind, START_TURN_ACTION_KIND);
    let ids = decode_start_turn_ids(&action.request_body).expect("action ids");
    assert_eq!(ids.thread_id, THREAD_ID);
    assert_eq!(ids.run_id, RUN_ID);
    assert_eq!(ids.attempt_id, ATTEMPT_ID);
    assert_eq!(ids.user_message_id, "message-run-1");
    let item = message_item(&decision, "message-run-1");
    let state = change_permission_mode(state, PERMISSION_MODE_ASK_FIRST, 60);
    let request = turn_start_request(&state, &ids, &item).expect("turn start request");
    assert_eq!(request.thread_id, THREAD_ID);
    assert_eq!(request.run_id, RUN_ID);
    assert_eq!(request.attempt_id, ATTEMPT_ID);
    assert_eq!(request.configured_provider, PROVIDER);
    assert_eq!(request.model, MODEL);
    assert_eq!(request.permission_mode, PermissionMode::AskFirst);
    assert_eq!(request.work_style, WorkStyle::Normal);
    assert_eq!(request.folder, "/work/project");
    assert_eq!(request.user_message, "Text for run-1");
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").permission_mode,
        PERMISSION_MODE_ASK_FIRST
    );
}

#[test]
fn b195_unsupported_thread_mode_runs_as_ask_first_and_thread_keeps_mode() {
    let state = idle_thread_state();
    let (state, decision) =
        send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let action = &decision.queued_actions[0];
    let ids = decode_start_turn_ids(&action.request_body).expect("action ids");
    let item = message_item(&decision, "message-run-1");
    let state = change_permission_mode(state, PERMISSION_MODE_ROUTINE_ACTIONS, 60);
    let request = turn_start_request(&state, &ids, &item).expect("turn start request");
    assert_eq!(request.permission_mode, PermissionMode::AskFirst);
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").permission_mode,
        PERMISSION_MODE_ROUTINE_ACTIONS
    );
}

#[test]
fn b195_empty_provider_mode_list_supports_each_thread_mode() {
    let state = state_with_provider_modes(OTHER_PROVIDER, Vec::new());
    let (state, decision) =
        send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let action = &decision.queued_actions[0];
    let ids = decode_start_turn_ids(&action.request_body).expect("action ids");
    let item = message_item(&decision, "message-run-1");
    let state = change_permission_mode(state, PERMISSION_MODE_ROUTINE_ACTIONS, 60);
    let request = turn_start_request(&state, &ids, &item).expect("turn start request");
    assert_eq!(request.permission_mode, PermissionMode::RoutineActions);
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").permission_mode,
        PERMISSION_MODE_ROUTINE_ACTIONS
    );
    assert_eq!(request.work_style, WorkStyle::Normal);
    assert_eq!(request.folder, "/work/project");
    assert_eq!(request.user_message, "Text for run-1");
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").work_style,
        WORK_STYLE_NORMAL
    );
}

#[test]
fn b196_local_agent_record_without_mode_list_runs_routine_actions_as_ask_first() {
    let state = state_with_provider_modes(PROVIDER, Vec::new());
    let (state, decision) =
        send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let action = &decision.queued_actions[0];
    let ids = decode_start_turn_ids(&action.request_body).expect("action ids");
    let item = message_item(&decision, "message-run-1");
    let state = change_permission_mode(state, PERMISSION_MODE_ROUTINE_ACTIONS, 60);
    let request = turn_start_request(&state, &ids, &item).expect("turn start request");
    assert_eq!(request.permission_mode, PermissionMode::AskFirst);
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").permission_mode,
        PERMISSION_MODE_ROUTINE_ACTIONS
    );
}

#[test]
fn b196_local_agent_without_record_runs_routine_actions_as_ask_first() {
    let state = state_without_provider_record();
    let (state, decision) =
        send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let action = &decision.queued_actions[0];
    let ids = decode_start_turn_ids(&action.request_body).expect("action ids");
    let item = message_item(&decision, "message-run-1");
    let state = change_permission_mode(state, PERMISSION_MODE_ROUTINE_ACTIONS, 60);
    let request = turn_start_request(&state, &ids, &item).expect("turn start request");
    assert_eq!(request.permission_mode, PermissionMode::AskFirst);
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").permission_mode,
        PERMISSION_MODE_ROUTINE_ACTIONS
    );
}

#[test]
fn b26_turn_start_request_returns_thread_deleted_for_deleted_thread() {
    let state = idle_thread_state();
    let (state, decision) =
        send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let ids = decode_start_turn_ids(&decision.queued_actions[0].request_body).expect("action ids");
    let item = message_item(&decision, "message-run-1");
    let delete = Command::DeleteThread(DeleteThread {
        command_id: "cmd-delete".to_string(),
        event_id: "evt-delete".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        open_items: Vec::new(),
    });
    let deleted = decide(&state, &delete).expect("delete thread");
    let mut after = state;
    for event in &deleted.events {
        after = apply(after, event).expect("apply delete");
    }
    let error = turn_start_request(&after, &ids, &item).expect_err("deleted thread rejects start");
    assert_eq!(error, CoreError::Run(RunError::ThreadDeleted));
}

#[test]
fn b26_b27_turn_start_request_returns_thread_not_found_when_thread_missing() {
    let state = idle_thread_state();
    let (_after_send, decision) =
        send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let ids = decode_start_turn_ids(&decision.queued_actions[0].request_body).expect("action ids");
    let item = message_item(&decision, "message-run-1");
    let mut orphan = DecisionState::default();
    for event in &decision.events {
        if event.event_type == RUN_CREATED_EVENT || event.event_type == ATTEMPT_CREATED_EVENT {
            orphan = apply(orphan, event).expect("apply run or attempt without thread");
        }
    }
    assert!(orphan.thread(THREAD_ID).is_none());
    let error = turn_start_request(&orphan, &ids, &item).expect_err("missing thread rejects start");
    assert_eq!(error, CoreError::Thread(ThreadError::ThreadNotFound));
}
