mod common;
mod engine_support;

use std::time::Instant;

use common::http::{Response, envelope, request};
use engine_support::{
    FRAME_TIMEOUT, assert_error, command_payload, command_response, expect_frame, fake_agent_path,
    open_socket, process_session, project_payload, send_payload, spawn_process, subscribe,
    thread_payload, wait_for_update, wait_log_line, wait_until, workspace_folder,
};
use raktar_core::LOCAL_PROVIDER_ID;
use raktar_wire::{
    CATALOG_CHANGE_THREAD_REMOVED, CREATE_THREAD, DELETE_THREAD, Envelope, EnvelopeKind,
    LOCAL_AGENT_SETTINGS_UPDATE, PROJECT_CREATE, PROVIDER_RECORD_READ, RENAME_THREAD,
    RETIRE_THREAD, SEND_MESSAGE, STARTUP_REPORT_READ, STOP_THREAD,
};
use serde_json::{Value, json};

const PROVIDER_RECORDS_PATH: &str = "/v1/providers/records";
const STARTUP_REPORT_PATH: &str = "/v1/environment/startup-report";
const THREAD_STREAM: &str = "thread";
const CATALOG_STREAM: &str = "catalog";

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

fn agent_payload(executable: &str, arguments: &[&str]) -> Value {
    json!({
        "enabled": true,
        "executable": executable,
        "arguments": arguments,
        "environment_variables": [],
    })
}

fn wait_provider_ready(client: &mut common::ws::WebSocketClient) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "provider ready timeout");
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Update
            && frame.name == "environment"
            && frame.payload["part"] == "provider_records"
            && frame.payload["value"][0]["status"] == "ready"
        {
            return;
        }
    }
}

fn wait_snapshot(client: &mut common::ws::WebSocketClient, sub_id: &str) -> Envelope {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "snapshot timeout for {sub_id}");
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Snapshot && frame.id.as_deref() == Some(sub_id) {
            return frame;
        }
    }
}

fn thread_event(frame: &Envelope) -> Option<&Value> {
    if frame.kind == EnvelopeKind::Update && frame.name == THREAD_STREAM {
        frame.payload.get("event")
    } else {
        None
    }
}

fn wait_run_status(client: &mut common::ws::WebSocketClient, expected: &str) -> String {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(
            Instant::now() < deadline,
            "run status timeout for {expected}"
        );
        let frame = expect_frame(client);
        let Some(event) = thread_event(&frame) else {
            continue;
        };
        if event["type"] == "run.updated" && event["payload"]["status"] == expected {
            return event["payload"]["run_id"]
                .as_str()
                .expect("run id")
                .to_string();
        }
    }
}

fn wait_queued_run(client: &mut common::ws::WebSocketClient, message_id: &str) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "queued run timeout");
        let frame = expect_frame(client);
        let Some(event) = thread_event(&frame) else {
            continue;
        };
        if event["type"] == "run.created"
            && event["payload"]["user_message_id"] == message_id
            && event["payload"]["status"] == "queued"
        {
            return;
        }
    }
}

fn verify_welcome_reads(port: u16, session: &str) {
    let startup = post_read(
        port,
        STARTUP_REPORT_PATH,
        session,
        "req-startup",
        STARTUP_REPORT_READ,
    );
    assert_eq!(startup.status, 200);
    let startup_json = startup.json();
    assert_eq!(startup_json["name"], STARTUP_REPORT_READ);
    assert!(startup_json["payload"]["startup_report"]["start_folder"].is_string());

    let providers = post_read(
        port,
        PROVIDER_RECORDS_PATH,
        session,
        "req-providers",
        PROVIDER_RECORD_READ,
    );
    assert_eq!(providers.status, 200);
    let records = providers.json()["payload"]["provider_records"]
        .as_array()
        .expect("provider_records")
        .clone();
    assert_eq!(records.len(), 1);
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
    let retired_update = wait_for_update(catalog, CATALOG_STREAM, |payload| {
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
    wait_for_update(catalog, CATALOG_STREAM, |payload| {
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
    wait_until(
        || {
            std::fs::read_to_string(request_log_text)
                .map(|text| {
                    text.lines()
                        .filter(|line| *line == "session/prompt")
                        .count()
                        >= 2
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
    wait_log_line(request_log_text, "session/cancel");
    wait_run_status(thread_ws, "interrupted");
}

fn delete_and_verify_hidden(port: u16, session: &str, catalog: &mut common::ws::WebSocketClient) {
    let deleted = command_payload(
        port,
        session,
        "cmd-delete-2",
        DELETE_THREAD,
        json!({"thread_id": "thread-2"}),
    );
    assert!(deleted["cursor"].as_i64().is_some());
    wait_for_update(catalog, CATALOG_STREAM, |payload| {
        payload["change"]["type"] == CATALOG_CHANGE_THREAD_REMOVED
            && payload["change"]["id"] == "thread-2"
    });
    let auth = format!("Bearer {session}");
    let history = request(
        port,
        "GET",
        "/v1/threads/thread-2/history?cursor=0",
        &[("Authorization", &auth)],
        None,
    );
    assert_error(&history, 404, "not-found");
}

fn configure_agent(
    port: u16,
    session: &str,
    command_id: &str,
    script: &str,
    request_log_text: &str,
    env_ws: &mut common::ws::WebSocketClient,
) {
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let response = command_response(
        port,
        session,
        command_id,
        LOCAL_AGENT_SETTINGS_UPDATE,
        agent_payload(
            &binary,
            &[
                "--turn-script",
                script,
                "--models",
                "default=Default",
                "--request-log",
                request_log_text,
            ],
        ),
    );
    assert_eq!(response.status, 200);
    wait_provider_ready(env_ws);
}

#[test]
fn step4_loopback_project_thread_message_queue_stop_rename_retire_delete_and_ready_check() {
    let home = common::TempHome::new("engine-step4-loopback");
    let workspace = workspace_folder(&home);
    let request_log = home.path.join("step4-requests.txt");
    let request_log_text = request_log.to_string_lossy().into_owned();
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);

    let mut env_ws = open_socket(port, &session);
    subscribe(&mut env_ws, "sub-env", "environment", json!({}));
    wait_snapshot(&mut env_ws, "sub-env");

    configure_agent(
        port,
        &session,
        "cmd-agent-full",
        "full",
        &request_log_text,
        &mut env_ws,
    );
    verify_welcome_reads(port, &session);

    let mut catalog = open_socket(port, &session);
    subscribe(&mut catalog, "sub-catalog", CATALOG_STREAM, json!({}));
    wait_snapshot(&mut catalog, "sub-catalog");

    let project = command_payload(
        port,
        &session,
        "cmd-project-1",
        PROJECT_CREATE,
        project_payload("project-1", "Step Four", &workspace),
    );
    assert_eq!(project["project"]["project_id"], "project-1");

    run_first_thread_retire_flow(port, &session, &mut catalog);
    configure_agent(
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
    for line in output.stderr.iter().chain(output.stdout.iter()) {
        assert!(
            !line.contains("internal-error"),
            "server logged an internal error: {line}"
        );
    }
}
