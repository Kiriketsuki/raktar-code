#![allow(dead_code)]

use std::path::Path;
use std::time::{Duration, Instant};

use crate::common::http::{Response, request};
use crate::common::ws::{WebSocketClient, WsRead};
use crate::common::{ProcessOutput, WAIT_TIMEOUT};
use raktar_core::RUN_UPDATED_EVENT;
use raktar_wire::{ANSWER_APPROVAL_REQUEST, Envelope, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE};
use serde_json::{Value, json};

use super::{assert_error, command_response, fake_agent_path, open_socket, subscribe};

pub const HTTP_OK: u16 = 200;
pub const HTTP_BAD_REQUEST: u16 = 400;
pub const HTTP_FORBIDDEN: u16 = 403;
pub const HTTP_NOT_FOUND: u16 = 404;
pub const HTTP_CONFLICT: u16 = 409;
pub const NOT_FOUND_TAG: &str = "not-found";
pub const UNKNOWN_THREAD_REASON: &str = "unknown-thread";
pub const INTERNAL_ERROR_TAG: &str = "internal-error";
pub const ENVIRONMENT_STREAM: &str = "environment";
pub const CATALOG_STREAM: &str = "catalog";
pub const THREAD_STREAM: &str = "thread";
pub const PROVIDER_READY: &str = "ready";
pub const POLL_INTERVAL: Duration = Duration::from_millis(20);
const SINGLE_FIELD_LEN: usize = 1;
const ENV_SUB_ID: &str = "env-sub";

pub fn assert_cursor_only(payload: &Value) -> i64 {
    assert_eq!(
        payload.as_object().map(serde_json::Map::len),
        Some(SINGLE_FIELD_LEN)
    );
    payload["cursor"].as_i64().expect("cursor integer")
}

pub fn assert_unknown_thread(response: &Response) {
    let env = assert_error(response, HTTP_NOT_FOUND, NOT_FOUND_TAG);
    assert_eq!(env["payload"]["details"]["reason"], UNKNOWN_THREAD_REASON);
}

pub fn assert_no_internal_errors(output: &ProcessOutput) {
    for line in output.stderr.iter().chain(output.stdout.iter()) {
        assert!(
            !line.contains(INTERNAL_ERROR_TAG),
            "server logged an internal error: {line}"
        );
    }
}

pub fn history_response(port: u16, session: &str, thread_id: &str) -> Response {
    let auth = format!("Bearer {session}");
    let path = format!("/v1/threads/{thread_id}/history?cursor=0");
    request(port, "GET", &path, &[("Authorization", &auth)], None)
}

pub fn wait_for_frame<F>(client: &mut WebSocketClient, label: &str, mut pred: F) -> Envelope
where
    F: FnMut(&Envelope) -> bool,
{
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for {label}");
        match client.recv(remaining) {
            WsRead::Frame(frame) if pred(&frame) => return frame,
            WsRead::Frame(_) => {}
            WsRead::Closed => panic!("socket closed while waiting for {label}"),
            WsRead::Timeout => panic!("timed out waiting for {label}"),
        }
    }
}

pub fn wait_snapshot(client: &mut WebSocketClient, sub_id: &str) -> Envelope {
    wait_for_frame(client, &format!("snapshot {sub_id}"), |frame| {
        frame.kind == EnvelopeKind::Snapshot && frame.id.as_deref() == Some(sub_id)
    })
}

pub fn wait_provider_ready(client: &mut WebSocketClient) {
    let record = wait_provider_settled_record(client);
    assert_eq!(record["status"], PROVIDER_READY);
}

pub fn wait_provider_settled_record(client: &mut WebSocketClient) -> Value {
    let frame = wait_for_frame(client, "settled provider record", |frame| {
        frame.kind == EnvelopeKind::Update
            && frame.name == ENVIRONMENT_STREAM
            && frame.payload["part"] == "provider_records"
            && frame.payload["value"][0]["found"] == true
    });
    frame.payload["value"][0].clone()
}

pub fn wait_catalog_update<F>(client: &mut WebSocketClient, mut pred: F) -> Envelope
where
    F: FnMut(&Value) -> bool,
{
    wait_for_frame(client, "catalog update", |frame| {
        frame.kind == EnvelopeKind::Update && frame.name == CATALOG_STREAM && pred(&frame.payload)
    })
}

pub fn wait_thread_event<F>(client: &mut WebSocketClient, label: &str, mut pred: F) -> Value
where
    F: FnMut(&Value) -> bool,
{
    let frame = wait_for_frame(client, label, |frame| {
        frame.kind == EnvelopeKind::Update
            && frame.name == THREAD_STREAM
            && pred(&frame.payload["event"])
    });
    frame.payload["event"].clone()
}

pub fn wait_run_status(client: &mut WebSocketClient, expected: &str) -> String {
    let event = wait_thread_event(client, &format!("run status {expected}"), |event| {
        event["type"] == RUN_UPDATED_EVENT && event["payload"]["status"] == expected
    });
    event["payload"]["run_id"]
        .as_str()
        .expect("run id")
        .to_string()
}

pub fn wait_until_ready<F>(mut pred: F, message: &str)
where
    F: FnMut() -> bool,
{
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        if pred() {
            return;
        }
        assert!(Instant::now() < deadline, "{message}");
        std::thread::sleep(POLL_INTERVAL);
    }
}

pub fn wait_file_line(path: &Path, needle: &str) {
    let message = format!("timed out waiting for log line {needle}");
    wait_until_ready(
        || {
            std::fs::read_to_string(path)
                .map(|text| text.lines().any(|line| line == needle))
                .unwrap_or(false)
        },
        &message,
    );
}

pub fn wait_pid_file(path: &Path) -> u32 {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        if let Ok(text) = std::fs::read_to_string(path)
            && let Ok(pid) = text.trim().parse::<u32>()
        {
            return pid;
        }
        assert!(Instant::now() < deadline, "timed out waiting for pid file");
        std::thread::sleep(POLL_INTERVAL);
    }
}

pub fn configure_local_agent(port: u16, session: &str, command_id: &str, arguments: &[&str]) {
    let mut env_ws = open_socket(port, session);
    subscribe(&mut env_ws, ENV_SUB_ID, ENVIRONMENT_STREAM, json!({}));
    wait_snapshot(&mut env_ws, ENV_SUB_ID);
    configure_local_agent_on_socket(port, session, command_id, arguments, &mut env_ws);
}

pub fn send_local_agent_settings(port: u16, session: &str, command_id: &str, arguments: &[&str]) {
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let response = command_response(
        port,
        session,
        command_id,
        LOCAL_AGENT_SETTINGS_UPDATE,
        json!({
            "enabled": true,
            "executable": binary,
            "arguments": arguments,
            "environment_variables": [],
        }),
    );
    assert_eq!(response.status, HTTP_OK);
}

pub fn configure_local_agent_on_socket(
    port: u16,
    session: &str,
    command_id: &str,
    arguments: &[&str],
    env_ws: &mut WebSocketClient,
) {
    send_local_agent_settings(port, session, command_id, arguments);
    wait_provider_ready(env_ws);
}

pub fn answer_approval_request(
    port: u16,
    session: &str,
    command_id: &str,
    thread_id: &str,
    request_id: &str,
    decision: &str,
) {
    let response = command_response(
        port,
        session,
        command_id,
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": thread_id,
            "request_id": request_id,
            "approval_decision": decision,
        }),
    );
    assert_eq!(response.status, HTTP_OK);
}

pub fn thread_projection(port: u16, session: &str, thread_id: &str) -> Value {
    const SNAPSHOT_SUB_ID: &str = "thread-projection-sub";
    let mut client = open_socket(port, session);
    subscribe(
        &mut client,
        SNAPSHOT_SUB_ID,
        THREAD_STREAM,
        json!({ "thread_id": thread_id, "stream_text": false }),
    );
    let frame = wait_snapshot(&mut client, SNAPSHOT_SUB_ID);
    frame.payload["projection"].clone()
}
