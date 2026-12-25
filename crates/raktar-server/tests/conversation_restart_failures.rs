mod common;
mod conversation_support;
mod engine_support;

use std::path::Path;

use common::TempHome;
use conversation_support::{
    CONVERSATION_NOTICE_TEXT, RunningServer, THREAD_CONVERSATION_RECORD_KIND, THREAD_ID,
    clear_request_log, count_log_line, thread_projection,
};
use engine_support::{fake_agent_path, workspace_folder};
use raktar_server::state_home;
use raktar_store::Store;

const OLD_SESSION_ID: &str = "old-session";
const NEW_SESSION_ID: &str = "new-session";
const THIRD_SESSION_ID: &str = "third-session";
const SESSION_LOAD_OLD_LINE: &str = "session/load id=old-session";
const SESSION_NEW_LINE: &str = "session/new";
const SESSION_PROMPT_LINE: &str = "session/prompt";
const REQUEST_LOG_FILE: &str = "requests.txt";
const FAILED_STATUS: &str = "failed";
const WARNING_STATUS: &str = "warning";
const NOTICE_ITEM_TYPE: &str = "notice";
const ERROR_ITEM_TYPE: &str = "error";

fn read_conversation_record(home: &TempHome) -> Option<String> {
    let store = Store::open(state_home::database_path(&home.path)).expect("read store");
    store
        .read_model_row(THREAD_CONVERSATION_RECORD_KIND, THREAD_ID)
        .expect("read conversation record")
}

fn notice_items(projection: &serde_json::Value) -> Vec<&serde_json::Value> {
    projection["items"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|item| {
                    item["type"] == NOTICE_ITEM_TYPE
                        && item["body"]["text"] == CONVERSATION_NOTICE_TEXT
                })
                .collect()
        })
        .unwrap_or_default()
}

fn any_notice_item(projection: &serde_json::Value) -> bool {
    projection["items"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item["type"] == NOTICE_ITEM_TYPE))
}

fn error_items_for_run<'a>(
    projection: &'a serde_json::Value,
    run_id: &str,
) -> Vec<&'a serde_json::Value> {
    projection["items"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|item| {
                    item["type"] == ERROR_ITEM_TYPE && item["run_id"].as_str() == Some(run_id)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn assert_record_has_only(home: &TempHome, expected: &str, absent: &str) {
    let record = read_conversation_record(home).expect("conversation record");
    assert!(record.contains(expected));
    assert!(!record.contains(absent));
}

fn seed_old_load_session(home: &TempHome, request_log: &Path, binary: &Path) {
    let workspace = workspace_folder(home);
    let log_text = request_log.to_string_lossy().into_owned();
    let arguments = [
        "--turn-script",
        "end-turn",
        "--load-session",
        "--session-id",
        OLD_SESSION_ID,
        "--request-log",
        log_text.as_str(),
    ];
    let mut server = RunningServer::start(home);
    server.configure_agent("cmd-agent-1", binary, &arguments);
    clear_request_log(request_log);
    server.create_project(&workspace);
    server.create_thread();
    let mut thread = server.open_thread();
    thread.send_and_wait_answer(&server, "cmd-send-1", "message-1", "First message");
    assert_record_has_only(home, OLD_SESSION_ID, NEW_SESSION_ID);
    server.stop_in_order();
}

fn assert_a82_both_fail_turn(
    home: &TempHome,
    server: &RunningServer,
    thread: &mut conversation_support::ThreadClient,
    request_log: &Path,
) {
    let (failed_run, status) =
        thread.send_and_wait_run_end(server, "cmd-send-2", "message-2", "Second message");
    assert_eq!(status, FAILED_STATUS);
    assert_eq!(count_log_line(request_log, SESSION_LOAD_OLD_LINE), 1);
    assert_eq!(count_log_line(request_log, SESSION_NEW_LINE), 1);
    assert_eq!(count_log_line(request_log, SESSION_PROMPT_LINE), 0);
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    assert_eq!(error_items_for_run(&projection, &failed_run).len(), 1);
    assert!(notice_items(&projection).is_empty());
    assert!(!any_notice_item(&projection));
    assert_record_has_only(home, OLD_SESSION_ID, NEW_SESSION_ID);
}

fn assert_a82_recovery_turn(
    home: &TempHome,
    server: &mut RunningServer,
    thread: &mut conversation_support::ThreadClient,
    request_log: &Path,
    binary: &Path,
) {
    let log_text = request_log.to_string_lossy().into_owned();
    let recover_arguments = [
        "--turn-script",
        "end-turn",
        "--load-session",
        "--session-id",
        THIRD_SESSION_ID,
        "--request-log",
        log_text.as_str(),
    ];
    server.configure_agent("cmd-agent-3", binary, &recover_arguments);
    clear_request_log(request_log);
    let ok_run = thread.send_and_wait_answer(server, "cmd-send-3", "message-3", "Third message");
    assert_eq!(count_log_line(request_log, SESSION_LOAD_OLD_LINE), 1);
    assert_eq!(count_log_line(request_log, SESSION_NEW_LINE), 0);
    assert_eq!(count_log_line(request_log, SESSION_PROMPT_LINE), 1);
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    assert!(notice_items(&projection).is_empty());
    assert!(!any_notice_item(&projection));
    assert!(error_items_for_run(&projection, &ok_run).is_empty());
    assert_record_has_only(home, OLD_SESSION_ID, THIRD_SESSION_ID);
}

// Spec 05 A82, B209, B210.
#[test]
fn a82_b209_b210_load_and_new_both_fail_with_no_notice_then_old_loads() {
    let home = TempHome::new("conversation-restart-a82-both-fail");
    let request_log = home.path.join(REQUEST_LOG_FILE);
    let log_text = request_log.to_string_lossy().into_owned();
    let binary = fake_agent_path();
    seed_old_load_session(&home, &request_log, &binary);
    let fail_arguments = [
        "--turn-script",
        "end-turn",
        "--load-session",
        "--fail-load",
        "--fail-session",
        "--session-id",
        NEW_SESSION_ID,
        "--request-log",
        log_text.as_str(),
    ];
    let mut server = RunningServer::start(&home);
    server.configure_agent_expect_status("cmd-agent-2", &binary, &fail_arguments, WARNING_STATUS);
    clear_request_log(&request_log);
    let mut thread = server.open_thread();
    assert_a82_both_fail_turn(&home, &server, &mut thread, &request_log);
    assert_a82_recovery_turn(&home, &mut server, &mut thread, &request_log, &binary);
    server.stop_in_order();
}

struct ExitTurnCase<'a> {
    expected_loads: usize,
    command_id: &'a str,
    message_id: &'a str,
    text: &'a str,
}

fn assert_b211_exit_turn(
    home: &TempHome,
    server: &RunningServer,
    thread: &mut conversation_support::ThreadClient,
    request_log: &Path,
    case: &ExitTurnCase<'_>,
) {
    let (failed_run, status) =
        thread.send_and_wait_run_end(server, case.command_id, case.message_id, case.text);
    assert_eq!(status, FAILED_STATUS);
    assert_eq!(
        count_log_line(request_log, SESSION_LOAD_OLD_LINE),
        case.expected_loads
    );
    assert_eq!(count_log_line(request_log, SESSION_NEW_LINE), 0);
    assert_eq!(count_log_line(request_log, SESSION_PROMPT_LINE), 0);
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    assert_eq!(error_items_for_run(&projection, &failed_run).len(), 1);
    assert!(notice_items(&projection).is_empty());
    assert_record_has_only(home, OLD_SESSION_ID, NEW_SESSION_ID);
}

#[test]
fn b211_process_end_during_load_fails_and_next_turn_loads_again() {
    let home = TempHome::new("conversation-restart-load-exit");
    let request_log = home.path.join(REQUEST_LOG_FILE);
    let log_text = request_log.to_string_lossy().into_owned();
    let binary = fake_agent_path();
    seed_old_load_session(&home, &request_log, &binary);
    let exit_arguments = [
        "--turn-script",
        "end-turn",
        "--load-session",
        "--exit-on-load",
        "--session-id",
        NEW_SESSION_ID,
        "--request-log",
        log_text.as_str(),
    ];
    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-2", &binary, &exit_arguments);
    clear_request_log(&request_log);
    let mut thread = server.open_thread();
    let first_case = ExitTurnCase {
        expected_loads: 1,
        command_id: "cmd-send-2",
        message_id: "message-2",
        text: "Second message",
    };
    let second_case = ExitTurnCase {
        expected_loads: 2,
        command_id: "cmd-send-3",
        message_id: "message-3",
        text: "Third message",
    };
    assert_b211_exit_turn(&home, &server, &mut thread, &request_log, &first_case);
    assert_b211_exit_turn(&home, &server, &mut thread, &request_log, &second_case);
    server.stop_in_order();
}
