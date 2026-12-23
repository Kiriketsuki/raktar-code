//! Shared catalog stream helpers for server integration tests.

use std::fs;
use std::sync::Arc;

use raktar_core::ProviderCheckResult;
use raktar_server::command_task::CommandHandle;
use raktar_store::{CommandStatus, CommitRequest, NewEvent, ReadModelChange, TargetKind};
use raktar_wire::{CatalogSnapshot, Envelope, EnvelopeKind};
use serde_json::Value;

use super::http::{issue_pass, start_session};
use super::rig::{Rig, TestClock, token_for_seconds};
use super::thread_support::{accepted_create, accepted_cursor, create_thread, seed_provider};
use super::ws::{Handshake, WebSocketClient, WsRead, connect};
use super::{QUIET_WAIT, WAIT_TIMEOUT};

pub const BASE_SECONDS: i64 = 1_798_761_600;
pub const PROJECT_ID: &str = "project-1";
pub const SUBSCRIPTION_ID: &str = "sub";
const SEED_SCHEMA_VERSION: i64 = 1;

pub fn test_clock() -> Arc<TestClock> {
    TestClock::new(BASE_SECONDS)
}

pub fn open_socket(port: u16, pass: &str) -> WebSocketClient {
    match connect(port, &format!("/v1/socket?pass={pass}")) {
        Handshake::Open(client) => client,
        Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
    }
}

pub fn socket_pass(rig: &Rig) -> String {
    let startup_token = token_for_seconds(BASE_SECONDS);
    let response = start_session(rig.port, &startup_token);
    assert_eq!(response.status, 200);
    let session = response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    let response = issue_pass(rig.port, &session);
    assert_eq!(response.status, 200);
    response.json()["payload"]["pass"]
        .as_str()
        .expect("pass")
        .to_string()
}

pub fn attach_catalog_socket(rig: &Rig) -> WebSocketClient {
    let pass = socket_pass(rig);
    open_socket(rig.port, &pass)
}

pub fn subscribe_catalog(client: &mut WebSocketClient, id: &str, payload: Value) {
    client.send_envelope(EnvelopeKind::Subscribe, Some(id), "catalog", payload);
}

pub fn expect_frame(client: &mut WebSocketClient) -> Envelope {
    match client.recv(WAIT_TIMEOUT) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed while waiting for a frame"),
        WsRead::Timeout => panic!("timed out waiting for a frame"),
    }
}

pub fn expect_quiet(client: &mut WebSocketClient) {
    assert!(
        matches!(client.recv(QUIET_WAIT), WsRead::Timeout),
        "unexpected frame while expecting quiet"
    );
}

pub fn snapshot_from_payload(payload: &Value) -> CatalogSnapshot {
    serde_json::from_value(payload.clone()).expect("catalog snapshot")
}

pub async fn create_project(rig: &Rig, command_id: &str, project_id: &str, title: &str) -> i64 {
    let folder = rig.home.path.join(project_id);
    fs::create_dir_all(&folder).expect("create work folder");
    let root = folder.to_string_lossy().into_owned();
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        rig.system
            .handle()
            .create_project(command_id, project_id, title, &root, false),
    )
    .await
    .expect("project timeout")
    .expect("project result");
    accepted_cursor(&reply)
}

pub async fn seed_ready_project(rig: &Rig, project_id: &str, title: &str) -> i64 {
    seed_provider(
        &rig.system.handle(),
        "cmd-provider",
        ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    )
    .await;
    create_project(rig, "cmd-project", project_id, title).await
}

pub async fn create_thread_with_cursor(
    handle: &CommandHandle,
    command_id: &str,
    thread_id: &str,
    project_id: &str,
    title: &str,
) -> i64 {
    let reply = create_thread(handle, command_id, Some(thread_id), project_id, title).await;
    let (_, _, cursor) = accepted_create(&reply);
    cursor
}

pub async fn commit_seed(
    rig: &Rig,
    command_id: &str,
    events: Vec<NewEvent>,
    read_model_changes: Vec<ReadModelChange>,
) -> i64 {
    let request = CommitRequest {
        command_id: command_id.to_string(),
        target_kind: TargetKind::Project,
        target: "seed".to_string(),
        target_stream: "seed:rows".to_string(),
        command_name: "seed".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events,
        read_model_changes,
        queued_actions: Vec::new(),
    };
    let result = tokio::time::timeout(WAIT_TIMEOUT, rig.system.store_handle().commit(request))
        .await
        .expect("seed commit timeout")
        .expect("seed commit");
    result.outcome_sequence
}

pub fn seed_event(event_id: &str) -> NewEvent {
    NewEvent {
        event_id: event_id.to_string(),
        stream: "environment:seed".to_string(),
        stream_position: 1,
        event_type: raktar_core::DISPLAY_NAME_SET_EVENT.to_string(),
        occurred_at: 1,
        run_id: None,
        turn_step_id: None,
        payload: String::new(),
        schema_version: SEED_SCHEMA_VERSION,
    }
}
