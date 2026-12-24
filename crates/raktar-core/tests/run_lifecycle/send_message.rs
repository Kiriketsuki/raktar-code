use super::*;
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ATTEMPT_CREATED_EVENT, ATTEMPT_STATUS_PENDING,
    ATTEMPT_STATUS_RUNNING, DeleteThread, RUN_CREATED_EVENT, RunReply, START_TURN_ACTION_KIND,
    THREAD_STATUS_STARTING, THREAD_VISITED_EVENT,
};
use raktar_messages::{Value, record_field};

fn send_with_text(state: &DecisionState, text: String) -> Result<RunDecision, CoreError> {
    let mut command = send_command("cmd-send", RUN_ID, ATTEMPT_ID, DeliveryChoice::Automatic);
    command.text = text;
    decide_send_message(state, &command)
}

fn action_text_field<'a>(action: &'a raktar_messages::ActionRequest, name: &str) -> &'a str {
    match record_field(&action.request_body, name) {
        Ok(Value::Text(text)) => text.as_str(),
        other => panic!("missing text field {name}: {other:?}"),
    }
}

#[test]
fn a3_b7_b8_b10_b12_send_message_starts_run_and_reports_commit() {
    let state = idle_thread_state();
    let command = send_command("cmd-send", RUN_ID, ATTEMPT_ID, DeliveryChoice::Automatic);
    let decision = decide_send_message(&state, &command).expect("send message");
    assert_eq!(
        decision.reply,
        RunReply::MessageSent {
            thread_id: THREAD_ID.to_string(),
            message_id: "message-run-1".to_string(),
            run_id: RUN_ID.to_string(),
        }
    );
    let event_types: Vec<&str> = decision
        .events
        .iter()
        .map(|event| event.event_type.as_str())
        .collect();
    assert_eq!(
        event_types,
        vec![
            ACTIVITY_ITEM_CHANGED_EVENT,
            RUN_CREATED_EVENT,
            ATTEMPT_CREATED_EVENT,
            THREAD_VISITED_EVENT,
        ]
    );
    assert_eq!(decision.queued_actions.len(), 1);
    assert_eq!(decision.queued_actions[0].kind, START_TURN_ACTION_KIND);
    assert_eq!(
        action_text_field(&decision.queued_actions[0], "thread_id"),
        THREAD_ID
    );
    assert_eq!(
        action_text_field(&decision.queued_actions[0], "run_id"),
        RUN_ID
    );
    assert_eq!(
        action_text_field(&decision.queued_actions[0], "attempt_id"),
        ATTEMPT_ID
    );
    assert_eq!(
        action_text_field(&decision.queued_actions[0], "user_message_id"),
        "message-run-1"
    );
    assert!(record_field(&decision.queued_actions[0].request_body, "message_text").is_err());
    assert!(decision.cancelled_action_ids.is_empty());
    let next = apply_run(state, &decision);
    let run = next.run(RUN_ID).expect("run");
    assert_eq!(run.status, THREAD_STATUS_STARTING);
    assert_eq!(run.ordinal, 1);
    assert_eq!(run.provider, PROVIDER);
    assert_eq!(run.model, MODEL);
    assert_eq!(run.user_message_id, "message-run-1");
    assert_eq!(run.current_attempt.as_deref(), Some(ATTEMPT_ID));
    assert_eq!(run.requested_at, TIME_2);
    assert_eq!(run.started_at, None);
    assert_eq!(run.completed_at, None);
    assert!(!run.on_hold);
    let attempt = next.attempt(ATTEMPT_ID).expect("attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_PENDING);
    assert_eq!(attempt.ordinal, 1);
    assert_eq!(attempt.reason, raktar_core::ATTEMPT_REASON_INITIAL);
    assert_eq!(attempt.provider_conversation_id, "");
    assert_eq!(thread_status(&next), THREAD_STATUS_STARTING);
    let recorded_run = run_from_changes(&decision.read_model_changes, RUN_ID).expect("run record");
    assert_eq!(recorded_run.status, THREAD_STATUS_STARTING);
    assert_eq!(
        read_model_placement(
            &decision.read_model_changes,
            raktar_core::RUN_RECORD_KIND,
            RUN_ID
        ),
        Some((Some(THREAD_ID.to_string()), Some(recorded_run.ordinal)))
    );
    assert_eq!(
        read_model_placement(
            &decision.read_model_changes,
            raktar_core::ATTEMPT_RECORD_KIND,
            ATTEMPT_ID,
        ),
        Some((Some(THREAD_ID.to_string()), Some(attempt.ordinal)))
    );
    let item_text = read_model_text(
        &decision.read_model_changes,
        raktar_core::ACTIVITY_ITEM_RECORD_KIND,
        "message-run-1",
    )
    .expect("item record");
    let recorded_item =
        raktar_core::read_activity_item_record(&item_text).expect("decode item record");
    assert_eq!(recorded_item.item_id, "message-run-1");
    assert_eq!(recorded_item.thread_id, THREAD_ID);
    assert_eq!(recorded_item.run_id.as_deref(), Some(RUN_ID));
    assert_eq!(
        recorded_item.item_type,
        raktar_core::ACTIVITY_ITEM_TYPE_MESSAGE
    );
    assert_eq!(
        recorded_item.status,
        raktar_core::ACTIVITY_ITEM_STATUS_COMPLETED
    );
    assert_eq!(item_body_text(&recorded_item.body, "role"), "user");
    assert_eq!(item_body_text(&recorded_item.body, "maker"), "user");
    assert_eq!(
        item_body_text(&recorded_item.body, "text"),
        "Text for run-1"
    );
    assert_eq!(item_body_text(&recorded_item.body, "created_at"), TIME_2);
    assert_eq!(
        read_model_placement(
            &decision.read_model_changes,
            raktar_core::ACTIVITY_ITEM_RECORD_KIND,
            "message-run-1",
        ),
        Some((Some(THREAD_ID.to_string()), Some(recorded_item.ordinal)))
    );
}

#[test]
fn b36_a8_first_message_sets_last_visit_time_one_millisecond_before() {
    let state = idle_thread_state();
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").last_visited_at,
        None
    );
    let (next, decision) = send_message_state(
        state,
        "cmd-send-first",
        "run-first",
        DeliveryChoice::Automatic,
    );
    let expected = "2026-12-21T16:59:59.999Z";
    let thread = next.thread(THREAD_ID).expect("thread");
    assert_eq!(thread.last_visited_at.as_deref(), Some(expected));
    let recorded = thread_from_changes(&decision.read_model_changes).expect("thread record");
    assert_eq!(recorded.last_visited_at.as_deref(), Some(expected));
    let visit_event = decision.events.last().expect("visit event");
    assert_eq!(visit_event.event_type, THREAD_VISITED_EVENT);
    let mut second = send_command(
        "cmd-send-second",
        "run-second",
        "attempt-run-second",
        DeliveryChoice::Queue,
    );
    second.occurred_at = TIME_3.to_string();
    let second_decision = decide_send_message(&next, &second).expect("second message");
    let after = apply_run(next, &second_decision);
    assert_eq!(
        after
            .thread(THREAD_ID)
            .expect("thread")
            .last_visited_at
            .as_deref(),
        Some(expected)
    );
    assert!(
        second_decision
            .events
            .iter()
            .all(|event| event.event_type != THREAD_VISITED_EVENT)
    );
}

fn item_body_text<'a>(body: &'a Value, name: &str) -> &'a str {
    match record_field(body, name) {
        Ok(Value::Text(text)) => text.as_str(),
        other => panic!("missing text field {name}: {other:?}"),
    }
}

#[test]
fn a3_b8_e6_text_limit_counts_utf16_code_units_without_trim() {
    let state = idle_thread_state();
    assert!(send_with_text(&state, "a".repeat(120_000)).is_ok());
    let error = send_with_text(&state, "a".repeat(120_001)).expect_err("over limit");
    assert_eq!(
        error,
        CoreError::Run(RunError::MessageTooLong {
            units: 120_001,
            limit: 120_000,
        })
    );
    let wide_at_limit = "\u{1F600}".repeat(60_000);
    assert!(send_with_text(&state, wide_at_limit.clone()).is_ok());
    let error = send_with_text(&state, format!("{wide_at_limit}x")).expect_err("wide over");
    assert_eq!(
        error,
        CoreError::Run(RunError::MessageTooLong {
            units: 120_001,
            limit: 120_000,
        })
    );
    let spaced = format!("{}x", " ".repeat(119_999));
    assert!(send_with_text(&state, spaced).is_ok());
    let error =
        send_with_text(&state, format!("{}x", " ".repeat(120_000))).expect_err("spaces count");
    assert_eq!(
        error,
        CoreError::Run(RunError::MessageTooLong {
            units: 120_001,
            limit: 120_000,
        })
    );
}

#[test]
fn a3_b9_e5_send_message_refuses_unknown_and_deleted_thread() {
    let state = idle_thread_state();
    let mut command = send_command("cmd-send", RUN_ID, ATTEMPT_ID, DeliveryChoice::Automatic);
    command.thread_id = "missing".to_string();
    let error = decide_send_message(&state, &command).expect_err("unknown thread");
    assert_eq!(
        error,
        CoreError::Thread(raktar_core::ThreadError::ThreadNotFound)
    );
    let delete = Command::DeleteThread(DeleteThread {
        command_id: "cmd-delete".to_string(),
        event_id: "evt-delete".to_string(),
        occurred_at: TIME_2.to_string(),
        thread_id: THREAD_ID.to_string(),
        open_items: Vec::new(),
    });
    let decision = decide(&state, &delete).expect("delete thread");
    let mut deleted = state;
    for event in &decision.events {
        deleted = apply(deleted, event).expect("apply delete");
    }
    let error = decide_send_message(
        &deleted,
        &send_command("cmd-send", RUN_ID, ATTEMPT_ID, DeliveryChoice::Automatic),
    )
    .expect_err("deleted thread");
    assert_eq!(
        error,
        CoreError::Thread(raktar_core::ThreadError::ThreadNotFound)
    );
    assert!(deleted.run(RUN_ID).is_none());
}

#[test]
fn b7_b126_message_id_conflict_send_message_refuses_in_flight_and_queued_runs() {
    let state = idle_thread_state();
    let (state, _) = send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let mut duplicate_in_flight = send_command(
        "cmd-dup-flight",
        "run-2",
        "attempt-run-2",
        DeliveryChoice::Queue,
    );
    duplicate_in_flight.message_id = format!("message-{RUN_ID}");
    let before = state.clone();
    let error = decide_send_message(&state, &duplicate_in_flight).expect_err("in flight");
    assert_eq!(error, CoreError::Run(RunError::MessageIdExists));
    assert_eq!(state, before);
    let (state, _) = send_message_state(state, "cmd-send-2", "run-3", DeliveryChoice::Queue);
    let mut duplicate_queued = send_command(
        "cmd-dup-queued",
        "run-4",
        "attempt-run-4",
        DeliveryChoice::Queue,
    );
    duplicate_queued.message_id = "message-run-3".to_string();
    let before = state.clone();
    let error = decide_send_message(&state, &duplicate_queued).expect_err("queued run");
    assert_eq!(error, CoreError::Run(RunError::MessageIdExists));
    assert_eq!(state, before);
}

#[test]
fn b126_message_id_conflict_covers_other_threads() {
    let state = idle_thread_state();
    let command = create_first_message_command("cmd-first-2", "evt-first-2", "thread-2");
    let decision =
        decide_create_thread_with_first_message(&state, &command).expect("second thread");
    let state = apply_run(state, &decision);
    let mut duplicate = send_command("cmd-dup", "run-2", "attempt-run-2", DeliveryChoice::Queue);
    duplicate.message_id = MESSAGE_ID.to_string();
    let before = state.clone();
    let error = decide_send_message(&state, &duplicate).expect_err("message id in other thread");
    assert_eq!(error, CoreError::Run(RunError::MessageIdExists));
    assert_eq!(state, before);
}

#[test]
fn a3_b7_b10_b22_every_delivery_choice_starts_a_run_on_an_idle_thread() {
    for (index, delivery) in [
        DeliveryChoice::Automatic,
        DeliveryChoice::Queue,
        DeliveryChoice::Steer,
    ]
    .into_iter()
    .enumerate()
    {
        let state = idle_thread_state();
        let run_id = format!("run-choice-{index}");
        let attempt_id = format!("attempt-choice-{index}");
        let command = send_command("cmd-send", &run_id, &attempt_id, delivery);
        let decision = decide_send_message(&state, &command).expect("send choice");
        let next = apply_run(state, &decision);
        let run = next.run(&run_id).expect("run");
        assert_eq!(run.status, THREAD_STATUS_STARTING);
        assert_eq!(
            next.attempt(&attempt_id).expect("attempt").status,
            ATTEMPT_STATUS_PENDING
        );
        assert!(next.run(&run_id).is_some());
    }
}

#[test]
fn a4_b11_turn_started_moves_pending_attempt_and_run_to_running() {
    let state = idle_thread_state();
    let (state, _) = send_message_state(state, "cmd-send", RUN_ID, DeliveryChoice::Automatic);
    let input = TurnStarted {
        command_id: "cmd-start".to_string(),
        event_id: "evt-start".to_string(),
        occurred_at: TIME_3.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: ATTEMPT_ID.to_string(),
        provider_conversation_id: Some("conversation-9".to_string()),
        steer_attempt_id: None,
        open_items: Vec::new(),
    };
    let decision = decide_turn_started(&state, &input).expect("turn started");
    let next = apply_run(state, &decision);
    let run = next.run(RUN_ID).expect("run");
    assert_eq!(run.status, raktar_core::THREAD_STATUS_RUNNING);
    assert_eq!(run.started_at.as_deref(), Some(TIME_3));
    let attempt = next.attempt(ATTEMPT_ID).expect("attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_RUNNING);
    assert_eq!(attempt.started_at.as_deref(), Some(TIME_3));
    assert_eq!(attempt.provider_conversation_id, "conversation-9");
    assert_eq!(thread_status(&next), raktar_core::THREAD_STATUS_RUNNING);
}
