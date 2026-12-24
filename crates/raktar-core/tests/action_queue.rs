use raktar_core::{
    ActionQueue, ActionQueueError, MAX_ACTION_ATTEMPTS, PROCESS_ENDED_REASON, QueueKinds,
    QueuedAction, RETRY_BASE_DELAY_MS, RETRY_MAX_DELAY_MS, STEER_ACTION_KIND, STOP_ACTION_KIND,
    cancel_action, claim, enqueue, fail_unknown_kind, next_eligible_action, record_failure,
    record_success, retry_delay_ms, startup_recovery, stop_exception,
};
use raktar_messages::{ActionStatus, Value};

const THREAD: &str = "thread-1";
const OTHER_THREAD: &str = "thread-2";
const NOW: i64 = 10_000;
const WORKER: &str = "worker-1";
const OTHER_WORKER: &str = "worker-2";
const STOP_KIND: &str = STOP_ACTION_KIND;
const STEER_KIND: &str = STEER_ACTION_KIND;
const START_RUN_KIND: &str = "test.start_run";
const PROCESS_BOUND_KIND: &str = "test.process_bound";
const ORDINARY_KIND: &str = "test.ordinary";
const RELEASE_KIND: &str = "worker.release";
const EMERGENCY_STOP_KIND: &str = "thread.emergency_stop";

fn kinds() -> QueueKinds {
    QueueKinds::default()
        .with_stop(STOP_KIND)
        .with_steer(STEER_KIND)
        .with_start_run(START_RUN_KIND)
        .with_process_bound(PROCESS_BOUND_KIND)
}

fn action(action_id: &str, kind: &str, created_at_ms: i64) -> QueuedAction {
    QueuedAction {
        action_id: action_id.to_string(),
        command_id: format!("cmd-{action_id}"),
        thread_id: THREAD.to_string(),
        kind: kind.to_string(),
        request_body: Value::Record(Vec::new()),
        status: ActionStatus::Pending,
        attempt_count: 0,
        available_at_ms: created_at_ms,
        owner: None,
        created_at_ms,
        updated_at_ms: created_at_ms,
        completed_at_ms: None,
        last_error: None,
    }
}

fn queue(actions: Vec<QueuedAction>) -> ActionQueue {
    ActionQueue::with_actions(kinds(), actions)
}

fn claim_ok(state: ActionQueue, action_id: &str, worker: &str, now_ms: i64) -> ActionQueue {
    let (state, result) = claim(state, action_id, worker, now_ms);
    result.expect("claim");
    state
}

#[test]
fn a9_b20_b21_enqueue_keeps_fields_and_ignores_duplicate_id() {
    let mut original = action("a1", ORDINARY_KIND, NOW);
    original.attempt_count = 2;
    original.status = ActionStatus::Running;
    original.owner = Some(WORKER.to_string());
    original.last_error = Some("earlier failure".to_string());
    let state = enqueue(ActionQueue::new(kinds()), original.clone());
    let mut duplicate = action("a1", ORDINARY_KIND, NOW + 5);
    duplicate.last_error = Some("other".to_string());
    let state = enqueue(state, duplicate);
    assert_eq!(state.actions().len(), 1);
    let stored = state.action("a1").expect("stored action");
    assert_eq!(stored, &original);
    assert_eq!(stored.attempt_count, 2);
    assert_eq!(stored.last_error.as_deref(), Some("earlier failure"));
}

#[test]
fn a10_b22_next_eligible_action_waits_for_running_action() {
    let mut other = action("a3", ORDINARY_KIND, NOW);
    other.thread_id = OTHER_THREAD.to_string();
    let state = queue(vec![
        action("a1", ORDINARY_KIND, NOW),
        action("a2", ORDINARY_KIND, NOW + 1),
        other,
    ]);
    let state = claim_ok(state, "a1", WORKER, NOW + 2);
    let (state, next) = next_eligible_action(state, THREAD, NOW + 3);
    assert_eq!(next, None);
    let (other_state, next) = next_eligible_action(state.clone(), OTHER_THREAD, NOW + 3);
    assert_eq!(next.expect("other thread eligible").action_id, "a3");
    let (other_state, next) = next_eligible_action(other_state, OTHER_THREAD, NOW + 4);
    assert_eq!(next.expect("other thread still eligible").action_id, "a3");
    assert_eq!(other_state, state);
    assert_eq!(state.actions().len(), 3);

    let (done, result) = record_success(state.clone(), "a1", WORKER, NOW + 5);
    result.expect("success");
    let (_done, next) = next_eligible_action(done, THREAD, NOW + 5);
    assert_eq!(next.expect("next action").action_id, "a2");
}

#[test]
fn a10_b23_delayed_stop_holds_back_ready_steer() {
    let state = queue(vec![
        action("steer", STEER_KIND, NOW),
        action("stop", STOP_KIND, NOW + 100),
    ]);
    let (state, next) = next_eligible_action(state, THREAD, NOW + 1);
    assert_eq!(next, None);
    let (_state, next) = next_eligible_action(state, THREAD, NOW + 100);
    assert_eq!(next.expect("stop after delay").action_id, "stop");
}

#[test]
fn a10_b23_stop_waits_for_earlier_ordinary_action() {
    let state = queue(vec![
        action("steer", STEER_KIND, NOW),
        action("other", ORDINARY_KIND, NOW + 1),
        action("stop", STOP_KIND, NOW + 2),
    ]);
    let (state, stop) = stop_exception(state.clone(), THREAD, NOW + 3);
    assert_eq!(stop, None);
    let (state, next) = next_eligible_action(state, THREAD, NOW + 3);
    assert_eq!(next.expect("earliest pending action").action_id, "steer");

    let state = claim_ok(state, "steer", WORKER, NOW + 4);
    let (state, result) = record_success(state, "steer", WORKER, NOW + 4);
    result.expect("steer success");
    let (state, next) = next_eligible_action(state, THREAD, NOW + 4);
    assert_eq!(next.expect("ordinary action").action_id, "other");

    let state = claim_ok(state, "other", WORKER, NOW + 5);
    let (state, result) = record_success(state, "other", WORKER, NOW + 5);
    result.expect("other success");
    let (_state, next) = next_eligible_action(state, THREAD, NOW + 5);
    assert_eq!(next.expect("stop action").action_id, "stop");
}

#[test]
fn a10_b22_b23_stop_passes_steer_and_waits_for_other_actions() {
    // Queue two actions for one thread, then a stop action while the steer is pending.
    let state = queue(vec![
        action("other", ORDINARY_KIND, NOW),
        action("steer", STEER_KIND, NOW + 1),
        action("stop", STOP_KIND, NOW + 2),
    ]);
    let (_state, blocked_stop) = stop_exception(state.clone(), THREAD, NOW + 3);
    assert_eq!(blocked_stop, None);
    let (state, first) = next_eligible_action(state, THREAD, NOW + 3);
    assert_eq!(first.expect("earlier ordinary action").action_id, "other");
    let state = claim_ok(state, "other", WORKER, NOW + 3);
    let (state, result) = record_success(state, "other", WORKER, NOW + 4);
    result.expect("success");
    let (state, stop) = stop_exception(state.clone(), THREAD, NOW + 4);
    assert_eq!(stop.expect("stop exception").action_id, "stop");
    let (state, next) = next_eligible_action(state, THREAD, NOW + 4);
    assert_eq!(next.expect("stop passes pending steer").action_id, "stop");
    let state = claim_ok(state, "stop", WORKER, NOW + 4);
    let (state, result) = record_success(state, "stop", WORKER, NOW + 5);
    result.expect("success");
    let (_state, next) = next_eligible_action(state, THREAD, NOW + 5);
    assert_eq!(next.expect("steer after stop").action_id, "steer");

    // A stop action passes a running steer action of the same thread.
    let state = queue(vec![
        action("steer", STEER_KIND, NOW),
        action("stop", STOP_KIND, NOW + 1),
    ]);
    let state = claim_ok(state, "steer", WORKER, NOW + 2);
    let (_state, stop) = stop_exception(state.clone(), THREAD, NOW + 3);
    assert_eq!(stop.expect("stop passes running steer").action_id, "stop");
    let (_state, next) = next_eligible_action(state.clone(), THREAD, NOW + 3);
    assert_eq!(next.expect("stop while steer runs").action_id, "stop");
    let (_state, result) = claim(state, "stop", OTHER_WORKER, NOW + 3);
    result.expect("claim stop while steer runs");

    // Queue a stop action in its retry delay, then a ready steer action after it.
    let state = queue(vec![
        action("stop", STOP_KIND, NOW),
        action("steer", STEER_KIND, NOW + 1),
    ]);
    let state = claim_ok(state, "stop", WORKER, NOW + 2);
    let (state, result) = record_failure(state, "stop", WORKER, "retry", NOW + 2);
    result.expect("failure");
    let stop = state.action("stop").expect("stop action").clone();
    assert_eq!(stop.status, ActionStatus::Pending);
    assert_eq!(stop.available_at_ms, NOW + 2 + retry_delay_ms(1));
    let (_state, next) = next_eligible_action(state.clone(), THREAD, NOW + 3);
    assert_eq!(next, None);
    let (_state, next) = next_eligible_action(state, THREAD, stop.available_at_ms);
    assert_eq!(next.expect("stop after delay").action_id, "stop");
}

#[test]
fn b22_b23_b105_stop_release_and_emergency_stop_pass_a_running_start() {
    let state_kinds = kinds()
        .with_start_override(STOP_KIND)
        .with_start_override(RELEASE_KIND)
        .with_start_override(EMERGENCY_STOP_KIND)
        .with_stop(RELEASE_KIND)
        .with_stop(EMERGENCY_STOP_KIND);
    for (action_id, kind) in [
        ("stop", STOP_KIND),
        ("release", RELEASE_KIND),
        ("emergency", EMERGENCY_STOP_KIND),
    ] {
        let state = ActionQueue::with_actions(
            state_kinds.clone(),
            vec![
                action("start", START_RUN_KIND, NOW),
                action(action_id, kind, NOW + 1),
            ],
        );
        let state = claim_ok(state, "start", WORKER, NOW + 2);
        let (state, next) = next_eligible_action(state, THREAD, NOW + 3);
        assert_eq!(next.expect("override action").action_id, action_id);
        let (_state, result) = claim(state, action_id, OTHER_WORKER, NOW + 3);
        result.expect("claim override action");
    }
    let ordinary_state = ActionQueue::with_actions(
        state_kinds,
        vec![
            action("start", START_RUN_KIND, NOW),
            action("ordinary", ORDINARY_KIND, NOW + 1),
        ],
    );
    let ordinary_state = claim_ok(ordinary_state, "start", WORKER, NOW + 2);
    let (_state, next) = next_eligible_action(ordinary_state, THREAD, NOW + 3);
    assert_eq!(next, None);
}

#[test]
fn b45_emergency_stop_passes_a_running_stop_action() {
    let state_kinds = QueueKinds::default()
        .with_stop(STOP_KIND)
        .with_stop(EMERGENCY_STOP_KIND)
        .with_start_override(EMERGENCY_STOP_KIND)
        .with_abort(EMERGENCY_STOP_KIND);
    let state = ActionQueue::with_actions(
        state_kinds,
        vec![
            action("stop", STOP_KIND, NOW),
            action("emergency", EMERGENCY_STOP_KIND, NOW + 1),
        ],
    );
    let state = claim_ok(state, "stop", WORKER, NOW + 2);
    let (_state, next) = next_eligible_action(state.clone(), THREAD, NOW + 3);
    assert_eq!(
        next.expect("emergency stop passes running stop").action_id,
        "emergency"
    );
    let (_state, result) = claim(state, "emergency", OTHER_WORKER, NOW + 3);
    result.expect("claim emergency stop while stop runs");

    let delayed_stop_kinds = QueueKinds::default()
        .with_stop(STOP_KIND)
        .with_abort(EMERGENCY_STOP_KIND);
    let state = ActionQueue::with_actions(
        delayed_stop_kinds,
        vec![
            action("stop", STOP_KIND, NOW),
            action("emergency", EMERGENCY_STOP_KIND, NOW + 50),
        ],
    );
    let (state, result) = claim(state, "stop", WORKER, NOW + 2);
    result.expect("claim stop");
    let (state, result) = record_failure(state, "stop", WORKER, "retry", NOW + 2);
    result.expect("fail stop");
    let (_state, next) = next_eligible_action(state, THREAD, NOW + 50);
    assert_eq!(
        next.expect("emergency stop passes delayed stop").action_id,
        "emergency"
    );
}

#[test]
fn a11_b24_claim_sets_owner_and_raises_attempt_count() {
    let state = queue(vec![action("a1", ORDINARY_KIND, NOW)]);
    let (state, result) = claim(state, "a1", WORKER, NOW + 10);
    result.expect("claim");
    let claimed = state.action("a1").expect("claimed action");
    assert_eq!(claimed.status, ActionStatus::Running);
    assert_eq!(claimed.owner.as_deref(), Some(WORKER));
    assert_eq!(claimed.attempt_count, 1);
    assert_eq!(claimed.updated_at_ms, NOW + 10);

    let (state, result) = claim(state, "a1", WORKER, NOW + 11);
    assert_eq!(
        result,
        Err(ActionQueueError::InvalidStatus {
            action_id: "a1".to_string(),
            status: ActionStatus::Running,
        })
    );
    assert_eq!(state.action("a1").expect("action").attempt_count, 1);

    let state = queue(vec![action("a1", ORDINARY_KIND, NOW + 100)]);
    let (state, result) = claim(state, "a1", WORKER, NOW);
    assert!(matches!(
        result,
        Err(ActionQueueError::NotYetAvailable { .. })
    ));
    assert_eq!(
        state.action("a1").expect("action").status,
        ActionStatus::Pending
    );

    let state = queue(vec![
        action("a1", ORDINARY_KIND, NOW),
        action("a2", ORDINARY_KIND, NOW + 1),
    ]);
    let state = claim_ok(state, "a1", WORKER, NOW + 2);
    let (state, result) = claim(state, "a2", OTHER_WORKER, NOW + 3);
    assert_eq!(
        result,
        Err(ActionQueueError::ThreadBusy {
            thread_id: THREAD.to_string(),
        })
    );
    assert_eq!(
        state.action("a2").expect("action").status,
        ActionStatus::Pending
    );
}

#[test]
fn a11_b25_e11_lost_owner_outcome_is_refused_and_state_is_kept() {
    let state = queue(vec![action("a1", ORDINARY_KIND, NOW)]);
    let state = claim_ok(state, "a1", WORKER, NOW + 1);
    let (same_state, result) = record_success(state.clone(), "a1", OTHER_WORKER, NOW + 2);
    assert!(matches!(result, Err(ActionQueueError::NotOwner { .. })));
    assert_eq!(same_state, state);
    let (same_state, result) = record_failure(state.clone(), "a1", OTHER_WORKER, "boom", NOW + 2);
    assert!(matches!(result, Err(ActionQueueError::NotOwner { .. })));
    assert_eq!(same_state, state);

    let (state, result) = record_success(state, "a1", WORKER, NOW + 3);
    result.expect("owner outcome");
    assert_eq!(
        state.action("a1").expect("action").status,
        ActionStatus::Succeeded
    );
    let (same_state, result) = record_success(state.clone(), "a1", WORKER, NOW + 4);
    assert!(matches!(result, Err(ActionQueueError::NotOwner { .. })));
    assert_eq!(same_state, state);
}

#[test]
fn a11_b26_b27_retry_delay_grows_and_ordinary_action_fails_after_five_attempts() {
    assert_eq!(retry_delay_ms(1), RETRY_BASE_DELAY_MS);
    assert_eq!(retry_delay_ms(2), RETRY_BASE_DELAY_MS * 2);
    assert_eq!(retry_delay_ms(3), RETRY_BASE_DELAY_MS * 4);
    assert_eq!(retry_delay_ms(8), 12_800);
    assert_eq!(retry_delay_ms(9), 25_600);
    assert_eq!(retry_delay_ms(10), RETRY_MAX_DELAY_MS);
    assert_eq!(retry_delay_ms(100), RETRY_MAX_DELAY_MS);

    let mut state = queue(vec![
        action("a1", ORDINARY_KIND, NOW),
        action("a2", ORDINARY_KIND, NOW + 1),
    ]);
    let mut now = NOW + 10;
    for attempt in 1..=MAX_ACTION_ATTEMPTS {
        let (claimed, result) = claim(state, "a1", WORKER, now);
        result.expect("claim");
        assert_eq!(claimed.action("a1").expect("action").attempt_count, attempt);
        let (failed, result) = record_failure(claimed, "a1", WORKER, "retry error", now);
        result.expect("failure");
        let stored = failed.action("a1").expect("action");
        assert_eq!(stored.last_error.as_deref(), Some("retry error"));
        assert_eq!(stored.owner, None);
        if attempt < MAX_ACTION_ATTEMPTS {
            assert_eq!(stored.status, ActionStatus::Pending);
            let expected_delay = retry_delay_ms(attempt);
            assert_eq!(stored.available_at_ms, now + expected_delay);
            let (_waited, next) = next_eligible_action(failed.clone(), THREAD, now);
            assert_eq!(next, None);
            let (_waited, next) =
                next_eligible_action(failed.clone(), THREAD, now + expected_delay - 1);
            assert_eq!(next, None);
            let (_waited, next) =
                next_eligible_action(failed.clone(), THREAD, now + expected_delay);
            assert_eq!(next.expect("eligible").action_id, "a1");
            state = failed;
            now += expected_delay;
        } else {
            assert_eq!(stored.status, ActionStatus::Failed);
            assert_eq!(stored.completed_at_ms, Some(now));
            let (_failed, next) = next_eligible_action(failed.clone(), THREAD, now);
            assert_eq!(next.expect("later action").action_id, "a2");
            state = failed;
        }
    }
    assert!(state.action("a1").is_some());
}

#[test]
fn a11_b36_start_run_action_retries_past_five_attempts() {
    let mut state = queue(vec![action("run", START_RUN_KIND, NOW)]);
    let attempts = MAX_ACTION_ATTEMPTS + 2;
    let mut now = NOW + 1;
    for attempt in 1..=attempts {
        let (claimed, result) = claim(state, "run", WORKER, now);
        result.expect("claim");
        assert_eq!(
            claimed.action("run").expect("action").attempt_count,
            attempt
        );
        let (failed, result) = record_failure(claimed, "run", WORKER, "start failed", now);
        result.expect("failure");
        let stored = failed.action("run").expect("action");
        assert_eq!(stored.status, ActionStatus::Pending);
        assert_eq!(stored.attempt_count, attempt);
        let delay = retry_delay_ms(attempt);
        assert_eq!(stored.available_at_ms, now + delay);
        state = failed;
        now += delay;
    }
    assert_eq!(
        state.action("run").expect("action").status,
        ActionStatus::Pending
    );
}

#[test]
fn a12_b28_cancel_pending_and_running_actions_with_reason() {
    let state = queue(vec![
        action("pending", ORDINARY_KIND, NOW),
        action("running", ORDINARY_KIND, NOW + 1),
    ]);
    let (state, result) = claim(state, "running", WORKER, NOW + 2);
    result.expect("claim");
    let (state, result) = cancel_action(state, "pending", "user cancelled", NOW + 3);
    result.expect("cancel pending");
    let stored = state.action("pending").expect("pending");
    assert_eq!(stored.status, ActionStatus::Cancelled);
    assert_eq!(stored.last_error.as_deref(), Some("user cancelled"));
    assert_eq!(stored.owner, None);
    assert_eq!(stored.completed_at_ms, Some(NOW + 3));

    let (state, result) = cancel_action(state, "running", "stop requested", NOW + 4);
    result.expect("cancel running");
    let stored = state.action("running").expect("running");
    assert_eq!(stored.status, ActionStatus::Cancelled);
    assert_eq!(stored.owner, None);
    assert_eq!(stored.last_error.as_deref(), Some("stop requested"));
    let (same_state, next) = next_eligible_action(state.clone(), THREAD, NOW + 5);
    assert_eq!(next, None);
    assert_eq!(same_state, state);
    let (same_state, result) = cancel_action(state.clone(), "running", "again", NOW + 6);
    assert!(matches!(
        result,
        Err(ActionQueueError::InvalidStatus { .. })
    ));
    assert_eq!(same_state, state);
}

#[test]
fn a13_b29_b30_e9_startup_recovery_requeues_repeatable_and_cancels_process_bound() {
    let mut pending_bound = action("pending-bound", PROCESS_BOUND_KIND, NOW);
    pending_bound.status = ActionStatus::Pending;
    let mut running_repeatable = action("running-repeatable", ORDINARY_KIND, NOW);
    running_repeatable.status = ActionStatus::Running;
    running_repeatable.owner = Some(WORKER.to_string());
    running_repeatable.attempt_count = 2;
    let mut running_bound = action("running-bound", PROCESS_BOUND_KIND, NOW);
    running_bound.status = ActionStatus::Running;
    running_bound.owner = Some(WORKER.to_string());
    let mut pending_repeatable = action("pending-repeatable", ORDINARY_KIND, NOW);
    pending_repeatable.status = ActionStatus::Pending;

    let state = queue(vec![
        pending_bound,
        running_repeatable,
        running_bound,
        pending_repeatable,
    ]);
    let recovered = startup_recovery(state, NOW + 50);
    let pending_bound = recovered.action("pending-bound").expect("pending-bound");
    assert_eq!(pending_bound.status, ActionStatus::Cancelled);
    assert_eq!(pending_bound.owner, None);
    assert_eq!(
        pending_bound.last_error.as_deref(),
        Some(PROCESS_ENDED_REASON)
    );
    assert_eq!(pending_bound.completed_at_ms, Some(NOW + 50));
    let repeatable = recovered.action("running-repeatable").expect("repeatable");
    assert_eq!(repeatable.status, ActionStatus::Pending);
    assert_eq!(repeatable.owner, None);
    assert_eq!(repeatable.attempt_count, 2);
    assert_eq!(repeatable.completed_at_ms, None);
    assert_eq!(repeatable.updated_at_ms, NOW + 50);
    let running_bound = recovered.action("running-bound").expect("running-bound");
    assert_eq!(running_bound.status, ActionStatus::Cancelled);
    assert_eq!(running_bound.owner, None);
    assert_eq!(
        running_bound.last_error.as_deref(),
        Some(PROCESS_ENDED_REASON)
    );
    let pending_repeatable = recovered
        .action("pending-repeatable")
        .expect("pending-repeatable");
    assert_eq!(pending_repeatable.status, ActionStatus::Pending);
    assert_eq!(pending_repeatable.owner, None);
}

#[test]
fn b29_b30_b105_startup_recovery_cancels_begun_start_and_keeps_pending_start() {
    let mut pending_start = action("pending-start", START_RUN_KIND, NOW);
    pending_start.status = ActionStatus::Pending;
    let mut running_start = action("running-start", START_RUN_KIND, NOW);
    running_start.status = ActionStatus::Running;
    running_start.owner = Some(WORKER.to_string());
    running_start.attempt_count = 1;
    let state = queue(vec![pending_start, running_start]);
    let recovered = startup_recovery(state, NOW + 50);
    let pending = recovered.action("pending-start").expect("pending start");
    assert_eq!(pending.status, ActionStatus::Pending);
    assert_eq!(pending.owner, None);
    let running = recovered.action("running-start").expect("running start");
    assert_eq!(running.status, ActionStatus::Cancelled);
    assert_eq!(running.owner, None);
    assert_eq!(running.last_error.as_deref(), Some(PROCESS_ENDED_REASON));
    assert_eq!(running.completed_at_ms, Some(NOW + 50));
}

#[test]
fn a14_b31_e10_unknown_kind_becomes_failed_and_blocks_no_later_action() {
    let state = queue(vec![
        action("unknown", "test.unknown", NOW),
        action("next", ORDINARY_KIND, NOW + 1),
    ]);
    let (state, result) = fail_unknown_kind(state, "unknown", "unknown action kind", NOW + 2);
    result.expect("fail unknown");
    let stored = state.action("unknown").expect("unknown");
    assert_eq!(stored.status, ActionStatus::Failed);
    assert_eq!(stored.last_error.as_deref(), Some("unknown action kind"));
    assert_eq!(stored.completed_at_ms, Some(NOW + 2));
    let (_state, next) = next_eligible_action(state, THREAD, NOW + 3);
    assert_eq!(next.expect("next action").action_id, "next");
}

#[test]
fn queue_errors_are_values_and_missing_action_keeps_state() {
    let state = queue(vec![action("a1", ORDINARY_KIND, NOW)]);
    let (same_state, result) = claim(state.clone(), "missing", WORKER, NOW);
    assert_eq!(
        result,
        Err(ActionQueueError::ActionNotFound {
            action_id: "missing".to_string(),
        })
    );
    assert_eq!(same_state, state);
    let (same_state, result) = record_success(state.clone(), "missing", WORKER, NOW);
    assert!(matches!(
        result,
        Err(ActionQueueError::ActionNotFound { .. })
    ));
    assert_eq!(same_state, state);
}
