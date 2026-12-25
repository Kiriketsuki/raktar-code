mod common;
mod engine_support;

use std::time::Instant;

use engine_support::{
    FRAME_TIMEOUT, command_payload, command_response, expect_frame, fake_agent_path, open_socket,
    process_session, project_payload, send_payload, spawn_process, subscribe,
};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, APPROVAL_REQUEST_RECORD_KIND,
    approval_request_row_id, read_activity_item_record, read_approval_request_record,
};
use raktar_messages::{Value as CoreValue, record_field};
use raktar_server::state_home;
use raktar_store::Store;
use raktar_wire::{
    ANSWER_APPROVAL_REQUEST, CREATE_THREAD, Envelope, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE,
    PROJECT_CREATE, SEND_MESSAGE,
};
use serde_json::{Value, json};

const SCRIPTED_TOOL: &str = "scripted-tool";
const REASON_FIELD: &str = "reason";
const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const NORMAL_REASON: &str = "Need to run tests before editing the file.";
const INVISIBLE_REASON: &str =
    "Check \u{202E}order\u{200B} with Bearer secret-659 and https://user:pass@example.com/a?tok=1";
const EXPECTED_CLEAN_REASON: &str =
    "Check \u{202E}order\u{200B} with Bearer [redacted] and https://example.com/a";
const FORBIDDEN_REASON_SECRETS: [&str; 3] = ["secret-659", "user:pass", "tok=1"];

fn agent_payload(executable: &str, tool_call: &Value) -> Value {
    let raw = tool_call.to_string();
    json!({
        "enabled": true,
        "executable": executable,
        "arguments": ["--turn-script", "full", "--raw-permission-tool-call", raw],
        "environment_variables": [],
    })
}

fn ask_first_thread_payload(thread_id: &str) -> Value {
    json!({
        "thread_id": thread_id,
        "project_id": PROJECT_ID,
        "title": "Approval reason thread",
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

struct PendingEvents {
    request_id: String,
    request_payload: Value,
    row_item: Value,
}

fn wait_pending_events(client: &mut common::ws::WebSocketClient) -> PendingEvents {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    let mut request_id = None;
    let mut request_payload = None;
    let mut row_item = None;
    while request_id.is_none() || row_item.is_none() {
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
            request_payload = Some(payload);
        }
        if event["type"] == "activity_item.changed" {
            let item = &event["payload"]["item"];
            if item["type"] == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST
                && item["status"] == "waiting"
                && item["body"]["request_id"].as_str() == request_id.as_deref()
            {
                row_item = Some(item.clone());
            }
        }
    }
    PendingEvents {
        request_id: request_id.expect("request id"),
        request_payload: request_payload.expect("request payload"),
        row_item: row_item.expect("row item"),
    }
}

fn thread_snapshot(port: u16, session: &str) -> Value {
    let mut client = open_socket(port, session);
    subscribe(
        &mut client,
        "snap-sub",
        "thread",
        json!({"thread_id": THREAD_ID, "stream_text": false}),
    );
    let frame = expect_frame(&mut client);
    assert_eq!(frame.kind, EnvelopeKind::Snapshot);
    frame.payload["projection"].clone()
}

fn wait_run_completed(client: &mut common::ws::WebSocketClient) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "run completed timeout");
        let frame = expect_frame(client);
        if let Some(event) = thread_event(&frame)
            && event["type"] == "run.updated"
            && event["payload"]["status"] == "completed"
        {
            return;
        }
    }
}

struct ReasonSession {
    home: common::TempHome,
    process: common::ServerProcess,
    port: u16,
    session: String,
    _env_client: common::ws::WebSocketClient,
    thread_client: common::ws::WebSocketClient,
}

fn seed_project_and_thread(port: u16, session: &str, workspace: &str) {
    let _ = command_payload(
        port,
        session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload(PROJECT_ID, "Reason", workspace),
    );
    let _ = command_payload(
        port,
        session,
        "cmd-thread",
        CREATE_THREAD,
        ask_first_thread_payload(THREAD_ID),
    );
}

fn start_reason_session(name: &str, tool_call: Value) -> ReasonSession {
    let home = common::TempHome::new(name);
    let workspace = engine_support::workspace_folder(&home);
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let mut env_client = open_socket(port, &session);
    subscribe(&mut env_client, "env-sub", "environment", json!({}));
    assert_eq!(expect_frame(&mut env_client).kind, EnvelopeKind::Snapshot);
    let configured = command_response(
        port,
        &session,
        "cmd-agent",
        LOCAL_AGENT_SETTINGS_UPDATE,
        agent_payload(&binary, &tool_call),
    );
    assert_eq!(configured.status, 200);
    wait_provider_ready(&mut env_client);
    seed_project_and_thread(port, &session, &workspace);
    let mut thread_client = open_socket(port, &session);
    subscribe(
        &mut thread_client,
        "thread-sub",
        "thread",
        json!({"thread_id": THREAD_ID, "stream_text": false}),
    );
    assert_eq!(
        expect_frame(&mut thread_client).kind,
        EnvelopeKind::Snapshot
    );
    ReasonSession {
        home,
        process,
        port,
        session,
        _env_client: env_client,
        thread_client,
    }
}

fn run_reason_case(name: &str, tool_call: Value, expected_reason: Option<&str>) {
    let mut session = start_reason_session(name, tool_call);
    let _ = command_payload(
        session.port,
        &session.session,
        "cmd-send-1",
        SEND_MESSAGE,
        send_payload(THREAD_ID, "message-1", "Run one turn", "automatic"),
    );
    let pending = wait_pending_events(&mut session.thread_client);
    assert_wire_reason(&pending.request_payload, expected_reason);
    assert_wire_reason(&pending.row_item["body"], expected_reason);
    let snapshot = thread_snapshot(session.port, &session.session);
    assert_wire_reason(&snapshot["pending_requests"][0], expected_reason);
    let snap_row = snapshot["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["type"] == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST)
        .expect("snapshot request row");
    assert_wire_reason(&snap_row["body"], expected_reason);
    let answered = command_response(
        session.port,
        &session.session,
        "cmd-answer",
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": THREAD_ID,
            "request_id": pending.request_id,
            "approval_decision": "approve",
        }),
    );
    assert_eq!(answered.status, 200);
    wait_run_completed(&mut session.thread_client);
    assert_output_excludes_secrets(session.process.finish());
    assert_stored_reason(&session.home.path, &pending.request_id, expected_reason);
}

fn assert_output_excludes_secrets(output: common::ProcessOutput) {
    for (stream, lines) in [("stdout", &output.stdout), ("stderr", &output.stderr)] {
        for line in lines {
            for secret in FORBIDDEN_REASON_SECRETS {
                assert!(
                    !line.contains(secret),
                    "server {stream} leaked {secret}: {line}"
                );
            }
        }
    }
}

fn assert_wire_reason(object: &Value, expected: Option<&str>) {
    match expected {
        Some(text) => assert_eq!(object.get(REASON_FIELD).and_then(Value::as_str), Some(text)),
        None => assert!(
            object.get(REASON_FIELD).is_none(),
            "reason must be omitted, got {object}"
        ),
    }
}

fn assert_stored_reason(home: &std::path::Path, request_id: &str, expected: Option<&str>) {
    let store = Store::open(state_home::database_path(home)).expect("open store");
    let row_id = approval_request_row_id(request_id);
    let row_text = store
        .read_model_row(ACTIVITY_ITEM_RECORD_KIND, &row_id)
        .expect("read row")
        .expect("row exists");
    let row = read_activity_item_record(&row_text).expect("decode row");
    match expected {
        Some(text) => assert_eq!(
            record_field(&row.body, REASON_FIELD).expect("stored reason"),
            &CoreValue::Text(text.to_string())
        ),
        None => assert!(record_field(&row.body, REASON_FIELD).is_err()),
    }
    let record_text = store
        .read_model_row(APPROVAL_REQUEST_RECORD_KIND, request_id)
        .expect("read request record")
        .expect("request record exists");
    let record = read_approval_request_record(&record_text).expect("decode request record");
    assert_eq!(record.reason, None);
}

#[test]
// Spec 12 B1 and B4: live worker stores the agent reason on the request row and change events.
fn spec12_b1_b4_live_worker_stores_reason_on_row_and_change_events() {
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Run the tests",
        "kind": "execute",
        "reason": NORMAL_REASON,
        "rawInput": {"command": "echo hello"},
    });
    run_reason_case("approval-reason-present", tool_call, Some(NORMAL_REASON));
}

#[test]
// Spec 12 B1, B4 and B34: cleans secrets from agent reason and keeps format characters.
fn spec12_b1_b4_live_worker_cleans_secrets_and_keeps_format_chars() {
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Run the tests",
        "kind": "execute",
        "rawInput": {"command": "echo hello", "reason": INVISIBLE_REASON},
    });
    run_reason_case(
        "approval-reason-cleaned",
        tool_call,
        Some(EXPECTED_CLEAN_REASON),
    );
}

#[test]
// Spec 12 B1, B19 and B21: omits reason when absent or blank.
fn spec12_b1_b19_b21_live_worker_omits_absent_and_blank_reason() {
    let absent = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Run the tests",
        "kind": "execute",
        "rawInput": {"command": "echo hello"},
    });
    run_reason_case("approval-reason-absent", absent, None);

    let blank = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Run the tests",
        "kind": "execute",
        "reason": "   \t\n  ",
        "rawInput": {"command": "echo hello"},
    });
    run_reason_case("approval-reason-blank", blank, None);
}
