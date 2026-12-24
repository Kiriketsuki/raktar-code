use super::*;
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_RECORD_KIND, ATTEMPT_STATUS_CANCELLED,
    EditQueuedMessage, FIRST_ITEM_NUMBER, FIRST_RUN_ORDINAL, PERMISSION_MODE_ASK_FIRST,
    PERMISSION_MODE_UNRESTRICTED, RUN_ORDINAL_STRIDE, RemoveQueuedMessage, START_TURN_ACTION_KIND,
    THREAD_RENAMED_EVENT, THREAD_STATUS_CANCELLED, THREAD_STATUS_COMPLETED, THREAD_STATUS_QUEUED,
    THREAD_STATUS_STARTING, decide_edit_queued_message, decide_remove_queued_message,
};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, FromValue, ToValue, Value, record_field,
};

fn item_ordinal(run_ordinal: u64, item_number: u64) -> u64 {
    run_ordinal * RUN_ORDINAL_STRIDE + item_number
}

fn attempt_for(run_id: &str) -> String {
    if run_id == RUN_ID {
        ATTEMPT_ID.to_string()
    } else {
        format!("attempt-{run_id}")
    }
}

fn has_item_event(decision: &RunDecision) -> bool {
    decision
        .events
        .iter()
        .any(|event| event.event_type == ACTIVITY_ITEM_CHANGED_EVENT)
}

fn has_item_change(decision: &RunDecision) -> bool {
    decision
        .read_model_changes
        .iter()
        .any(|change| match change {
            raktar_messages::ReadModelChange::Put { kind, .. } => kind == ACTIVITY_ITEM_RECORD_KIND,
            raktar_messages::ReadModelChange::Delete { .. } => false,
        })
}

fn body_text(item: &ActivityItemRecord, name: &str) -> String {
    match record_field(&item.body, name) {
        Ok(Value::Text(text)) => text.clone(),
        other => panic!("missing text field {name}: {other:?}"),
    }
}

fn queued_run_state() -> DecisionState {
    let state = idle_thread_state();
    let (state, _) = send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let (state, _) = send_message_state(state, "cmd-send-2", "run-2", DeliveryChoice::Queue);
    state
}

fn complete_run_collecting(
    state: DecisionState,
    command_id: &str,
    run_id: &str,
    items: &mut Vec<ActivityItemRecord>,
) -> DecisionState {
    let attempt_id = attempt_for(run_id);
    let (state, started) = turn_started(
        state,
        &format!("cmd-start-{command_id}"),
        run_id,
        &attempt_id,
    );
    collect_item_events(&started, items);
    let (state, ended) = turn_ended(
        state,
        &format!("cmd-end-{command_id}"),
        run_id,
        &attempt_id,
        TurnEndState::Completed,
    );
    collect_item_events(&ended, items);
    state
}

#[test]
fn b116_b117_late_item_of_an_older_run_stands_above_the_message_of_the_next_run() {
    let state = idle_thread_state();
    let (state, first) =
        send_message_state(state, "cmd-send-1", "run-1", DeliveryChoice::Automatic);
    let (state, second) = send_message_state(state, "cmd-send-2", "run-2", DeliveryChoice::Queue);
    let mut items = Vec::new();
    collect_item_events(&first, &mut items);
    collect_item_events(&second, &mut items);
    let state = complete_run_collecting(state, "run-1", "run-1", &mut items);
    assert_eq!(
        state.run("run-1").expect("run 1").ordinal,
        FIRST_RUN_ORDINAL
    );
    assert_eq!(state.run("run-2").expect("run 2").ordinal, 2);
    let late_ordinal = item_ordinal(FIRST_RUN_ORDINAL, 2);
    let late_item = ActivityItemRecord {
        item_id: "late-item-1".to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: Some("run-1".to_string()),
        attempt_id: Some(ATTEMPT_ID.to_string()),
        ordinal: late_ordinal,
        item_type: "reasoning".to_string(),
        status: "completed".to_string(),
        body: Value::Record(vec![("text".to_string(), Value::Text("late".to_string()))]),
        updated_at: TIME_3.to_string(),
    };
    let event = raktar_messages::Event {
        event_sequence: 0,
        event_id: "evt-late-item".to_string(),
        command_id: None,
        stream: raktar_core::thread_stream(THREAD_ID),
        stream_position: 50,
        event_type: ACTIVITY_ITEM_CHANGED_EVENT.to_string(),
        occurred_at: TIME_3.to_string(),
        run_id: Some("run-1".to_string()),
        turn_step_id: None,
        payload: ActivityItemChanged {
            item: late_item.clone(),
            continues_from: None,
        }
        .to_value(),
    };
    let state = apply(state, &event).expect("apply late item");
    assert_eq!(state.next_item_number("run-1").expect("next number"), 3);
    items.push(late_item);
    let items = sorted_items(items);
    let ordinals: Vec<(String, u64)> = items
        .into_iter()
        .map(|item| (item.item_id, item.ordinal))
        .collect();
    assert_eq!(
        ordinals,
        vec![
            (
                "message-run-1".to_string(),
                item_ordinal(1, FIRST_ITEM_NUMBER)
            ),
            ("late-item-1".to_string(), late_ordinal),
            (
                "message-run-2".to_string(),
                item_ordinal(2, FIRST_ITEM_NUMBER)
            ),
        ]
    );
}

#[test]
fn b18_b116_b117_two_runs_where_the_newer_run_starts_first_order_by_ordinal() {
    let state = idle_thread_state();
    let (state, first) =
        send_message_state(state, "cmd-send-1", "run-1", DeliveryChoice::Automatic);
    let (state, second) = send_message_state(state, "cmd-send-2", "run-2", DeliveryChoice::Queue);
    let mut items = Vec::new();
    collect_item_events(&first, &mut items);
    collect_item_events(&second, &mut items);
    let stop = stop_command("cmd-stop", TIME_2);
    let stopped = decide_stop_thread(&state, &stop).expect("stop starting");
    let state = apply_run(state, &stopped);
    let (state, third) =
        send_message_state(state, "cmd-send-3", "run-3", DeliveryChoice::Automatic);
    collect_item_events(&third, &mut items);
    assert_eq!(state.run("run-2").expect("run 2").ordinal, 2);
    assert_eq!(state.run("run-3").expect("run 3").ordinal, 3);
    assert_eq!(
        state.run("run-3").expect("run 3").status,
        THREAD_STATUS_STARTING
    );
    assert_eq!(
        state.run("run-2").expect("run 2").status,
        THREAD_STATUS_QUEUED
    );
    assert_eq!(thread_status(&state), THREAD_STATUS_STARTING);
    let state = complete_run_collecting(state, "run-3", "run-3", &mut items);
    assert_eq!(state.run("run-2").expect("run 2").ordinal, 4);
    assert_eq!(thread_status(&state), THREAD_STATUS_STARTING);
    let items = sorted_items(items);
    let ids: Vec<&str> = items.iter().map(|item| item.item_id.as_str()).collect();
    assert_eq!(ids, vec!["message-run-1", "message-run-3", "message-run-2"]);
    let ordinals: Vec<u64> = items.iter().map(|item| item.ordinal).collect();
    assert_eq!(
        ordinals,
        vec![
            item_ordinal(1, FIRST_ITEM_NUMBER),
            item_ordinal(3, FIRST_ITEM_NUMBER),
            item_ordinal(4, FIRST_ITEM_NUMBER),
        ]
    );
}

#[test]
fn b117_b119_a_queued_message_makes_no_item_until_its_run_starts() {
    let state = idle_thread_state();
    let (state, _) = send_message_state(state, "cmd-send-1", "run-1", DeliveryChoice::Automatic);
    let (state, queued) = send_message_state(state, "cmd-send-2", "run-2", DeliveryChoice::Queue);
    assert!(!has_item_event(&queued));
    assert!(!has_item_change(&queued));
    let run = state.run("run-2").expect("queued run");
    let message = run.queued_message.as_ref().expect("queued message");
    assert_eq!(message.message_id, "message-run-2");
    assert_eq!(message.maker, "user");
    assert_eq!(message.text, "Text for run-2");
    assert_eq!(message.created_at, TIME_2);
    let (state, _) = turn_started(state, "cmd-start-1", "run-1", ATTEMPT_ID);
    let (state, ended) = turn_ended(
        state,
        "cmd-end-1",
        "run-1",
        ATTEMPT_ID,
        TurnEndState::Completed,
    );
    let item_event = ended
        .events
        .iter()
        .find(|event| event.event_type == ACTIVITY_ITEM_CHANGED_EVENT)
        .expect("item event");
    let payload = ActivityItemChanged::from_value(item_event.payload.clone()).expect("payload");
    assert_eq!(payload.item.item_id, "message-run-2");
    let run = state.run("run-2").expect("run 2");
    assert_eq!(run.status, THREAD_STATUS_STARTING);
    assert_eq!(run.ordinal, 2);
    assert!(run.queued_message.is_none());
    assert_eq!(payload.item.ordinal, item_ordinal(2, FIRST_ITEM_NUMBER));
    assert_eq!(body_text(&payload.item, "text"), "Text for run-2");
    assert_eq!(state.next_item_number("run-2").expect("next number"), 2);
}

#[test]
fn b117_b2_b6_queued_run_keeps_its_ordinal_when_no_newer_run_started() {
    let state = idle_thread_state();
    let (state, _) = send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let (state, _) = send_message_state(state, "cmd-send-2", "run-2", DeliveryChoice::Queue);
    let (state, _) = send_message_state(state, "cmd-send-3", "run-3", DeliveryChoice::Queue);
    let mut items = Vec::new();
    let state = complete_run_collecting(state, "run-1", RUN_ID, &mut items);
    assert_eq!(
        state.run(RUN_ID).expect("run 1").status,
        THREAD_STATUS_COMPLETED
    );
    assert_eq!(
        state.run("run-2").expect("run 2").status,
        THREAD_STATUS_STARTING
    );
    assert_eq!(state.run("run-2").expect("run 2").ordinal, 2);
    assert_eq!(
        state.run("run-3").expect("run 3").status,
        THREAD_STATUS_QUEUED
    );
    assert_eq!(state.run("run-3").expect("run 3").ordinal, 3);
    assert_eq!(thread_status(&state), THREAD_STATUS_QUEUED);
}

#[test]
fn b117_b29_b32_edit_and_removal_of_a_queued_message_keep_it_out_of_items() {
    let state = queued_run_state();
    let edit = EditQueuedMessage {
        command_id: "cmd-edit".to_string(),
        event_id: "evt-edit".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: "run-2".to_string(),
        text: "Edited text".to_string(),
    };
    let edited = decide_edit_queued_message(&state, &edit).expect("edit queued message");
    assert!(!has_item_event(&edited));
    assert!(!has_item_change(&edited));
    let state = apply_run(state, &edited);
    let run = state.run("run-2").expect("edited run");
    assert_eq!(run.status, THREAD_STATUS_QUEUED);
    let message = run.queued_message.as_ref().expect("queued message");
    assert_eq!(message.text, "Edited text");
    assert_eq!(message.message_id, "message-run-2");
    assert_eq!(message.maker, "user");
    assert_eq!(message.created_at, TIME_2);
    let remove = RemoveQueuedMessage {
        command_id: "cmd-remove".to_string(),
        event_id: "evt-remove".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: "run-2".to_string(),
    };
    let removed = decide_remove_queued_message(&state, &remove).expect("remove queued message");
    assert!(!has_item_event(&removed));
    assert!(!has_item_change(&removed));
    let state = apply_run(state, &removed);
    let run = state.run("run-2").expect("cancelled run");
    assert_eq!(run.status, THREAD_STATUS_CANCELLED);
    assert_eq!(run.completed_at.as_deref(), Some(TIME_3));
    assert!(run.queued_message.is_none());
    let attempt = state.attempt("attempt-run-2").expect("attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_CANCELLED);
    assert_eq!(attempt.completed_at.as_deref(), Some(TIME_3));
    assert_eq!(state.highest_item_number("run-2"), None);
}

#[test]
fn b18_b116_b117_a_new_message_on_a_held_queue_starts_first_and_older_runs_follow_in_order() {
    let state = running_state();
    let (state, second) = send_message_state(state, "cmd-send-2", "run-2", DeliveryChoice::Queue);
    let (state, third) = send_message_state(state, "cmd-send-3", "run-3", DeliveryChoice::Queue);
    let mut items = Vec::new();
    collect_item_events(&second, &mut items);
    collect_item_events(&third, &mut items);
    items.push(message_item_record());
    let stop = stop_command("cmd-stop", TIME_3);
    let stopped = decide_stop_thread(&state, &stop).expect("stop");
    let state = apply_run(state, &stopped);
    let (state, ended) = turn_ended(
        state,
        "cmd-end-1",
        "run-1",
        ATTEMPT_ID,
        TurnEndState::Interrupted,
    );
    collect_item_events(&ended, &mut items);
    assert!(state.run("run-2").expect("run 2").on_hold);
    assert!(state.run("run-3").expect("run 3").on_hold);
    let (state, fourth) =
        send_message_state(state, "cmd-send-4", "run-4", DeliveryChoice::Automatic);
    collect_item_events(&fourth, &mut items);
    assert_eq!(state.run("run-4").expect("run 4").ordinal, 4);
    assert_eq!(
        state.run("run-4").expect("run 4").status,
        THREAD_STATUS_STARTING
    );
    assert_eq!(thread_status(&state), THREAD_STATUS_STARTING);
    assert_eq!(
        state.run("run-2").expect("run 2").status,
        THREAD_STATUS_QUEUED
    );
    assert_eq!(
        state.run("run-3").expect("run 3").status,
        THREAD_STATUS_QUEUED
    );
    assert!(!state.run("run-2").expect("run 2").on_hold);
    assert!(!state.run("run-3").expect("run 3").on_hold);
    assert_eq!(state.next_item_number("run-2").expect("run 2 next"), 1);
    assert_eq!(state.next_item_number("run-3").expect("run 3 next"), 1);
    let state = complete_run_collecting(state, "run-4", "run-4", &mut items);
    assert_eq!(state.run("run-2").expect("run 2").ordinal, 5);
    assert_eq!(state.run("run-3").expect("run 3").ordinal, 3);
    assert_eq!(thread_status(&state), THREAD_STATUS_STARTING);
    let state = complete_run_collecting(state, "run-2", "run-2", &mut items);
    assert_eq!(state.run("run-3").expect("run 3").ordinal, 6);
    assert_eq!(thread_status(&state), THREAD_STATUS_STARTING);
    let items = sorted_items(items);
    let ids: Vec<&str> = items.iter().map(|item| item.item_id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "message-1",
            "message-run-4",
            "message-run-2",
            "message-run-3"
        ]
    );
    let ordinals: Vec<u64> = items.iter().map(|item| item.ordinal).collect();
    assert_eq!(
        ordinals,
        vec![
            item_ordinal(1, FIRST_ITEM_NUMBER),
            item_ordinal(4, FIRST_ITEM_NUMBER),
            item_ordinal(5, FIRST_ITEM_NUMBER),
            item_ordinal(6, FIRST_ITEM_NUMBER),
        ]
    );
}

fn message_item_record() -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: MESSAGE_ID.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: Some(RUN_ID.to_string()),
        attempt_id: None,
        ordinal: item_ordinal(FIRST_RUN_ORDINAL, FIRST_ITEM_NUMBER),
        item_type: raktar_core::ACTIVITY_ITEM_TYPE_MESSAGE.to_string(),
        status: raktar_core::ACTIVITY_ITEM_STATUS_COMPLETED.to_string(),
        body: Value::Record(vec![
            ("role".to_string(), Value::Text("user".to_string())),
            ("maker".to_string(), Value::Text("user".to_string())),
            ("text".to_string(), Value::Text("Hello world".to_string())),
            ("created_at".to_string(), Value::Text(TIME.to_string())),
        ]),
        updated_at: TIME.to_string(),
    }
}

#[test]
fn b30_e1_edit_of_queued_message_with_blank_text_fails_and_keeps_text() {
    let state = queued_run_state();
    for (index, blank) in ["", "   ", "\t\n"].into_iter().enumerate() {
        let edit = EditQueuedMessage {
            command_id: format!("cmd-edit-blank-{index}"),
            event_id: format!("evt-edit-blank-{index}"),
            occurred_at: TIME_3.to_string(),
            thread_id: THREAD_ID.to_string(),
            run_id: "run-2".to_string(),
            text: blank.to_string(),
        };
        let error = decide_edit_queued_message(&state, &edit).expect_err("blank edit");
        assert_eq!(error, CoreError::Run(RunError::BlankEditText));
    }
    let run = state.run("run-2").expect("queued run");
    let message = run.queued_message.as_ref().expect("queued message");
    assert_eq!(message.text, "Text for run-2");
    let idle = idle_thread_state();
    let mut send = send_command(
        "cmd-blank-send",
        "run-blank",
        "attempt-run-blank",
        DeliveryChoice::Automatic,
    );
    send.text = String::new();
    assert!(decide_send_message(&idle, &send).is_ok());
}

#[test]
fn b10_queued_run_start_action_holds_ids_only() {
    let state = idle_thread_state();
    let (state, _) = send_message_state(state, "cmd-send-1", "run-1", DeliveryChoice::Automatic);
    let (state, _) = send_message_state(state, "cmd-send-2", "run-2", DeliveryChoice::Queue);
    let thread = state.thread(THREAD_ID).expect("thread").clone();
    assert_eq!(thread.permission_mode, PERMISSION_MODE_UNRESTRICTED);
    let changed = raktar_messages::ThreadRecord {
        permission_mode: PERMISSION_MODE_ASK_FIRST.to_string(),
        updated_at: TIME_3.to_string(),
        ..thread
    };
    let event = raktar_messages::Event {
        event_sequence: 0,
        event_id: "evt-mode".to_string(),
        command_id: None,
        stream: raktar_core::thread_stream(THREAD_ID),
        stream_position: 60,
        event_type: THREAD_RENAMED_EVENT.to_string(),
        occurred_at: TIME_3.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: changed.to_value(),
    };
    let state = apply(state, &event).expect("change permission mode");
    let (state, _) = turn_started(state, "cmd-start-1", "run-1", ATTEMPT_ID);
    let (state, ended) = turn_ended(
        state,
        "cmd-end-1",
        "run-1",
        ATTEMPT_ID,
        TurnEndState::Completed,
    );
    assert_eq!(ended.queued_actions.len(), 1);
    let action = &ended.queued_actions[0];
    assert_eq!(action.kind, START_TURN_ACTION_KIND);
    for (name, expected) in [
        ("thread_id", THREAD_ID),
        ("run_id", "run-2"),
        ("attempt_id", "attempt-run-2"),
        ("user_message_id", "message-run-2"),
    ] {
        match record_field(&action.request_body, name) {
            Ok(Value::Text(text)) => assert_eq!(text, expected),
            other => panic!("missing text field {name}: {other:?}"),
        }
    }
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
    assert_eq!(
        state.run("run-2").expect("run 2").status,
        THREAD_STATUS_STARTING
    );
}

#[test]
fn spec09_b26_spec13_e2_e3_edit_and_remove_fail_for_unknown_or_deleted_thread() {
    let state = queued_run_state();
    let mut edit = EditQueuedMessage {
        command_id: "cmd-edit".to_string(),
        event_id: "evt-edit".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: "missing".to_string(),
        run_id: "run-2".to_string(),
        text: "Edited".to_string(),
    };
    let error = decide_edit_queued_message(&state, &edit).expect_err("edit unknown thread");
    assert_eq!(
        error,
        CoreError::Thread(raktar_core::ThreadError::ThreadNotFound)
    );
    let mut remove = RemoveQueuedMessage {
        command_id: "cmd-remove".to_string(),
        event_id: "evt-remove".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: "missing".to_string(),
        run_id: "run-2".to_string(),
    };
    let error = decide_remove_queued_message(&state, &remove).expect_err("remove unknown thread");
    assert_eq!(
        error,
        CoreError::Thread(raktar_core::ThreadError::ThreadNotFound)
    );
    let delete = Command::DeleteThread(raktar_core::DeleteThread {
        command_id: "cmd-delete".to_string(),
        event_id: "evt-delete".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        open_items: Vec::new(),
    });
    let delete_decision = decide(&state, &delete).expect("delete thread");
    let mut deleted = state;
    for event in &delete_decision.events {
        deleted = apply(deleted, event).expect("apply delete");
    }
    edit.thread_id = THREAD_ID.to_string();
    let error = decide_edit_queued_message(&deleted, &edit).expect_err("edit deleted thread");
    assert_eq!(
        error,
        CoreError::Thread(raktar_core::ThreadError::ThreadNotFound)
    );
    remove.thread_id = THREAD_ID.to_string();
    let error = decide_remove_queued_message(&deleted, &remove).expect_err("remove deleted thread");
    assert_eq!(
        error,
        CoreError::Thread(raktar_core::ThreadError::ThreadNotFound)
    );
}
