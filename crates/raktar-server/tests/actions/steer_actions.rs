use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use crate::common::{TempHome, WAIT_TIMEOUT};
use raktar_core::{
    PROCESS_ENDED_REASON, QueueKinds, QueuedAction, STEER_ACTION_KIND, STOP_ACTION_KIND,
};
use raktar_server::follow_up_task::ActionExecutor;
use raktar_server::test_actions::{TEST_SUCCEED_KIND, TestActionExecutor};
use raktar_store::ActionStatus;

use super::support::{
    TestClock, action_row, assert_cancelled, assert_retries_past_five, commit_action, read_store,
    seed_running_action, start_system, start_system_with_kinds, wait_action,
};

const STEER_FAIL_ERROR: &str = "steer failed";

struct FailingSteerExecutor;

impl ActionExecutor for FailingSteerExecutor {
    fn can_run(&self, kind: &str) -> bool {
        kind == STEER_ACTION_KIND
    }

    fn execute<'a>(
        &'a self,
        _action: &'a QueuedAction,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async { Err(STEER_FAIL_ERROR.to_string()) })
    }
}

struct RealSteerAndStopExecutor {
    records: Mutex<Vec<String>>,
}

impl RealSteerAndStopExecutor {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            records: Mutex::new(Vec::new()),
        })
    }

    fn records(&self) -> Vec<String> {
        self.records.lock().expect("records lock").clone()
    }
}

impl ActionExecutor for RealSteerAndStopExecutor {
    fn can_run(&self, kind: &str) -> bool {
        matches!(
            kind,
            STOP_ACTION_KIND | STEER_ACTION_KIND | TEST_SUCCEED_KIND
        )
    }

    fn execute<'a>(
        &'a self,
        action: &'a QueuedAction,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        self.records
            .lock()
            .expect("records lock")
            .push(action.action_id.clone());
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn a10_b23_real_stop_action_runs_ahead_of_real_pending_steer() {
    let home = TempHome::new("actions-a10-b23-real");
    let executor = RealSteerAndStopExecutor::new();
    // Use default QueueKinds so only production wiring classifies stop and steer.
    let mut system = start_system_with_kinds(
        &home,
        TestClock::new(2_000),
        executor.clone(),
        QueueKinds::default(),
        "worker-a10-b23-real",
    );
    let cmd_handle = system.handle();
    // Steer is oldest, so stop runs first only when steer is wired in production.
    let actions = vec![
        action_row("steer", "cmd-steer", "t1", STEER_ACTION_KIND, 1_000, 1_000),
        action_row("stop", "cmd-stop", "t1", STOP_ACTION_KIND, 1_001, 1_001),
        action_row("other", "cmd-other", "t1", TEST_SUCCEED_KIND, 1_002, 1_002),
    ];
    tokio::time::timeout(
        WAIT_TIMEOUT,
        cmd_handle.commit_test_action_batch("cmd-real-steer-stop", "t1", actions),
    )
    .await
    .expect("commit timeout")
    .expect("commit real steer and stop batch");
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
async fn b30_b34_startup_cancels_pending_and_running_turn_steer_actions() {
    let home = TempHome::new("actions-b30-b34");
    commit_action(
        &home,
        "cmd-pending-steer",
        action_row(
            "pending-steer",
            "cmd-pending-steer",
            "t1",
            STEER_ACTION_KIND,
            1_000,
            1_000,
        ),
    );
    let mut running_steer = action_row(
        "running-steer",
        "cmd-running-steer",
        "t2",
        STEER_ACTION_KIND,
        1_000,
        1_000,
    );
    running_steer.attempt_count = 1;
    seed_running_action(&home, &running_steer);
    let mut system = start_system(
        &home,
        TestClock::new(5_000),
        Arc::new(TestActionExecutor),
        "new-worker",
    );
    let store = read_store(&home);
    let pending = wait_action(&store, "pending-steer", |row| {
        row.status == ActionStatus::Cancelled
    })
    .await;
    assert_cancelled(&pending, PROCESS_ENDED_REASON, 5_000, 0);
    let running = wait_action(&store, "running-steer", |row| {
        row.status == ActionStatus::Cancelled
    })
    .await;
    assert_cancelled(&running, PROCESS_ENDED_REASON, 5_000, 1);
    system.shutdown().await;
}

#[tokio::test]
async fn b36_turn_steer_action_retries_past_five_attempts() {
    let home = TempHome::new("actions-b36-steer");
    let clock = TestClock::new(1_000);
    let mut system = start_system(
        &home,
        clock.clone(),
        Arc::new(FailingSteerExecutor),
        "worker-b36",
    );
    let cmd_handle = system.handle();
    let steer = action_row(
        "steer-retry",
        "cmd-steer-retry",
        "t1",
        STEER_ACTION_KIND,
        1_000,
        1_000,
    );
    tokio::time::timeout(
        WAIT_TIMEOUT,
        cmd_handle.commit_test_action_batch("cmd-steer-retry", "t1", vec![steer]),
    )
    .await
    .expect("commit timeout")
    .expect("commit steer action");
    let handle = system.follow_up_handle();
    let store = read_store(&home);
    assert_retries_past_five(&store, &clock, &handle, "steer-retry", STEER_FAIL_ERROR).await;
    system.shutdown().await;
}
