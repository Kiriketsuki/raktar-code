#![allow(dead_code)]

mod wait;
#[allow(unused_imports)]
pub use wait::*;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::common::http::{Response, issue_pass, send_command, start_session};
use crate::common::rig::{HOST, Rig, TestClock, token_for_seconds};
use crate::common::ws::{Handshake, WebSocketClient, WsRead, connect};
use crate::common::{
    ServerProcess, TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port,
    spawn_ready_with_token, unique_secret,
};
use raktar_core::{LOCAL_PROVIDER_ID, ProviderCheckResult, RecordProviderCheck};
use raktar_server::command_task::CommandHandle;
use raktar_wire::{Envelope, EnvelopeKind};
use serde_json::{Value, json};

pub const BASE_SECONDS: i64 = 1_798_761_600;
pub const FRAME_TIMEOUT: Duration = Duration::from_secs(15);
pub const QUIET_WAIT: Duration = Duration::from_millis(200);
pub const FIXED_TIME: &str = "2027-01-01T00:00:00Z";

pub fn fake_agent_path() -> PathBuf {
    if let Some(path) = std::env::var_os("RAKTAR_FAKE_AGENT_BIN") {
        return PathBuf::from(path);
    }
    let current = std::env::current_exe().expect("current exe");
    let name = if cfg!(windows) {
        "raktar-fake-agent.exe"
    } else {
        "raktar-fake-agent"
    };
    let mut folder = current.parent();
    while let Some(ancestor) = folder {
        let candidate = ancestor.join(name);
        if candidate.is_file() {
            return candidate;
        }
        folder = ancestor.parent();
    }
    panic!("raktar-fake-agent binary was not found");
}

pub fn spawn_process(home: &TempHome) -> (ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret("engine-secret");
    let token = derive_token(&secret);
    let process = spawn_ready_with_token(&home.path, HOST, port, &secret, &token);
    let port = process.port();
    (process, port, token)
}

pub fn process_session(port: u16, startup_token: &str) -> String {
    let response = start_session(port, startup_token);
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

pub async fn spawn_rig(name: &str) -> Rig {
    let clock = TestClock::new(BASE_SECONDS);
    Rig::spawn(name, clock).await.ready().await
}

pub fn rig_session(port: u16) -> String {
    let response = start_session(port, &token_for_seconds(BASE_SECONDS));
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

pub async fn record_provider(handle: CommandHandle, command_id: &str, result: ProviderCheckResult) {
    let input = RecordProviderCheck {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        stream: String::new(),
        occurred_at: FIXED_TIME.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: FIXED_TIME.to_string(),
        result,
    };
    tokio::time::timeout(WAIT_TIMEOUT, handle.record_provider_check(input))
        .await
        .expect("provider check timeout")
        .expect("provider check result");
}

pub async fn seed_provider(handle: CommandHandle) {
    record_provider(
        handle,
        "cmd-engine-provider",
        ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    )
    .await;
}

pub fn workspace_folder(home: &TempHome) -> String {
    let folder = home.path.join("workspace");
    std::fs::create_dir_all(&folder).expect("create workspace folder");
    folder.to_string_lossy().into_owned()
}

pub fn open_socket_with_pass(port: u16, session: &str) -> (WebSocketClient, String) {
    let response = issue_pass(port, session);
    assert_eq!(response.status, 200);
    let pass = response.json()["payload"]["pass"]
        .as_str()
        .expect("pass")
        .to_string();
    crate::common::stop_output::register_port_secret(port, &pass);
    match connect(port, &format!("/v1/socket?pass={pass}")) {
        Handshake::Open(client) => (client, pass),
        Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
    }
}

pub fn open_socket(port: u16, session: &str) -> WebSocketClient {
    open_socket_with_pass(port, session).0
}

pub fn subscribe(client: &mut WebSocketClient, id: &str, name: &str, payload: Value) {
    client.send_envelope(EnvelopeKind::Subscribe, Some(id), name, payload);
}

pub fn expect_frame(client: &mut WebSocketClient) -> Envelope {
    match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed while waiting for a frame"),
        WsRead::Timeout => panic!("timed out waiting for a frame"),
    }
}

pub fn expect_quiet(client: &mut WebSocketClient) {
    match client.recv(QUIET_WAIT) {
        WsRead::Timeout => {}
        WsRead::Frame(envelope) => panic!("unexpected frame: {envelope:?}"),
        WsRead::Closed => panic!("socket closed while expecting quiet"),
    }
}

pub fn command_response(
    port: u16,
    session: &str,
    command_id: &str,
    name: &str,
    payload: Value,
) -> Response {
    send_command(port, session, command_id, name, payload)
}

pub fn command_payload(
    port: u16,
    session: &str,
    command_id: &str,
    name: &str,
    payload: Value,
) -> Value {
    let response = send_command(port, session, command_id, name, payload);
    assert_eq!(
        response.status,
        200,
        "{name} failed: {}",
        String::from_utf8_lossy(&response.body)
    );
    let envelope = response.json();
    assert_eq!(envelope["kind"], "reply");
    assert_eq!(envelope["id"], command_id);
    assert_eq!(envelope["name"], name);
    envelope["payload"].clone()
}

pub fn assert_error(response: &Response, status: u16, tag: &str) -> Value {
    assert_eq!(
        response.status,
        status,
        "unexpected status body: {}",
        String::from_utf8_lossy(&response.body)
    );
    let envelope = response.json();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["payload"]["tag"], tag);
    assert!(
        envelope["payload"]["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty())
    );
    envelope
}

pub fn project_payload(project_id: &str, title: &str, root: &str) -> Value {
    json!({
        "project_id": project_id,
        "title": title,
        "workspace_root": root,
        "create_folder": false,
    })
}

pub fn thread_payload(project_id: &str, thread_id: &str, title: &str) -> Value {
    json!({
        "thread_id": thread_id,
        "project_id": project_id,
        "title": title,
        "provider_id": LOCAL_PROVIDER_ID,
        "model": "default",
        "permission_mode": "unrestricted",
        "work_style": "normal_work",
    })
}

pub fn send_payload(thread_id: &str, message_id: &str, text: &str, delivery: &str) -> Value {
    json!({
        "thread_id": thread_id,
        "message_id": message_id,
        "text": text,
        "delivery": delivery,
    })
}

pub fn wait_for_update<F>(client: &mut WebSocketClient, name: &str, mut predicate: F) -> Envelope
where
    F: FnMut(&Value) -> bool,
{
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for update on {name}"
        );
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Update && frame.name == name && predicate(&frame.payload) {
            return frame;
        }
    }
}

pub fn wait_log_line(path: &str, needle: &str) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        if std::fs::read_to_string(path)
            .map(|text| text.lines().any(|line| line == needle))
            .unwrap_or(false)
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for log line {needle}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn count_log_lines(path: &str, needle: &str) -> usize {
    std::fs::read_to_string(path)
        .map(|text| text.lines().filter(|line| *line == needle).count())
        .unwrap_or(0)
}

pub fn log_contains(path: &str, needle: &str) -> bool {
    std::fs::read_to_string(path)
        .map(|text| text.lines().any(|line| line == needle))
        .unwrap_or(false)
}

pub fn wait_until<F>(mut predicate: F, message: &str)
where
    F: FnMut() -> bool,
{
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        if predicate() {
            return;
        }
        assert!(Instant::now() < deadline, "{message}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
