use super::*;
use raktar_core::{
    ATTEMPT_STATUS_INTERRUPTED, EMERGENCY_STOP_ACTION_KIND, EmergencyStop, EmergencyStopOutcome,
    RemoveQueuedMessage, THREAD_STATUS_INTERRUPTED, THREAD_STATUS_QUEUED, decide_emergency_stop,
    decide_remove_queued_message,
};
use raktar_messages::{
    ActivityItemChanged, ApprovalRequestOutcome, FromValue, Value, record_field,
};

const CORE_PLACEHOLDER_OUTCOME: EmergencyStopOutcome = EmergencyStopOutcome::Released;

fn emergency_command(run_id: Option<&str>) -> EmergencyStop {
    EmergencyStop {
        command_id: "cmd-emergency".to_string(),
        event_id: "evt-emergency".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: run_id.map(str::to_string),
    }
}

fn action_run_id(action: &raktar_messages::ActionRequest) -> Option<String> {
    record_field(&action.request_body, "run_id")
        .ok()
        .and_then(|value| match value {
            Value::Text(text) => Some(text.to_string()),
            _ => None,
        })
}

#[test]
fn b23_b24_b25_b51_b52_emergency_stop_ends_in_flight_and_holds_queued_run() {
    let state = running_state();
    let (state, _) = send_message_state(state, "cmd-queue-2", "run-2", DeliveryChoice::Queue);
    let hold = stop_command("cmd-stop", TIME_3);
    let hold_decision = decide_stop_thread(&state, &hold).expect("stop holds queue");
    let state = apply_run(state, &hold_decision);
    let pending = pending_command("cmd-pending", RUN_ID, "request-1", TIME_3);
    let pending_decision = decide_approval_request_pending(&state, &pending).expect("pending");
    let state = apply_run(state, &pending_decision);

    let decision = decide_emergency_stop(&state, &emergency_command(None)).expect("emergency");
    assert_eq!(
        decision.reply,
        RunReply::ThreadEmergencyStopped {
            outcome: CORE_PLACEHOLDER_OUTCOME
        }
    );
    assert_eq!(decision.queued_actions.len(), 1);
    assert_eq!(decision.queued_actions[0].kind, EMERGENCY_STOP_ACTION_KIND);
    assert_eq!(
        action_run_id(&decision.queued_actions[0]).as_deref(),
        Some(RUN_ID)
    );
    assert!(decision.cancelled_action_ids.is_empty());
    let has_error_item = decision
        .events
        .iter()
        .filter(|event| event.event_type == raktar_core::ACTIVITY_ITEM_CHANGED_EVENT)
        .filter_map(|event| ActivityItemChanged::from_value(event.payload.clone()).ok())
        .any(|payload| payload.item.item_type == raktar_core::ACTIVITY_ITEM_TYPE_ERROR);
    assert!(!has_error_item);
    let ended = decision
        .events
        .iter()
        .find(|event| event.event_type == raktar_core::APPROVAL_REQUEST_ENDED_EVENT)
        .expect("approval ended")
        .payload
        .clone();
    let ended = raktar_messages::ApprovalRequestEnd::from_value(ended).expect("ended payload");
    assert_eq!(ended.outcome, ApprovalRequestOutcome::Cancelled);

    let next = apply_run(state, &decision);
    let run = next.run(RUN_ID).expect("run");
    assert_eq!(run.status, THREAD_STATUS_INTERRUPTED);
    assert_eq!(run.completed_at.as_deref(), Some(TIME_3));
    let attempt = next.attempt(ATTEMPT_ID).expect("attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_INTERRUPTED);
    assert_eq!(attempt.completed_at.as_deref(), Some(TIME_3));
    assert!(next.pending_request_mark(THREAD_ID).is_none());
    let queued = next.run("run-2").expect("queued run");
    assert_eq!(queued.status, THREAD_STATUS_QUEUED);
    assert!(queued.on_hold);
    assert_eq!(thread_status(&next), THREAD_STATUS_INTERRUPTED);
}

#[test]
fn b51_emergency_stop_picks_newest_not_queued_including_cancelled_run() {
    let state = running_state();
    let (state, _) = send_message_state(state, "cmd-queue-2", "run-2", DeliveryChoice::Queue);
    let hold = stop_command("cmd-stop", TIME_3);
    let hold_decision = decide_stop_thread(&state, &hold).expect("stop holds queue");
    let state = apply_run(state, &hold_decision);
    let (state, _) = turn_ended(
        state,
        "cmd-end-1",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Interrupted,
    );
    let remove = RemoveQueuedMessage {
        command_id: "cmd-remove".to_string(),
        event_id: "evt-remove".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: "run-2".to_string(),
    };
    let remove_decision = decide_remove_queued_message(&state, &remove).expect("remove queued");
    let state = apply_run(state, &remove_decision);
    assert_eq!(
        state.run("run-2").expect("cancelled run").status,
        raktar_core::THREAD_STATUS_CANCELLED
    );

    let decision = decide_emergency_stop(&state, &emergency_command(None)).expect("emergency");
    assert_eq!(
        action_run_id(&decision.queued_actions[0]).as_deref(),
        Some("run-2")
    );
    assert!(decision.events.is_empty());
    let matched =
        decide_emergency_stop(&state, &emergency_command(Some("run-2"))).expect("named target");
    assert_eq!(
        action_run_id(&matched.queued_actions[0]).as_deref(),
        Some("run-2")
    );
    let older = decide_emergency_stop(&state, &emergency_command(Some(RUN_ID)))
        .expect_err("older run is superseded");
    assert_eq!(older, CoreError::Run(RunError::Superseded));
    let unknown = decide_emergency_stop(&state, &emergency_command(Some("missing-run")))
        .expect_err("unknown run is superseded");
    assert_eq!(unknown, CoreError::Run(RunError::Superseded));
}

#[test]
fn b27_e8_e9_emergency_stop_after_run_end_and_deleted_thread() {
    let state = running_state();
    let superseded = decide_emergency_stop(&state, &emergency_command(Some("other-run")))
        .expect_err("superseded");
    assert_eq!(superseded, CoreError::Run(RunError::Superseded));

    let (state, _) = turn_ended(
        state,
        "cmd-end",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Completed,
    );
    let decision = decide_emergency_stop(&state, &emergency_command(None)).expect("after end");
    assert!(decision.events.is_empty());
    assert!(decision.read_model_changes.is_empty());
    assert_eq!(
        action_run_id(&decision.queued_actions[0]).as_deref(),
        Some(RUN_ID)
    );
    let next = apply_run(state.clone(), &decision);
    assert_eq!(next.run(RUN_ID).expect("run").status, "completed");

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
    let result = decide_emergency_stop(&deleted, &emergency_command(Some("run-1")))
        .expect("deleted thread emergency stop");
    assert_eq!(
        result.reply,
        RunReply::ThreadEmergencyStopped {
            outcome: CORE_PLACEHOLDER_OUTCOME
        }
    );
    assert!(result.events.is_empty());
    assert!(result.read_model_changes.is_empty());
}

#[test]
fn b20_owner_note_second_stop_sends_action_again_and_renews_time() {
    let state = running_state();
    let first = stop_command("cmd-stop-1", TIME_3);
    let first_decision = decide_stop_thread(&state, &first).expect("first stop");
    let state = apply_run(state, &first_decision);
    let later = "2026-12-21T18:00:10Z";
    let second = stop_command("cmd-stop-2", later);
    let second_decision = decide_stop_thread(&state, &second).expect("second stop");
    assert_eq!(second_decision.queued_actions.len(), 1);
    assert_ne!(
        first_decision.queued_actions[0].action_id,
        second_decision.queued_actions[0].action_id
    );
    let next = apply_run(state, &second_decision);
    assert_eq!(
        next.run(RUN_ID).expect("run").stop_requested_at.as_deref(),
        Some(later)
    );
}
