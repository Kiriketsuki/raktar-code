mod common;
mod engine_support;

use std::time::Instant;

use engine_support::{
    FRAME_TIMEOUT, assert_error, command_payload, command_response, expect_frame, fake_agent_path,
    open_socket, process_session, project_payload, send_payload, spawn_process, subscribe,
};
use raktar_core::{
    ACTIVITY_ITEM_STATUS_CANCELLED, ACTIVITY_ITEM_STATUS_COMPLETED,
    ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, APPROVAL_REQUEST_RECORD_KIND, read_activity_item_record,
    read_approval_request_record,
};
use raktar_messages::ActivityItemRecord;
use raktar_server::state_home;
use raktar_store::Store;
use raktar_wire::{
    ANSWER_APPROVAL_REQUEST, CREATE_THREAD, Envelope, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE,
    PROJECT_CREATE, SEND_MESSAGE,
};
use serde_json::{Value, json};

fn agent_payload(executable: &str, arguments: &[&str]) -> Value {
    json!({
        "enabled": true,
        "executable": executable,
        "arguments": arguments,
        "environment_variables": [],
    })
}

fn ask_first_thread_payload(thread_id: &str) -> Value {
    json!({
        "thread_id": thread_id,
        "project_id": "project-1",
        "title": "Approval thread",
        "provider_id": raktar_core::LOCAL_PROVIDER_ID,
        "model": "default",
        "permission_mode": "ask_first",
        "work_style": "normal_work",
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

fn thread_event(frame: &Envelope) -> Option<&Value> {
    if frame.kind == EnvelopeKind::Update && frame.name == "thread" {
        frame.payload.get("event")
    } else {
        None
    }
}

struct PendingView {
    request_id: String,
    request: Value,
    row: Value,
}

fn wait_pending(client: &mut common::ws::WebSocketClient) -> PendingView {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    let mut request_id = None;
    let mut request = None;
    let mut row = None;
    while request_id.is_none() || row.is_none() {
        assert!(Instant::now() < deadline, "approval pending timeout");
        let frame = expect_frame(client);
        let Some(event) = thread_event(&frame) else {
            continue;
        };
        if event["type"] == "approval_request.pending" {
            let payload = event["payload"].clone();
            request_id = Some(
                payload["request_id"]
                    .as_str()
                    .expect("request id")
                    .to_string(),
            );
            request = Some(payload);
        }
        if event["type"] == "activity_item.changed" {
            let item = &event["payload"]["item"];
            if item["type"] == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST
                && item["status"] == "waiting"
                && item["body"]["request_id"].as_str() == request_id.as_deref()
            {
                row = Some(item.clone());
            }
        }
    }
    PendingView {
        request_id: request_id.expect("pending request"),
        request: request.expect("pending record"),
        row: row.expect("request row"),
    }
}

fn wait_answer_completed(client: &mut common::ws::WebSocketClient, expected_choice: &str) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    let mut saw_choice = false;
    let mut run_completed = false;
    while !(saw_choice && run_completed) {
        assert!(Instant::now() < deadline, "answer completion timeout");
        let frame = expect_frame(client);
        let Some(event) = thread_event(&frame) else {
            continue;
        };
        if event["type"] == "activity_item.changed" {
            let item = &event["payload"]["item"];
            if item["body"]["maker"] == "agent"
                && item["body"]["text"]
                    .as_str()
                    .is_some_and(|text| text.contains(expected_choice))
            {
                saw_choice = true;
            }
        }
        if event["type"] == "run.updated" && event["payload"]["status"] == "completed" {
            run_completed = true;
        }
    }
}

fn final_snapshot(port: u16, session: &str, thread_id: &str) -> Value {
    let mut client = open_socket(port, session);
    subscribe(
        &mut client,
        "final-sub",
        "thread",
        json!({"thread_id": thread_id, "stream_text": false}),
    );
    let frame = expect_frame(&mut client);
    assert_eq!(frame.kind, EnvelopeKind::Snapshot);
    assert_eq!(frame.id.as_deref(), Some("final-sub"));
    frame.payload["projection"].clone()
}

fn run_answer_loopback(name: &str, decision: &str, expected_choice: &str, row_status: &str) {
    let home = common::TempHome::new(name);
    let workspace = engine_support::workspace_folder(&home);
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let mut env_client = open_socket(port, &session);
    subscribe(&mut env_client, "env-sub", "environment", json!({}));
    let env_snapshot = expect_frame(&mut env_client);
    assert_eq!(env_snapshot.kind, EnvelopeKind::Snapshot);
    let configured = command_response(
        port,
        &session,
        "cmd-agent",
        LOCAL_AGENT_SETTINGS_UPDATE,
        agent_payload(&binary, &["--turn-script", "full"]),
    );
    assert_eq!(configured.status, 200);
    wait_provider_ready(&mut env_client);
    let project = command_payload(
        port,
        &session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload("project-1", "Loopback", &workspace),
    );
    assert_eq!(project["project"]["project_id"], "project-1");
    let thread = command_payload(
        port,
        &session,
        "cmd-thread",
        CREATE_THREAD,
        ask_first_thread_payload("thread-1"),
    );
    assert_eq!(thread["thread_id"], "thread-1");
    let mut client = open_socket(port, &session);
    subscribe(
        &mut client,
        "thread-sub",
        "thread",
        json!({"thread_id": "thread-1", "stream_text": false}),
    );
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    let sent = command_payload(
        port,
        &session,
        "cmd-send-1",
        SEND_MESSAGE,
        send_payload("thread-1", "message-1", "Run one turn", "automatic"),
    );
    assert!(sent["cursor"].as_i64().is_some());
    let pending = wait_pending(&mut client);
    assert_eq!(pending.request["request_id"], pending.request_id);
    assert_eq!(pending.request["kind"], "command");
    assert_eq!(pending.request["state"], "pending");
    assert_eq!(pending.request["answer_state"], "live");
    assert_eq!(pending.row["body"]["detail"], "Run scripted tool");
    let wrong = command_response(
        port,
        &session,
        "cmd-bad-decision",
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": "thread-1",
            "request_id": pending.request_id,
            "approval_decision": "maybe",
        }),
    );
    assert_error(&wrong, 400, "invalid-request");
    let missing = command_response(
        port,
        &session,
        "cmd-no-decision",
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": "thread-1",
            "request_id": pending.request_id,
        }),
    );
    assert_error(&missing, 400, "invalid-request");
    let answer_payload = json!({
        "thread_id": "thread-1",
        "request_id": pending.request_id,
        "approval_decision": decision,
    });
    let answered = command_response(
        port,
        &session,
        "cmd-answer",
        ANSWER_APPROVAL_REQUEST,
        answer_payload.clone(),
    );
    let answered_envelope = answered.json();
    assert_eq!(answered_envelope["kind"], "reply");
    assert!(answered_envelope["payload"]["cursor"].as_i64().is_some());
    wait_answer_completed(&mut client, expected_choice);
    let projection = final_snapshot(port, &session, "thread-1");
    assert_eq!(projection["thread"]["status"], "completed");
    assert_eq!(
        projection["pending_requests"]
            .as_array()
            .expect("pending")
            .len(),
        0
    );
    let run = projection["runs"]
        .as_array()
        .expect("runs")
        .iter()
        .find(|run| run["status"] == "completed")
        .expect("completed run");
    assert_eq!(run["attempts"][0]["status"], "completed");
    let row_item = projection["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["type"] == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST)
        .expect("request row");
    assert_eq!(row_item["status"], row_status);
    let repeated = command_response(
        port,
        &session,
        "cmd-answer",
        ANSWER_APPROVAL_REQUEST,
        answer_payload,
    );
    assert_eq!(repeated.json(), answered_envelope);
    let second = command_response(
        port,
        &session,
        "cmd-answer-2",
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": "thread-1",
            "request_id": pending.request_id,
            "approval_decision": "decline",
        }),
    );
    let ended = assert_error(&second, 409, "conflict");
    assert_eq!(ended["payload"]["details"]["reason"], "request-ended");
    let unknown = command_response(
        port,
        &session,
        "cmd-answer-unknown",
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": "thread-1",
            "request_id": "request-missing",
            "approval_decision": "approve",
        }),
    );
    let unknown_error = assert_error(&unknown, 404, "not-found");
    assert_eq!(
        unknown_error["payload"]["details"]["reason"],
        "unknown-request"
    );
    let _ = process.finish();
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let record_text = store
        .read_model_row(APPROVAL_REQUEST_RECORD_KIND, &pending.request_id)
        .expect("request record read")
        .expect("request record row");
    let record = read_approval_request_record(&record_text).expect("decode request record");
    assert_eq!(record.state, "resolved");
    assert_eq!(record.approval_decision.as_deref(), Some(decision));
    assert_eq!(record.answer_state, "live");
    assert!(record.resolved_at.is_some());
    let row_id = raktar_core::approval_request_row_id(&pending.request_id);
    let row_text = store
        .read_model_row(raktar_core::ACTIVITY_ITEM_RECORD_KIND, &row_id)
        .expect("request row read")
        .expect("request row item");
    let row = read_activity_item_record(&row_text).expect("decode request row");
    assert_eq!(row.status, row_status);
}

#[test]
fn loopback_ask_first_approve_continues_the_turn() {
    run_answer_loopback(
        "approval-loopback-approve",
        "approve",
        "Permission choice: allow-once",
        ACTIVITY_ITEM_STATUS_COMPLETED,
    );
}

#[test]
fn loopback_ask_first_decline_continues_the_turn() {
    run_answer_loopback(
        "approval-loopback-decline",
        "decline",
        "Permission choice: reject-once",
        ACTIVITY_ITEM_STATUS_CANCELLED,
    );
}

#[test]
fn loopback_start_after_crash_expires_pending_request() {
    let home = common::TempHome::new("approval-loopback-crash");
    let workspace = engine_support::workspace_folder(&home);
    let (mut process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let mut env_client = open_socket(port, &session);
    subscribe(&mut env_client, "env-sub", "environment", json!({}));
    let _ = expect_frame(&mut env_client);
    let configured = command_response(
        port,
        &session,
        "cmd-agent",
        LOCAL_AGENT_SETTINGS_UPDATE,
        agent_payload(&binary, &["--turn-script", "full"]),
    );
    assert_eq!(configured.status, 200);
    wait_provider_ready(&mut env_client);
    let _ = command_payload(
        port,
        &session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload("project-1", "Loopback", &workspace),
    );
    let _ = command_payload(
        port,
        &session,
        "cmd-thread",
        CREATE_THREAD,
        ask_first_thread_payload("thread-1"),
    );
    let mut client = open_socket(port, &session);
    subscribe(
        &mut client,
        "thread-sub",
        "thread",
        json!({"thread_id": "thread-1", "stream_text": false}),
    );
    let _ = expect_frame(&mut client);
    let _ = command_payload(
        port,
        &session,
        "cmd-send-1",
        SEND_MESSAGE,
        send_payload("thread-1", "message-1", "Run one turn", "automatic"),
    );
    let pending = wait_pending(&mut client);
    process.hard_kill();
    let _ = process.finish();
    let (second, port2, startup2) = spawn_process(&home);
    let session2 = process_session(port2, &startup2);
    let mut second_env = open_socket(port2, &session2);
    subscribe(&mut second_env, "second-env-sub", "environment", json!({}));
    wait_provider_ready(&mut second_env);
    let projection = final_snapshot(port2, &session2, "thread-1");
    assert_eq!(
        projection["pending_requests"]
            .as_array()
            .expect("pending")
            .len(),
        0
    );
    let row_item = projection["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["type"] == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST)
        .expect("request row");
    assert_eq!(row_item["status"], ACTIVITY_ITEM_STATUS_CANCELLED);
    let _ = second.finish();
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let record_text = store
        .read_model_row(APPROVAL_REQUEST_RECORD_KIND, &pending.request_id)
        .expect("request record read")
        .expect("request record row");
    let record = read_approval_request_record(&record_text).expect("decode request record");
    assert_eq!(record.state, "expired");
    assert_eq!(record.answer_state, "unavailable");
    assert!(record.resolved_at.is_some());
    let row_id = raktar_core::approval_request_row_id(&pending.request_id);
    let row_text = store
        .read_model_row(raktar_core::ACTIVITY_ITEM_RECORD_KIND, &row_id)
        .expect("request row read")
        .expect("request row item");
    let row: ActivityItemRecord =
        raktar_messages::from_text(&row_text).expect("decode request row");
    assert_eq!(row.status, ACTIVITY_ITEM_STATUS_CANCELLED);
}
