#![allow(dead_code)]

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use raktar_core::{
    DeliveryChoice, LOCAL_PROVIDER_ID, ProviderCheckResult, QueueKinds, QueuedAction,
    RecordProviderCheck, WORK_STYLE_NORMAL,
};
use raktar_server::command_task::{
    CommandOutcome, CommandSystem, CreateThreadInput, SettingsSaveOutcome, ThreadCreateOutcome,
};
use raktar_server::follow_up_task::{ActionExecutor, FollowUpConfig};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::ProviderWorkerConfig;
use raktar_server::state_home;
use raktar_server::timestamp::SystemClock;
use raktar_store::{ActionRecord, ActionStatus};
use tokio::sync::Notify;

use crate::common::{TempHome, WAIT_TIMEOUT, process};
use crate::provider_worker_support::{WorkerRig, agent_settings, args, fake_agent_path};
use crate::turn_support;

pub const PROJECT_ID: &str = "project-1";
pub const THREAD_ID: &str = "thread-1";
pub const WORKSPACE_FOLDER: &str = "workspace";
pub const GATE_KIND: &str = "test.gate";
pub const GATE_ACTION_ID: &str = "gate-action";
pub const GATE_COMMAND_ID: &str = "cmd-gate";
pub const GATE_CREATED_AT: i64 = 1_000;
pub const GATE_BODY: &str = "rkm1 1 (\"body\":{})";
pub const OWNER_PREFIX: &str = "worker-end-test";
pub const TURN_SCRIPT_FULL: &str = "full";
pub const TURN_SCRIPT_END_TURN: &str = "end-turn";
pub const ACTIVITY_ITEM_COMMAND_NAME: &str = "activity.item.changed";
pub const TURN_ENDED_COMMAND_NAME: &str = "turn.ended";
pub const APPROVAL_ENDED_COMMAND_NAME: &str = "approval.ended";
pub const SNAPSHOT_POLL_INTERVAL: Duration = Duration::from_millis(10);
pub const PID_EXIT_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Gate {
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

impl Gate {
    pub fn new() -> Self {
        Self {
            entered: Arc::new(Notify::new()),
            release: Arc::new(Notify::new()),
        }
    }

    pub fn release(&self) {
        self.release.notify_one();
    }
}

struct GateExecutor {
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

impl ActionExecutor for GateExecutor {
    fn can_run(&self, kind: &str) -> bool {
        kind == GATE_KIND
    }

    fn execute<'a>(
        &'a self,
        _action: &'a QueuedAction,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        let entered = Arc::clone(&self.entered);
        let release = Arc::clone(&self.release);
        Box::pin(async move {
            entered.notify_one();
            release.notified().await;
            Ok(())
        })
    }
}

pub struct GatedSystem {
    pub home: TempHome,
    pub system: CommandSystem,
    pub workspace: PathBuf,
    gate: Gate,
}

impl GatedSystem {
    pub async fn start(name: &str) -> Self {
        let home = TempHome::new(name);
        let workspace = home.path.join(WORKSPACE_FOLDER);
        fs::create_dir_all(&workspace).expect("create workspace");
        let identity = load_or_create_environment_identity(&home.path).expect("identity");
        let store =
            raktar_store::Store::open(state_home::database_path(&home.path)).expect("store");
        let gate = Gate::new();
        let executor = Arc::new(GateExecutor {
            entered: Arc::clone(&gate.entered),
            release: Arc::clone(&gate.release),
        });
        let config = FollowUpConfig {
            clock: Arc::new(SystemClock),
            executor,
            kinds: QueueKinds::default(),
            owner_id: format!("{OWNER_PREFIX}-{name}"),
        };
        let system =
            CommandSystem::start_with_follow_up(store, identity, config).expect("command system");
        let gated = Self {
            home,
            system,
            workspace,
            gate,
        };
        gated.engage_gate().await;
        gated
    }

    async fn engage_gate(&self) {
        let action = ActionRecord {
            action_id: GATE_ACTION_ID.to_string(),
            command_id: GATE_COMMAND_ID.to_string(),
            thread_id: THREAD_ID.to_string(),
            kind: GATE_KIND.to_string(),
            request_body: GATE_BODY.to_string(),
            status: ActionStatus::Pending,
            attempt_count: 0,
            available_at: GATE_CREATED_AT,
            owner: None,
            created_at: GATE_CREATED_AT,
            updated_at: GATE_CREATED_AT,
            completed_at: None,
            last_error: None,
        };
        tokio::time::timeout(
            WAIT_TIMEOUT,
            self.system
                .handle()
                .commit_test_action_batch(GATE_COMMAND_ID, THREAD_ID, vec![action]),
        )
        .await
        .expect("gate commit timeout")
        .expect("gate commit result");
        tokio::time::timeout(WAIT_TIMEOUT, self.gate.entered.notified())
            .await
            .expect("gate enter timeout");
    }

    pub fn into_rig(mut self, config: ProviderWorkerConfig) -> (WorkerRig, Gate) {
        let workers = self.system.start_provider_workers(config);
        let rig = WorkerRig {
            home: self.home,
            system: self.system,
            workers,
            workspace: self.workspace,
        };
        (rig, self.gate)
    }
}

pub async fn save_script_agent_args(system: &CommandSystem, extra_args: &[&str]) {
    let settings = agent_settings(&fake_agent_path(), &args(extra_args));
    let outcome = tokio::time::timeout(
        WAIT_TIMEOUT,
        system
            .handle()
            .save_local_agent_settings("cmd-settings", settings),
    )
    .await
    .expect("save settings timeout")
    .expect("save settings result");
    assert!(
        matches!(outcome, SettingsSaveOutcome::Saved(_)),
        "settings save must be accepted: {outcome:?}"
    );
}

pub async fn seed_system_thread(system: &CommandSystem, workspace: &Path, permission_mode: &str) {
    let handle = system.handle();
    let check = RecordProviderCheck {
        command_id: "cmd-provider".to_string(),
        event_id: "evt-provider".to_string(),
        stream: String::new(),
        occurred_at: turn_support::FIXED_TIME.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: turn_support::FIXED_TIME.to_string(),
        result: ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    };
    tokio::time::timeout(WAIT_TIMEOUT, handle.record_provider_check(check))
        .await
        .expect("provider check timeout")
        .expect("provider check result");
    let root = workspace.to_string_lossy().into_owned();
    let project = handle.create_project("cmd-project", PROJECT_ID, "Project", &root, false);
    let project = tokio::time::timeout(WAIT_TIMEOUT, project)
        .await
        .expect("project create timeout")
        .expect("project create result");
    assert!(matches!(project.outcome, CommandOutcome::Accepted { .. }));
    let thread_input = CreateThreadInput {
        command_id: "cmd-thread",
        thread_id: Some(THREAD_ID),
        project_id: PROJECT_ID,
        title: "Thread",
        provider: LOCAL_PROVIDER_ID,
        model: turn_support::MODEL,
        permission_mode,
        work_style: WORK_STYLE_NORMAL,
    };
    let thread = tokio::time::timeout(WAIT_TIMEOUT, handle.create_thread(thread_input))
        .await
        .expect("thread create timeout")
        .expect("thread create result");
    assert!(matches!(
        thread.outcome,
        ThreadCreateOutcome::Accepted { .. }
    ));
}

pub async fn send_turn(rig: &WorkerRig, number: usize) -> String {
    let command_id = format!("cmd-send-{number}");
    let message_id = format!("message-{number}");
    let text = format!("Prompt {number}");
    turn_support::send_run_id(
        &rig.system.handle(),
        &command_id,
        THREAD_ID,
        &message_id,
        &text,
        DeliveryChoice::Automatic,
    )
    .await
}

pub async fn wait_pending_request(rig: &WorkerRig) -> String {
    let projection =
        turn_support::wait_projection(rig, THREAD_ID, |proj| proj.pending_requests.len() == 1)
            .await;
    projection.pending_requests[0].request_id.clone()
}

pub fn action_by_kind(home: &TempHome, kind: &str) -> ActionRecord {
    turn_support::stored_actions(home)
        .into_iter()
        .find(|action| action.kind == kind)
        .unwrap_or_else(|| panic!("missing stored action for kind {kind}"))
}

pub async fn wait_pid_from_log(path: &Path) -> u32 {
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        if let Ok(text) = fs::read_to_string(path)
            && let Some(line) = text.lines().next()
        {
            return line.trim().parse::<u32>().expect("fake agent pid line");
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for fake agent pid log"
        );
        tokio::time::sleep(SNAPSHOT_POLL_INTERVAL).await;
    }
}

pub fn assert_pid_gone(pid: u32) {
    assert!(
        process::wait_process_gone(pid, PID_EXIT_TIMEOUT),
        "fake agent process {pid} was still running after close"
    );
}
