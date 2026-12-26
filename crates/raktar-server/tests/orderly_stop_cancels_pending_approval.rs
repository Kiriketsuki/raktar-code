mod common;
mod conversation_support;
mod engine_support;

use common::{TempHome, parse_logs};
use conversation_support::{PROJECT_ID, RunningServer, THREAD_ID, poll_thread_projection};
use engine_support::{
    FRAME_TIMEOUT, command_payload, fake_agent_path, send_payload, workspace_folder,
};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_CANCELLED, APPROVAL_REQUEST_RECORD_KIND,
    LOCAL_PROVIDER_ID, approval_request_row_id, read_activity_item_record,
    read_approval_request_record,
};
use raktar_server::state_home;
use raktar_store::Store;
use raktar_wire::{CREATE_THREAD, SEND_MESSAGE};
use serde_json::json;

const TEST_HOME_NAME: &str = "orderly-stop-pending-approval";
const AGENT_COMMAND_ID: &str = "cmd-agent-pending-approval";
const THREAD_COMMAND_ID: &str = "cmd-thread-pending-approval";
const SEND_COMMAND_ID: &str = "cmd-send-pending-approval";
const MESSAGE_ID: &str = "message-1";
const FIRST_MESSAGE: &str = "Run approval turn";
const THREAD_TITLE: &str = "Pending approval stop thread";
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
const ANSWER_STATE_UNAVAILABLE: &str = "unavailable";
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

fn wait_pending_request_id(server: &RunningServer) -> String {
    let projection = poll_thread_projection(
        server.port,
        &server.session,
        THREAD_ID,
        FRAME_TIMEOUT,
        "a pending approval request",
        |projection| {
            projection["pending_requests"]
                .as_array()
                .is_some_and(|requests| !requests.is_empty())
        },
    );
    projection["pending_requests"][0]["request_id"]
        .as_str()
        .expect("pending request id")
        .to_string()
}

fn assert_approval_cancelled_in_store(home: &TempHome, request_id: &str) {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let record_text = store
        .read_model_row(APPROVAL_REQUEST_RECORD_KIND, request_id)
        .expect("read approval record")
        .expect("approval record row");
    let record = read_approval_request_record(&record_text).expect("decode approval record");
    assert_eq!(record.state, OUTCOME_CANCELLED);
    assert_eq!(record.answer_state, ANSWER_STATE_UNAVAILABLE);
    let row_id = approval_request_row_id(request_id);
    let row_text = store
        .read_model_row(ACTIVITY_ITEM_RECORD_KIND, &row_id)
        .expect("read activity row")
        .expect("approval activity row");
    let row = read_activity_item_record(&row_text).expect("decode activity row");
    assert_eq!(row.status, ACTIVITY_ITEM_STATUS_CANCELLED);
}

#[test]
// Spec 05 A10, A73, B39, B106 and B197: orderly stop sends cancelled to a waiting approval.
fn spec05_a10_a73_orderly_stop_cancels_pending_approval_request() {
    let home = TempHome::new(TEST_HOME_NAME);
    let log_path = home_file_path(&home, REQUEST_LOG_NAME);
    let outcome_path = home_file_path(&home, OUTCOME_FILE_NAME);
    let workspace = workspace_folder(&home);
    let binary = fake_agent_path();
    let arguments = [
        "--turn-script",
        "full",
        "--close-session",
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
    let request_id = wait_pending_request_id(&server);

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
        request_log.lines().any(|line| line == METHOD_PROMPT),
        "expected request log to contain {METHOD_PROMPT}"
    );
    assert!(
        !request_log.lines().any(|line| line == METHOD_CLOSE),
        "orderly stop must skip {METHOD_CLOSE} when an approval waited"
    );
    assert_approval_cancelled_in_store(&home, &request_id);
}
