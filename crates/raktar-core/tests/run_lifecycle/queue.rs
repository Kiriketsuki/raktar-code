use super::*;
use raktar_core::{
    ATTEMPT_STATUS_PENDING, START_TURN_ACTION_KIND, THREAD_STATUS_COMPLETED, THREAD_STATUS_QUEUED,
    THREAD_STATUS_STARTING,
};
use raktar_messages::{Value, record_field};

fn action_run_id(action: &raktar_messages::ActionRequest) -> &str {
    match record_field(&action.request_body, "run_id") {
        Ok(Value::Text(text)) => text.as_str(),
        other => panic!("missing run id: {other:?}"),
    }
}

#[test]
fn a5_b16_b17_send_during_active_run_queues_in_send_order_and_starts_after_end() {
    let state = idle_thread_state();
    let (state, first) =
        send_message_state(state, "cmd-send-1", "run-1", DeliveryChoice::Automatic);
    assert_eq!(first.queued_actions.len(), 1);
    assert_eq!(
        state.run("run-1").expect("run 1").status,
        THREAD_STATUS_STARTING
    );
    let (state, second) =
        send_message_state(state, "cmd-send-2", "run-2", DeliveryChoice::Automatic);
    let run2 = state.run("run-2").expect("run 2");
    assert_eq!(run2.status, THREAD_STATUS_QUEUED);
    assert_eq!(run2.ordinal, 2);
    assert!(!run2.on_hold);
    assert_eq!(run2.current_attempt.as_deref(), Some("attempt-run-2"));
    assert_eq!(
        state.attempt("attempt-run-2").expect("attempt 2").status,
        ATTEMPT_STATUS_PENDING
    );
    assert!(second.queued_actions.is_empty());
    assert_eq!(thread_status(&state), THREAD_STATUS_QUEUED);
    let (state, third) = send_message_state(state, "cmd-send-3", "run-3", DeliveryChoice::Queue);
    let run3 = state.run("run-3").expect("run 3");
    assert_eq!(run3.status, THREAD_STATUS_QUEUED);
    assert_eq!(run3.ordinal, 3);
    assert!(!run3.on_hold);
    assert!(third.queued_actions.is_empty());
    let order: Vec<u64> = state
        .thread_runs(THREAD_ID)
        .into_iter()
        .map(|run| run.ordinal)
        .collect();
    assert_eq!(order, vec![1, 2, 3]);
    let (state, _) = turn_started(state, "cmd-start-1", "run-1", "attempt-run-1");
    let (state, ended) = turn_ended(
        state,
        "cmd-end-1",
        "run-1",
        "attempt-run-1",
        TurnEndState::Completed,
    );
    assert_eq!(ended.queued_actions.len(), 1);
    assert_eq!(ended.queued_actions[0].kind, START_TURN_ACTION_KIND);
    assert_eq!(action_run_id(&ended.queued_actions[0]), "run-2");
    assert_eq!(
        state.run("run-1").expect("run 1").status,
        THREAD_STATUS_COMPLETED
    );
    assert_eq!(
        state.run("run-2").expect("run 2").status,
        THREAD_STATUS_STARTING
    );
    assert_eq!(
        state.run("run-3").expect("run 3").status,
        THREAD_STATUS_QUEUED
    );
    assert_eq!(
        state.run_attempts("run-2")[0].status,
        ATTEMPT_STATUS_PENDING
    );
    let (state, _) = turn_started(state, "cmd-start-2", "run-2", "attempt-run-2");
    let (state, ended) = turn_ended(
        state,
        "cmd-end-2",
        "run-2",
        "attempt-run-2",
        TurnEndState::Completed,
    );
    assert_eq!(ended.queued_actions.len(), 1);
    assert_eq!(action_run_id(&ended.queued_actions[0]), "run-3");
    assert_eq!(
        state.run("run-3").expect("run 3").status,
        THREAD_STATUS_STARTING
    );
    assert_eq!(
        state.attempt("attempt-run-3").expect("attempt 3").status,
        ATTEMPT_STATUS_PENDING
    );
    let recorded_run =
        run_from_changes(&ended.read_model_changes, "run-3").expect("run 3 read model");
    assert_eq!(recorded_run.status, THREAD_STATUS_STARTING);
}

#[test]
fn a5_b16_queue_and_automatic_while_preparing_create_queued_runs() {
    let state = create_first_message_state(THREAD_ID);
    assert_eq!(
        state.run(RUN_ID).expect("first run").status,
        raktar_core::THREAD_STATUS_PREPARING
    );
    let (state, _) = send_message_state(state, "cmd-send-1", "run-2", DeliveryChoice::Queue);
    let (state, _) = send_message_state(state, "cmd-send-2", "run-3", DeliveryChoice::Automatic);
    assert_eq!(
        state.run("run-2").expect("run 2").status,
        THREAD_STATUS_QUEUED
    );
    assert_eq!(
        state.run("run-3").expect("run 3").status,
        THREAD_STATUS_QUEUED
    );
    assert_eq!(
        state.run(RUN_ID).expect("run 1").status,
        raktar_core::THREAD_STATUS_PREPARING
    );
    assert_eq!(thread_status(&state), THREAD_STATUS_QUEUED);
}
