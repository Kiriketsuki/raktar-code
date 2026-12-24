mod common;
mod conversation_support;
mod engine_support;

use std::path::Path;
use std::time::{Duration, Instant};

use common::process::{
    kill_matching_process, process_alive, wait_no_processes_with_marker, wait_process_gone,
};
use common::{ProcessOutput, TempHome, parse_logs};
use conversation_support::{RunningServer, THREAD_ID, thread_projection};
use engine_support::{command_response, fake_agent_path, wait_log_line, workspace_folder};
use raktar_server::state_home;
use raktar_wire::LOCAL_AGENT_SETTINGS_UPDATE;
use serde_json::{Value, json};

const AGENT_MODELS: &str = "a=Alpha,b=Beta";
const SLOW_CLOSE_DELAY_MS: &str = "300000";
const SLOW_HANDSHAKE_DELAY_MS: &str = "60000";
const REQUEST_LOG_NAME: &str = "orderly-stop-requests.txt";
const AGENT_PID_FILE_NAME: &str = "orderly-stop-agent.pid";
const CHILD_PID_FILE_NAME: &str = "orderly-stop-child.pid";
const AGENT_GONE_WAIT: Duration = Duration::from_secs(15);
const WIDE_STOP_MARGIN: Duration = Duration::from_secs(25);
const CUT_STAGE_PROVIDER_WORKERS: &str = "provider-workers";

struct ProcessCleanupGuard {
    program_name: String,
    home_marker: String,
    pid_files: Vec<String>,
    armed: bool,
}

impl ProcessCleanupGuard {
    fn new(home: &TempHome, pid_files: Vec<String>) -> Self {
        let program_name = fake_agent_path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        let home_marker = home.path.to_string_lossy().into_owned();
        Self {
            program_name,
            home_marker,
            pid_files,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for ProcessCleanupGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        for path in &self.pid_files {
            if let Some(pid) = read_pid_if_present(path) {
                kill_matching_process(pid, &self.program_name, &self.home_marker);
            }
        }
    }
}

#[test]
// Spec 01 B34, 05 B103, 05 B214, and 05 A27: orderly stop with a slow session close exits zero.
fn b214_b103_a27_orderly_stop_with_slow_close_exits_zero() {
    let home = TempHome::new("orderly-stop-slow-close");
    let log_text = home_file_path(&home, REQUEST_LOG_NAME);
    let agent_pid_path = home_file_path(&home, AGENT_PID_FILE_NAME);
    let mut cleanup = ProcessCleanupGuard::new(&home, vec![agent_pid_path.clone()]);
    let arguments = [
        "--turn-script",
        "end-turn",
        "--models",
        AGENT_MODELS,
        "--close-session",
        "--close-session-delay-ms",
        SLOW_CLOSE_DELAY_MS,
        "--pid-file",
        agent_pid_path.as_str(),
        "--request-log",
        log_text.as_str(),
    ];
    let server = start_server_with_live_worker(
        &home,
        "cmd-agent-slow-close",
        "cmd-send-slow-close",
        &arguments,
    );

    let started = Instant::now();
    let output = server.stop_in_order();
    assert_cut_stop_finished(&home, &output, started.elapsed(), &log_text);
    cleanup.disarm();
}

#[test]
// Spec 01 B34, 05 B214, and 05 A27: stop request ends an ignoring agent, its child, and restarts cleanly.
fn b214_a27_orderly_stop_ends_ignoring_agent_and_child_and_restarts_cleanly() {
    let home = TempHome::new("orderly-stop-ignore");
    let log_text = home_file_path(&home, REQUEST_LOG_NAME);
    let agent_pid_path = home_file_path(&home, AGENT_PID_FILE_NAME);
    let child_pid_path = home_file_path(&home, CHILD_PID_FILE_NAME);
    let mut cleanup =
        ProcessCleanupGuard::new(&home, vec![child_pid_path.clone(), agent_pid_path.clone()]);
    let arguments = ignoring_agent_with_child_args(&log_text, &agent_pid_path, &child_pid_path);
    let server =
        start_server_with_live_worker(&home, "cmd-agent-ignore", "cmd-send-ignore", &arguments);
    let child_pid = read_live_child_pid(&child_pid_path);

    let started = Instant::now();
    let output = server.stop_in_order();
    assert_a27_stop_and_restart(&home, &output, started.elapsed(), &log_text, child_pid);
    cleanup.disarm();
}

#[cfg(unix)]
#[test]
// Spec 01 B34, 05 B214, and 05 A27: termination signal ends an ignoring agent, its child, and restarts cleanly.
fn b214_a27_termination_signal_ends_ignoring_agent_and_child_and_restarts_cleanly() {
    let home = TempHome::new("orderly-stop-signal");
    let log_text = home_file_path(&home, REQUEST_LOG_NAME);
    let agent_pid_path = home_file_path(&home, AGENT_PID_FILE_NAME);
    let child_pid_path = home_file_path(&home, CHILD_PID_FILE_NAME);
    let mut cleanup =
        ProcessCleanupGuard::new(&home, vec![child_pid_path.clone(), agent_pid_path.clone()]);
    let arguments = ignoring_agent_with_child_args(&log_text, &agent_pid_path, &child_pid_path);
    let server =
        start_server_with_live_worker(&home, "cmd-agent-signal", "cmd-send-signal", &arguments);
    let child_pid = read_live_child_pid(&child_pid_path);

    let started = Instant::now();
    let status = std::process::Command::new("kill")
        .args(["-TERM", &server.process.id().to_string()])
        .status()
        .expect("send termination signal to server");
    assert!(status.success(), "kill -TERM returned {status}");
    let output = server.wait_exit_expect_zero();
    assert_a27_stop_and_restart(&home, &output, started.elapsed(), &log_text, child_pid);
    cleanup.disarm();
}

#[test]
// Spec 05 B215 and 05 A85: stop while a slow ready check runs exits zero at once and ends the agent.
fn b215_a85_stop_during_slow_ready_check_exits_zero_and_ends_agent() {
    let home = TempHome::new("orderly-stop-ready-check");
    let log_text = home_file_path(&home, REQUEST_LOG_NAME);
    let agent_pid_path = home_file_path(&home, AGENT_PID_FILE_NAME);
    let mut cleanup = ProcessCleanupGuard::new(&home, vec![agent_pid_path.clone()]);
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let server = RunningServer::start(&home);
    let response = command_response(
        server.port,
        &server.session,
        "cmd-slow-ready-check",
        LOCAL_AGENT_SETTINGS_UPDATE,
        json!({
            "enabled": true,
            "executable": binary,
            "arguments": [
                "--slow-handshake-ms",
                SLOW_HANDSHAKE_DELAY_MS,
                "--pid-file",
                agent_pid_path.as_str(),
                "--request-log",
                log_text.as_str(),
            ],
            "environment_variables": [],
        }),
    );
    assert_eq!(response.status, 200);
    wait_log_line(&log_text, "initialize");

    let started = Instant::now();
    let output = server.stop_in_order();
    assert!(
        started.elapsed() < WIDE_STOP_MARGIN,
        "orderly stop during a slow ready check took {:?}",
        started.elapsed()
    );
    assert!(!home.path.join(state_home::OWNER_RUNTIME_FILE_NAME).exists());
    let logs = parse_logs(&output.stderr);
    assert!(logs.iter().any(|log| log["event"] == "server_stopped"));
    assert!(
        !logs.iter().any(|log| log["event"] == "server_stop_cut"),
        "slow ready check should end before the cut limit"
    );
    assert!(
        wait_no_processes_with_marker(&log_text, AGENT_GONE_WAIT),
        "the ready check agent process stayed alive after orderly stop"
    );
    cleanup.disarm();
}

fn home_file_path(home: &TempHome, name: &str) -> String {
    home.path.join(name).to_string_lossy().into_owned()
}

fn read_pid_if_present(path: &str) -> Option<u32> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
}

fn ignoring_agent_with_child_args<'a>(
    log_text: &'a str,
    agent_pid_path: &'a str,
    child_pid_path: &'a str,
) -> [&'a str; 14] {
    [
        "--turn-script",
        "end-turn",
        "--models",
        AGENT_MODELS,
        "--ignore-stop",
        "--close-session",
        "--close-session-delay-ms",
        SLOW_CLOSE_DELAY_MS,
        "--pid-file",
        agent_pid_path,
        "--child-pid-file",
        child_pid_path,
        "--request-log",
        log_text,
    ]
}

fn read_live_child_pid(path: &str) -> u32 {
    let text = std::fs::read_to_string(path).expect("read child pid file");
    let pid = text.trim().parse::<u32>().expect("parse child pid");
    assert!(
        process_alive(pid),
        "expected the child process {pid} to be alive before server stop"
    );
    pid
}

fn start_server_with_live_worker(
    home: &TempHome,
    agent_command_id: &str,
    send_command_id: &str,
    arguments: &[&str],
) -> RunningServer {
    let workspace = workspace_folder(home);
    let binary = fake_agent_path();
    let mut server = RunningServer::start(home);
    server.configure_agent(agent_command_id, &binary, arguments);
    server.create_project(&workspace);
    server.create_thread();
    let mut thread = server.open_thread();
    thread.send_and_wait_answer(&server, send_command_id, "message-1", "First message");
    server
}

fn assert_a27_stop_and_restart(
    home: &TempHome,
    output: &ProcessOutput,
    elapsed: Duration,
    marker: &str,
    child_pid: u32,
) {
    assert_cut_stop_finished(home, output, elapsed, marker);
    assert!(
        wait_process_gone(child_pid, AGENT_GONE_WAIT),
        "the child process {child_pid} stayed alive after orderly stop"
    );
    assert_restart_opens_storage_cleanly(home);
}

fn assert_restart_opens_storage_cleanly(home: &TempHome) {
    let restarted = RunningServer::start(home);
    let projection = thread_projection(restarted.port, &restarted.session, THREAD_ID);
    assert_eq!(projection["thread"]["thread_id"], THREAD_ID);
    assert!(
        projection["runs"]
            .as_array()
            .is_some_and(|runs| !runs.is_empty()),
        "restarted server storage did not keep the completed run"
    );
    let restart_output = restarted.stop_in_order();
    let logs = parse_logs(&restart_output.stderr);
    assert!(logs.iter().any(|log| log["event"] == "server_stopped"));
    assert!(
        !logs
            .iter()
            .any(|log| log["event"] == "store_shutdown_checkpoint_failed"),
        "storage checkpoint failed after restart"
    );
}

fn assert_cut_stop_finished(
    home: &TempHome,
    output: &ProcessOutput,
    elapsed: Duration,
    marker: &str,
) {
    assert!(
        elapsed < WIDE_STOP_MARGIN,
        "orderly stop took {elapsed:?}, beyond the wide margin {WIDE_STOP_MARGIN:?}"
    );
    assert!(!home.path.join(state_home::OWNER_RUNTIME_FILE_NAME).exists());
    let logs = parse_logs(&output.stderr);
    assert_cut_log(&logs, CUT_STAGE_PROVIDER_WORKERS, &home.path);
    assert!(logs.iter().any(|log| log["event"] == "server_stopped"));
    assert!(
        !logs
            .iter()
            .any(|log| log["event"] == "store_shutdown_checkpoint_failed"),
        "storage checkpoint failed during cut stop"
    );
    assert!(
        wait_no_processes_with_marker(marker, AGENT_GONE_WAIT),
        "the agent process stayed alive after orderly stop"
    );
}

fn assert_cut_log(logs: &[Value], expected_cut: &str, home_path: &Path) {
    let cut_logs: Vec<&Value> = logs
        .iter()
        .filter(|log| log["event"] == "server_stop_cut")
        .collect();
    assert_eq!(cut_logs.len(), 1, "expected one server_stop_cut log line");
    let Some(cut_log) = cut_logs.first() else {
        panic!("expected one server_stop_cut log line");
    };
    assert_eq!(cut_log["cut"], expected_cut);
    let rendered = cut_log.to_string();
    let home_text = home_path.to_string_lossy();
    assert!(
        !rendered.contains(home_text.as_ref()),
        "server_stop_cut log must not contain a local path: {rendered}"
    );
}
