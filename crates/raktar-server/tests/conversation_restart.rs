mod common;
mod conversation_support;
mod engine_support;

use std::path::Path;

use common::TempHome;
use conversation_support::{
    CONVERSATION_NOTICE_TEXT, RunningServer, THREAD_CONVERSATION_RECORD_KIND, THREAD_ID,
    clear_request_log, count_log_line, count_log_prefix, log_lines, thread_projection,
    wait_run_running,
};
use engine_support::{
    command_payload, fake_agent_path, send_payload, wait_log_line, workspace_folder,
};
use raktar_core::RESTART_NOTICE_TEXT;
use raktar_server::state_home;
use raktar_store::Store;
use raktar_wire::SEND_MESSAGE;

const OLD_SESSION_ID: &str = "old-session";
const NEW_SESSION_ID: &str = "new-session";
const THIRD_SESSION_ID: &str = "third-session";
const SESSION_LOAD_OLD_LINE: &str = "session/load id=old-session";
const SESSION_LOAD_NEW_LINE: &str = "session/load id=new-session";
const SESSION_NEW_LINE: &str = "session/new";
const SESSION_PROMPT_LINE: &str = "session/prompt";
const REQUEST_LOG_FILE: &str = "requests.txt";
const FAILED_STATUS: &str = "failed";
const WARNING_STATUS: &str = "warning";
const NOTICE_ITEM_TYPE: &str = "notice";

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
                    item["type"] == "notice" && item["body"]["text"] == CONVERSATION_NOTICE_TEXT
                })
                .collect()
        })
        .unwrap_or_default()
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
                .filter(|item| item["type"] == "error" && item["run_id"].as_str() == Some(run_id))
                .collect()
        })
        .unwrap_or_default()
}

fn assert_notice_before_message(
    projection: &serde_json::Value,
    run_id: &str,
    user_message_id: &str,
) {
    let notices = notice_items(projection);
    assert_eq!(notices.len(), 1, "one notice for the new conversation");
    assert_eq!(notices[0]["run_id"].as_str(), Some(run_id));
    let message = projection["items"]
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .find(|item| item["item_id"].as_str() == Some(user_message_id))
        })
        .expect("the person message item");
    assert!(
        notices[0]["ordinal"].as_u64() < message["ordinal"].as_u64(),
        "the notice stands before the person message"
    );
}

fn send_turn(
    thread: &mut conversation_support::ThreadClient,
    server: &RunningServer,
    command_id: &str,
    message_id: &str,
    text: &str,
) -> String {
    thread.send_and_wait_answer(server, command_id, message_id, text)
}

#[test]
fn a5_b13_b14_b15_b17_restart_after_ordered_stop_and_kill_loads_same_conversation() {
    let home = TempHome::new("conversation-restart-order-kill");
    let workspace = workspace_folder(&home);
    let request_log = home.path.join("requests.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    let binary = fake_agent_path();
    let arguments = [
        "--turn-script",
        "end-turn",
        "--load-session",
        "--request-log",
        log_text.as_str(),
    ];

    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-1", &binary, &arguments);
    clear_request_log(&request_log);
    server.create_project(&workspace);
    server.create_thread();
    let mut thread = server.open_thread();
    send_turn(
        &mut thread,
        &server,
        "cmd-send-1",
        "message-1",
        "First message",
    );
    send_turn(
        &mut thread,
        &server,
        "cmd-send-2",
        "message-2",
        "Second message",
    );
    assert_eq!(count_log_line(&request_log, "session/new"), 1);
    assert_eq!(count_log_line(&request_log, "session/prompt"), 2);
    assert_eq!(count_log_prefix(&request_log, "session/load"), 0);
    assert!(
        read_conversation_record(&home)
            .expect("conversation record")
            .contains("scripted-session")
    );
    server.stop_in_order();

    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-2", &binary, &arguments);
    clear_request_log(&request_log);
    let mut thread = server.open_thread();
    send_turn(
        &mut thread,
        &server,
        "cmd-send-3",
        "message-3",
        "Third message",
    );
    assert_eq!(count_log_line(&request_log, "session/new"), 0);
    assert_eq!(
        count_log_line(&request_log, "session/load id=scripted-session"),
        1
    );
    assert_eq!(count_log_line(&request_log, "session/prompt"), 1);
    server.hard_kill();

    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-3", &binary, &arguments);
    clear_request_log(&request_log);
    let mut thread = server.open_thread();
    send_turn(
        &mut thread,
        &server,
        "cmd-send-4",
        "message-4",
        "Fourth message",
    );
    assert_eq!(count_log_line(&request_log, "session/new"), 0);
    assert_eq!(
        count_log_line(&request_log, "session/load id=scripted-session"),
        1
    );
    assert_eq!(count_log_line(&request_log, "session/prompt"), 1);
    assert!(
        log_lines(&request_log)
            .iter()
            .any(|line| line == "session/load")
    );
    server.stop_in_order();
}

#[test]
fn b15_b83_restart_with_resume_only_loads_the_same_conversation() {
    let home = TempHome::new("conversation-restart-resume");
    let workspace = workspace_folder(&home);
    let request_log = home.path.join("requests.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    let binary = fake_agent_path();
    let arguments = [
        "--turn-script",
        "end-turn",
        "--resume-session",
        "--session-id",
        "resume-session",
        "--request-log",
        log_text.as_str(),
    ];
    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-1", &binary, &arguments);
    clear_request_log(&request_log);
    server.create_project(&workspace);
    server.create_thread();
    let mut thread = server.open_thread();
    send_turn(
        &mut thread,
        &server,
        "cmd-send-1",
        "message-1",
        "First message",
    );
    assert_eq!(count_log_line(&request_log, "session/new"), 1);
    assert_eq!(count_log_line(&request_log, "session/prompt"), 1);
    assert!(
        read_conversation_record(&home)
            .expect("conversation record")
            .contains("resume-session")
    );
    server.stop_in_order();

    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-2", &binary, &arguments);
    clear_request_log(&request_log);
    let mut thread = server.open_thread();
    send_turn(
        &mut thread,
        &server,
        "cmd-send-2",
        "message-2",
        "Second message",
    );
    assert_eq!(count_log_line(&request_log, "session/new"), 0);
    assert_eq!(
        count_log_line(&request_log, "session/resume id=resume-session"),
        1
    );
    assert_eq!(count_log_line(&request_log, "session/prompt"), 1);
    server.stop_in_order();
}

#[test]
fn b208_b209_b210_b212_neither_call_opens_new_conversation_with_one_notice() {
    let home = TempHome::new("conversation-restart-neither");
    let workspace = workspace_folder(&home);
    let request_log = home.path.join("requests.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    let binary = fake_agent_path();
    let first_arguments = [
        "--turn-script",
        "end-turn",
        "--session-id",
        "old-session",
        "--request-log",
        log_text.as_str(),
    ];
    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-1", &binary, &first_arguments);
    clear_request_log(&request_log);
    server.create_project(&workspace);
    server.create_thread();
    let mut thread = server.open_thread();
    send_turn(
        &mut thread,
        &server,
        "cmd-send-1",
        "message-1",
        "First message",
    );
    assert!(
        read_conversation_record(&home)
            .expect("conversation record")
            .contains("old-session")
    );
    server.stop_in_order();

    let second_arguments = [
        "--turn-script",
        "end-turn",
        "--session-id",
        "new-session",
        "--request-log",
        log_text.as_str(),
    ];
    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-2", &binary, &second_arguments);
    clear_request_log(&request_log);
    let mut thread = server.open_thread();
    let run_id = send_turn(
        &mut thread,
        &server,
        "cmd-send-2",
        "message-2",
        "Second message",
    );
    assert_eq!(count_log_line(&request_log, "session/new"), 1);
    assert_eq!(count_log_line(&request_log, "session/prompt"), 1);
    assert_eq!(count_log_prefix(&request_log, "session/load"), 0);
    assert_eq!(count_log_prefix(&request_log, "session/resume"), 0);
    let record = read_conversation_record(&home).expect("conversation record");
    assert!(record.contains("new-session"));
    assert!(!record.contains("old-session"));
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    assert!(error_items_for_run(&projection, &run_id).is_empty());
    assert_notice_before_message(&projection, &run_id, "message-2");

    send_turn(
        &mut thread,
        &server,
        "cmd-send-3",
        "message-3",
        "Third message",
    );
    assert_eq!(count_log_line(&request_log, "session/new"), 1);
    assert_eq!(count_log_line(&request_log, "session/prompt"), 2);
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    assert_eq!(notice_items(&projection).len(), 1);
    server.stop_in_order();
}

fn any_notice_item(projection: &serde_json::Value) -> bool {
    projection["items"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item["type"] == NOTICE_ITEM_TYPE))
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
    send_turn(
        &mut thread,
        &server,
        "cmd-send-1",
        "message-1",
        "First message",
    );
    assert_record_has_only(home, OLD_SESSION_ID, NEW_SESSION_ID);
    server.stop_in_order();
}

fn assert_a35_load_error_restart(home: &TempHome, request_log: &Path, binary: &Path) {
    let log_text = request_log.to_string_lossy().into_owned();
    let arguments = [
        "--turn-script",
        "end-turn",
        "--load-session",
        "--fail-load",
        "--session-id",
        NEW_SESSION_ID,
        "--request-log",
        log_text.as_str(),
    ];
    let mut server = RunningServer::start(home);
    server.configure_agent("cmd-agent-2", binary, &arguments);
    clear_request_log(request_log);
    let mut thread = server.open_thread();
    let run_id = send_turn(
        &mut thread,
        &server,
        "cmd-send-2",
        "message-2",
        "Second message",
    );
    assert_eq!(count_log_line(request_log, SESSION_LOAD_OLD_LINE), 1);
    assert_eq!(count_log_line(request_log, SESSION_NEW_LINE), 1);
    assert_eq!(count_log_line(request_log, SESSION_PROMPT_LINE), 1);
    assert_record_has_only(home, NEW_SESSION_ID, OLD_SESSION_ID);
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    assert!(error_items_for_run(&projection, &run_id).is_empty());
    assert_notice_before_message(&projection, &run_id, "message-2");
    send_turn(
        &mut thread,
        &server,
        "cmd-send-3",
        "message-3",
        "Third message",
    );
    assert_eq!(count_log_line(request_log, SESSION_NEW_LINE), 1);
    assert_eq!(count_log_line(request_log, SESSION_PROMPT_LINE), 2);
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    assert_eq!(notice_items(&projection).len(), 1);
    server.stop_in_order();
}

fn assert_a35_third_start(home: &TempHome, request_log: &Path, binary: &Path) {
    let log_text = request_log.to_string_lossy().into_owned();
    let arguments = [
        "--turn-script",
        "end-turn",
        "--load-session",
        "--session-id",
        THIRD_SESSION_ID,
        "--request-log",
        log_text.as_str(),
    ];
    let mut server = RunningServer::start(home);
    server.configure_agent("cmd-agent-3", binary, &arguments);
    clear_request_log(request_log);
    let mut thread = server.open_thread();
    send_turn(
        &mut thread,
        &server,
        "cmd-send-4",
        "message-4",
        "Fourth message",
    );
    assert_eq!(count_log_line(request_log, SESSION_LOAD_NEW_LINE), 1);
    assert_eq!(count_log_line(request_log, SESSION_NEW_LINE), 0);
    assert_eq!(count_log_line(request_log, SESSION_PROMPT_LINE), 1);
    assert_record_has_only(home, NEW_SESSION_ID, THIRD_SESSION_ID);
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    assert_eq!(notice_items(&projection).len(), 1);
    server.stop_in_order();
}

// Spec 05 A35, B208, B209, B210.
#[test]
fn a35_b208_b209_b210_load_error_opens_new_conversation_with_one_notice() {
    let home = TempHome::new("conversation-restart-load-error");
    let request_log = home.path.join(REQUEST_LOG_FILE);
    let binary = fake_agent_path();
    seed_old_load_session(&home, &request_log, &binary);
    assert_a35_load_error_restart(&home, &request_log, &binary);
    assert_a35_third_start(&home, &request_log, &binary);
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
    let ok_run = send_turn(thread, server, "cmd-send-3", "message-3", "Third message");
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

#[test]
fn b211_process_end_during_load_fails_and_next_turn_loads_again() {
    let home = TempHome::new("conversation-restart-load-exit");
    let workspace = workspace_folder(&home);
    let request_log = home.path.join("requests.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    let binary = fake_agent_path();
    let first_arguments = [
        "--turn-script",
        "end-turn",
        "--load-session",
        "--session-id",
        "old-session",
        "--request-log",
        log_text.as_str(),
    ];
    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-1", &binary, &first_arguments);
    clear_request_log(&request_log);
    server.create_project(&workspace);
    server.create_thread();
    let mut thread = server.open_thread();
    send_turn(
        &mut thread,
        &server,
        "cmd-send-1",
        "message-1",
        "First message",
    );
    server.stop_in_order();

    let second_arguments = [
        "--turn-script",
        "end-turn",
        "--load-session",
        "--exit-on-load",
        "--session-id",
        "new-session",
        "--request-log",
        log_text.as_str(),
    ];
    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-2", &binary, &second_arguments);
    clear_request_log(&request_log);
    let mut thread = server.open_thread();
    let (first_failed_run, status) =
        thread.send_and_wait_run_end(&server, "cmd-send-2", "message-2", "Second message");
    assert_eq!(status, "failed");
    assert_eq!(
        count_log_line(&request_log, "session/load id=old-session"),
        1
    );
    assert_eq!(count_log_line(&request_log, "session/new"), 0);
    assert_eq!(count_log_line(&request_log, "session/prompt"), 0);
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    assert_eq!(error_items_for_run(&projection, &first_failed_run).len(), 1);
    assert!(notice_items(&projection).is_empty());
    let record = read_conversation_record(&home).expect("conversation record");
    assert!(record.contains("old-session"));
    assert!(!record.contains("new-session"));

    let (second_failed_run, status) =
        thread.send_and_wait_run_end(&server, "cmd-send-3", "message-3", "Third message");
    assert_eq!(status, "failed");
    assert_eq!(
        count_log_line(&request_log, "session/load id=old-session"),
        2
    );
    assert_eq!(count_log_line(&request_log, "session/new"), 0);
    assert_eq!(count_log_line(&request_log, "session/prompt"), 0);
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    assert_eq!(
        error_items_for_run(&projection, &second_failed_run).len(),
        1
    );
    assert!(notice_items(&projection).is_empty());
    assert!(
        read_conversation_record(&home)
            .expect("conversation record")
            .contains("old-session")
    );
    server.stop_in_order();
}

#[test]
fn b210_b211_crash_restart_notices_stay_in_their_own_runs() {
    let home = TempHome::new("conversation-restart-crash-notices");
    let workspace = workspace_folder(&home);
    let request_log = home.path.join("requests.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    let binary = fake_agent_path();
    let first_arguments = [
        "--turn-script",
        "wait-cancel",
        "--load-session",
        "--session-id",
        "old-session",
        "--request-log",
        log_text.as_str(),
    ];
    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-1", &binary, &first_arguments);
    clear_request_log(&request_log);
    server.create_project(&workspace);
    server.create_thread();
    let sent = command_payload(
        server.port,
        &server.session,
        "cmd-send-1",
        SEND_MESSAGE,
        send_payload(THREAD_ID, "message-1", "First message", "automatic"),
    );
    assert!(sent["cursor"].as_i64().is_some());
    let running = wait_run_running(server.port, &server.session, THREAD_ID);
    let old_run_id = running["runs"]
        .as_array()
        .and_then(|runs| runs.iter().find(|run| run["status"] == "running"))
        .and_then(|run| run["run_id"].as_str())
        .expect("running run")
        .to_string();
    wait_log_line(&log_text, "session/prompt");
    server.hard_kill();

    let second_arguments = [
        "--turn-script",
        "end-turn",
        "--load-session",
        "--fail-load",
        "--session-id",
        "new-session",
        "--request-log",
        log_text.as_str(),
    ];
    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-2", &binary, &second_arguments);
    clear_request_log(&request_log);
    let mut thread = server.open_thread();
    let new_run_id = send_turn(
        &mut thread,
        &server,
        "cmd-send-2",
        "message-2",
        "Second message",
    );
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    let items = projection["items"].as_array().expect("items");
    let old_notices: Vec<&serde_json::Value> = items
        .iter()
        .filter(|item| {
            item["run_id"].as_str() == Some(old_run_id.as_str()) && item["type"] == "notice"
        })
        .collect();
    assert_eq!(old_notices.len(), 1, "old run has one restart notice");
    assert_eq!(old_notices[0]["body"]["text"], RESTART_NOTICE_TEXT);
    let new_notices: Vec<&serde_json::Value> = items
        .iter()
        .filter(|item| {
            item["run_id"].as_str() == Some(new_run_id.as_str()) && item["type"] == "notice"
        })
        .collect();
    assert_eq!(new_notices.len(), 1, "new run has one conversation notice");
    assert_eq!(new_notices[0]["body"]["text"], CONVERSATION_NOTICE_TEXT);
    let old_last = items
        .iter()
        .filter(|item| item["run_id"].as_str() == Some(old_run_id.as_str()))
        .max_by_key(|item| item["ordinal"].as_u64().unwrap_or(0))
        .expect("old run item");
    assert_eq!(old_last["item_id"], old_notices[0]["item_id"]);
    let restart_ordinal = old_notices[0]["ordinal"].as_u64().expect("restart ordinal");
    let conversation_ordinal = new_notices[0]["ordinal"]
        .as_u64()
        .expect("conversation ordinal");
    assert!(
        restart_ordinal < conversation_ordinal,
        "restart notice comes before the new conversation notice"
    );
    assert_notice_before_message(&projection, &new_run_id, "message-2");
    assert!(error_items_for_run(&projection, &old_run_id).is_empty());
    assert!(error_items_for_run(&projection, &new_run_id).is_empty());
    let old_run = projection["runs"]
        .as_array()
        .and_then(|runs| {
            runs.iter()
                .find(|run| run["run_id"].as_str() == Some(old_run_id.as_str()))
        })
        .expect("old run row");
    assert_eq!(old_run["status"], "cancelled");
    server.stop_in_order();
}
