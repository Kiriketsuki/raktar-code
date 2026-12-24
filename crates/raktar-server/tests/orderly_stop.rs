mod common;
mod conversation_support;
mod engine_support;

use std::path::Path;
use std::time::{Duration, Instant};

use common::process::wait_no_processes_with_marker;
use common::{ProcessOutput, TempHome, parse_logs};
use conversation_support::RunningServer;
use engine_support::{command_response, fake_agent_path, wait_log_line, workspace_folder};
use raktar_server::state_home;
use raktar_wire::LOCAL_AGENT_SETTINGS_UPDATE;
use serde_json::{Value, json};

const AGENT_MODELS: &str = "a=Alpha,b=Beta";
const SLOW_CLOSE_DELAY_MS: &str = "300000";
const SLOW_HANDSHAKE_DELAY_MS: &str = "60000";
const REQUEST_LOG_NAME: &str = "orderly-stop-requests.txt";
const AGENT_GONE_WAIT: Duration = Duration::from_secs(15);
const WIDE_STOP_MARGIN: Duration = Duration::from_secs(25);
const CUT_STAGE_PROVIDER_WORKERS: &str = "provider-workers";

#[test]
// Owner rule of 24 December, 01 B34 and 05 B103: orderly stop with a slow agent close exits zero.
fn owner_rule_24_dec_b34_b103_t1_orderly_stop_with_slow_close_exits_zero() {
    let home = TempHome::new("orderly-stop-t1");
    let log_text = request_log_path(&home);
    let arguments = [
        "--turn-script",
        "end-turn",
        "--models",
        AGENT_MODELS,
        "--close-session",
        "--close-session-delay-ms",
        SLOW_CLOSE_DELAY_MS,
        "--request-log",
        log_text.as_str(),
    ];
    let server = start_server_with_live_worker(&home, "cmd-agent-t1", "cmd-send-t1", &arguments);

    let started = Instant::now();
    let output = server.stop_in_order();
    assert_cut_stop_finished(&home, &output, started.elapsed(), &log_text);
}

#[test]
// Owner rule of 24 December, 01 B34 and 05 B103: orderly stop with an agent ignoring stop exits zero.
fn owner_rule_24_dec_b34_b103_t2_orderly_stop_with_agent_ignoring_stop_exits_zero() {
    let home = TempHome::new("orderly-stop-t2");
    let log_text = request_log_path(&home);
    let arguments = [
        "--turn-script",
        "end-turn",
        "--models",
        AGENT_MODELS,
        "--ignore-stop",
        "--request-log",
        log_text.as_str(),
    ];
    let server = start_server_with_live_worker(&home, "cmd-agent-t2", "cmd-send-t2", &arguments);

    let started = Instant::now();
    let output = server.stop_in_order();
    assert_orderly_stop_finished(&home, &output, started.elapsed(), &log_text, cfg!(unix));
}

#[cfg(unix)]
#[test]
// Owner rule of 24 December, 01 B34 and 05 B103: termination signal with an agent ignoring stop exits zero.
fn owner_rule_24_dec_b34_b103_t3_termination_signal_with_agent_ignoring_stop_exits_zero() {
    let home = TempHome::new("orderly-stop-t3");
    let log_text = request_log_path(&home);
    let arguments = [
        "--turn-script",
        "end-turn",
        "--models",
        AGENT_MODELS,
        "--ignore-stop",
        "--request-log",
        log_text.as_str(),
    ];
    let server = start_server_with_live_worker(&home, "cmd-agent-t3", "cmd-send-t3", &arguments);

    let started = Instant::now();
    let status = std::process::Command::new("kill")
        .args(["-TERM", &server.process.id().to_string()])
        .status()
        .expect("send termination signal to server");
    assert!(status.success(), "kill -TERM returned {status}");
    let output = server.wait_exit_expect_zero();
    assert_cut_stop_finished(&home, &output, started.elapsed(), &log_text);
}

#[test]
// Owner rule of 24 December, 01 B34 and 05 B103: stop while a slow ready check runs exits zero at once.
fn owner_rule_24_dec_b34_b103_stop_during_slow_ready_check_exits_zero() {
    let home = TempHome::new("orderly-stop-ready-check");
    let log_text = request_log_path(&home);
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
}

fn request_log_path(home: &TempHome) -> String {
    home.path
        .join(REQUEST_LOG_NAME)
        .to_string_lossy()
        .into_owned()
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

fn assert_cut_stop_finished(
    home: &TempHome,
    output: &ProcessOutput,
    elapsed: Duration,
    marker: &str,
) {
    assert_orderly_stop_finished(home, output, elapsed, marker, true);
}

fn assert_orderly_stop_finished(
    home: &TempHome,
    output: &ProcessOutput,
    elapsed: Duration,
    marker: &str,
    expect_cut: bool,
) {
    assert!(
        elapsed < WIDE_STOP_MARGIN,
        "orderly stop took {elapsed:?}, beyond the wide margin {WIDE_STOP_MARGIN:?}"
    );
    assert!(!home.path.join(state_home::OWNER_RUNTIME_FILE_NAME).exists());
    let logs = parse_logs(&output.stderr);
    if expect_cut {
        assert_cut_log(&logs, CUT_STAGE_PROVIDER_WORKERS, &home.path);
    }
    assert!(logs.iter().any(|log| log["event"] == "server_stopped"));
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
