mod common;
mod provider_worker_support;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use common::process::{kill_matching_process, process_alive, wait_process_gone};
use provider_worker_support::{
    WorkerRig, activity_text, agent_settings, args, fake_agent_path, fast_config, log_lines,
    next_event, save_agent, simple_turn, start_accepted, start_rig, stop_rig, turn_request,
    wait_turn_end,
};
use raktar_messages::{PermissionMode, TurnStopReply, TurnStopRequest, WorkStyle};
use raktar_provider_acp::{AcpOptions, SESSION_CLOSE_TIMEOUT};
use raktar_server::provider_worker::{
    ORDERLY_CLOSE_TIMEOUT, ProviderEvent, ProviderTurnStatus, ProviderWorkerConfig,
};
use serde_json::Value;
use tokio::sync::broadcast::{self, error::TryRecvError};
use tokio::time::timeout;
use tracing_subscriber::fmt::MakeWriter;

const AGENT_PID_FILE: &str = "agent.pid";
const CHILD_PID_FILE: &str = "child.pid";
const REQUEST_LOG_FILE: &str = "requests.log";
const CLOSE_ARRIVED_FILE: &str = "close.arrived";
const CLOSE_WAIT_FILE: &str = "close.release";
const CLOSE_REPLIED_FILE: &str = "close.replied";
const DISCONNECT_MARKER_FILE: &str = "disconnect.eof";
const SESSION_CLOSE_METHOD: &str = "session/close";
const STOP_TIMEOUT_TAG: &str = "stop-timeout";
const CLOSE_SESSION_FAILED_EVENT: &str = "provider_worker_close_session_failed";
const EXPECTED_ORDERLY_CLOSE_TIMEOUT: Duration = Duration::from_secs(10);
const SHORT_STOP_TIMEOUT: Duration = Duration::from_millis(150);
const SHORT_CLOSE_TIMEOUT: Duration = Duration::from_millis(250);
const SHORT_CLOSE_LOWER_BOUND: Duration = Duration::from_millis(200);
const SHORT_CLOSE_UPPER_BOUND: Duration = Duration::from_secs(5);
const B107_CLOSE_TIMEOUT: Duration = Duration::from_secs(4);
const B107_STOP_GRACE_MS: u64 = 500;
const FILE_POLL_INTERVAL: Duration = Duration::from_millis(10);
const FILE_WAIT_TIMEOUT: Duration = Duration::from_secs(15);
const PROCESS_EXIT_TIMEOUT: Duration = Duration::from_secs(15);
const SHUTDOWN_JOIN_TIMEOUT: Duration = Duration::from_secs(15);
const PIPE_EOF_SETTLE_DELAY: Duration = Duration::from_millis(200);
const WORKING_CHUNK: &str = "Working.";
const RELEASE_BYTES: &[u8] = b"go";

static CAPTURED_LOGS: Mutex<String> = Mutex::new(String::new());
static LOG_TEST_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

#[derive(Clone, Copy)]
struct CaptureWriter;

impl<'a> MakeWriter<'a> for CaptureWriter {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        CaptureWriter
    }
}

impl io::Write for CaptureWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        logs_mut().push_str(&String::from_utf8_lossy(bytes));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn logs_mut() -> MutexGuard<'static, String> {
    match CAPTURED_LOGS.lock() {
        Ok(logs) => logs,
        Err(poisoned) => poisoned.into_inner(),
    }
}

async fn lock_log_capture() -> tokio::sync::MutexGuard<'static, ()> {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        let subscriber = tracing_subscriber::fmt()
            .json()
            .flatten_event(true)
            .with_current_span(false)
            .with_span_list(false)
            .with_target(false)
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(CaptureWriter)
            .finish();
        tracing::subscriber::set_global_default(subscriber)
            .expect("the log capture subscriber must install");
    });
    LOG_TEST_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await
}

fn single_worker_id(rig: &WorkerRig) -> String {
    let workers = rig.workers.snapshot().workers;
    assert_eq!(workers.len(), 1, "expected one provider worker record");
    workers[0].id.clone()
}

fn close_session_failed_events(worker_id: &str) -> Vec<String> {
    logs_mut()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter(|line| {
            let entry: Value =
                serde_json::from_str(line).expect("captured log line must be valid json");
            entry["event"] == CLOSE_SESSION_FAILED_EVENT && entry["worker_id"] == worker_id
        })
        .map(str::to_owned)
        .collect()
}

fn assert_no_close_session_failed(worker_id: &str) {
    let unexpected = close_session_failed_events(worker_id);
    assert!(
        unexpected.is_empty(),
        "unexpected {CLOSE_SESSION_FAILED_EVENT} events: {unexpected:?}"
    );
}

fn assert_has_close_session_failed(worker_id: &str) {
    let matched = close_session_failed_events(worker_id);
    assert!(
        !matched.is_empty(),
        "expected {CLOSE_SESSION_FAILED_EVENT} event for worker {worker_id}"
    );
}

fn assert_turn_still_running(
    rig: &WorkerRig,
    events: &mut broadcast::Receiver<ProviderEvent>,
    turn_id: &str,
) {
    let snapshot = rig.workers.snapshot();
    let turn = snapshot
        .turns
        .iter()
        .find(|record| record.id == turn_id)
        .expect("turn must stay in snapshot after stop timeout");
    assert_eq!(turn.status, ProviderTurnStatus::Running);
    assert!(
        turn.completed_at.is_none(),
        "turn must not have completed_at"
    );
    loop {
        match events.try_recv() {
            Ok(ProviderEvent::TurnEnded {
                turn_id: ended_id, ..
            }) => assert_ne!(ended_id, turn_id, "turn must not emit TurnEnded"),
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Closed) => panic!("provider event channel closed"),
        }
    }
}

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

async fn wait_until<T>(
    limit: Duration,
    label: &str,
    path: &Path,
    mut check: impl FnMut() -> Option<T>,
) -> T {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {label} {}",
            path.display()
        );
        tokio::time::sleep(FILE_POLL_INTERVAL).await;
    }
}

async fn wait_pid_file(path: &Path, limit: Duration) -> u32 {
    wait_until(limit, "pid file", path, || read_pid(path)).await
}

async fn wait_file_exists(path: &Path, limit: Duration) {
    wait_until(limit, "marker file", path, || path.is_file().then_some(())).await;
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

async fn save_fake_agent(
    rig: &WorkerRig,
    command_id: &str,
    flags: &[&str],
    pairs: &[(&str, String)],
) {
    let mut raw = Vec::with_capacity(flags.len() + pairs.len() * 2);
    raw.extend(flags.iter().copied());
    for (flag, value) in pairs {
        raw.extend([*flag, value.as_str()]);
    }
    save_agent(
        rig,
        command_id,
        agent_settings(&fake_agent_path(), &args(&raw)),
    )
    .await;
}

async fn save_b101_agent(rig: &WorkerRig, agent_pid_file: &Path, child_pid_file: &Path) {
    let pairs = [
        ("--turn-script", "wait-cancel".to_string()),
        ("--pid-file", path_text(agent_pid_file)),
        ("--child-pid-file", path_text(child_pid_file)),
    ];
    save_fake_agent(rig, "cmd-b101", &["--ignore-cancel"], &pairs).await;
}

async fn save_b105_agent(rig: &WorkerRig, agent_pid_file: &Path, arrived: &Path, wait_for: &Path) {
    let pairs = [
        ("--turn-script", "end-turn".to_string()),
        ("--close-arrived-file", path_text(arrived)),
        ("--close-wait-for", path_text(wait_for)),
        ("--pid-file", path_text(agent_pid_file)),
    ];
    save_fake_agent(rig, "cmd-b105", &["--close-session"], &pairs).await;
}

async fn save_b107_agent(rig: &WorkerRig, markers: &B107Markers) {
    let pairs = [
        ("--turn-script", "end-turn".to_string()),
        ("--close-arrived-file", path_text(&markers.arrived)),
        ("--close-wait-for", path_text(&markers.release)),
        ("--close-replied-file", path_text(&markers.replied)),
        ("--disconnect-marker", path_text(&markers.eof)),
        ("--pid-file", path_text(&markers.agent_pid_file)),
    ];
    save_fake_agent(
        rig,
        "cmd-b107",
        &["--close-session", "--ignore-stop"],
        &pairs,
    )
    .await;
}

async fn save_b109_agent(
    rig: &WorkerRig,
    agent_pid_file: &Path,
    child_pid_file: &Path,
    request_log: &Path,
) {
    let pairs = [
        ("--turn-script", "break-transport".to_string()),
        ("--request-log", path_text(request_log)),
        ("--pid-file", path_text(agent_pid_file)),
        ("--child-pid-file", path_text(child_pid_file)),
    ];
    save_fake_agent(rig, "cmd-b109", &["--close-session"], &pairs).await;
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
            turn_id: turn_id.clone(),
        })
        .await;
    match stop {
        TurnStopReply::Failed { error } => assert_eq!(error.tag, STOP_TIMEOUT_TAG),
        other => panic!("unconfirmed stop must time out: {other:?}"),
    }
    assert_turn_still_running(&rig, &mut events, &turn_id);
    assert!(process_alive(agent_pid), "agent exited after stop timeout");
    assert!(process_alive(child_pid), "child exited after stop timeout");
    stop_rig(rig).await;
    assert_process_gone(agent_pid, "b101-agent-cleanup");
    assert_process_gone(child_pid, "b101-child-cleanup");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A28 and B105: close timeout defaults are 10s and a short timeout sends close promptly.
async fn spec05_a28_b105_orderly_close_timeout_and_short_timeout_sends_close() {
    let _log_guard = lock_log_capture().await;
    assert_eq!(ORDERLY_CLOSE_TIMEOUT, EXPECTED_ORDERLY_CLOSE_TIMEOUT);
    assert_eq!(SESSION_CLOSE_TIMEOUT, EXPECTED_ORDERLY_CLOSE_TIMEOUT);
    assert_eq!(
        ProviderWorkerConfig::default().close_session_timeout,
        EXPECTED_ORDERLY_CLOSE_TIMEOUT
    );
    assert_eq!(
        AcpOptions::default().close_session_timeout,
        EXPECTED_ORDERLY_CLOSE_TIMEOUT
    );
    let config = config_with_close_timeout(SHORT_CLOSE_TIMEOUT);
    let rig = start_rig("spec05-a28-b105", config).await;
    let agent_pid_file = rig.home.path.join(AGENT_PID_FILE);
    let arrived = rig.home.path.join(CLOSE_ARRIVED_FILE);
    let never_created = rig.home.path.join(CLOSE_WAIT_FILE);
    save_b105_agent(&rig, &agent_pid_file, &arrived, &never_created).await;
    run_completed_turn(&rig, "thread-b105-open").await;
    let agent_pid = wait_pid_file(&agent_pid_file, FILE_WAIT_TIMEOUT).await;
    let worker_id = single_worker_id(&rig);
    logs_mut().clear();
    let WorkerRig {
        home, mut system, ..
    } = rig;
    let _guard = FakeAgentCleanupGuard::new(&home.path, vec![agent_pid_file]);
    let close_started = Instant::now();
    system.shutdown().await;
    let elapsed = close_started.elapsed();
    assert!(arrived.is_file(), "session/close was not sent");
    assert_has_close_session_failed(&worker_id);
    assert!(
        elapsed >= SHORT_CLOSE_LOWER_BOUND,
        "shutdown returned before the short close timeout: {elapsed:?}"
    );
    assert!(
        elapsed < SHORT_CLOSE_UPPER_BOUND,
        "shutdown waited past the short close timeout: {elapsed:?}"
    );
    assert_process_gone(agent_pid, "b105-agent");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A28 and B106: orderly close skips session/close when the agent has exited.
async fn spec05_a28_b106_orderly_close_skips_session_close_after_agent_exit() {
    let _log_guard = lock_log_capture().await;
    let config = config_with_close_timeout(SHORT_CLOSE_TIMEOUT);
    let rig = start_rig("spec05-a28-b106", config).await;
    let agent_pid_file = rig.home.path.join(AGENT_PID_FILE);
    let request_log = rig.home.path.join(REQUEST_LOG_FILE);
    let pairs = [
        ("--turn-script", "end-turn".to_string()),
        ("--request-log", path_text(&request_log)),
        ("--pid-file", path_text(&agent_pid_file)),
    ];
    save_fake_agent(&rig, "cmd-b106", &["--close-session"], &pairs).await;
    run_completed_turn(&rig, "thread-b106-open").await;
    let agent_pid = wait_pid_file(&agent_pid_file, FILE_WAIT_TIMEOUT).await;
    let guard = FakeAgentCleanupGuard::new(&rig.home.path, vec![agent_pid_file]);
    kill_matching_process(agent_pid, &guard.program_name, &guard.home_marker);
    assert_process_gone(agent_pid, "b106-agent-before-close");
    // Idle workers expose no event or status change on agent EOF; wait for the driver pipe read.
    tokio::time::sleep(PIPE_EOF_SETTLE_DELAY).await;
    let worker_id = single_worker_id(&rig);
    logs_mut().clear();
    let WorkerRig {
        home, mut system, ..
    } = rig;
    let _keep_home = home;
    system.shutdown().await;
    assert_no_close_session_failed(&worker_id);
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
    let pairs = [
        ("--turn-script", "end-turn".to_string()),
        ("--disconnect-marker", path_text(&eof)),
        ("--request-log", path_text(&request_log)),
        ("--pid-file", path_text(&agent_pid_file)),
    ];
    save_fake_agent(&rig, "cmd-b107-skip", &["--ignore-stop"], &pairs).await;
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
    let _log_guard = lock_log_capture().await;
    let rig = start_rig("spec05-a28-b109", fast_config()).await;
    let agent_pid_file = rig.home.path.join(AGENT_PID_FILE);
    let child_pid_file = rig.home.path.join(CHILD_PID_FILE);
    let request_log = rig.home.path.join(REQUEST_LOG_FILE);
    let _guard = FakeAgentCleanupGuard::new(
        &rig.home.path,
        vec![child_pid_file.clone(), agent_pid_file.clone()],
    );
    save_b109_agent(&rig, &agent_pid_file, &child_pid_file, &request_log).await;
    logs_mut().clear();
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
    let worker_id = single_worker_id(&rig);
    let agent_pid = wait_pid_file(&agent_pid_file, FILE_WAIT_TIMEOUT).await;
    let child_pid = wait_pid_file(&child_pid_file, FILE_WAIT_TIMEOUT).await;
    assert_process_gone(agent_pid, "b109-agent");
    assert_process_gone(child_pid, "b109-child");
    assert!(
        !has_session_close(&request_log),
        "session/close must not be sent after a broken transport"
    );
    stop_rig(rig).await;
    assert_no_close_session_failed(&worker_id);
}
