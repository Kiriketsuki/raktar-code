use super::steer::*;
use super::*;
use raktar_core::{
    ACTIVITY_ITEM_TYPE_ERROR, ATTEMPT_STATUS_CANCELLED, ATTEMPT_STATUS_FAILED,
    ATTEMPT_STATUS_RUNNING, EditQueuedMessage, MESSAGE_TEXT_MAX_UTF16, RemoveQueuedMessage,
    STEER_ACTION_KIND, SteerActionMode, THREAD_STATUS_CANCELLED, THREAD_STATUS_FAILED,
    THREAD_STATUS_QUEUED, THREAD_STATUS_RUNNING, THREAD_STATUS_STARTING,
    decide_edit_queued_message, decide_remove_queued_message, decode_steer_turn_ids,
};
use raktar_messages::{CapabilityReport, Value, record_field};

const EDITED_STEER_TEXT: &str = "Edited waiting steer";
const OVERLONG_ERROR_TAG: &str = "message-too-long";
const TEXT_FIELD: &str = "text";
const TAG_FIELD: &str = "tag";

fn mode_cases() -> [(&'static str, CapabilityReport, SteerActionMode); 2] {
    [
        (
            "active",
            capabilities_with(true, false, true, true),
            SteerActionMode::Active,
        ),
        (
            "restart",
            CapabilityReport::acp_base(),
            SteerActionMode::Restart,
        ),
    ]
}

fn starting_with_waiting_steer_for(report: CapabilityReport) -> DecisionState {
    let state = idle_thread_state();
    let (state, _) = record_capabilities(state, "cmd-caps", report);
    let (state, _) = send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let steer = steer_command(
        "cmd-steer",
        STEER_RUN_ID,
        ATTEMPT_2,
        STEER_MESSAGE_ID,
        "Initial waiting steer",
    );
    let decision = decide_send_message(&state, &steer).expect("waiting steer");
    apply_run(state, &decision)
}

fn edit_waiting_steer(state: DecisionState, command_id: &str, text: String) -> DecisionState {
    let edit = EditQueuedMessage {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: STEER_RUN_ID.to_string(),
        text,
    };
    let decision = decide_edit_queued_message(&state, &edit).expect("edit waiting steer");
    apply_run(state, &decision)
}

fn body_text<'a>(item: &'a ActivityItemRecord, field: &str) -> Option<&'a str> {
    match record_field(&item.body, field) {
        Ok(Value::Text(text)) => Some(text.as_str()),
        _ => None,
    }
}

#[test]
fn b8_b21_b44_valid_edit_of_waiting_steer_joins_with_edited_text_in_both_modes() {
    for (label, report, expected_mode) in mode_cases() {
        let state = starting_with_waiting_steer_for(report);
        let state = edit_waiting_steer(state, "cmd-edit-valid", EDITED_STEER_TEXT.to_string());
        let queued = state.run(STEER_RUN_ID).expect("edited steer run");
        assert_eq!(queued.status, THREAD_STATUS_QUEUED, "{label}");
        assert!(queued.steer_when_running, "{label}");
        assert_eq!(
            queued.queued_message.as_ref().map(|m| m.text.as_str()),
            Some(EDITED_STEER_TEXT),
            "{label}"
        );
        let (next, started) = turn_started(state, "cmd-start-1", RUN_ID, ATTEMPT_ID);
        assert_eq!(started.queued_actions.len(), 1, "{label}");
        assert_eq!(started.queued_actions[0].kind, STEER_ACTION_KIND, "{label}");
        let ids = decode_steer_turn_ids(&started.queued_actions[0].request_body)
            .expect("decode steer ids");
        assert_eq!(ids.mode, expected_mode, "{label}");
        let steer_item = item_events(&started)
            .into_iter()
            .find(|item| item.item_id == STEER_MESSAGE_ID)
            .expect("joined steer item");
        assert_eq!(
            body_text(&steer_item, TEXT_FIELD),
            Some(EDITED_STEER_TEXT),
            "{label}"
        );
        let cancelled = next.run(STEER_RUN_ID).expect("cancelled steer run");
        assert_eq!(cancelled.status, THREAD_STATUS_CANCELLED, "{label}");
        assert!(!cancelled.steer_when_running, "{label}");
        let expected_run_status = match expected_mode {
            SteerActionMode::Active => THREAD_STATUS_RUNNING,
            SteerActionMode::Restart => THREAD_STATUS_STARTING,
        };
        assert_eq!(
            next.run(RUN_ID).expect("run 1").status,
            expected_run_status,
            "{label}"
        );
    }
}

#[test]
fn b8_b21_b28_b44_overlong_edit_of_waiting_steer_fails_and_supersedes_nothing_in_both_modes() {
    let overlong = "a".repeat(MESSAGE_TEXT_MAX_UTF16 + 1);
    for (label, report, _mode) in mode_cases() {
        let state = starting_with_waiting_steer_for(report);
        let state = edit_waiting_steer(state, "cmd-edit-overlong", overlong.clone());
        let (next, started) = turn_started(state, "cmd-start-1", RUN_ID, ATTEMPT_ID);
        assert!(started.queued_actions.is_empty(), "{label}");
        let run_1 = next.run(RUN_ID).expect("run 1");
        assert_eq!(run_1.status, THREAD_STATUS_RUNNING, "{label}");
        assert_eq!(
            run_1.current_attempt.as_deref(),
            Some(ATTEMPT_ID),
            "{label}"
        );
        assert_eq!(
            next.attempt(ATTEMPT_ID).expect("attempt 1").status,
            ATTEMPT_STATUS_RUNNING,
            "{label}"
        );
        let failed = next.run(STEER_RUN_ID).expect("failed overlong steer");
        assert_eq!(failed.status, THREAD_STATUS_FAILED, "{label}");
        assert!(!failed.steer_when_running, "{label}");
        assert!(failed.queued_message.is_none(), "{label}");
        assert_eq!(
            next.attempt(ATTEMPT_2).expect("attempt 2").status,
            ATTEMPT_STATUS_FAILED,
            "{label}"
        );
        let error_item = item_events(&started)
            .into_iter()
            .find(|item| item.item_type == ACTIVITY_ITEM_TYPE_ERROR)
            .expect("message-too-long error item");
        assert_eq!(
            body_text(&error_item, TAG_FIELD),
            Some(OVERLONG_ERROR_TAG),
            "{label}"
        );
    }
}

#[test]
fn b21_b44_remove_waiting_steer_cancels_it_without_joining_in_both_modes() {
    for (label, report, _mode) in mode_cases() {
        let state = starting_with_waiting_steer_for(report);
        let remove = RemoveQueuedMessage {
            command_id: "cmd-remove-steer".to_string(),
            event_id: "evt-remove-steer".to_string(),
            occurred_at: TIME_3.to_string(),
            thread_id: THREAD_ID.to_string(),
            run_id: STEER_RUN_ID.to_string(),
        };
        let decision = decide_remove_queued_message(&state, &remove).expect("remove waiting steer");
        let state = apply_run(state, &decision);
        let removed = state.run(STEER_RUN_ID).expect("removed steer run");
        assert_eq!(removed.status, THREAD_STATUS_CANCELLED, "{label}");
        assert!(!removed.steer_when_running, "{label}");
        assert!(removed.queued_message.is_none(), "{label}");
        assert_eq!(
            state.attempt(ATTEMPT_2).expect("attempt 2").status,
            ATTEMPT_STATUS_CANCELLED,
            "{label}"
        );
        let (next, started) = turn_started(state, "cmd-start-1", RUN_ID, ATTEMPT_ID);
        assert!(started.queued_actions.is_empty(), "{label}");
        let run_1 = next.run(RUN_ID).expect("run 1");
        assert_eq!(run_1.status, THREAD_STATUS_RUNNING, "{label}");
        assert_eq!(
            run_1.current_attempt.as_deref(),
            Some(ATTEMPT_ID),
            "{label}"
        );
    }
}
