mod common;
mod provider_worker_support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::process::{kill_matching_process, process_alive, wait_process_gone};
use provider_worker_support::{
    WorkerRig, activity_text, agent_settings, args, fake_agent_path, fast_config, log_lines,
    next_event, save_agent, simple_turn, start_accepted, start_rig, stop_rig, turn_request,
    wait_turn_end,
};
use raktar_messages::{PermissionMode, TurnStopReply, TurnStopRequest, WorkStyle};
use raktar_provider_acp::SESSION_CLOSE_TIMEOUT;
use raktar_server::provider_worker::{
    ORDERLY_CLOSE_TIMEOUT, ProviderTurnStatus, ProviderWorkerConfig,
};
use tokio::time::timeout;

const AGENT_PID_FILE: &str = "agent.pid";
const CHILD_PID_FILE: &str = "child.pid";
const REQUEST_LOG_FILE: &str = "requests.log";
const CLOSE_ARRIVED_FILE: &str = "close.arrived";
const CLOSE_WAIT_FILE: &str = "close.release";
const CLOSE_REPLIED_FILE: &str = "close.replied";
const DISCONNECT_MARKER_FILE: &str = "disconnect.eof";
const SESSION_CLOSE_METHOD: &str = "session/close";
const STOP_TIMEOUT_TAG: &str = "stop-timeout";
const EXPECTED_ORDERLY_CLOSE_TIMEOUT: Duration = Duration::from_secs(10);
const SHORT_STOP_TIMEOUT: Duration = Duration::from_millis(150);
const SHORT_CLOSE_TIMEOUT: Duration = Duration::from_millis(150);
const SHORT_CLOSE_UPPER_BOUND: Duration = Duration::from_secs(5);
const B107_CLOSE_TIMEOUT: Duration = Duration::from_secs(4);
const B107_STOP_GRACE_MS: u64 = 500;
const FILE_POLL_INTERVAL: Duration = Duration::from_millis(10);
const FILE_WAIT_TIMEOUT: Duration = Duration::from_secs(15);
const PROCESS_EXIT_TIMEOUT: Duration = Duration::from_secs(15);
const SHUTDOWN_JOIN_TIMEOUT: Duration = Duration::from_secs(15);
const WORKING_CHUNK: &str = "Working.";
const RELEASE_BYTES: &[u8] = b"go";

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

struct B107Markers {
    agent_pid_file: PathBuf,
    arrived: PathBuf,
    release: PathBuf,
    replied: PathBuf,
    eof: PathBuf,
}

impl B107Markers {
    fn in_home(home: &Path) -> Self {
        Self {
            agent_pid_file: home.join(AGENT_PID_FILE),
            arrived: home.join(CLOSE_ARRIVED_FILE),
            release: home.join(CLOSE_WAIT_FILE),
            replied: home.join(CLOSE_REPLIED_FILE),
            eof: home.join(DISCONNECT_MARKER_FILE),
        }
    }
}

fn read_pid(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
}

async fn wait_pid_file(path: &Path, limit: Duration) -> u32 {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(pid) = read_pid(path) {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for pid file {}",
            path.display()
        );
        tokio::time::sleep(FILE_POLL_INTERVAL).await;
    }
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

fn assert_process_gone(pid: u32, context: &str) {
    assert!(
        wait_process_gone(pid, PROCESS_EXIT_TIMEOUT),
        "{context}: process {pid} stayed alive"
    );
}

fn config_with_close_timeout(close_session_timeout: Duration) -> ProviderWorkerConfig {
    let mut config = fast_config();
    config.close_session_timeout = close_session_timeout;
    config
}

fn b107_config() -> ProviderWorkerConfig {
    let mut config = fast_config();
    config.close_session_timeout = B107_CLOSE_TIMEOUT;
    config.stop_grace_ms = B107_STOP_GRACE_MS;
    config
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn has_session_close(request_log: &Path) -> bool {
    log_lines(request_log)
        .iter()
        .any(|line| line == SESSION_CLOSE_METHOD)
}

async fn run_completed_turn(rig: &WorkerRig, thread_id: &str) {
    let request = turn_request(
        thread_id,
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (status, error, _) = simple_turn(rig, request).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
}

async fn save_b101_agent(rig: &WorkerRig, agent_pid_file: &Path, child_pid_file: &Path) {
    let agent_text = path_text(agent_pid_file);
    let child_text = path_text(child_pid_file);
    let agent_args = args(&[
        "--turn-script",
        "wait-cancel",
        "--ignore-cancel",
        "--pid-file",
        &agent_text,
        "--child-pid-file",
        &child_text,
    ]);
    save_agent(
        rig,
        "cmd-b101",
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
}

async fn save_b105_agent(rig: &WorkerRig, agent_pid_file: &Path, arrived: &Path, wait_for: &Path) {
    let agent_text = path_text(agent_pid_file);
    let arrived_text = path_text(arrived);
    let wait_text = path_text(wait_for);
    let agent_args = args(&[
        "--turn-script",
        "end-turn",
        "--close-session",
        "--close-arrived-file",
        &arrived_text,
        "--close-wait-for",
        &wait_text,
        "--pid-file",
        &agent_text,
    ]);
    save_agent(
        rig,
        "cmd-b105",
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
}

async fn save_b107_agent(rig: &WorkerRig, markers: &B107Markers) {
    let agent_text = path_text(&markers.agent_pid_file);
    let arrived_text = path_text(&markers.arrived);
    let release_text = path_text(&markers.release);
    let replied_text = path_text(&markers.replied);
    let eof_text = path_text(&markers.eof);
    let agent_args = args(&[
        "--turn-script",
        "end-turn",
        "--close-session",
        "--close-arrived-file",
        &arrived_text,
        "--close-wait-for",
        &release_text,
        "--close-replied-file",
        &replied_text,
        "--disconnect-marker",
        &eof_text,
        "--ignore-stop",
        "--pid-file",
        &agent_text,
    ]);
    save_agent(
        rig,
        "cmd-b107",
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
}

async fn save_b109_agent(
    rig: &WorkerRig,
    agent_pid_file: &Path,
    child_pid_file: &Path,
    request_log: &Path,
) {
    let agent_text = path_text(agent_pid_file);
    let child_text = path_text(child_pid_file);
    let log_text = path_text(request_log);
    let agent_args = args(&[
        "--turn-script",
        "break-transport",
        "--close-session",
        "--request-log",
        &log_text,
        "--pid-file",
        &agent_text,
        "--child-pid-file",
        &child_text,
    ]);
    save_agent(
        rig,
        "cmd-b109",
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A27 and B101: unconfirmed stop leaves the agent and child processes alive.
async fn spec05_a27_b101_unconfirmed_stop_keeps_agent_and_child_alive() {
    let mut config = fast_config();
    config.stop_confirmation_timeout = SHORT_STOP_TIMEOUT;
    let rig = start_rig("spec05-a27-b101", config).await;
    let agent_pid_file = rig.home.path.join(AGENT_PID_FILE);
    let child_pid_file = rig.home.path.join(CHILD_PID_FILE);
    let _guard = FakeAgentCleanupGuard::new(
        &rig.home.path,
        vec![child_pid_file.clone(), agent_pid_file.clone()],
    );
    save_b101_agent(&rig, &agent_pid_file, &child_pid_file).await;
    let mut events = rig.workers.subscribe();
    let request = turn_request(
        "thread-b101-open",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (turn_id, conversation_id) = start_accepted(&rig, &mut events, request).await;
    let _ = next_event(&mut events, |event| {
        activity_text(event).is_some_and(|text| text.contains(WORKING_CHUNK))
    })
    .await;
    let agent_pid = wait_pid_file(&agent_pid_file, FILE_WAIT_TIMEOUT).await;
    let child_pid = wait_pid_file(&child_pid_file, FILE_WAIT_TIMEOUT).await;
    let stop = rig
        .workers
        .stop_turn(TurnStopRequest {
            thread_id: "thread-b101-open".to_string(),
            conversation_id,
            turn_id,
        })
        .await;
    match stop {
        TurnStopReply::Failed { error } => assert_eq!(error.tag, STOP_TIMEOUT_TAG),
        other => panic!("unconfirmed stop must time out: {other:?}"),
    }
    assert!(process_alive(agent_pid), "agent exited after stop timeout");
    assert!(process_alive(child_pid), "child exited after stop timeout");
    stop_rig(rig).await;
    assert_process_gone(agent_pid, "b101-agent-cleanup");
    assert_process_gone(child_pid, "b101-child-cleanup");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A28 and B105: close timeout defaults are 10s and a short timeout sends close promptly.
async fn spec05_a28_b105_orderly_close_timeout_and_short_timeout_sends_close() {
    assert_eq!(ORDERLY_CLOSE_TIMEOUT, EXPECTED_ORDERLY_CLOSE_TIMEOUT);
    assert_eq!(SESSION_CLOSE_TIMEOUT, EXPECTED_ORDERLY_CLOSE_TIMEOUT);
    let config = config_with_close_timeout(SHORT_CLOSE_TIMEOUT);
    let rig = start_rig("spec05-a28-b105", config).await;
    let agent_pid_file = rig.home.path.join(AGENT_PID_FILE);
    let arrived = rig.home.path.join(CLOSE_ARRIVED_FILE);
    let never_created = rig.home.path.join(CLOSE_WAIT_FILE);
    save_b105_agent(&rig, &agent_pid_file, &arrived, &never_created).await;
    run_completed_turn(&rig, "thread-b105-open").await;
    let agent_pid = wait_pid_file(&agent_pid_file, FILE_WAIT_TIMEOUT).await;
    let WorkerRig {
        home, mut system, ..
    } = rig;
    let _guard = FakeAgentCleanupGuard::new(&home.path, vec![agent_pid_file]);
    let close_started = Instant::now();
    system.shutdown().await;
    let elapsed = close_started.elapsed();
    assert!(arrived.is_file(), "session/close was not sent");
    assert!(
        elapsed < SHORT_CLOSE_UPPER_BOUND,
        "shutdown waited past the short close timeout: {elapsed:?}"
    );
    assert_process_gone(agent_pid, "b105-agent");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A28 and B106: orderly close skips session/close when the agent has exited.
async fn spec05_a28_b106_orderly_close_skips_session_close_after_agent_exit() {
    let config = config_with_close_timeout(SHORT_CLOSE_TIMEOUT);
    let rig = start_rig("spec05-a28-b106", config).await;
    let agent_pid_file = rig.home.path.join(AGENT_PID_FILE);
    let request_log = rig.home.path.join(REQUEST_LOG_FILE);
    let agent_text = path_text(&agent_pid_file);
    let log_text = path_text(&request_log);
    let agent_args = args(&[
        "--turn-script",
        "answer-then-exit",
        "--close-session",
        "--request-log",
        &log_text,
        "--pid-file",
        &agent_text,
    ]);
    save_agent(
        &rig,
        "cmd-b106",
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
    run_completed_turn(&rig, "thread-b106-open").await;
    let agent_pid = wait_pid_file(&agent_pid_file, FILE_WAIT_TIMEOUT).await;
    assert_process_gone(agent_pid, "b106-agent-before-close");
    let WorkerRig {
        home, mut system, ..
    } = rig;
    let _guard = FakeAgentCleanupGuard::new(&home.path, vec![agent_pid_file]);
    system.shutdown().await;
    assert!(
        !has_session_close(&request_log),
        "session/close must be skipped after the agent exits"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A28 and B107: agent stdin stays open until session/close finishes.
async fn spec05_a28_b107_stdin_stays_open_until_session_close_finishes() {
    let rig = start_rig("spec05-a28-b107", b107_config()).await;
    let markers = B107Markers::in_home(&rig.home.path);
    save_b107_agent(&rig, &markers).await;
    run_completed_turn(&rig, "thread-b107-open").await;
    let agent_pid = wait_pid_file(&markers.agent_pid_file, FILE_WAIT_TIMEOUT).await;
    let WorkerRig {
        home, mut system, ..
    } = rig;
    let _guard = FakeAgentCleanupGuard::new(&home.path, vec![markers.agent_pid_file]);
    let shutdown = tokio::spawn(async move {
        system.shutdown().await;
    });
    wait_file_exists(&markers.arrived, FILE_WAIT_TIMEOUT).await;
    assert!(
        !markers.eof.exists(),
        "stdin closed before session/close completed"
    );
    std::fs::write(&markers.release, RELEASE_BYTES).expect("write close release marker");
    wait_file_exists(&markers.replied, FILE_WAIT_TIMEOUT).await;
    // Windows force-ends the tree at once, so EOF marker delivery is guaranteed on Unix.
    #[cfg(unix)]
    wait_file_exists(&markers.eof, FILE_WAIT_TIMEOUT).await;
    timeout(SHUTDOWN_JOIN_TIMEOUT, shutdown)
        .await
        .expect("shutdown finished")
        .expect("shutdown task succeeded");
    assert_process_gone(agent_pid, "b107-agent");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A28 and B107: skipping session/close still closes agent stdin on orderly close.
async fn spec05_a28_b107_skip_close_session_closes_stdin() {
    let rig = start_rig("spec05-a28-b107-skip", b107_config()).await;
    let agent_pid_file = rig.home.path.join(AGENT_PID_FILE);
    let request_log = rig.home.path.join(REQUEST_LOG_FILE);
    let eof = rig.home.path.join(DISCONNECT_MARKER_FILE);
    let agent_text = path_text(&agent_pid_file);
    let log_text = path_text(&request_log);
    let eof_text = path_text(&eof);
    let agent_args = args(&[
        "--turn-script",
        "end-turn",
        "--disconnect-marker",
        &eof_text,
        "--ignore-stop",
        "--request-log",
        &log_text,
        "--pid-file",
        &agent_text,
    ]);
    save_agent(
        &rig,
        "cmd-b107-skip",
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
    run_completed_turn(&rig, "thread-b107-skip").await;
    let agent_pid = wait_pid_file(&agent_pid_file, FILE_WAIT_TIMEOUT).await;
    let WorkerRig {
        home, mut system, ..
    } = rig;
    let _guard = FakeAgentCleanupGuard::new(&home.path, vec![agent_pid_file]);
    system.shutdown().await;
    assert!(
        !has_session_close(&request_log),
        "session/close must be skipped when not advertised"
    );
    wait_file_exists(&eof, FILE_WAIT_TIMEOUT).await;
    assert_process_gone(agent_pid, "b107-skip-agent");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A28 and B109: broken transport sends no session/close and ends agent and child.
async fn spec05_a28_b109_broken_transport_skips_session_close_and_ends_tree() {
    let rig = start_rig("spec05-a28-b109", fast_config()).await;
    let agent_pid_file = rig.home.path.join(AGENT_PID_FILE);
    let child_pid_file = rig.home.path.join(CHILD_PID_FILE);
    let request_log = rig.home.path.join(REQUEST_LOG_FILE);
    let _guard = FakeAgentCleanupGuard::new(
        &rig.home.path,
        vec![child_pid_file.clone(), agent_pid_file.clone()],
    );
    save_b109_agent(&rig, &agent_pid_file, &child_pid_file, &request_log).await;
    let mut events = rig.workers.subscribe();
    let request = turn_request(
        "thread-b109-open",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (turn_id, _) = start_accepted(&rig, &mut events, request).await;
    let (status, error, _) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Failed);
    assert!(error.is_some(), "broken transport must report an error");
    let agent_pid = wait_pid_file(&agent_pid_file, FILE_WAIT_TIMEOUT).await;
    let child_pid = wait_pid_file(&child_pid_file, FILE_WAIT_TIMEOUT).await;
    assert_process_gone(agent_pid, "b109-agent");
    assert_process_gone(child_pid, "b109-child");
    assert!(
        !has_session_close(&request_log),
        "session/close must not be sent after a broken transport"
    );
    stop_rig(rig).await;
}
