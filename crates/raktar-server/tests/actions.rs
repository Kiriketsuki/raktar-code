mod common;

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{QUIET_WAIT, TempHome, WAIT_TIMEOUT};
use raktar_core::{PROCESS_ENDED_REASON, QueuedAction, STEER_ACTION_KIND, retry_delay_ms};
use raktar_server::command_task::CommandSystem;
use raktar_server::follow_up_task::{ActionExecutor, FollowUpConfig, UNKNOWN_ACTION_KIND_ERROR};
use raktar_server::state_home;
use raktar_server::test_actions::{
    TEST_FAIL_KIND, TEST_PROCESS_BOUND_KIND, TEST_READABLE_KINDS, TEST_REPEATABLE_KIND,
    TEST_START_RUN_KIND, TEST_STEER_KIND, TEST_STOP_KIND, TEST_SUCCEED_KIND, TestActionExecutor,
    test_queue_kinds,
};
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::{ActionRecord, ActionStatus, CommandStatus, CommitRequest, Store, TargetKind};
use tokio::sync::Notify;

static NEXT_COMMAND: AtomicU64 = AtomicU64::new(0);
const POLL_INTERVAL: Duration = Duration::from_millis(5);
const STEER_FAIL_ERROR: &str = "steer failed";

struct TestClock {
    millis: AtomicI64,
}

impl TestClock {
    fn new(millis: i64) -> Arc<Self> {
        Arc::new(Self {
            millis: AtomicI64::new(millis),
        })
    }

    fn set(&self, millis: i64) {
        self.millis.store(millis, Ordering::SeqCst);
    }
}

impl Clock for TestClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        let unix_millis = self.millis.load(Ordering::SeqCst);
        Ok(ServerTime {
            unix_seconds: unix_millis / 1_000,
            unix_millis,
            timestamp: "2026-01-01T00:00:00Z".to_string(),
        })
    }
}

struct RecordingExecutor {
    records: Mutex<Vec<String>>,
}

impl RecordingExecutor {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            records: Mutex::new(Vec::new()),
        })
    }

    fn records(&self) -> Vec<String> {
        self.records.lock().expect("records lock").clone()
    }
}

impl ActionExecutor for RecordingExecutor {
    fn can_run(&self, kind: &str) -> bool {
        TEST_READABLE_KINDS.contains(&kind)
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

struct BlockingExecutor {
    entered: Arc<Notify>,
    release: Arc<Notify>,
    records: Mutex<Vec<String>>,
}

impl BlockingExecutor {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            entered: Arc::new(Notify::new()),
            release: Arc::new(Notify::new()),
            records: Mutex::new(Vec::new()),
        })
    }
}

impl ActionExecutor for BlockingExecutor {
    fn can_run(&self, kind: &str) -> bool {
        TEST_READABLE_KINDS.contains(&kind)
    }

    fn execute<'a>(
        &'a self,
        action: &'a QueuedAction,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        self.records
            .lock()
            .expect("records lock")
            .push(action.action_id.clone());
        let entered = Arc::clone(&self.entered);
        let release = Arc::clone(&self.release);
        Box::pin(async move {
            entered.notify_one();
            release.notified().await;
            Ok(())
        })
    }
}

fn action_row(
    action_id: &str,
    command_id: &str,
    thread_id: &str,
    kind: &str,
    created_at: i64,
    available_at: i64,
) -> ActionRecord {
    ActionRecord {
        action_id: action_id.to_string(),
        command_id: command_id.to_string(),
        thread_id: thread_id.to_string(),
        kind: kind.to_string(),
        request_body: "rkm1 1 (\"body\":{})".to_string(),
        status: ActionStatus::Pending,
        attempt_count: 0,
        available_at,
        owner: None,
        created_at,
        updated_at: created_at,
        completed_at: None,
        last_error: None,
    }
}

fn commit_action(home: &TempHome, command_id: &str, action: ActionRecord) {
    let thread_id = action.thread_id.clone();
    let created_at = action.created_at;
    let request = CommitRequest {
        command_id: command_id.to_string(),
        target_kind: TargetKind::Thread,
        target: thread_id.clone(),
        target_stream: thread_id,
        command_name: "test.queue_action".to_string(),
        accepted_at: created_at,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: Vec::new(),
        read_model_changes: Vec::new(),
        queued_actions: vec![action],
    };
    let mut store = Store::open(state_home::database_path(&home.path)).expect("open store");
    store.commit(request).expect("commit action");
}

fn commit_actions(home: &TempHome, actions: Vec<ActionRecord>) {
    let Some(first) = actions.first() else {
        panic!("needs one action");
    };
    let command_id = format!(
        "queue-{}-{}",
        first.action_id,
        NEXT_COMMAND.fetch_add(1, Ordering::Relaxed)
    );
    commit_many(home, &command_id, actions);
}

fn commit_many(home: &TempHome, command_id: &str, actions: Vec<ActionRecord>) {
    let Some(first) = actions.first() else {
        panic!("needs one action");
    };
    let thread_id = first.thread_id.clone();
    let created_at = first.created_at;
    let request = CommitRequest {
        command_id: command_id.to_string(),
        target_kind: TargetKind::Thread,
        target: thread_id.clone(),
        target_stream: thread_id,
        command_name: "test.queue_actions".to_string(),
        accepted_at: created_at,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: Vec::new(),
        read_model_changes: Vec::new(),
        queued_actions: actions,
    };
    let mut store = Store::open(state_home::database_path(&home.path)).expect("open store");
    store.commit(request).expect("commit actions");
}

fn seed_running_action(home: &TempHome, action: &ActionRecord) {
    commit_action(home, &format!("seed-{}", action.action_id), action.clone());
    let mut store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let mut running = action.clone();
    running.status = ActionStatus::Running;
    running.owner = Some("old-worker".to_string());
    running.attempt_count = action.attempt_count.max(1);
    store.save_action(&running).expect("save running action");
}

fn start_system(
    home: &TempHome,
    clock: Arc<dyn Clock>,
    executor: Arc<dyn ActionExecutor>,
    owner_id: &str,
) -> CommandSystem {
    let identity = raktar_server::identity::load_or_create_environment_identity(&home.path)
        .expect("load identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let config = FollowUpConfig {
        clock,
        executor,
        kinds: test_queue_kinds(),
        owner_id: owner_id.to_string(),
    };
    CommandSystem::start_with_follow_up(store, identity, config).expect("start command system")
}

fn read_store(home: &TempHome) -> Store {
    Store::open(state_home::database_path(&home.path)).expect("open read store")
}

async fn wait_action<F>(store: &Store, action_id: &str, predicate: F) -> ActionRecord
where
    F: Fn(&ActionRecord) -> bool,
{
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        if let Some(row) = store.action(action_id).expect("read action")
            && predicate(&row)
        {
            return row;
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("timed out waiting for action {action_id}");
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

fn assert_cancelled(row: &ActionRecord, reason: &str, completed_at: i64, attempts: i64) {
    assert_eq!(row.owner, None);
    assert_eq!(row.last_error.as_deref(), Some(reason));
    assert_eq!(row.completed_at, Some(completed_at));
    assert_eq!(row.attempt_count, attempts);
}

fn seed_recovery_actions(home: &TempHome) {
    commit_action(
        home,
        "cmd-1",
        action_row(
            "pending-bound",
            "cmd-1",
            "t1",
            TEST_PROCESS_BOUND_KIND,
            1_000,
            1_000,
        ),
    );
    let mut running_repeatable = action_row(
        "running-repeatable",
        "cmd-2",
        "t2",
        TEST_REPEATABLE_KIND,
        1_000,
        1_000,
    );
    running_repeatable.attempt_count = 2;
    seed_running_action(home, &running_repeatable);
    let mut running_bound = action_row(
        "running-bound",
        "cmd-3",
        "t3",
        TEST_PROCESS_BOUND_KIND,
        1_000,
        1_000,
    );
    running_bound.attempt_count = 1;
    seed_running_action(home, &running_bound);
}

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
    let mut now = 1_000;
    for attempt in 1..=6 {
        let row = wait_action(&store, "run", |row| {
            row.status == ActionStatus::Pending && row.attempt_count == attempt
        })
        .await;
        assert_eq!(row.owner, None);
        assert_eq!(row.last_error.as_deref(), Some("test.start_run failed"));
        let delay = retry_delay_ms(u64::try_from(attempt).expect("attempt"));
        assert_eq!(row.available_at, now + delay);
        if attempt < 6 {
            now = row.available_at;
            clock.set(now);
            handle.wake().expect("wake");
        }
    }
    let final_row = store.action("run").expect("read action").expect("action");
    assert_eq!(final_row.status, ActionStatus::Pending);
    assert_eq!(final_row.attempt_count, 6);
    assert_eq!(final_row.completed_at, None);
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

async fn assert_retries_past_five(
    store: &Store,
    clock: &TestClock,
    handle: &raktar_server::follow_up_task::FollowUpHandle,
    action_id: &str,
    expected_error: &str,
) {
    let mut now = 1_000;
    for attempt in 1..=6 {
        let row = wait_action(store, action_id, |row| {
            row.status == ActionStatus::Pending && row.attempt_count == attempt
        })
        .await;
        assert_eq!(row.owner, None);
        assert_eq!(row.last_error.as_deref(), Some(expected_error));
        let delay = retry_delay_ms(u64::try_from(attempt).expect("attempt"));
        assert_eq!(row.available_at, now + delay);
        if attempt < 6 {
            now = row.available_at;
            clock.set(now);
            handle.wake().expect("wake");
        }
    }
    let final_row = store
        .action(action_id)
        .expect("read action")
        .expect("action");
    assert_eq!(final_row.status, ActionStatus::Pending);
    assert_eq!(final_row.attempt_count, 6);
    assert_eq!(final_row.completed_at, None);
}
