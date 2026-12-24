use super::*;
use raktar_core::{
    ATTEMPT_STATUS_COMPLETED, ATTEMPT_UPDATED_EVENT, RELEASE_WORKER_ACTION_KIND, RUN_UPDATED_EVENT,
    RetireBlocker, RetireThread, THREAD_REACTIVATED_EVENT, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_QUEUED, thread_stream,
};
use raktar_messages::{Event, ToValue};

fn finish_run_without_ending_requests(state: DecisionState) -> DecisionState {
    let mut run = state.run(RUN_ID).expect("run").clone();
    run.status = THREAD_STATUS_COMPLETED.to_string();
    run.completed_at = Some(TIME_3.to_string());
    let run_event = Event {
        event_sequence: 0,
        event_id: "evt-manual-run-end".to_string(),
        command_id: None,
        stream: thread_stream(THREAD_ID),
        stream_position: 100,
        event_type: RUN_UPDATED_EVENT.to_string(),
        occurred_at: TIME_3.to_string(),
        run_id: Some(RUN_ID.to_string()),
        turn_step_id: None,
        payload: run.to_value(),
    };
    let state = apply(state, &run_event).expect("apply run end");
    let mut attempt = state.attempt(ATTEMPT_ID).expect("attempt").clone();
    attempt.status = ATTEMPT_STATUS_COMPLETED.to_string();
    attempt.completed_at = Some(TIME_3.to_string());
    let attempt_event = Event {
        event_sequence: 0,
        event_id: "evt-manual-attempt-end".to_string(),
        command_id: None,
        stream: thread_stream(THREAD_ID),
        stream_position: 101,
        event_type: ATTEMPT_UPDATED_EVENT.to_string(),
        occurred_at: TIME_3.to_string(),
        run_id: Some(RUN_ID.to_string()),
        turn_step_id: None,
        payload: attempt.to_value(),
    };
    apply(state, &attempt_event).expect("apply attempt end")
}

fn retire_command(command_id: &str, occurred_at: &str) -> Command {
    Command::RetireThread(RetireThread {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: occurred_at.to_string(),
        thread_id: THREAD_ID.to_string(),
    })
}

#[test]
fn a8_b29_e11_e12_e13_retire_refuses_each_blocker_and_stays_active() {
    let running = running_state();
    let error = decide(&running, &retire_command("cmd-retire-run", TIME_3))
        .expect_err("in-flight run blocks retire");
    assert_eq!(
        error,
        CoreError::Run(RunError::RetireBlocked {
            blocker: RetireBlocker::InFlightRun,
        })
    );
    assert!(!running.thread(THREAD_ID).expect("thread").retired);
    let state = idle_thread_state();
    let (state, _) = send_message_state(state, "cmd-1", RUN_ID, DeliveryChoice::Automatic);
    let (state, _) = send_message_state(state, "cmd-2", "run-2", DeliveryChoice::Automatic);
    let stop = stop_command("cmd-stop", TIME_3);
    let stopped = decide_stop_thread(&state, &stop).expect("stop starting");
    let queued_state = apply_run(state, &stopped);
    assert_eq!(
        queued_state.run("run-2").expect("queued").status,
        THREAD_STATUS_QUEUED
    );
    let error = decide(&queued_state, &retire_command("cmd-retire-queue", TIME_3))
        .expect_err("queued message blocks retire");
    assert_eq!(
        error,
        CoreError::Run(RunError::RetireBlocked {
            blocker: RetireBlocker::QueuedMessage,
        })
    );
    let state = running_state();
    let pending = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending", RUN_ID, "request-1", TIME_2),
    )
    .expect("pending request");
    let state = apply_run(state, &pending);
    let state = finish_run_without_ending_requests(state);
    assert!(state.pending_request_mark(THREAD_ID).is_some());
    let error = decide(&state, &retire_command("cmd-retire-request", TIME_3))
        .expect_err("pending request blocks retire");
    assert_eq!(
        error,
        CoreError::Run(RunError::RetireBlocked {
            blocker: RetireBlocker::PendingApprovalRequest,
        })
    );
    assert!(!state.thread(THREAD_ID).expect("thread").retired);
    assert!(state.thread(THREAD_ID).is_some());
}

#[test]
fn a8_b28_b30_b31_b32_e14_retire_sets_fields_releases_worker_and_keeps_time() {
    let state = running_state();
    let (state, _) = turn_ended(
        state,
        "cmd-end",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Completed,
    );
    assert_eq!(thread_status(&state), THREAD_STATUS_COMPLETED);
    let decision = decide(&state, &retire_command("cmd-retire", TIME_3)).expect("retire");
    assert_eq!(decision.reply, raktar_core::Reply::ThreadRetired);
    assert!(
        decision
            .events
            .iter()
            .any(|event| { event.event_type == raktar_core::THREAD_RETIRED_EVENT })
    );
    assert_eq!(decision.queued_actions.len(), 1);
    let action = &decision.queued_actions[0];
    assert_eq!(action.kind, RELEASE_WORKER_ACTION_KIND);
    assert_eq!(action.thread_id, THREAD_ID);
    let next = apply_decision(state.clone(), &decision);
    let thread = next.thread(THREAD_ID).expect("readable thread");
    assert!(thread.retired);
    assert_eq!(thread.retired_at.as_deref(), Some(TIME_3));
    assert_eq!(thread.status, THREAD_STATUS_COMPLETED);
    let recorded_thread = thread_from_changes(&decision.read_model_changes).expect("thread record");
    assert!(recorded_thread.retired);
    let repeat = decide(&next, &retire_command("cmd-retire-2", TIME_3)).expect("repeat retire");
    assert_eq!(repeat.reply, raktar_core::Reply::ThreadRetired);
    assert!(repeat.events.is_empty());
    assert!(repeat.read_model_changes.is_empty());
    assert!(repeat.queued_actions.is_empty());
    assert_eq!(
        next.thread(THREAD_ID)
            .expect("thread")
            .retired_at
            .as_deref(),
        Some(TIME_3)
    );
}

#[test]
fn a8_b33_e15_send_reactivates_retired_thread_before_run_starts() {
    let state = running_state();
    let (state, _) = turn_ended(
        state,
        "cmd-end",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Completed,
    );
    let retire = decide(&state, &retire_command("cmd-retire", TIME_3)).expect("retire");
    let retired = apply_decision(state, &retire);
    assert!(retired.thread(THREAD_ID).expect("thread").retired);
    let command = SendMessage {
        command_id: "cmd-reactivate".to_string(),
        event_id: "evt-reactivate".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        message_id: "message-reactivate".to_string(),
        text: "Back to work".to_string(),
        delivery: DeliveryChoice::Automatic,
        run_id: "run-2".to_string(),
        attempt_id: "attempt-run-2".to_string(),
        message_id_exists: false,
        open_items: Vec::new(),
    };
    let decision = decide_send_message(&retired, &command).expect("reactivate send");
    assert_eq!(decision.events[0].event_type, THREAD_REACTIVATED_EVENT);
    let next = apply_run(retired, &decision);
    let thread = next.thread(THREAD_ID).expect("thread");
    assert!(!thread.retired);
    assert_eq!(thread.retired_at, None);
    assert_eq!(thread.status, raktar_core::THREAD_STATUS_STARTING);
    assert_eq!(
        next.run("run-2").expect("run").status,
        raktar_core::THREAD_STATUS_STARTING
    );
    assert_eq!(decision.queued_actions.len(), 1);
    assert_eq!(
        decision.queued_actions[0].kind,
        raktar_core::START_TURN_ACTION_KIND
    );
    assert_eq!(
        next.thread_runs(THREAD_ID).len(),
        2,
        "history stays readable with both runs"
    );
}

fn apply_decision(state: DecisionState, decision: &raktar_core::Decision) -> DecisionState {
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event).expect("apply decision");
    }
    next
}
