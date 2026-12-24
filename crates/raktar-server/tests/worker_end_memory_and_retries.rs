mod common;
mod provider_worker_support;
mod turn_support;

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{TempHome, WAIT_TIMEOUT};
use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, start_rig, stop_rig,
};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_ERROR, ACTIVITY_ITEM_TYPE_MESSAGE,
    ATTEMPT_RECORD_KIND, ATTEMPT_STATUS_FAILED, DeliveryChoice, LOCAL_PROVIDER_ID,
    MESSAGE_MAKER_AGENT, PERMISSION_MODE_ASK_FIRST, PERMISSION_MODE_UNRESTRICTED,
    ProviderCheckResult, QueueKinds, QueuedAction, RUN_RECORD_KIND, RecordProviderCheck,
    START_TURN_ACTION_KIND, THREAD_RECORD_KIND, THREAD_STATUS_COMPLETED, THREAD_STATUS_FAILED,
    ThreadRecord, WORK_STYLE_NORMAL, read_activity_item_record, read_attempt_record,
    read_run_record, read_thread_record, thread_stream,
};
use raktar_messages::{ActivityItemRecord, ApprovalDecision, AttemptRecord, RunRecord};
use raktar_server::command_task::{
    CommandOutcome, CommandSystem, CreateThreadInput, RunCommandOutcome, SettingsSaveOutcome,
    ThreadCreateOutcome,
};
use raktar_server::follow_up_task::{ActionExecutor, FollowUpConfig};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::{
    ApprovalStatus, PROVIDER_INPUT_RETRY_BASE_DELAY, ProviderTurnStatus, ProviderWorkerConfig,
};
use raktar_server::state_home;
use raktar_server::thread_parts::ThreadProjection;
use raktar_server::timestamp::SystemClock;
use raktar_store::{
    ActionRecord, ActionStatus, CommandStatus, CommitRequest, ReadModelChange, TargetKind,
};
use tokio::sync::Notify;

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const WORKSPACE_FOLDER: &str = "workspace";
const GATE_KIND: &str = "test.gate";
const GATE_ACTION_ID: &str = "gate-action";
const GATE_COMMAND_ID: &str = "cmd-gate";
const GATE_CREATED_AT: i64 = 1_000;
const GATE_BODY: &str = "rkm1 1 (\"body\":{})";
const OWNER_PREFIX: &str = "worker-end-test";
const TURN_SCRIPT_FULL: &str = "full";
const TURN_SCRIPT_END_TURN: &str = "end-turn";
const MANY_TURNS: usize = 12;
const FINAL_TURN_NUMBER: usize = MANY_TURNS + 1;
const STORE_FAULT_COUNT: usize = 2;
const MIN_STORE_RETRY_ATTEMPTS: i64 = 3;
const EXPECTED_UNREADABLE_ATTEMPTS: i64 = 1;
const NO_RETRY_SETTLE_DELAY: Duration = Duration::from_millis(200);
const TURN_START_INPUTS_INVALID_TAG: &str = "turn-start-inputs-invalid";
const ACTIVITY_ITEM_COMMAND_NAME: &str = "activity.item.changed";
const TURN_ENDED_COMMAND_NAME: &str = "turn.ended";
const MIN_INPUT_RETRY_MULTIPLIER: u32 = 2;
const FIRST_MESSAGE_ID: &str = "message-1";
const FIRST_SEND_COMMAND_ID: &str = "cmd-send-1";
const FIRST_PROMPT: &str = "Prompt 1";
const TEST_MUTATE_COMMAND_NAME: &str = "test.mutate_message";
const CORRUPT_MESSAGE_TEXT: &str = "not valid message text";
const MISSING_REASON_PART: &str = "user message";
const CORRUPT_REASON_PART: &str = "decoded";
const DONE_TEXT: &str = "Done.";
const FIELD_MAKER: &str = "maker";
const FIELD_TEXT: &str = "text";
const FIELD_TAG: &str = "tag";
const FIELD_MESSAGE: &str = "message";

struct Gate {
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

impl Gate {
    fn new() -> Self {
        Self {
            entered: Arc::new(Notify::new()),
            release: Arc::new(Notify::new()),
        }
    }

    fn release(&self) {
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

struct GatedSystem {
    home: TempHome,
    system: CommandSystem,
    workspace: PathBuf,
    gate: Gate,
}

impl GatedSystem {
    async fn start(name: &str) -> Self {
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

    fn into_rig(mut self, config: ProviderWorkerConfig) -> (WorkerRig, Gate) {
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

async fn save_script_agent(system: &CommandSystem, script: &str) {
    let settings = agent_settings(&fake_agent_path(), &args(&["--turn-script", script]));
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

async fn seed_system_thread(system: &CommandSystem, workspace: &Path, permission_mode: &str) {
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
    let project = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.create_project("cmd-project", PROJECT_ID, "Project", &root, false),
    )
    .await
    .expect("project create timeout")
    .expect("project create result");
    assert!(matches!(project.outcome, CommandOutcome::Accepted { .. }));
    let thread = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.create_thread(CreateThreadInput {
            command_id: "cmd-thread",
            thread_id: Some(THREAD_ID),
            project_id: PROJECT_ID,
            title: "Thread",
            provider: LOCAL_PROVIDER_ID,
            model: turn_support::MODEL,
            permission_mode,
            work_style: WORK_STYLE_NORMAL,
        }),
    )
    .await
    .expect("thread create timeout")
    .expect("thread create result");
    assert!(matches!(
        thread.outcome,
        ThreadCreateOutcome::Accepted { .. }
    ));
}

async fn start_script_rig(name: &str, script: &str, permission_mode: &str) -> WorkerRig {
    let rig = start_rig(name, fast_config()).await;
    save_script_agent(&rig.system, script).await;
    turn_support::seed_ready_with_mode(&rig, PROJECT_ID, THREAD_ID, permission_mode).await;
    rig
}

async fn send_turn(rig: &WorkerRig, number: usize) -> String {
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

async fn wait_pending_request(rig: &WorkerRig) -> String {
    let projection =
        turn_support::wait_projection(rig, THREAD_ID, |proj| proj.pending_requests.len() == 1)
            .await;
    projection.pending_requests[0].request_id.clone()
}

async fn approve_request(rig: &WorkerRig, command_id: &str, request_id: &str) {
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        rig.system.handle().answer_approval_request(
            command_id,
            THREAD_ID,
            request_id,
            ApprovalDecision::Approve,
        ),
    )
    .await
    .expect("answer approval timeout")
    .expect("answer approval result");
    assert!(
        matches!(reply.outcome, RunCommandOutcome::Accepted { .. }),
        "approval answer must be accepted: {reply:?}"
    );
}

fn start_turn_action(home: &TempHome) -> ActionRecord {
    turn_support::stored_actions(home)
        .into_iter()
        .find(|action| action.kind == START_TURN_ACTION_KIND)
        .expect("turn start action")
}

async fn mutate_message_row(system: &CommandSystem, change: ReadModelChange) {
    let request = CommitRequest {
        command_id: format!("cmd-mutate-{}", uuid::Uuid::new_v4()),
        target_kind: TargetKind::Thread,
        target: THREAD_ID.to_string(),
        target_stream: thread_stream(THREAD_ID),
        command_name: TEST_MUTATE_COMMAND_NAME.to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: Vec::new(),
        read_model_changes: vec![change],
        queued_actions: Vec::new(),
    };
    tokio::time::timeout(WAIT_TIMEOUT, system.store_handle().commit(request))
        .await
        .expect("mutate row timeout")
        .expect("mutate row result");
}

struct FailedStartSnapshot {
    thread: ThreadRecord,
    runs: Vec<RunRecord>,
    attempts: Vec<AttemptRecord>,
    items: Vec<ActivityItemRecord>,
}

async fn read_start_snapshot(rig: &WorkerRig) -> FailedStartSnapshot {
    let queries = [
        (RUN_RECORD_KIND, None),
        (ATTEMPT_RECORD_KIND, None),
        (ACTIVITY_ITEM_RECORD_KIND, None),
    ];
    let snapshot = tokio::time::timeout(
        WAIT_TIMEOUT,
        rig.system.store_handle().read_model_thread_snapshot(
            THREAD_RECORD_KIND,
            THREAD_ID,
            THREAD_ID,
            &queries,
        ),
    )
    .await
    .expect("snapshot timeout")
    .expect("snapshot result");
    let thread_row = snapshot.row.expect("thread row");
    let thread = read_thread_record(&thread_row.record_text).expect("thread record");
    let mut runs = Vec::new();
    let mut attempts = Vec::new();
    let mut items = Vec::new();
    for row in snapshot.parts {
        match row.kind.as_str() {
            RUN_RECORD_KIND => runs.push(read_run_record(&row.record_text).expect("run record")),
            ATTEMPT_RECORD_KIND => {
                attempts.push(read_attempt_record(&row.record_text).expect("attempt record"))
            }
            ACTIVITY_ITEM_RECORD_KIND => match read_activity_item_record(&row.record_text) {
                Ok(item) => items.push(item),
                Err(_) if row.key == FIRST_MESSAGE_ID => {}
                Err(error) => panic!(
                    "unexpected activity decode error for {}: {error:?}",
                    row.key
                ),
            },
            other => panic!("unexpected record kind {other}"),
        }
    }
    FailedStartSnapshot {
        thread,
        runs,
        attempts,
        items,
    }
}

async fn wait_failed_start_snapshot(rig: &WorkerRig, run_id: &str) -> FailedStartSnapshot {
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        let snapshot = read_start_snapshot(rig).await;
        if snapshot
            .runs
            .iter()
            .any(|run| run.run_id == run_id && run.status == THREAD_STATUS_FAILED)
        {
            return snapshot;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for failed start snapshot"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn assert_failed_start_snapshot(
    snapshot: &FailedStartSnapshot,
    run_id: &str,
    expected_reason: &str,
) {
    assert_eq!(snapshot.thread.status, THREAD_STATUS_FAILED);
    let run = snapshot
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .expect("run record");
    assert_eq!(run.status, THREAD_STATUS_FAILED);
    let attempt = snapshot
        .attempts
        .iter()
        .find(|attempt| attempt.run_id == run_id)
        .expect("attempt record");
    assert_eq!(attempt.status, ATTEMPT_STATUS_FAILED);
    let error_item = snapshot
        .items
        .iter()
        .find(|item| {
            item.run_id.as_deref() == Some(run_id) && item.item_type == ACTIVITY_ITEM_TYPE_ERROR
        })
        .expect("error item");
    assert_eq!(
        turn_support::body_text(error_item, FIELD_TAG),
        Some(TURN_START_INPUTS_INVALID_TAG)
    );
    let message = turn_support::body_text(error_item, FIELD_MESSAGE).expect("error message");
    assert!(
        message.contains(expected_reason),
        "unexpected error message: {message}"
    );
}

fn has_assistant_done(projection: &ThreadProjection) -> bool {
    projection.items.iter().any(|item| {
        item.item_type == ACTIVITY_ITEM_TYPE_MESSAGE
            && turn_support::body_text(item, FIELD_MAKER) == Some(MESSAGE_MAKER_AGENT)
            && turn_support::body_text(item, FIELD_TEXT)
                .is_some_and(|text| text.contains(DONE_TEXT))
    })
}

async fn run_unreadable_start_case(name: &str, change: ReadModelChange, expected_reason: &str) {
    let gated = GatedSystem::start(name).await;
    save_script_agent(&gated.system, TURN_SCRIPT_END_TURN).await;
    seed_system_thread(
        &gated.system,
        &gated.workspace,
        PERMISSION_MODE_UNRESTRICTED,
    )
    .await;
    let run_id = turn_support::send_run_id(
        &gated.system.handle(),
        FIRST_SEND_COMMAND_ID,
        THREAD_ID,
        FIRST_MESSAGE_ID,
        FIRST_PROMPT,
        DeliveryChoice::Automatic,
    )
    .await;
    mutate_message_row(&gated.system, change).await;
    // Start workers only after the row fault is committed so the gate releases straight into the real executor.
    let (rig, gate) = gated.into_rig(fast_config());
    gate.release();
    let snapshot = wait_failed_start_snapshot(&rig, &run_id).await;
    assert_failed_start_snapshot(&snapshot, &run_id, expected_reason);
    let action = start_turn_action(&rig.home);
    assert_eq!(action.status, ActionStatus::Succeeded);
    assert_eq!(action.attempt_count, EXPECTED_UNREADABLE_ATTEMPTS);
    tokio::time::sleep(NO_RETRY_SETTLE_DELAY).await;
    let settled = start_turn_action(&rig.home);
    assert_eq!(settled.status, ActionStatus::Succeeded);
    assert_eq!(settled.attempt_count, EXPECTED_UNREADABLE_ATTEMPTS);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worker_keeps_only_live_turns_and_requests_after_many_turns() {
    let rig = start_script_rig(
        "worker-end-memory",
        TURN_SCRIPT_FULL,
        PERMISSION_MODE_ASK_FIRST,
    )
    .await;
    for turn in 1..=MANY_TURNS {
        let run_id = send_turn(&rig, turn).await;
        let request_id = wait_pending_request(&rig).await;
        approve_request(&rig, &format!("cmd-answer-{turn}"), &request_id).await;
        turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    }
    let after_many = turn_support::projection_of(&rig, THREAD_ID)
        .await
        .expect("projection");
    let completed = after_many
        .runs
        .iter()
        .filter(|run| run.status == THREAD_STATUS_COMPLETED)
        .count();
    assert_eq!(completed, MANY_TURNS);
    let idle = rig.workers.snapshot();
    assert!(idle.turns.is_empty());
    assert!(idle.approvals.is_empty());

    let final_run_id = send_turn(&rig, FINAL_TURN_NUMBER).await;
    let final_request_id = wait_pending_request(&rig).await;
    let live = rig.workers.snapshot();
    assert_eq!(live.turns.len(), 1);
    assert_eq!(live.turns[0].status, ProviderTurnStatus::Running);
    assert_eq!(live.approvals.len(), 1);
    assert_eq!(live.approvals[0].status, ApprovalStatus::Pending);

    approve_request(&rig, "cmd-answer-final", &final_request_id).await;
    turn_support::wait_run_status(&rig, THREAD_ID, &final_run_id, THREAD_STATUS_COMPLETED).await;
    let finished = rig.workers.snapshot();
    assert!(finished.turns.is_empty());
    assert!(finished.approvals.is_empty());
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_431_unreadable_start_action_fails_run_with_reason_without_retrying() {
    let delete_change = ReadModelChange::Delete {
        kind: ACTIVITY_ITEM_RECORD_KIND.to_string(),
        key: FIRST_MESSAGE_ID.to_string(),
    };
    run_unreadable_start_case(
        "worker-end-missing-message",
        delete_change,
        MISSING_REASON_PART,
    )
    .await;

    let corrupt_change = ReadModelChange::Put {
        kind: ACTIVITY_ITEM_RECORD_KIND.to_string(),
        key: FIRST_MESSAGE_ID.to_string(),
        record_text: CORRUPT_MESSAGE_TEXT.to_string(),
        thread_id: Some(THREAD_ID.to_string()),
        place: Some(1),
    };
    run_unreadable_start_case(
        "worker-end-corrupt-message",
        corrupt_change,
        CORRUPT_REASON_PART,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_431_start_action_retries_only_on_store_error_and_completes() {
    let gated = GatedSystem::start("worker-end-start-retry").await;
    save_script_agent(&gated.system, TURN_SCRIPT_END_TURN).await;
    seed_system_thread(
        &gated.system,
        &gated.workspace,
        PERMISSION_MODE_UNRESTRICTED,
    )
    .await;
    let run_id = turn_support::send_run_id(
        &gated.system.handle(),
        FIRST_SEND_COMMAND_ID,
        THREAD_ID,
        FIRST_MESSAGE_ID,
        FIRST_PROMPT,
        DeliveryChoice::Automatic,
    )
    .await;
    // Arm the read fault after send_message because send_message reads the same record kind.
    gated
        .system
        .store_handle()
        .fail_next_reads_for_kind(ACTIVITY_ITEM_RECORD_KIND, STORE_FAULT_COUNT);
    let (rig, gate) = gated.into_rig(fast_config());
    gate.release();
    turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    assert_eq!(
        rig.system
            .store_handle()
            .read_failure_count(ACTIVITY_ITEM_RECORD_KIND),
        STORE_FAULT_COUNT
    );
    let action = start_turn_action(&rig.home);
    assert_eq!(action.status, ActionStatus::Succeeded);
    assert!(action.attempt_count >= MIN_STORE_RETRY_ATTEMPTS);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_431_provider_input_commit_failure_retries_with_delay_and_loses_nothing() {
    let rig = start_script_rig(
        "worker-end-input-retry",
        TURN_SCRIPT_END_TURN,
        PERMISSION_MODE_UNRESTRICTED,
    )
    .await;
    let store = rig.system.store_handle();
    store.fail_next_commits_for_command(ACTIVITY_ITEM_COMMAND_NAME, STORE_FAULT_COUNT);
    store.fail_next_commits_for_command(TURN_ENDED_COMMAND_NAME, STORE_FAULT_COUNT);
    let started = Instant::now();
    let run_id = send_turn(&rig, 1).await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    let elapsed = started.elapsed();
    assert_eq!(
        store.commit_failure_count(ACTIVITY_ITEM_COMMAND_NAME),
        STORE_FAULT_COUNT
    );
    assert_eq!(
        store.commit_failure_count(TURN_ENDED_COMMAND_NAME),
        STORE_FAULT_COUNT
    );
    assert!(elapsed >= PROVIDER_INPUT_RETRY_BASE_DELAY * MIN_INPUT_RETRY_MULTIPLIER);
    assert_eq!(projection.thread.status, THREAD_STATUS_COMPLETED);
    let run = projection
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .expect("run record");
    assert_eq!(run.status, THREAD_STATUS_COMPLETED);
    assert!(has_assistant_done(&projection));
    stop_rig(rig).await;
}
