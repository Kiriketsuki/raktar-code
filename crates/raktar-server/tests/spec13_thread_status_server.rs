//! Server tests for spec 13 thread status and presented run rules.
//! Drives real server state with a stepping clock and scripted fake agent.

mod common;
mod provider_worker_support;
mod turn_support;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use common::process::kill_matching_process;
use common::{TempHome, WAIT_TIMEOUT};
use provider_worker_support::{
    WorkerRig, agent_settings, fake_agent_path, fast_config, save_agent,
};
use raktar_core::{
    DeliveryChoice, THREAD_CATALOG_RECORD_KIND, THREAD_STATUS_CANCELLED, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_INTERRUPTED, THREAD_STATUS_QUEUED, THREAD_STATUS_RUNNING, presented_run,
    read_thread_catalog_summary,
};
use raktar_messages::{RunRecord, ThreadCatalogSummary};
use raktar_server::command_task::{CommandHandle, CommandSystem, RunCommandOutcome};
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_server::thread_parts::{ThreadProjection, thread_projection};
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::Store;

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const WORKSPACE_FOLDER: &str = "workspace";
const GATE_FILE_NAME: &str = "prompt.gate";
const ARRIVED_FILE_NAME: &str = "prompt.arrived";
const AGENT_PID_FILE_NAME: &str = "agent.pid";
const GATE_MARKER_BYTES: &[u8] = b"go";
const FILE_POLL: Duration = Duration::from_millis(10);
const RUNTIME_THREADS: usize = 2;
const MILLIS_PER_SECOND: i64 = 1_000;
const T1_SECONDS: i64 = 1_798_761_600;
const STEP_SECONDS: i64 = 60;
const T2_SECONDS: i64 = T1_SECONDS + STEP_SECONDS;
const T3_SECONDS: i64 = T1_SECONDS + STEP_SECONDS * 2;
const T1_TIME: &str = "2027-01-01T00:00:00Z";
const T2_TIME: &str = "2027-01-01T00:01:00Z";
const T3_TIME: &str = "2027-01-01T00:02:00Z";

struct SteppingClock {
    seconds: AtomicI64,
}

impl SteppingClock {
    fn new(seconds: i64) -> Arc<Self> {
        Arc::new(Self {
            seconds: AtomicI64::new(seconds),
        })
    }

    fn set(&self, seconds: i64) {
        self.seconds.store(seconds, Ordering::SeqCst);
    }
}

impl Clock for SteppingClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        let seconds = self.seconds.load(Ordering::SeqCst);
        let timestamp = match seconds {
            T1_SECONDS => T1_TIME,
            T2_SECONDS => T2_TIME,
            T3_SECONDS => T3_TIME,
            other => panic!("unexpected stepping clock value: {other}"),
        };
        Ok(ServerTime {
            unix_seconds: seconds,
            unix_millis: seconds * MILLIS_PER_SECOND,
            timestamp: timestamp.to_string(),
        })
    }
}

struct ProcessCleanupGuard {
    program_name: String,
    home_marker: String,
    pid_file: String,
    armed: bool,
}

impl ProcessCleanupGuard {
    fn new(home: &TempHome, pid_file: String) -> Self {
        let program_name = fake_agent_path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        let home_marker = home.path.to_string_lossy().into_owned();
        Self {
            program_name,
            home_marker,
            pid_file,
            armed: true,
        }
    }

    fn kill_agent(&mut self) {
        if !self.armed {
            return;
        }
        self.armed = false;
        if let Some(pid) = read_pid_if_present(&self.pid_file) {
            kill_matching_process(pid, &self.program_name, &self.home_marker);
        }
    }
}

impl Drop for ProcessCleanupGuard {
    fn drop(&mut self) {
        self.kill_agent();
    }
}

fn read_pid_if_present(path: &str) -> Option<u32> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(text.trim().parse::<u32>().expect("parse agent pid")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("read agent pid file failed: {error}"),
    }
}

fn remove_file_if_present(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("remove file failed: {error}"),
    }
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn build_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(RUNTIME_THREADS)
        .enable_all()
        .build()
        .expect("build runtime")
}

fn start_clocked_rig(home: TempHome, workspace: &Path, clock: Arc<dyn Clock>) -> WorkerRig {
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let follow_up = FollowUpConfig {
        clock: clock.clone(),
        ..FollowUpConfig::default()
    };
    let mut system =
        CommandSystem::start_with_follow_up(store, identity, follow_up).expect("start system");
    let mut config = fast_config();
    config.clock = clock;
    let workers = system.start_provider_workers(config);
    WorkerRig {
        home,
        system,
        workers,
        workspace: workspace.to_path_buf(),
    }
}

fn new_clocked_rig(name: &str, start_seconds: i64) -> (WorkerRig, Arc<SteppingClock>) {
    let home = TempHome::new(name);
    let workspace = home.path.join(WORKSPACE_FOLDER);
    std::fs::create_dir_all(&workspace).expect("create workspace");
    let clock = SteppingClock::new(start_seconds);
    let rig = start_clocked_rig(home, &workspace, clock.clone());
    (rig, clock)
}

async fn save_agent_args(rig: &WorkerRig, command_id: &str, args: &[&str]) {
    let owned: Vec<String> = args.iter().map(|item| (*item).to_string()).collect();
    save_agent(rig, command_id, agent_settings(&fake_agent_path(), &owned)).await;
}

async fn seed_with_agent(rig: &WorkerRig, command_id: &str, args: &[&str]) {
    save_agent_args(rig, command_id, args).await;
    turn_support::seed_ready(rig, PROJECT_ID, THREAD_ID).await;
}

async fn send_turn(
    handle: &CommandHandle,
    command_id: &str,
    message_id: &str,
    text: &str,
    delivery: DeliveryChoice,
) -> String {
    turn_support::send_run_id(handle, command_id, THREAD_ID, message_id, text, delivery).await
}

async fn wait_file(path: &Path) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    while !path.is_file() {
        assert!(Instant::now() < deadline, "timed out waiting for marker");
        tokio::time::sleep(FILE_POLL).await;
    }
}

async fn remove_queued(handle: &CommandHandle, command_id: &str, run_id: &str) {
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.remove_queued_message(command_id, THREAD_ID, run_id),
    )
    .await
    .expect("remove queued timeout")
    .expect("remove queued result");
    assert!(
        matches!(reply.outcome, RunCommandOutcome::Accepted { .. }),
        "remove queued must be accepted"
    );
}

fn find_run<'a>(projection: &'a ThreadProjection, run_id: &str) -> &'a RunRecord {
    projection
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .expect("run present in projection")
}

fn read_catalog_summary(home: &TempHome) -> ThreadCatalogSummary {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let text = store
        .read_model_row(THREAD_CATALOG_RECORD_KIND, THREAD_ID)
        .expect("read catalog summary")
        .expect("catalog summary row exists");
    read_thread_catalog_summary(&text).expect("decode catalog summary")
}

fn assert_presented(
    home: &TempHome,
    projection: &ThreadProjection,
    expected_run_id: &str,
    expected_status: &str,
) {
    let shown = presented_run(&projection.runs).expect("presented run");
    assert_eq!(shown.run_id, expected_run_id);
    assert_eq!(projection.thread.status, expected_status);
    let summary = read_catalog_summary(home);
    let catalog_run = summary
        .presented_run
        .expect("catalog summary presented_run");
    assert_eq!(catalog_run.run_id, expected_run_id);
    assert_eq!(catalog_run.status, expected_status);
}

async fn wait_started_running(rig: &WorkerRig, run_id: &str) -> ThreadProjection {
    turn_support::wait_projection(rig, THREAD_ID, |projection| {
        projection.runs.iter().any(|run| {
            run.run_id == run_id && run.status == THREAD_STATUS_RUNNING && run.started_at.is_some()
        })
    })
    .await
}

async fn start_and_queue(rig: &WorkerRig, arrived_file: &Path) -> (String, String) {
    let handle = rig.system.handle();
    let run1 = send_turn(
        &handle,
        "cmd-send-1",
        "message-1",
        "First turn",
        DeliveryChoice::Automatic,
    )
    .await;
    wait_file(arrived_file).await;
    wait_started_running(rig, &run1).await;
    let run2 = send_turn(
        &handle,
        "cmd-send-2",
        "message-2",
        "Queued turn",
        DeliveryChoice::Queue,
    )
    .await;
    turn_support::wait_run_status(rig, THREAD_ID, &run2, THREAD_STATUS_QUEUED).await;
    (run1, run2)
}

fn abandon_rig(rig: WorkerRig) -> TempHome {
    let WorkerRig {
        home,
        system,
        workers,
        ..
    } = rig;
    // Abandon the server without shutdown to simulate a crash mid-turn.
    std::mem::forget(workers);
    std::mem::forget(system);
    home
}

async fn start_recovery_agent(
    rig: &WorkerRig,
    gate_file: &Path,
    arrived_file: &Path,
    pid_file: &Path,
) {
    let (gate, arrived, pid) = (
        path_text(gate_file),
        path_text(arrived_file),
        path_text(pid_file),
    );
    let args = [
        "--turn-script",
        "end-turn",
        "--pid-file",
        &pid,
        "--prompt-wait-for",
        &gate,
        "--prompt-arrived",
        &arrived,
    ];
    seed_with_agent(rig, "cmd-agent-recovery", &args).await;
}

async fn run_two_turns_and_abandon(
    home: TempHome,
    workspace: &Path,
    clock: Arc<SteppingClock>,
    gate_file: &Path,
    arrived_file: &Path,
    pid_file: &Path,
) -> (TempHome, String, String) {
    let rig = start_clocked_rig(home, workspace, clock.clone());
    start_recovery_agent(&rig, gate_file, arrived_file, pid_file).await;
    let handle = rig.system.handle();
    let run1 = send_turn(
        &handle,
        "cmd-send-1",
        "message-1",
        "First turn",
        DeliveryChoice::Automatic,
    )
    .await;
    turn_support::wait_run_status(&rig, THREAD_ID, &run1, THREAD_STATUS_COMPLETED).await;
    remove_file_if_present(gate_file);
    remove_file_if_present(arrived_file);
    clock.set(T2_SECONDS);
    let run2 = send_turn(
        &handle,
        "cmd-send-2",
        "message-2",
        "Second turn",
        DeliveryChoice::Automatic,
    )
    .await;
    wait_file(arrived_file).await;
    wait_started_running(&rig, &run2).await;
    (abandon_rig(rig), run1, run2)
}

async fn verify_recovered_status(home: &TempHome, clock: Arc<dyn Clock>, run1: &str, run2: &str) {
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let follow_up = FollowUpConfig {
        clock,
        ..FollowUpConfig::default()
    };
    let mut system =
        CommandSystem::start_with_follow_up(store, identity, follow_up).expect("restart system");
    system.start_provider_workers(fast_config());
    let projection = thread_projection(&system.store_handle(), THREAD_ID)
        .await
        .expect("read projection")
        .expect("thread projection");
    let first = find_run(&projection, run1);
    let second = find_run(&projection, run2);
    assert_eq!(first.status, THREAD_STATUS_COMPLETED);
    assert!(second.started_at.is_some());
    assert_eq!(second.status, THREAD_STATUS_CANCELLED);
    assert_presented(home, &projection, run2, THREAD_STATUS_CANCELLED);
    system.shutdown().await;
}

// Spec 13 A3, B2, B3: started run cancelled by startup recovery wins thread status.
#[test]
fn spec13_a3_b2_b3_server_started_run_cancelled_by_recovery_wins_thread_status() {
    let home = TempHome::new("spec13-status-recovery");
    let workspace = home.path.join(WORKSPACE_FOLDER);
    std::fs::create_dir_all(&workspace).expect("create workspace");
    let gate_file = home.path.join(GATE_FILE_NAME);
    let arrived_file = home.path.join(ARRIVED_FILE_NAME);
    let pid_file = home.path.join(AGENT_PID_FILE_NAME);
    std::fs::write(&gate_file, GATE_MARKER_BYTES).expect("write initial gate");
    let mut cleanup = ProcessCleanupGuard::new(&home, path_text(&pid_file));
    let clock = SteppingClock::new(T1_SECONDS);
    let (home, run1, run2) = {
        let runtime = build_runtime();
        let result = runtime.block_on(run_two_turns_and_abandon(
            home,
            &workspace,
            clock.clone(),
            &gate_file,
            &arrived_file,
            &pid_file,
        ));
        runtime.shutdown_background();
        result
    };
    cleanup.kill_agent();
    clock.set(T3_SECONDS);
    let runtime = build_runtime();
    runtime.block_on(verify_recovered_status(&home, clock, &run1, &run2));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 13 A3, B2, B3, E4: removed queued run stays behind running and later completed run.
async fn spec13_a3_b2_b3_e4_server_removed_queued_run_kept_behind_running_and_later_end() {
    let (mut rig, clock) = new_clocked_rig("spec13-status-queued-behind", T1_SECONDS);
    let gate_file = rig.home.path.join(GATE_FILE_NAME);
    let arrived_file = rig.home.path.join(ARRIVED_FILE_NAME);
    let (gate, arrived) = (path_text(&gate_file), path_text(&arrived_file));
    let args = [
        "--turn-script",
        "end-turn",
        "--prompt-wait-for",
        &gate,
        "--prompt-arrived",
        &arrived,
    ];
    seed_with_agent(&rig, "cmd-agent-queued", &args).await;
    let (run1, run2) = start_and_queue(&rig, &arrived_file).await;
    clock.set(T2_SECONDS);
    remove_queued(&rig.system.handle(), "cmd-remove-2", &run2).await;
    let after_remove =
        turn_support::wait_run_status(&rig, THREAD_ID, &run2, THREAD_STATUS_CANCELLED).await;
    let removed = find_run(&after_remove, &run2);
    assert!(removed.started_at.is_none());
    assert_eq!(removed.completed_at.as_deref(), Some(T2_TIME));
    assert_presented(&rig.home, &after_remove, &run1, THREAD_STATUS_RUNNING);
    clock.set(T3_SECONDS);
    std::fs::write(&gate_file, GATE_MARKER_BYTES).expect("release gate");
    let after_end =
        turn_support::wait_run_status(&rig, THREAD_ID, &run1, THREAD_STATUS_COMPLETED).await;
    assert_eq!(
        find_run(&after_end, &run1).completed_at.as_deref(),
        Some(T3_TIME)
    );
    assert_presented(&rig.home, &after_end, &run1, THREAD_STATUS_COMPLETED);
    rig.system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 13 A3, B2, B3, B14, B15: queued run removed after end cancels until a newer run wins.
async fn spec13_a3_b2_b3_b14_b15_server_removed_queued_after_end_cancels_then_newer_run_wins() {
    let (mut rig, clock) = new_clocked_rig("spec13-status-removed-after-end", T1_SECONDS);
    let arrived_file = rig.home.path.join(ARRIVED_FILE_NAME);
    let arrived = path_text(&arrived_file);
    let args = ["--turn-script", "wait-cancel", "--prompt-arrived", &arrived];
    seed_with_agent(&rig, "cmd-agent-wait", &args).await;
    let (run1, run2) = start_and_queue(&rig, &arrived_file).await;
    let handle = rig.system.handle();
    turn_support::stop_thread(&handle, "cmd-stop-1", THREAD_ID).await;
    let after_stop =
        turn_support::wait_run_status(&rig, THREAD_ID, &run1, THREAD_STATUS_INTERRUPTED).await;
    assert_eq!(
        find_run(&after_stop, &run1).completed_at.as_deref(),
        Some(T1_TIME)
    );
    let held = find_run(&after_stop, &run2);
    assert_eq!(held.status, THREAD_STATUS_QUEUED);
    assert!(held.on_hold);
    clock.set(T2_SECONDS);
    remove_queued(&handle, "cmd-remove-2", &run2).await;
    let after_remove =
        turn_support::wait_run_status(&rig, THREAD_ID, &run2, THREAD_STATUS_CANCELLED).await;
    let removed = find_run(&after_remove, &run2);
    assert!(removed.started_at.is_none());
    assert_eq!(removed.completed_at.as_deref(), Some(T2_TIME));
    assert_presented(&rig.home, &after_remove, &run2, THREAD_STATUS_CANCELLED);
    clock.set(T3_SECONDS);
    save_agent_args(
        &rig,
        "cmd-agent-end",
        &["--turn-script", "end-turn", "--load-session"],
    )
    .await;
    let run3 = send_turn(
        &handle,
        "cmd-send-3",
        "message-3",
        "Third turn",
        DeliveryChoice::Automatic,
    )
    .await;
    let after_third =
        turn_support::wait_run_status(&rig, THREAD_ID, &run3, THREAD_STATUS_COMPLETED).await;
    assert!(find_run(&after_third, &run3).ordinal > find_run(&after_third, &run2).ordinal);
    assert_presented(&rig.home, &after_third, &run3, THREAD_STATUS_COMPLETED);
    rig.system.shutdown().await;
}
