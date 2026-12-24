mod common;
mod conversation_support;
mod engine_support;

use common::TempHome;
use conversation_support::{
    CONVERSATION_NOTICE_TEXT, RunningServer, THREAD_CONVERSATION_RECORD_KIND, THREAD_ID,
    clear_request_log, count_log_line, count_log_prefix, log_lines, thread_projection,
};
use engine_support::{fake_agent_path, workspace_folder};
use raktar_server::state_home;
use raktar_store::Store;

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

#[test]
fn b208_b209_b210_load_error_opens_new_conversation_with_one_notice() {
    let home = TempHome::new("conversation-restart-load-error");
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
    let run_id = send_turn(
        &mut thread,
        &server,
        "cmd-send-2",
        "message-2",
        "Second message",
    );
    assert_eq!(
        count_log_line(&request_log, "session/load id=old-session"),
        1
    );
    assert_eq!(count_log_line(&request_log, "session/new"), 1);
    assert_eq!(count_log_line(&request_log, "session/prompt"), 1);
    let record = read_conversation_record(&home).expect("conversation record");
    assert!(record.contains("new-session"));
    assert!(!record.contains("old-session"));
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    assert!(error_items_for_run(&projection, &run_id).is_empty());
    assert_notice_before_message(&projection, &run_id, "message-2");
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
