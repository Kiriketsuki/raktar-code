mod common;
mod conversation_support;
mod engine_support;

use common::{TempHome, parse_logs};
use conversation_support::RunningServer;
use engine_support::{command_response, fake_agent_path, wait_log_line, workspace_folder};
use raktar_wire::LOCAL_AGENT_SETTINGS_UPDATE;
use serde_json::{Value, json};

const AGENT_MODELS: &str = "a=Alpha,b=Beta";
const EVENT_HOST_EVENT_DROPPED: &str = "provider_worker_host_event_dropped";
const SLOW_HANDSHAKE_DELAY_MS: &str = "60000";
const REQUEST_LOG_NAME: &str = "shutdown-log-noise-requests.txt";

#[test]
fn normal_ready_check_end_and_server_stop_log_no_drop_warning() {
    let home = TempHome::new("shutdown-log-ready");
    let binary = fake_agent_path();
    let mut server = RunningServer::start(&home);
    server.configure_agent(
        "cmd-ready-agent",
        &binary,
        &["--models", AGENT_MODELS, "--delete-session"],
    );
    let output = server.stop_in_order();
    assert_no_host_event_drop_logs(&output.stderr);
}

#[test]
fn normal_worker_turn_and_server_stop_log_no_drop_warning() {
    let home = TempHome::new("shutdown-log-worker");
    let workspace = workspace_folder(&home);
    let binary = fake_agent_path();
    let mut server = RunningServer::start(&home);
    server.configure_agent(
        "cmd-worker-agent",
        &binary,
        &[
            "--turn-script",
            "end-turn",
            "--models",
            AGENT_MODELS,
            "--close-session",
        ],
    );
    server.create_project(&workspace);
    server.create_thread();
    let mut thread = server.open_thread();
    thread.send_and_wait_answer(&server, "cmd-send-clean", "message-1", "First message");
    let output = server.stop_in_order();
    assert_no_host_event_drop_logs(&output.stderr);
}

#[test]
fn server_stop_during_slow_ready_check_logs_no_drop_warning() {
    let home = TempHome::new("shutdown-log-slow-ready");
    let log_text = home
        .path
        .join(REQUEST_LOG_NAME)
        .to_string_lossy()
        .into_owned();
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let server = RunningServer::start(&home);
    let response = command_response(
        server.port,
        &server.session,
        "cmd-slow-ready-agent",
        LOCAL_AGENT_SETTINGS_UPDATE,
        json!({
            "enabled": true,
            "executable": binary,
            "arguments": [
                "--slow-handshake-ms",
                SLOW_HANDSHAKE_DELAY_MS,
                "--request-log",
                log_text.as_str(),
            ],
            "environment_variables": [],
        }),
    );
    assert_eq!(response.status, 200);
    wait_log_line(&log_text, "initialize");
    let output = server.stop_in_order();
    assert_no_host_event_drop_logs(&output.stderr);
}

fn assert_no_host_event_drop_logs(stderr: &[String]) {
    let logs = parse_logs(stderr);
    assert!(
        logs.iter().any(|log| log["event"] == "server_stopped"),
        "expected a server_stopped log entry"
    );
    let dropped: Vec<&Value> = logs
        .iter()
        .filter(|log| log["event"] == EVENT_HOST_EVENT_DROPPED)
        .collect();
    assert!(
        dropped.is_empty(),
        "expected no {EVENT_HOST_EVENT_DROPPED} warning on normal shutdown: {dropped:?}"
    );
}
