use super::*;
use raktar_core::{
    ATTEMPT_STATUS_CANCELLED, ATTEMPT_STATUS_COMPLETED, ATTEMPT_STATUS_FAILED,
    ATTEMPT_STATUS_INTERRUPTED, RunReply, THREAD_STATUS_CANCELLED, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_FAILED, THREAD_STATUS_INTERRUPTED, THREAD_STATUS_RUNNING,
};

#[test]
fn a4_b10_b11_b14_turn_end_sets_run_attempt_and_thread_status() {
    let cases = [
        (
            TurnEndState::Completed,
            THREAD_STATUS_COMPLETED,
            ATTEMPT_STATUS_COMPLETED,
        ),
        (
            TurnEndState::Failed,
            THREAD_STATUS_FAILED,
            ATTEMPT_STATUS_FAILED,
        ),
        (
            TurnEndState::Interrupted,
            THREAD_STATUS_INTERRUPTED,
            ATTEMPT_STATUS_INTERRUPTED,
        ),
        (
            TurnEndState::Cancelled,
            THREAD_STATUS_CANCELLED,
            ATTEMPT_STATUS_CANCELLED,
        ),
    ];
    for (index, (end_state, run_status, attempt_status)) in cases.into_iter().enumerate() {
        let state = running_state();
        assert_eq!(thread_status(&state), THREAD_STATUS_RUNNING);
        let (next, decision) = turn_ended(
            state,
            &format!("cmd-end-{index}"),
            RUN_ID,
            ATTEMPT_ID,
            end_state,
        );
        assert_eq!(
            decision.reply,
            RunReply::TurnEnded {
                run_id: RUN_ID.to_string(),
                attempt_id: ATTEMPT_ID.to_string(),
                status: run_status.to_string(),
            }
        );
        let run = next.run(RUN_ID).expect("run");
        assert_eq!(run.status, run_status);
        assert_eq!(run.completed_at.as_deref(), Some(TIME_3));
        let attempt = next.attempt(ATTEMPT_ID).expect("attempt");
        assert_eq!(attempt.status, attempt_status);
        assert_eq!(attempt.completed_at.as_deref(), Some(TIME_3));
        assert_eq!(thread_status(&next), run_status);
        let recorded_run =
            run_from_changes(&decision.read_model_changes, RUN_ID).expect("run record");
        assert_eq!(recorded_run.status, run_status);
        let recorded_thread =
            thread_from_changes(&decision.read_model_changes).expect("thread record");
        assert_eq!(recorded_thread.status, run_status);
    }
}

#[test]
fn a4_b15_turn_start_failure_ends_run_and_attempt_failed() {
    let state = create_first_message_state(THREAD_ID);
    let (state, _) = workspace_ready(state, "cmd-ready", RUN_ID);
    let input = TurnStartFailed {
        command_id: "cmd-fail".to_string(),
        event_id: "evt-fail".to_string(),
        occurred_at: TIME_3.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: ATTEMPT_ID.to_string(),
        error: raktar_messages::FailureItem {
            tag: "agent-start-failed".to_string(),
            code: None,
            message: "The agent start failed.".to_string(),
        },
    };
    let decision = decide_turn_start_failed(&state, &input).expect("turn start failed");
    assert_eq!(
        decision.reply,
        RunReply::TurnStartFailed {
            run_id: RUN_ID.to_string(),
            attempt_id: ATTEMPT_ID.to_string(),
        }
    );
    let next = apply_run(state, &decision);
    let run = next.run(RUN_ID).expect("run");
    assert_eq!(run.status, THREAD_STATUS_FAILED);
    assert_eq!(run.started_at, None);
    assert_eq!(run.completed_at.as_deref(), Some(TIME_3));
    let attempt = next.attempt(ATTEMPT_ID).expect("attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_FAILED);
    assert_eq!(attempt.started_at, None);
    assert_eq!(attempt.completed_at.as_deref(), Some(TIME_3));
    assert_eq!(thread_status(&next), THREAD_STATUS_FAILED);
    assert!(decision.queued_actions.is_empty());
}

#[test]
fn a4_b11_turn_started_requires_pending_attempt_and_starting_run() {
    let state = create_first_message_state(THREAD_ID);
    let input = TurnStarted {
        command_id: "cmd-start-early".to_string(),
        event_id: "evt-start-early".to_string(),
        occurred_at: TIME_2.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: ATTEMPT_ID.to_string(),
        provider_conversation_id: None,
        steer_attempt_id: None,
        open_items: Vec::new(),
    };
    let error = decide_turn_started(&state, &input).expect_err("preparing run");
    assert_eq!(
        error,
        CoreError::Run(RunError::InvalidRunState {
            status: raktar_core::THREAD_STATUS_PREPARING.to_string(),
        })
    );
    let (state, _) = workspace_ready(state, "cmd-ready", RUN_ID);
    let (state, _) = turn_started(state, "cmd-start", RUN_ID, ATTEMPT_ID);
    let error = decide_turn_started(&state, &input).expect_err("already running");
    assert_eq!(
        error,
        CoreError::Run(RunError::InvalidRunState {
            status: THREAD_STATUS_RUNNING.to_string(),
        })
    );
}
