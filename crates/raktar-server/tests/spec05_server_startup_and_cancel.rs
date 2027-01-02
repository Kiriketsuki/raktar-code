mod common;
mod provider_worker_support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::TempHome;
use common::process::kill_matching_process;
use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, log_lines, save_agent,
    start_accepted, start_rig, stop_rig, turn_request, wait_turn_end,
};
use raktar_messages::{FailureItem, PermissionMode, TurnStartReply, TurnStartRequest, WorkStyle};
use raktar_server::command_task::CommandSystem;
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::{ProviderEvent, ProviderTurnStatus, ProviderWorkerConfig};
use raktar_server::state_home;
use raktar_store::Store;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

const AGENT_PID_FILE: &str = "agent.pid";
const REQUEST_LOG_FILE: &str = "requests.log";
const PROMPT_ARRIVED_FILE: &str = "prompt.arrived";
const HANDSHAKE_ARRIVED_FILE: &str = "handshake.arrived";
const HANDSHAKE_WAIT_FILE: &str = "handshake.go";
const SESSION_ARRIVED_FILE: &str = "session.arrived";
const SESSION_WAIT_FILE: &str = "session.go";
const RELEASE_BYTES: &[u8] = b"go";
const TAG_TRANSPORT_CLOSED: &str = "transport-closed";
const TAG_STARTUP_TIMEOUT: &str = "startup-timeout";
const SESSION_LOAD_METHOD: &str = "session/load";
const SESSION_RESUME_METHOD: &str = "session/resume";
const LOAD_TIMEOUT_TEXT: &str = "session load";
const RESUME_TIMEOUT_TEXT: &str = "session resume";
const EXPECTED_STARTUP_TIMEOUT: Duration = Duration::from_secs(90);
const STARTUP_LIMIT: Duration = Duration::from_millis(3_000);
const STARTUP_STEP_DELAY: Duration = Duration::from_millis(1_600);
const STARTUP_TIMEOUT_MIN: Duration = Duration::from_millis(2_500);
const CANCELLED_WAIT_MIN: Duration = Duration::from_millis(2_500);
const FILE_POLL_INTERVAL: Duration = Duration::from_millis(10);
const FILE_WAIT_TIMEOUT: Duration = Duration::from_secs(15);

struct FakeAgentCleanupGuard {
    program_name: String,
    home_marker: String,
    pid_files: Vec<PathBuf>,
}

impl FakeAgentCleanupGuard {
    fn new(home_path: &Path, pid_files: Vec<PathBuf>) -> Self {
        let program_name = fake_agent_path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        Self {
            program_name,
            home_marker: home_path.to_string_lossy().into_owned(),
            pid_files,
        }
    }
}

impl Drop for FakeAgentCleanupGuard {
    fn drop(&mut self) {
        for path in &self.pid_files {
            if let Some(pid) = read_pid(path) {
                kill_matching_process(pid, &self.program_name, &self.home_marker);
            }
        }
    }
}

struct StartupMarkers {
    pid_file: PathBuf,
    request_log: PathBuf,
    handshake_arrived: PathBuf,
    handshake_wait_for: PathBuf,
    session_arrived: PathBuf,
    session_wait_for: PathBuf,
}

impl StartupMarkers {
    fn in_home(home: &Path) -> Self {
        Self {
            pid_file: home.join(AGENT_PID_FILE),
            request_log: home.join(REQUEST_LOG_FILE),
            handshake_arrived: home.join(HANDSHAKE_ARRIVED_FILE),
            handshake_wait_for: home.join(HANDSHAKE_WAIT_FILE),
            session_arrived: home.join(SESSION_ARRIVED_FILE),
            session_wait_for: home.join(SESSION_WAIT_FILE),
        }
    }

    fn pre_release(&self) {
        write_marker(&self.handshake_wait_for);
        write_marker(&self.session_wait_for);
    }

    fn clear_gates(&self) {
        remove_file(&self.handshake_arrived);
        remove_file(&self.handshake_wait_for);
        remove_file(&self.session_arrived);
        remove_file(&self.session_wait_for);
    }

    fn agent_args(&self, mode_flag: Option<&str>) -> Vec<String> {
        let pid = path_text(&self.pid_file);
        let log = path_text(&self.request_log);
        let h_arr = path_text(&self.handshake_arrived);
        let h_go = path_text(&self.handshake_wait_for);
        let s_arr = path_text(&self.session_arrived);
        let s_go = path_text(&self.session_wait_for);
        let mut items = Vec::new();
        if let Some(flag) = mode_flag {
            items.push(flag.to_string());
        }
        items.extend(args(&[
            "--turn-script",
            "end-turn",
            "--pid-file",
            &pid,
            "--request-log",
            &log,
            "--handshake-arrived",
            &h_arr,
            "--handshake-wait-for",
            &h_go,
            "--session-call-arrived",
            &s_arr,
            "--session-call-wait-for",
            &s_go,
        ]));
        items
    }
}

fn read_pid(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn write_marker(path: &Path) {
    std::fs::write(path, RELEASE_BYTES).expect("write marker file");
}

fn remove_file(path: &Path) {
    std::fs::remove_file(path).expect("remove marker file");
}

async fn wait_file_exists(path: &Path, limit: Duration) {
    let deadline = Instant::now() + limit;
    loop {
        if path.is_file() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for marker file {}",
            path.display()
        );
        tokio::time::sleep(FILE_POLL_INTERVAL).await;
    }
}

fn restart_rig(home: TempHome, workspace: PathBuf, config: ProviderWorkerConfig) -> WorkerRig {
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let mut system =
        CommandSystem::start_with_follow_up(store, identity, FollowUpConfig::default())
            .expect("restart command system");
    let workers = system.start_provider_workers(config);
    WorkerRig {
        home,
        system,
        workers,
        workspace,
    }
}

fn startup_config() -> ProviderWorkerConfig {
    let mut config = fast_config();
    config.startup_timeout = STARTUP_LIMIT;
    config
}

fn second_turn_request(thread_id: &str, folder: &Path) -> TurnStartRequest {
    let mut request = turn_request(
        thread_id,
        folder,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    request.run_id = format!("run-{thread_id}-2");
    request.attempt_id = format!("attempt-{thread_id}-2");
    request
}

fn expect_accepted(reply: TurnStartReply) -> String {
    match reply {
        TurnStartReply::Accepted { turn_id, .. } => turn_id,
        TurnStartReply::Failed { error } => panic!("turn start failed: {error:?}"),
    }
}

async fn spawn_turn_start(
    rig: &WorkerRig,
    request: TurnStartRequest,
) -> JoinHandle<TurnStartReply> {
    rig.system
        .handle()
        .seed_test_turn(&request.thread_id, &request.run_id, &request.attempt_id)
        .await
        .expect("seed test turn");
    let workers = rig.workers.clone();
    tokio::spawn(async move { workers.start_turn(request).await })
}

async fn run_gated_turn(
    rig: &WorkerRig,
    events: &mut broadcast::Receiver<ProviderEvent>,
    markers: &StartupMarkers,
    request: TurnStartRequest,
) -> (ProviderTurnStatus, Option<FailureItem>) {
    let start_task = spawn_turn_start(rig, request).await;
    wait_file_exists(&markers.handshake_arrived, FILE_WAIT_TIMEOUT).await;
    tokio::time::sleep(STARTUP_STEP_DELAY).await;
    write_marker(&markers.handshake_wait_for);
    wait_file_exists(&markers.session_arrived, FILE_WAIT_TIMEOUT).await;
    tokio::time::sleep(STARTUP_STEP_DELAY).await;
    write_marker(&markers.session_wait_for);
    let turn_id = expect_accepted(start_task.await.expect("start turn task"));
    let (status, error, _) = wait_turn_end(events, &turn_id).await;
    (status, error)
}

async fn run_first_turn_and_close(
    name: &str,
    command_id: &str,
    thread_id: &str,
    mode_flag: &str,
) -> (TempHome, PathBuf, StartupMarkers) {
    let rig = start_rig(name, fast_config()).await;
    let markers = StartupMarkers::in_home(&rig.home.path);
    let _guard = FakeAgentCleanupGuard::new(&rig.home.path, vec![markers.pid_file.clone()]);
    let agent_args = markers.agent_args(Some(mode_flag));
    save_agent(
        &rig,
        command_id,
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
    markers.pre_release();
    let mut events = rig.workers.subscribe();
    let first_request = turn_request(
        thread_id,
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (first_turn_id, _) = start_accepted(&rig, &mut events, first_request).await;
    let (first_status, first_error, _) = wait_turn_end(&mut events, &first_turn_id).await;
    assert_eq!(first_status, ProviderTurnStatus::Completed);
    assert!(first_error.is_none());
    let WorkerRig {
        home,
        mut system,
        workspace,
        ..
    } = rig;
    system.shutdown().await;
    markers.clear_gates();
    (home, workspace, markers)
}

async fn run_reactivation_startup_case(
    name: &str,
    command_id: &str,
    thread_id: &str,
    mode_flag: &str,
    expected_method: &str,
) {
    let (home, workspace, markers) =
        run_first_turn_and_close(name, command_id, thread_id, mode_flag).await;
    let rig = restart_rig(home, workspace, startup_config());
    let _guard = FakeAgentCleanupGuard::new(&rig.home.path, vec![markers.pid_file.clone()]);
    let mut events = rig.workers.subscribe();
    let second_request = second_turn_request(thread_id, &rig.workspace);
    let (second_status, second_error) =
        run_gated_turn(&rig, &mut events, &markers, second_request).await;
    assert_eq!(second_status, ProviderTurnStatus::Completed);
    assert!(second_error.is_none());
    let lines = log_lines(&markers.request_log);
    assert!(
        lines.iter().any(|line| line == expected_method),
        "expected {expected_method} in request log: {lines:?}"
    );
    stop_rig(rig).await;
}

async fn run_reactivation_timeout_case(
    name: &str,
    command_id: &str,
    thread_id: &str,
    mode_flag: &str,
    expected_method: &str,
    expected_text: &str,
) {
    let (home, workspace, markers) =
        run_first_turn_and_close(name, command_id, thread_id, mode_flag).await;
    write_marker(&markers.handshake_wait_for);
    let rig = restart_rig(home, workspace, startup_config());
    let _guard = FakeAgentCleanupGuard::new(&rig.home.path, vec![markers.pid_file.clone()]);
    let second_request = second_turn_request(thread_id, &rig.workspace);
    let start_task = spawn_turn_start(&rig, second_request).await;
    wait_file_exists(&markers.session_arrived, FILE_WAIT_TIMEOUT).await;
    let started_at = Instant::now();
    let reply = start_task.await.expect("start turn task");
    let elapsed = started_at.elapsed();
    let error = match reply {
        TurnStartReply::Failed { error } => error,
        TurnStartReply::Accepted { turn_id, .. } => {
            panic!("{expected_method} must fail on timeout, accepted {turn_id}")
        }
    };
    assert_eq!(error.tag, TAG_STARTUP_TIMEOUT);
    assert!(
        error.message.contains(expected_text),
        "unexpected timeout message: {}",
        error.message
    );
    assert!(
        elapsed >= STARTUP_TIMEOUT_MIN,
        "{expected_method} timed out early after {elapsed:?}"
    );
    let lines = log_lines(&markers.request_log);
    assert!(
        lines.iter().any(|line| line == expected_method),
        "expected {expected_method} in request log: {lines:?}"
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A8 and E8. Server turn waits three seconds after cancelled without stop.
async fn spec05_a8_e8_server_cancelled_without_stop_waits_three_seconds() {
    let rig = start_rig("spec05-a8-e8-server-wait", fast_config()).await;
    let pid_file = rig.home.path.join(AGENT_PID_FILE);
    let prompt_arrived = rig.home.path.join(PROMPT_ARRIVED_FILE);
    let _guard = FakeAgentCleanupGuard::new(&rig.home.path, vec![pid_file.clone()]);
    let pid_text = path_text(&pid_file);
    let arrived_text = path_text(&prompt_arrived);
    // Send no partial text chunk so the 800 ms text quiet timer does not fire during the wait.
    let agent_args = args(&[
        "--turn-script",
        "cancelled-silent",
        "--prompt-arrived",
        &arrived_text,
        "--pid-file",
        &pid_text,
    ]);
    save_agent(
        &rig,
        "cmd-a8-e8-wait",
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
    let mut events = rig.workers.subscribe();
    let request = turn_request(
        "thread-a8-e8-wait",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let start_task = spawn_turn_start(&rig, request).await;
    wait_file_exists(&prompt_arrived, FILE_WAIT_TIMEOUT).await;
    let arrived_at = Instant::now();
    let turn_id = expect_accepted(start_task.await.expect("start turn task"));
    let (status, error, _) = wait_turn_end(&mut events, &turn_id).await;
    let elapsed = arrived_at.elapsed();
    assert_eq!(status, ProviderTurnStatus::Cancelled);
    assert!(error.is_none());
    assert!(
        elapsed >= CANCELLED_WAIT_MIN,
        "cancelled wait ended early after {elapsed:?}"
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A8 and E8. Server exit during cancelled wait fails with transport-closed.
async fn spec05_a8_e8_server_exit_during_cancelled_wait_fails_transport_closed() {
    let rig = start_rig("spec05-a8-e8-server-exit", fast_config()).await;
    let pid_file = rig.home.path.join(AGENT_PID_FILE);
    let _guard = FakeAgentCleanupGuard::new(&rig.home.path, vec![pid_file.clone()]);
    let pid_text = path_text(&pid_file);
    let agent_args = args(&[
        "--turn-script",
        "cancelled-then-exit",
        "--pid-file",
        &pid_text,
    ]);
    save_agent(
        &rig,
        "cmd-a8-e8-exit",
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
    let mut events = rig.workers.subscribe();
    let request = turn_request(
        "thread-a8-e8-exit",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (turn_id, _) = start_accepted(&rig, &mut events, request).await;
    let (status, error, _) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Failed);
    assert_eq!(error.expect("error item").tag, TAG_TRANSPORT_CLOSED);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A22 and B81. Default startup timeout is ninety seconds with no shared limit on new.
async fn spec05_a22_b81_server_startup_default_is_ninety_seconds_and_no_shared_limit_on_new() {
    assert_eq!(
        ProviderWorkerConfig::default().startup_timeout,
        EXPECTED_STARTUP_TIMEOUT
    );
    let rig = start_rig("spec05-a22-b81-server-new", startup_config()).await;
    let markers = StartupMarkers::in_home(&rig.home.path);
    let _guard = FakeAgentCleanupGuard::new(&rig.home.path, vec![markers.pid_file.clone()]);
    let agent_args = markers.agent_args(None);
    save_agent(
        &rig,
        "cmd-a22-b81-new",
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
    let mut events = rig.workers.subscribe();
    let request = turn_request(
        "thread-a22-b81-new",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (status, error) = run_gated_turn(&rig, &mut events, &markers, request).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A22 and B81. Initialize and session/load have no shared startup limit.
async fn spec05_a22_b81_server_startup_no_shared_limit_on_load() {
    run_reactivation_startup_case(
        "spec05-a22-b81-server-load",
        "cmd-a22-b81-load",
        "thread-a22-b81-load",
        "--load-session",
        SESSION_LOAD_METHOD,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A22 and B81. Initialize and session/resume have no shared startup limit.
async fn spec05_a22_b81_server_startup_no_shared_limit_on_resume() {
    run_reactivation_startup_case(
        "spec05-a22-b81-server-resume",
        "cmd-a22-b81-resume",
        "thread-a22-b81-resume",
        "--resume-session",
        SESSION_RESUME_METHOD,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A22 and B81. Session load and session resume each fail on their own limit.
async fn spec05_a22_b81_server_load_and_resume_each_fail_on_own_timeout() {
    run_reactivation_timeout_case(
        "spec05-a22-b81-load-timeout",
        "cmd-a22-b81-load-timeout",
        "thread-a22-b81-load-timeout",
        "--load-session",
        SESSION_LOAD_METHOD,
        LOAD_TIMEOUT_TEXT,
    )
    .await;
    run_reactivation_timeout_case(
        "spec05-a22-b81-resume-timeout",
        "cmd-a22-b81-resume-timeout",
        "thread-a22-b81-resume-timeout",
        "--resume-session",
        SESSION_RESUME_METHOD,
        RESUME_TIMEOUT_TEXT,
    )
    .await;
}
