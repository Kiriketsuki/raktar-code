mod common;
mod conversation_support;
mod engine_support;

use std::time::Duration;

use common::TempHome;
use common::process::wait_no_processes_with_marker;
use conversation_support::RunningServer;
use engine_support::{fake_agent_path, workspace_folder};
use raktar_server::state_home;

const AGENT_MODELS: &str = "a=Alpha,b=Beta";
const SLOW_CLOSE_DELAY_MS: &str = "300000";
const REQUEST_LOG_NAME: &str = "orderly-stop-requests.txt";
const AGENT_GONE_WAIT: Duration = Duration::from_secs(15);

#[test]
// Owner rule of 24 December, 01 B34 and 05 B103: orderly stop with a slow agent close exits zero.
fn owner_rule_24_dec_b34_b103_t1_orderly_stop_with_slow_close_exits_zero() {
    let home = TempHome::new("orderly-stop-t1");
    let workspace = workspace_folder(&home);
    let request_log = home.path.join(REQUEST_LOG_NAME);
    let log_text = request_log.to_string_lossy().into_owned();
    let binary = fake_agent_path();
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

    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-t1", &binary, &arguments);
    server.create_project(&workspace);
    server.create_thread();
    let mut thread = server.open_thread();
    thread.send_and_wait_answer(&server, "cmd-send-t1", "message-1", "First message");

    let _output = server.stop_in_order();
    assert!(!home.path.join(state_home::OWNER_RUNTIME_FILE_NAME).exists());
    assert!(
        wait_no_processes_with_marker(&log_text, AGENT_GONE_WAIT),
        "the agent process stayed alive after orderly stop"
    );
}
