use std::sync::Arc;

use crate::common::{QUIET_WAIT, TempHome, WAIT_TIMEOUT};
use raktar_core::{PROCESS_ENDED_REASON, retry_delay_ms};
use raktar_server::follow_up_task::UNKNOWN_ACTION_KIND_ERROR;
use raktar_server::test_actions::{
    TEST_FAIL_KIND, TEST_REPEATABLE_KIND, TEST_START_RUN_KIND, TEST_STEER_KIND, TEST_STOP_KIND,
    TEST_SUCCEED_KIND, TestActionExecutor,
};
use raktar_store::ActionStatus;

use super::support::{
    BlockingExecutor, RecordingExecutor, TestClock, action_row, assert_cancelled,
    assert_retries_past_five, commit_action, commit_actions, read_store, seed_recovery_actions,
    start_system, wait_action,
};

#[tokio::test]
async fn a9_duplicate_action_id_is_ignored_and_fields_survive_restart() {
    let home = TempHome::new("actions-a9");
    let mut original = action_row("act-1", "cmd-1", "t1", TEST_SUCCEED_KIND, 1_000, 10_000_000);
    original.request_body = "rkm1 1 {\"key\":\"value\"}".to_string();
    commit_action(&home, "cmd-1", original.clone());
    let duplicate = action_row("act-1", "cmd-2", "t2", TEST_FAIL_KIND, 2_000, 2_000);
    commit_action(&home, "cmd-2", duplicate);

    {
        let mut system = start_system(
            &home,
            TestClock::new(1_000),
            Arc::new(TestActionExecutor),
            "worker-a9",
        );
        tokio::time::sleep(QUIET_WAIT).await;
        system.shutdown().await;
    }
    {
        let mut system = start_system(
            &home,
            TestClock::new(1_000),
            Arc::new(TestActionExecutor),
            "worker-a9-restart",
        );
        tokio::time::sleep(QUIET_WAIT).await;
        let store = read_store(&home);
        let rows = store.actions().expect("actions");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0], original);
        system.shutdown().await;
    }
}

#[tokio::test]
async fn a9_committed_batch_after_startup_is_claimed_and_completed() {
    let home = TempHome::new("actions-after-startup");
    let executor = RecordingExecutor::new();
    let mut system = start_system(
        &home,
        TestClock::new(2_000),
        executor.clone(),
        "worker-after-startup",
    );
    let handle = system.handle();
    let action = action_row("late", "cmd-late", "t1", TEST_SUCCEED_KIND, 1_000, 1_000);
    let result = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.commit_test_action_batch("cmd-late", "t1", vec![action]),
    )
    .await
    .expect("commit timeout")
    .expect("commit batch");
    assert_eq!(result.queued_actions.len(), 1);
    let store = read_store(&home);
    let row = wait_action(&store, "late", |row| row.status == ActionStatus::Succeeded).await;
    assert_eq!(row.attempt_count, 1);
    assert_eq!(row.completed_at, Some(2_000));
    assert_eq!(executor.records(), vec!["late".to_string()]);
    system.shutdown().await;
}

#[tokio::test]
async fn a10_stop_action_runs_ahead_of_pending_steer() {
    let home = TempHome::new("actions-a10");
    let actions = vec![
        action_row("steer", "cmd-steer", "t1", TEST_STEER_KIND, 1_000, 1_000),
        action_row("stop", "cmd-stop", "t1", TEST_STOP_KIND, 1_001, 1_001),
        action_row("other", "cmd-other", "t1", TEST_SUCCEED_KIND, 1_002, 1_002),
    ];
    commit_actions(&home, actions);
    let executor = RecordingExecutor::new();
    let mut system = start_system(&home, TestClock::new(2_000), executor.clone(), "worker-a10");
    let store = read_store(&home);
    for action_id in ["stop", "steer", "other"] {
        let row = wait_action(&store, action_id, |row| {
            row.status == ActionStatus::Succeeded
        })
        .await;
        assert_eq!(row.attempt_count, 1);
    }
    assert_eq!(
        executor.records(),
        vec!["stop".to_string(), "steer".to_string(), "other".to_string()]
    );
    system.shutdown().await;
}

#[tokio::test]
async fn a11_ordinary_action_fails_five_times_then_next_action_runs() {
    let home = TempHome::new("actions-a11");
    let actions = vec![
        action_row("fail", "cmd-fail", "t1", TEST_FAIL_KIND, 1_000, 1_000),
        action_row("next", "cmd-next", "t1", TEST_SUCCEED_KIND, 1_001, 1_001),
    ];
    commit_actions(&home, actions);
    let clock = TestClock::new(1_000);
    let mut system = start_system(
        &home,
        clock.clone(),
        Arc::new(TestActionExecutor),
        "worker-a11",
    );
    let handle = system.follow_up_handle();
    let store = read_store(&home);
    let mut now = 1_000;
    for attempt in 1..=4 {
        let row = wait_action(&store, "fail", |row| {
            row.status == ActionStatus::Pending && row.attempt_count == attempt
        })
        .await;
        assert_eq!(row.owner, None);
        assert_eq!(row.last_error.as_deref(), Some("test.fail failed"));
        let delay = retry_delay_ms(u64::try_from(attempt).expect("attempt"));
        assert_eq!(row.available_at, now + delay);
        now = row.available_at;
        clock.set(now);
        handle.wake().expect("wake");
    }
    let fifth = wait_action(&store, "fail", |row| {
        row.status == ActionStatus::Failed && row.attempt_count == 5
    })
    .await;
    assert_eq!(fifth.owner, None);
    assert_eq!(fifth.last_error.as_deref(), Some("test.fail failed"));
    assert_eq!(fifth.completed_at, Some(now));
    let next = wait_action(&store, "next", |row| row.status == ActionStatus::Succeeded).await;
    assert_eq!(next.attempt_count, 1);
    assert_eq!(next.completed_at, Some(now));
    system.shutdown().await;
}

#[tokio::test]
async fn a11_start_run_action_retries_past_five_attempts() {
    let home = TempHome::new("actions-a11-run");
    commit_action(
        &home,
        "cmd-run",
        action_row("run", "cmd-run", "t1", TEST_START_RUN_KIND, 1_000, 1_000),
    );
    let clock = TestClock::new(1_000);
    let mut system = start_system(
        &home,
        clock.clone(),
        Arc::new(TestActionExecutor),
        "worker-a11-run",
    );
    let handle = system.follow_up_handle();
    let store = read_store(&home);
    assert_retries_past_five(&store, &clock, &handle, "run", "test.start_run failed").await;
    system.shutdown().await;
}

#[tokio::test]
async fn a12_cancel_running_action_with_reason() {
    let home = TempHome::new("actions-a12");
    commit_action(
        &home,
        "cmd-running",
        action_row(
            "running",
            "cmd-running",
            "t1",
            TEST_REPEATABLE_KIND,
            1_000,
            1_000,
        ),
    );
    let executor = BlockingExecutor::new();
    let mut system = start_system(&home, TestClock::new(1_000), executor.clone(), "worker-a12");
    let handle = system.follow_up_handle();
    let store = read_store(&home);
    wait_action(&store, "running", |row| row.status == ActionStatus::Running).await;
    tokio::time::timeout(WAIT_TIMEOUT, executor.entered.notified())
        .await
        .expect("action execution entered");
    handle
        .cancel("running", "user cancelled")
        .expect("cancel running");
    let running = wait_action(&store, "running", |row| {
        row.status == ActionStatus::Cancelled
    })
    .await;
    assert_cancelled(&running, "user cancelled", 1_000, 1);
    assert_eq!(
        executor.records.lock().expect("records lock").clone(),
        vec!["running".to_string()]
    );
    executor.release.notify_one();
    system.shutdown().await;
}

#[tokio::test]
async fn a12_cancel_pending_action_with_reason() {
    let home = TempHome::new("actions-a12-pending");
    commit_action(
        &home,
        "cmd-pending",
        action_row(
            "pending",
            "cmd-pending",
            "t1",
            TEST_SUCCEED_KIND,
            1_000,
            100_000,
        ),
    );
    let executor = RecordingExecutor::new();
    let mut system = start_system(&home, TestClock::new(1_000), executor.clone(), "worker-a12");
    let handle = system.follow_up_handle();
    handle
        .cancel("pending", "queue removed")
        .expect("cancel pending");
    let store = read_store(&home);
    let pending = wait_action(&store, "pending", |row| {
        row.status == ActionStatus::Cancelled
    })
    .await;
    assert_cancelled(&pending, "queue removed", 1_000, 0);
    assert!(executor.records().is_empty());
    system.shutdown().await;
}

#[tokio::test]
async fn a13_startup_recovery_requeues_and_cancels_process_bound_actions() {
    let home = TempHome::new("actions-a13");
    seed_recovery_actions(&home);
    let mut system = start_system(
        &home,
        TestClock::new(5_000),
        Arc::new(TestActionExecutor),
        "new-worker",
    );
    let store = read_store(&home);
    let pending = wait_action(&store, "pending-bound", |row| {
        row.status == ActionStatus::Cancelled
    })
    .await;
    assert_cancelled(&pending, PROCESS_ENDED_REASON, 5_000, 0);
    let bound = wait_action(&store, "running-bound", |row| {
        row.status == ActionStatus::Cancelled
    })
    .await;
    assert_cancelled(&bound, PROCESS_ENDED_REASON, 5_000, 1);
    let repeatable = wait_action(&store, "running-repeatable", |row| {
        row.status == ActionStatus::Succeeded
    })
    .await;
    assert_eq!(repeatable.attempt_count, 3);
    assert_eq!(repeatable.owner, None);
    assert_eq!(repeatable.completed_at, Some(5_000));
    system.shutdown().await;
}

#[tokio::test]
async fn a14_unknown_action_kind_fails_and_next_action_runs() {
    let home = TempHome::new("actions-a14");
    let actions = vec![
        action_row("unknown", "cmd-unknown", "t1", "test.unknown", 1_000, 1_000),
        action_row("next", "cmd-next", "t1", TEST_SUCCEED_KIND, 1_001, 1_001),
    ];
    commit_actions(&home, actions);
    let executor = RecordingExecutor::new();
    let mut system = start_system(&home, TestClock::new(2_000), executor.clone(), "worker-a14");
    let store = read_store(&home);
    let unknown = wait_action(&store, "unknown", |row| row.status == ActionStatus::Failed).await;
    assert_eq!(unknown.attempt_count, 0);
    assert_eq!(
        unknown.last_error.as_deref(),
        Some(UNKNOWN_ACTION_KIND_ERROR)
    );
    assert_eq!(unknown.completed_at, Some(2_000));
    let next = wait_action(&store, "next", |row| row.status == ActionStatus::Succeeded).await;
    assert_eq!(next.attempt_count, 1);
    assert_eq!(executor.records(), vec!["next".to_string()]);
    system.shutdown().await;
}
