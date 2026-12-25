mod common;
mod conversation_support;
mod engine_support;

use common::{TempHome, parse_logs};
use conversation_support::{PROJECT_ID, RunningServer, THREAD_ID, wait_run_running};
use engine_support::{
    command_payload, fake_agent_path, send_payload, wait_log_line, workspace_folder,
};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, APPROVAL_REQUEST_RECORD_KIND,
    LOCAL_PROVIDER_ID, read_activity_item_record,
};
use raktar_server::state_home;
use raktar_store::Store;
use raktar_wire::{CREATE_THREAD, SEND_MESSAGE};
use serde_json::json;

const TEST_HOME_NAME: &str = "proof-orderly-cancel";
const AGENT_COMMAND_ID: &str = "cmd-agent-orderly-cancel";
const THREAD_COMMAND_ID: &str = "cmd-thread-ask-first";
const SEND_COMMAND_ID: &str = "cmd-send-orderly-cancel";
const MESSAGE_ID: &str = "message-1";
const FIRST_MESSAGE: &str = "Run wait cancel turn";
const THREAD_TITLE: &str = "Orderly cancel thread";
const DEFAULT_MODEL: &str = "default";
const AGENT_MODELS: &str = "default=Default,other=Other";
const PERMISSION_MODE_ASK_FIRST: &str = "ask_first";
const WORK_STYLE_NORMAL: &str = "normal_work";
const DELIVERY_AUTOMATIC: &str = "automatic";
const REQUEST_LOG_NAME: &str = "requests.txt";
const OUTCOME_FILE_NAME: &str = "permission-outcome.txt";
const METHOD_PROMPT: &str = "session/prompt";
const METHOD_CLOSE: &str = "session/close";
const OUTCOME_CANCELLED: &str = "cancelled";
const EVENT_SERVER_STOPPED: &str = "server_stopped";
const EVENT_SERVER_STOP_CUT: &str = "server_stop_cut";

fn home_file_path(home: &TempHome, name: &str) -> String {
    home.path.join(name).to_string_lossy().into_owned()
}

fn create_ask_first_thread(server: &RunningServer) {
    let thread = command_payload(
        server.port,
        &server.session,
        THREAD_COMMAND_ID,
        CREATE_THREAD,
        json!({
            "thread_id": THREAD_ID,
            "project_id": PROJECT_ID,
            "title": THREAD_TITLE,
            "provider_id": LOCAL_PROVIDER_ID,
            "model": DEFAULT_MODEL,
            "permission_mode": PERMISSION_MODE_ASK_FIRST,
            "work_style": WORK_STYLE_NORMAL,
        }),
    );
    assert_eq!(thread["thread_id"], THREAD_ID);
}

fn send_active_message(server: &RunningServer) {
    let sent = command_payload(
        server.port,
        &server.session,
        SEND_COMMAND_ID,
        SEND_MESSAGE,
        send_payload(THREAD_ID, MESSAGE_ID, FIRST_MESSAGE, DELIVERY_AUTOMATIC),
    );
    assert!(sent["cursor"].as_i64().is_some(), "missing send cursor");
}

fn assert_no_approval_saved(home: &TempHome) {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let approval_rows = store
        .read_model_rows(APPROVAL_REQUEST_RECORD_KIND)
        .expect("read approval request rows");
    assert!(
        approval_rows.is_empty(),
        "expected no approval request rows, found {}",
        approval_rows.len()
    );
    let activity_rows = store
        .read_model_rows(ACTIVITY_ITEM_RECORD_KIND)
        .expect("read activity item rows");
    for row in activity_rows {
        if row
            .thread_id
            .as_deref()
            .is_some_and(|thread_id| thread_id != THREAD_ID)
        {
            continue;
        }
        let item = read_activity_item_record(&row.record_text).expect("decode activity item");
        if item.thread_id == THREAD_ID {
            assert_ne!(
                item.item_type, ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST,
                "unexpected approval activity item saved for thread"
            );
        }
    }
}

#[test]
// Spec 05 B197 and A73: permission ask during orderly stop receives cancelled.
fn spec05_a73_05_orderly_stop_cancels_permission_asked_on_close() {
    let home = TempHome::new(TEST_HOME_NAME);
    let log_path = home_file_path(&home, REQUEST_LOG_NAME);
    let outcome_path = home_file_path(&home, OUTCOME_FILE_NAME);
    let workspace = workspace_folder(&home);
    let binary = fake_agent_path();
    let arguments = [
        "--turn-script",
        "wait-cancel",
        "--close-session",
        "--ask-permission-on-close",
        "--permission-outcome-file",
        outcome_path.as_str(),
        "--request-log",
        log_path.as_str(),
        "--models",
        AGENT_MODELS,
    ];
    let mut server = RunningServer::start(&home);
    server.configure_agent(AGENT_COMMAND_ID, &binary, &arguments);
    server.create_project(&workspace);
    create_ask_first_thread(&server);
    send_active_message(&server);
    let _running = wait_run_running(server.port, &server.session, THREAD_ID);
    wait_log_line(&log_path, METHOD_PROMPT);

    let output = server.stop_in_order();
    let logs = parse_logs(&output.stderr);
    assert!(
        logs.iter().any(|log| log["event"] == EVENT_SERVER_STOPPED),
        "expected server_stopped log line"
    );
    assert!(
        !logs.iter().any(|log| log["event"] == EVENT_SERVER_STOP_CUT),
        "orderly stop cut off worker close before permission cancel"
    );
    let outcome = std::fs::read_to_string(&outcome_path).expect("read permission outcome");
    assert_eq!(outcome.trim(), OUTCOME_CANCELLED);
    let request_log = std::fs::read_to_string(&log_path).expect("read request log");
    assert!(
        request_log.lines().any(|line| line == METHOD_CLOSE),
        "expected request log to contain {METHOD_CLOSE}"
    );
    assert_no_approval_saved(&home);
}
