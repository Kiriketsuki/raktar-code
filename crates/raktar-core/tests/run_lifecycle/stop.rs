use super::*;
use raktar_core::{
    APPROVAL_REQUEST_ENDED_EVENT, ATTEMPT_STATUS_INTERRUPTED, ATTEMPT_STATUS_RUNNING,
    STOP_ACTION_KIND, THREAD_STATUS_INTERRUPTED, THREAD_STATUS_QUEUED, THREAD_STATUS_RUNNING,
    THREAD_STATUS_STARTING,
};
use raktar_messages::FromValue;

#[test]
fn a7_b23_b24_b25_e8_stop_running_turn_requests_stop_cancels_requests_and_holds_queue() {
    let state = running_state();
    let (state, _) = send_message_state(state, "cmd-q", "run-2", DeliveryChoice::Queue);
    let pending_input = pending_command("cmd-pending", RUN_ID, "request-1", TIME_3);
    let pending = decide_approval_request_pending(&state, &pending_input).expect("pending");
    let state = apply_run(state, &pending);
    assert!(state.pending_request_mark(THREAD_ID).is_some());
    let command = stop_command("cmd-stop", TIME_3);
    let decision = decide_stop_thread(&state, &command).expect("stop running");
    assert_eq!(
        decision.reply,
        RunReply::ThreadStopped {
            run_id: Some(RUN_ID.to_string())
        }
    );
    assert_eq!(decision.queued_actions.len(), 1);
    assert_eq!(decision.queued_actions[0].kind, STOP_ACTION_KIND);
    assert_eq!(decision.queued_actions[0].thread_id, THREAD_ID);
    assert!(decision.cancelled_action_ids.is_empty());
    assert!(
        decision
            .events
            .iter()
            .any(|event| event.event_type == APPROVAL_REQUEST_ENDED_EVENT)
    );
    let next = apply_run(state, &decision);
    let run = next.run(RUN_ID).expect("run");
    assert_eq!(run.status, THREAD_STATUS_RUNNING);
    assert_eq!(run.stop_requested_at.as_deref(), Some(TIME_3));
    assert_eq!(run.completed_at, None);
    let attempt = next.attempt(ATTEMPT_ID).expect("attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_RUNNING);
    assert_eq!(attempt.completed_at, None);
    assert!(next.run("run-2").expect("queued run").on_hold);
    assert_eq!(
        next.run("run-2").expect("queued run").status,
        THREAD_STATUS_QUEUED
    );
    assert!(next.pending_request_mark(THREAD_ID).is_none());
    assert_eq!(next.pending_request_count(THREAD_ID), 0);
    assert_eq!(thread_status(&next), THREAD_STATUS_RUNNING);
    assert!(decision.read_model_changes.iter().any(|change| matches!(
        change,
        ReadModelChange::Delete { kind, key }
            if kind == raktar_core::PENDING_REQUEST_MARK_RECORD_KIND && key == THREAD_ID
    )));
}

#[test]
fn a7_b18_e8_turn_end_after_stop_keeps_held_queue_then_later_send_releases_it() {
    let state = running_state();
    let (state, _) = send_message_state(state, "cmd-q", "run-2", DeliveryChoice::Queue);
    let stop = stop_command("cmd-stop", TIME_3);
    let stop_decision = decide_stop_thread(&state, &stop).expect("stop running");
    let state = apply_run(state, &stop_decision);
    let (state, ended) = turn_ended(
        state,
        "cmd-end",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Interrupted,
    );
    assert_eq!(ended.queued_actions.len(), 0);
    assert_eq!(
        state.run(RUN_ID).expect("run").status,
        THREAD_STATUS_INTERRUPTED
    );
    assert_eq!(
        state.run("run-2").expect("queued").status,
        THREAD_STATUS_QUEUED
    );
    assert!(state.run("run-2").expect("queued").on_hold);
    assert_eq!(thread_status(&state), THREAD_STATUS_INTERRUPTED);
    let release = SendMessage {
        command_id: "cmd-release".to_string(),
        event_id: "evt-release".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        message_id: "message-run-3".to_string(),
        text: "Release the queue".to_string(),
        delivery: DeliveryChoice::Automatic,
        run_id: "run-3".to_string(),
        attempt_id: "attempt-run-3".to_string(),
        message_id_exists: false,
        open_items: Vec::new(),
    };
    let decision = decide_send_message(&state, &release).expect("release send");
    assert_eq!(decision.queued_actions.len(), 1);
    assert_eq!(
        decision.queued_actions[0].kind,
        raktar_core::START_TURN_ACTION_KIND
    );
    let next = apply_run(state, &decision);
    let item_ids: Vec<String> = decision
        .events
        .iter()
        .filter(|event| event.event_type == raktar_core::ACTIVITY_ITEM_CHANGED_EVENT)
        .map(|event| {
            raktar_messages::ActivityItemChanged::from_value(event.payload.clone())
                .expect("item payload")
                .item
                .item_id
        })
        .collect();
    assert_eq!(item_ids, vec!["message-run-3".to_string()]);
    assert_eq!(
        next.run("run-3").expect("run 3").status,
        THREAD_STATUS_STARTING
    );
    assert!(next.run("run-3").expect("run 3").queued_message.is_none());
    assert_eq!(
        next.run("run-2").expect("run 2").status,
        THREAD_STATUS_QUEUED
    );
    assert!(!next.run("run-2").expect("run 2").on_hold);
    assert_eq!(
        next.run("run-2")
            .expect("run 2")
            .queued_message
            .as_ref()
            .expect("queued message")
            .message_id,
        "message-run-2"
    );
    assert_eq!(next.highest_item_number("run-2"), None);
}

#[test]
fn a7_b26_e9_stop_before_turn_start_interrupts_at_once_and_cancels_turn_start() {
    let state = idle_thread_state();
    let (state, _) = send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let (state, _) = send_message_state(state, "cmd-send-2", "run-2", DeliveryChoice::Automatic);
    let command = stop_command("cmd-stop", TIME_3);
    let decision = decide_stop_thread(&state, &command).expect("stop starting");
    assert_eq!(
        decision.reply,
        RunReply::ThreadStopped {
            run_id: Some(RUN_ID.to_string())
        }
    );
    assert!(decision.queued_actions.is_empty());
    assert_eq!(
        decision.cancelled_action_ids,
        vec![format!("turn-start:{ATTEMPT_ID}")]
    );
    let next = apply_run(state, &decision);
    let run = next.run(RUN_ID).expect("run");
    assert_eq!(run.status, THREAD_STATUS_INTERRUPTED);
    assert_eq!(run.completed_at.as_deref(), Some(TIME_3));
    assert_eq!(run.started_at, None);
    let attempt = next.attempt(ATTEMPT_ID).expect("attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_INTERRUPTED);
    assert_eq!(attempt.completed_at.as_deref(), Some(TIME_3));
    assert_eq!(
        next.run("run-2").expect("queued").status,
        THREAD_STATUS_QUEUED
    );
    assert!(next.run("run-2").expect("queued").on_hold);
    assert_eq!(thread_status(&next), THREAD_STATUS_INTERRUPTED);
    let recorded_thread = thread_from_changes(&decision.read_model_changes).expect("thread record");
    assert_eq!(recorded_thread.status, THREAD_STATUS_INTERRUPTED);
}

#[test]
fn a7_b27_e10_stop_with_no_in_flight_run_succeeds_and_changes_no_run_status() {
    let state = idle_thread_state();
    let command = stop_command("cmd-stop-idle", TIME_3);
    let decision = decide_stop_thread(&state, &command).expect("stop idle");
    assert_eq!(decision.reply, RunReply::ThreadStopped { run_id: None });
    assert!(decision.events.is_empty());
    assert!(decision.read_model_changes.is_empty());
    assert!(decision.queued_actions.is_empty());
    let next = apply_run(state, &decision);
    assert_eq!(thread_status(&next), raktar_core::THREAD_STATUS_IDLE);
    let state2 = idle_thread_state();
    let (state2, _) = send_message_state(state2, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let (state2, _) = send_message_state(state2, "cmd-send-2", "run-2", DeliveryChoice::Automatic);
    let stop = stop_command("cmd-stop-starting", TIME_3);
    let stopped = decide_stop_thread(&state2, &stop).expect("stop starting");
    let state2 = apply_run(state2, &stopped);
    let second = stop_command("cmd-stop-again", TIME_3);
    let decision = decide_stop_thread(&state2, &second).expect("stop no in flight");
    assert_eq!(decision.reply, RunReply::ThreadStopped { run_id: None });
    assert!(decision.events.is_empty());
    let next = apply_run(state2, &decision);
    assert_eq!(
        next.run(RUN_ID).expect("run").status,
        THREAD_STATUS_INTERRUPTED
    );
    assert_eq!(
        next.run("run-2").expect("queued").status,
        THREAD_STATUS_QUEUED
    );
    assert!(next.run("run-2").expect("queued").on_hold);
}

#[test]
fn b23_b27_spec09_b26_stop_unknown_fails_and_deleted_thread_changes_nothing() {
    let state = running_state();
    let mut unknown = stop_command("cmd-stop-unknown", TIME_3);
    unknown.thread_id = "missing".to_string();
    let error = decide_stop_thread(&state, &unknown).expect_err("unknown thread");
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
    let stop = stop_command("cmd-stop-deleted", TIME_3);
    let decision = decide_stop_thread(&deleted, &stop).expect("stop deleted thread");
    assert_eq!(decision.reply, RunReply::ThreadStopped { run_id: None });
    assert!(decision.events.is_empty());
    assert!(decision.read_model_changes.is_empty());
    assert!(decision.queued_actions.is_empty());
    assert!(decision.cancelled_action_ids.is_empty());
    let after = apply_run(deleted.clone(), &decision);
    assert_eq!(after, deleted);
}

#[test]
fn b20_b24_second_stop_after_ten_seconds_sends_new_action_and_stop_time() {
    let state = running_state();
    let first = stop_command("cmd-stop-1", TIME_3);
    let first_decision = decide_stop_thread(&state, &first).expect("first stop");
    assert_eq!(first_decision.queued_actions.len(), 1);
    let state = apply_run(state, &first_decision);
    assert_eq!(
        state.run(RUN_ID).expect("run").stop_requested_at.as_deref(),
        Some(TIME_3)
    );
    let later = "2026-12-21T18:00:10Z";
    let second = stop_command("cmd-stop-2", later);
    let second_decision = decide_stop_thread(&state, &second).expect("second stop");
    assert_eq!(second_decision.queued_actions.len(), 1);
    let first_action = &first_decision.queued_actions[0];
    let second_action = &second_decision.queued_actions[0];
    assert_ne!(first_action.action_id, second_action.action_id);
    assert!(first_action.action_id.contains("cmd-stop-1"));
    assert!(second_action.action_id.contains("cmd-stop-2"));
    let next = apply_run(state, &second_decision);
    assert_eq!(
        next.run(RUN_ID).expect("run").stop_requested_at.as_deref(),
        Some(later)
    );
}
