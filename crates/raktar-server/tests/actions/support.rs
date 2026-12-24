use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::common::{TempHome, WAIT_TIMEOUT};
use raktar_core::{QueueKinds, QueuedAction, retry_delay_ms};
use raktar_server::command_task::CommandSystem;
use raktar_server::follow_up_task::{ActionExecutor, FollowUpConfig, FollowUpHandle};
use raktar_server::state_home;
use raktar_server::test_actions::{
    TEST_PROCESS_BOUND_KIND, TEST_READABLE_KINDS, TEST_REPEATABLE_KIND, test_queue_kinds,
};
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::{ActionRecord, ActionStatus, CommandStatus, CommitRequest, Store, TargetKind};
use tokio::sync::Notify;

static NEXT_COMMAND: AtomicU64 = AtomicU64::new(0);
const POLL_INTERVAL: Duration = Duration::from_millis(5);

pub(super) struct TestClock {
    millis: AtomicI64,
}

impl TestClock {
    pub(super) fn new(millis: i64) -> Arc<Self> {
        Arc::new(Self {
            millis: AtomicI64::new(millis),
        })
    }

    pub(super) fn set(&self, millis: i64) {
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

pub(super) struct RecordingExecutor {
    records: Mutex<Vec<String>>,
}

impl RecordingExecutor {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            records: Mutex::new(Vec::new()),
        })
    }

    pub(super) fn records(&self) -> Vec<String> {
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

pub(super) struct BlockingExecutor {
    pub(super) entered: Arc<Notify>,
    pub(super) release: Arc<Notify>,
    pub(super) records: Mutex<Vec<String>>,
}

impl BlockingExecutor {
    pub(super) fn new() -> Arc<Self> {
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

pub(super) fn action_row(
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

pub(super) fn commit_action(home: &TempHome, command_id: &str, action: ActionRecord) {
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

pub(super) fn commit_actions(home: &TempHome, actions: Vec<ActionRecord>) {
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

pub(super) fn seed_running_action(home: &TempHome, action: &ActionRecord) {
    commit_action(home, &format!("seed-{}", action.action_id), action.clone());
    let mut store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let mut running = action.clone();
    running.status = ActionStatus::Running;
    running.owner = Some("old-worker".to_string());
    running.attempt_count = action.attempt_count.max(1);
    store.save_action(&running).expect("save running action");
}

pub(super) fn start_system(
    home: &TempHome,
    clock: Arc<dyn Clock>,
    executor: Arc<dyn ActionExecutor>,
    owner_id: &str,
) -> CommandSystem {
    start_system_with_kinds(home, clock, executor, test_queue_kinds(), owner_id)
}

pub(super) fn start_system_with_kinds(
    home: &TempHome,
    clock: Arc<dyn Clock>,
    executor: Arc<dyn ActionExecutor>,
    kinds: QueueKinds,
    owner_id: &str,
) -> CommandSystem {
    let identity = raktar_server::identity::load_or_create_environment_identity(&home.path)
        .expect("load identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let config = FollowUpConfig {
        clock,
        executor,
        kinds,
        owner_id: owner_id.to_string(),
    };
    CommandSystem::start_with_follow_up(store, identity, config).expect("start command system")
}

pub(super) fn read_store(home: &TempHome) -> Store {
    Store::open(state_home::database_path(&home.path)).expect("open read store")
}

pub(super) async fn wait_action<F>(store: &Store, action_id: &str, predicate: F) -> ActionRecord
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

pub(super) fn assert_cancelled(row: &ActionRecord, reason: &str, completed_at: i64, attempts: i64) {
    assert_eq!(row.owner, None);
    assert_eq!(row.last_error.as_deref(), Some(reason));
    assert_eq!(row.completed_at, Some(completed_at));
    assert_eq!(row.attempt_count, attempts);
}

pub(super) async fn assert_retries_past_five(
    store: &Store,
    clock: &TestClock,
    handle: &FollowUpHandle,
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

pub(super) fn seed_recovery_actions(home: &TempHome) {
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
        "thread-3",
        TEST_PROCESS_BOUND_KIND,
        1_000,
        1_000,
    );
    running_bound.attempt_count = 1;
    seed_running_action(home, &running_bound);
}
