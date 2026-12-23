mod common;

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{TempHome, WAIT_TIMEOUT};
use raktar_core::{
    QueueKinds, QueuedAction, EMERGENCY_STOP_ACTION_KIND, RELEASE_WORKER_ACTION_KIND,
    START_TURN_ACTION_KIND, STOP_ACTION_KIND,
};
use raktar_server::command_task::CommandSystem;
use raktar_server::follow_up_task::{ActionExecutor, FollowUpConfig};
use raktar_server::state_home;
use raktar_server::timestamp::SystemClock;
use raktar_store::{
    ActionRecord, ActionStatus, CommandStatus, CommitRequest, Store, TargetKind,
};
use tokio::sync::Notify;

const THREAD_ID: &str = "thread-1";
const ORDINARY_KIND: &str = "test.ordinary";

struct GatedExecutor {
    entered: Arc<Notify>,
    release: Arc<Notify>,
    order: Arc<Mutex<Vec<String>>>,
}

impl ActionExecutor for GatedExecutor {
    fn can_run(&self, kind: &str) -> bool {
        matches!(
            kind,
            START_TURN_ACTION_KIND
                | STOP_ACTION_KIND
                | RELEASE_WORKER_ACTION_KIND
                | EMERGENCY_STOP_ACTION_KIND
        )
    }

    fn execute<'a>(
        &'a self,
        action: &'a QueuedAction,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        self.order
            .lock()
            .expect("order lock")
            .push(action.action_id.clone());
        if action.kind != START_TURN_ACTION_KIND {
            return Box::pin(async { Ok(()) });
        }
        let entered = Arc::clone(&self.entered);
        let release = Arc::clone(&self.release);
        Box::pin(async move {
            entered.notify_one();
            release.notified().await;
            Ok(())
        })
    }
}

fn action_row(action_id: &str, kind: &str, created_at: i64) -> ActionRecord {
    ActionRecord {
        action_id: action_id.to_string(),
        command_id: format!("cmd-{action_id}"),
        thread_id: THREAD_ID.to_string(),
        kind: kind.to_string(),
        request_body: "rkm1 1 (\"body\":{})".to_string(),
        status: ActionStatus::Pending,
        attempt_count: 0,
        available_at: created_at,
        owner: None,
        created_at,
        updated_at: created_at,
        completed_at: None,
        last_error: None,
    }
}

fn start_system(
    home: &TempHome,
    executor: Arc<GatedExecutor>,
) -> CommandSystem {
    let identity =
        raktar_server::identity::load_or_create_environment_identity(&home.path)
            .expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let kinds = QueueKinds::default()
        .with_stop(STOP_ACTION_KIND)
        .with_start_run(START_TURN_ACTION_KIND);
    let config = FollowUpConfig {
        clock: Arc::new(SystemClock),
        executor,
        kinds,
        owner_id: "start-override".to_string(),
    };
    CommandSystem::start_with_follow_up(store, identity, config).expect("command system")
}

async fn wait_action<F>(home: &TempHome, action_id: &str, mut predicate: F) -> ActionRecord
where
    F: FnMut(&ActionRecord) -> bool,
{
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        let store = Store::open(state_home::database_path(&home.path)).expect("read store");
        if let Some(row) = store.action(action_id).expect("read action")
            && predicate(&row)
        {
            return row;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for action {action_id}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn commit_action(home: &TempHome, command_id: &str, action: ActionRecord) {
    let request = CommitRequest {
        command_id: command_id.to_string(),
        target_kind: TargetKind::Thread,
        target: THREAD_ID.to_string(),
        target_stream: THREAD_ID.to_string(),
        command_name: "test.queue_action".to_string(),
        accepted_at: action.created_at,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: Vec::new(),
        read_model_changes: Vec::new(),
        queued_actions: vec![action],
    };
    let mut store = Store::open(state_home::database_path(&home.path)).expect("store");
    store.commit(request).expect("commit action");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b22_b23_b105_stop_release_and_emergency_stop_run_while_start_waits() {
    let home = TempHome::new("start-override");
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let order = Arc::new(Mutex::new(Vec::new()));
    let executor = Arc::new(GatedExecutor {
        entered: Arc::clone(&entered),
        release: Arc::clone(&release),
        order: Arc::clone(&order),
    });
    let mut system = start_system(&home, Arc::clone(&executor));
    let handle = system.handle();
    let first = commit_and_wait_entered(&home, &handle, &entered).await;
    assert_eq!(first.action_id, "start");

    for (command_id, action_id, kind, created_at) in [
        ("cmd-stop", "stop", STOP_ACTION_KIND, 2_000),
        (
            "cmd-release",
            "release",
            RELEASE_WORKER_ACTION_KIND,
            2_001,
        ),
        (
            "cmd-emergency",
            "emergency",
            EMERGENCY_STOP_ACTION_KIND,
            2_002,
        ),
    ] {
        commit_action(
            &home,
            command_id,
            action_row(action_id, kind, created_at),
        )
        .await;
        wait_action(&home, action_id, |row| {
            row.status == ActionStatus::Succeeded
        })
        .await;
    }
    let recorded = order.lock().expect("order lock").clone();
    assert_eq!(recorded[0], "start");
    for action_id in ["stop", "release", "emergency"] {
        assert!(recorded.iter().any(|entry| entry == action_id));
    }
    {
        let store = Store::open(state_home::database_path(&home.path)).expect("read store");
        let start = store
            .action("start")
            .expect("read start")
            .expect("start row");
        assert_eq!(start.status, ActionStatus::Running);
    }

    commit_action(
        &home,
        "cmd-ordinary",
        action_row("ordinary", ORDINARY_KIND, 2_003),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    {
        let store = Store::open(state_home::database_path(&home.path)).expect("read store");
        let ordinary = store
            .action("ordinary")
            .expect("read ordinary")
            .expect("ordinary row");
        assert_eq!(ordinary.status, ActionStatus::Pending);
    }
    release.notify_one();
    wait_action(&home, "start", |row| {
        row.status == ActionStatus::Succeeded
    })
    .await;
    system.shutdown().await;
}

async fn commit_and_wait_entered(
    home: &TempHome,
    handle: &raktar_server::command_task::CommandHandle,
    entered: &Arc<Notify>,
) -> ActionRecord {
    let action = action_row("start", START_TURN_ACTION_KIND, 1_000);
    let action_id = action.action_id.clone();
    tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.commit_test_action_batch("cmd-start", THREAD_ID, vec![action]),
    )
    .await
    .expect("commit timeout")
    .expect("commit action");
    tokio::time::timeout(WAIT_TIMEOUT, entered.notified())
        .await
        .expect("start action entered");
    wait_action(home, &action_id, |row| {
        row.status == ActionStatus::Running
    })
    .await
}
