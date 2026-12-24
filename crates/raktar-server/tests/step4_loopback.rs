mod common;
mod engine_support;

use std::path::Path;

use common::http::{Response, envelope, request};
use common::ws::WebSocketClient;
use engine_support::{
    CATALOG_STREAM, ENVIRONMENT_STREAM, HTTP_OK, THREAD_STREAM, assert_cursor_only,
    assert_no_internal_errors, assert_unknown_thread, command_payload,
    configure_local_agent_on_socket, history_response, open_socket, process_session,
    project_payload, send_payload, spawn_process, subscribe, thread_payload, wait_catalog_update,
    wait_file_line, wait_run_status, wait_snapshot, wait_thread_event, wait_until_ready,
    workspace_folder,
};
use raktar_core::LOCAL_PROVIDER_ID;
use raktar_wire::{
    CATALOG_CHANGE_THREAD_REMOVED, CREATE_THREAD, DELETE_THREAD, PROJECT_CREATE,
    PROVIDER_RECORD_READ, RENAME_THREAD, RETIRE_THREAD, SEND_MESSAGE, STOP_THREAD,
};
use serde_json::json;

const PROVIDER_RECORDS_PATH: &str = "/v1/providers/records";
const ENVIRONMENT_SUB_ID: &str = "sub-env";
const CATALOG_SUB_ID: &str = "sub-catalog";
const EXPECTED_PROVIDER_COUNT: usize = 1;
const MIN_PROMPT_COUNT: usize = 2;

fn post_read(port: u16, path: &str, session: &str, id: &str, name: &str) -> Response {
    let body = envelope("command", Some(id), name, json!({}));
    let auth = format!("Bearer {session}");
    request(
        port,
        "POST",
        path,
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &auth),
        ],
        Some(&body),
    )
}

fn wait_queued_run(client: &mut WebSocketClient, message_id: &str) {
    wait_thread_event(client, "queued run", |event| {
        event["type"] == "run.created"
            && event["payload"]["user_message_id"] == message_id
            && event["payload"]["status"] == "queued"
    });
}

fn verify_welcome_reads(port: u16, session: &str) {
    let providers = post_read(
        port,
        PROVIDER_RECORDS_PATH,
        session,
        "req-providers",
        PROVIDER_RECORD_READ,
    );
    assert_eq!(providers.status, HTTP_OK);
    let records = providers.json()["payload"]["provider_records"]
        .as_array()
        .expect("provider_records")
        .clone();
    assert_eq!(records.len(), EXPECTED_PROVIDER_COUNT);
    assert_eq!(records[0]["provider_id"], LOCAL_PROVIDER_ID);
    assert_eq!(records[0]["status"], "ready");
}

fn run_first_thread_retire_flow(
    port: u16,
    session: &str,
    catalog: &mut common::ws::WebSocketClient,
) {
    command_payload(
        port,
        session,
        "cmd-thread-1",
        CREATE_THREAD,
        thread_payload("project-1", "thread-1", "First thread"),
    );
    let mut thread_ws = open_socket(port, session);
    subscribe(
        &mut thread_ws,
        "sub-thread-1",
        THREAD_STREAM,
        json!({"thread_id": "thread-1", "stream_text": false}),
    );
    wait_snapshot(&mut thread_ws, "sub-thread-1");

    command_payload(
        port,
        session,
        "cmd-send-1",
        SEND_MESSAGE,
        send_payload("thread-1", "msg-1", "Complete this turn", "automatic"),
    );
    wait_run_status(&mut thread_ws, "completed");

    let retired = command_payload(
        port,
        session,
        "cmd-retire-1",
        RETIRE_THREAD,
        json!({"thread_id": "thread-1"}),
    );
    assert!(retired["cursor"].as_i64().is_some());
    let retired_update = wait_catalog_update(catalog, |payload| {
        payload["change"]["record"]["id"] == "thread-1"
            && payload["change"]["location"] == "retired"
    });
    assert_eq!(retired_update.payload["change"]["record"]["retired"], true);
}

fn rename_and_subscribe_second_thread(
    port: u16,
    session: &str,
    catalog: &mut common::ws::WebSocketClient,
) -> common::ws::WebSocketClient {
    command_payload(
        port,
        session,
        "cmd-thread-2",
        CREATE_THREAD,
        thread_payload("project-1", "thread-2", "Second thread"),
    );
    let renamed = command_payload(
        port,
        session,
        "cmd-rename-2",
        RENAME_THREAD,
        json!({"thread_id": "thread-2", "title": "Renamed second"}),
    );
    assert!(renamed["cursor"].as_i64().is_some());
    wait_catalog_update(catalog, |payload| {
        payload["change"]["record"]["id"] == "thread-2"
            && payload["change"]["record"]["title"] == "Renamed second"
    });
    let mut thread_ws = open_socket(port, session);
    subscribe(
        &mut thread_ws,
        "sub-thread-2",
        THREAD_STREAM,
        json!({"thread_id": "thread-2", "stream_text": false}),
    );
    wait_snapshot(&mut thread_ws, "sub-thread-2");
    thread_ws
}

fn queue_and_stop_second_thread(
    port: u16,
    session: &str,
    request_log_text: &str,
    thread_ws: &mut common::ws::WebSocketClient,
) {
    command_payload(
        port,
        session,
        "cmd-send-2",
        SEND_MESSAGE,
        send_payload("thread-2", "msg-2", "Hold this run", "automatic"),
    );
    wait_until_ready(
        || {
            std::fs::read_to_string(request_log_text)
                .map(|text| {
                    text.lines()
                        .filter(|line| *line == "session/prompt")
                        .count()
                        >= MIN_PROMPT_COUNT
                })
                .unwrap_or(false)
        },
        "second run did not reach the agent",
    );
    wait_run_status(thread_ws, "running");

    command_payload(
        port,
        session,
        "cmd-queue-3",
        SEND_MESSAGE,
        send_payload("thread-2", "msg-3", "Queued message", "queue"),
    );
    wait_queued_run(thread_ws, "msg-3");

    command_payload(
        port,
        session,
        "cmd-stop-2",
        STOP_THREAD,
        json!({"thread_id": "thread-2"}),
    );
    wait_file_line(Path::new(request_log_text), "session/cancel");
    wait_run_status(thread_ws, "interrupted");
}

fn delete_and_verify_hidden(port: u16, session: &str, catalog: &mut WebSocketClient) {
    let deleted = command_payload(
        port,
        session,
        "cmd-delete-2",
        DELETE_THREAD,
        json!({"thread_id": "thread-2"}),
    );
    assert!(assert_cursor_only(&deleted) > 0);
    wait_catalog_update(catalog, |payload| {
        payload["change"]["type"] == CATALOG_CHANGE_THREAD_REMOVED
            && payload["change"]["id"] == "thread-2"
    });
    let history = history_response(port, session, "thread-2");
    assert_unknown_thread(&history);
}

fn configure_step4_agent(
    port: u16,
    session: &str,
    command_id: &str,
    script: &str,
    request_log_text: &str,
    env_ws: &mut WebSocketClient,
) {
    configure_local_agent_on_socket(
        port,
        session,
        command_id,
        &[
            "--turn-script",
            script,
            "--models",
            "default=Default",
            "--request-log",
            request_log_text,
        ],
        env_ws,
    );
}

fn open_environment_socket(port: u16, session: &str) -> WebSocketClient {
    let mut env_ws = open_socket(port, session);
    subscribe(
        &mut env_ws,
        ENVIRONMENT_SUB_ID,
        ENVIRONMENT_STREAM,
        json!({}),
    );
    let env_snapshot = wait_snapshot(&mut env_ws, ENVIRONMENT_SUB_ID);
    assert!(env_snapshot.payload["startup_report"]["start_folder"].is_string());
    env_ws
}

fn open_catalog_socket(port: u16, session: &str) -> WebSocketClient {
    let mut catalog = open_socket(port, session);
    subscribe(&mut catalog, CATALOG_SUB_ID, CATALOG_STREAM, json!({}));
    wait_snapshot(&mut catalog, CATALOG_SUB_ID);
    catalog
}

fn create_project(port: u16, session: &str, workspace: &str) {
    let project = command_payload(
        port,
        session,
        "cmd-project-1",
        PROJECT_CREATE,
        project_payload("project-1", "Step Four", workspace),
    );
    assert_eq!(project["project"]["project_id"], "project-1");
}

#[test]
fn step4_loopback_project_thread_message_queue_stop_rename_retire_delete_and_ready_check() {
    let home = common::TempHome::new("engine-step4-loopback");
    let workspace = workspace_folder(&home);
    let request_log_text = home
        .path
        .join("step4-requests.txt")
        .to_string_lossy()
        .into_owned();
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);

    let mut env_ws = open_environment_socket(port, &session);
    configure_step4_agent(
        port,
        &session,
        "cmd-agent-full",
        "full",
        &request_log_text,
        &mut env_ws,
    );
    verify_welcome_reads(port, &session);

    let mut catalog = open_catalog_socket(port, &session);
    create_project(port, &session, &workspace);
    run_first_thread_retire_flow(port, &session, &mut catalog);
    configure_step4_agent(
        port,
        &session,
        "cmd-agent-cancel",
        "wait-cancel",
        &request_log_text,
        &mut env_ws,
    );

    let mut thread_ws = rename_and_subscribe_second_thread(port, &session, &mut catalog);
    queue_and_stop_second_thread(port, &session, &request_log_text, &mut thread_ws);
    delete_and_verify_hidden(port, &session, &mut catalog);

    let output = process.finish();
    assert_no_internal_errors(&output);
}
