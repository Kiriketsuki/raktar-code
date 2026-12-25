//! First snapshot identity mismatch socket close checks of spec 14 A49.

mod common;

use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{
    PASS_TEXT, SESSION_TEXT, TIMESTAMP_TEXT, TestWebSocket, WAIT, accept_environment_handshake_for,
    accept_websocket, peek_request_line, read_envelope, read_http_head, read_http_request,
    reply_for, send_envelope, spawn_scripted, write_card_reply, write_http,
};
use raktar_client::{
    ConnectionClient, ConnectionConfig, ConnectionState, ConnectionUpdate, FailureReason,
    KeepAliveTiming, SEND_MESSAGE_TIME_LIMIT,
};
use raktar_wire::{ENVIRONMENT_STREAM, Envelope, EnvelopeKind, SESSION_START, StartupToken};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

const IDENTITY_A: &str = "env-a";
const IDENTITY_B: &str = "env-b";
const STARTUP_TOKEN_TEXT: &str = "startup-token";
const CARD_PATH: &str = "GET /v1/environment/card";
const SOCKET_PATH: &str = "GET /v1/socket";
const SOCKET_CLOSED_EVENT: &str = "socket-closed";
const ENVIRONMENT_MISMATCH_TEXT: &str = "environment mismatch";
const FIRST_SOCKET_INDEX: usize = 1;
const SECOND_SOCKET_INDEX: usize = 2;
const EXPECTED_SEND_MESSAGE_LIMIT: Duration = Duration::from_secs(60);
const QUIET: Duration = Duration::from_millis(400);

type FrameLog = Arc<Mutex<Vec<String>>>;
type SocketCloseEvents = Receiver<(usize, &'static str)>;

fn start_client(
    base_url: String,
    expected_identity: Option<&str>,
) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    let config = ConnectionConfig {
        base_url: base_url.clone(),
        startup_token_source: Box::new(|| Ok(StartupToken::new(STARTUP_TOKEN_TEXT))),
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: expected_identity.map(str::to_string),
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    client
        .set_server_ready_at(&base_url)
        .expect("set server ready");
    (client, updates)
}

fn recv_state(updates: &Receiver<ConnectionUpdate>, state: ConnectionState) -> ConnectionUpdate {
    let deadline = Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for {state:?}");
        let update = updates.recv_timeout(remaining).expect("connection update");
        if update.state == state {
            return update;
        }
    }
}

fn recv_socket_closed(events: &SocketCloseEvents, expected_socket: usize) {
    let deadline = Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for socket {expected_socket} close"
        );
        let event = events.recv_timeout(remaining).expect("socket close event");
        if event == (expected_socket, SOCKET_CLOSED_EVENT) {
            return;
        }
    }
}

fn assert_mismatch_failed(update: &ConnectionUpdate) {
    let failure = update.failure.as_ref().expect("mismatch failure");
    assert!(failure.is_blocking());
    assert_eq!(failure.reason(), Some(FailureReason::EnvironmentMismatch));
    assert!(failure.message().contains(ENVIRONMENT_MISMATCH_TEXT));
    assert!(update.retry_delay.is_none());
}

fn serve_http(stream: &mut TcpStream, card_identity: &str) {
    if peek_request_line(stream).starts_with(CARD_PATH) {
        let _head = read_http_head(stream);
        write_card_reply(stream, card_identity);
        return;
    }
    let request = read_http_request(stream);
    let payload = if request.name == SESSION_START {
        json!({
            "session_token": SESSION_TEXT,
            "scopes": ["state-read"],
            "expires_at": TIMESTAMP_TEXT,
        })
    } else {
        json!({"pass": PASS_TEXT, "expires_at": TIMESTAMP_TEXT})
    };
    write_http(stream, &reply_for(&request, payload));
}

fn send_snapshot_without_unsubscribe(ws: &mut TestWebSocket, identity: &str) {
    let subscribe = read_envelope(ws);
    assert_eq!(subscribe.kind, EnvelopeKind::Subscribe);
    assert_eq!(subscribe.name, ENVIRONMENT_STREAM);
    let id = subscribe.id.expect("environment subscription id");
    let snapshot = Envelope::new(
        EnvelopeKind::Snapshot,
        Some(id),
        ENVIRONMENT_STREAM,
        json!({
            "environment_profile": {"environment_identity": identity},
            "server_settings": {"display_name": ""},
            "keyboard_bindings": {"effective": [], "problems": []},
            "provider_records": [],
            "local_agent_settings": [],
            "startup_report": null,
        }),
    )
    .expect("environment snapshot");
    send_envelope(ws, &snapshot);
}

fn drain_socket_until_close(ws: &mut TestWebSocket, frame_log: Option<&FrameLog>) {
    loop {
        match ws.read() {
            Ok(Message::Text(text)) => {
                if let Some(log) = frame_log {
                    log.lock().expect("frames").push(text.to_string());
                }
            }
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

fn spawn_first_mismatch_server() -> (String, FrameLog, Receiver<&'static str>) {
    let frames_after_mismatch: FrameLog = Arc::new(Mutex::new(Vec::new()));
    let server_frames = Arc::clone(&frames_after_mismatch);
    let (events_tx, events_rx) = mpsc::channel();
    let base = spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with(SOCKET_PATH) {
            let mut ws = accept_websocket(stream);
            send_snapshot_without_unsubscribe(&mut ws, IDENTITY_B);
            drain_socket_until_close(&mut ws, Some(&server_frames));
            let _ = events_tx.send(SOCKET_CLOSED_EVENT);
            return;
        }
        serve_http(&mut stream, IDENTITY_A);
    });
    (base, frames_after_mismatch, events_rx)
}

fn spawn_reconnect_mismatch_server(
    snapshot_identity: Arc<Mutex<String>>,
) -> (String, Arc<AtomicUsize>, FrameLog, SocketCloseEvents) {
    let sockets = Arc::new(AtomicUsize::new(0));
    let server_sockets = Arc::clone(&sockets);
    let frames_after_mismatch: FrameLog = Arc::new(Mutex::new(Vec::new()));
    let server_frames = Arc::clone(&frames_after_mismatch);
    let (events_tx, events_rx) = mpsc::channel();
    let base = spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with(SOCKET_PATH) {
            let socket_index = server_sockets.fetch_add(1, Ordering::SeqCst) + 1;
            let mut ws = accept_websocket(stream);
            let identity = snapshot_identity.lock().expect("snapshot identity").clone();
            if socket_index == FIRST_SOCKET_INDEX {
                let _ = accept_environment_handshake_for(&mut ws, &identity);
                drain_socket_until_close(&mut ws, None);
            } else {
                send_snapshot_without_unsubscribe(&mut ws, &identity);
                drain_socket_until_close(&mut ws, Some(&server_frames));
            }
            let _ = events_tx.send((socket_index, SOCKET_CLOSED_EVENT));
            return;
        }
        serve_http(&mut stream, IDENTITY_A);
    });
    (base, sockets, frames_after_mismatch, events_rx)
}

#[test]
fn a49_b157_first_snapshot_mismatch_closes_socket_before_shutdown() {
    let (base, frames_after_mismatch, events_rx) = spawn_first_mismatch_server();
    let (client, updates) = start_client(base, Some(IDENTITY_A));
    let failed = recv_state(&updates, ConnectionState::Failed);
    assert_mismatch_failed(&failed);
    // Verify the client closes the socket without sending frames or calling shutdown.
    assert_eq!(
        events_rx.recv_timeout(WAIT).expect("socket closed"),
        SOCKET_CLOSED_EVENT
    );
    assert!(frames_after_mismatch.lock().expect("frames").is_empty());
    assert!(updates.recv_timeout(QUIET).is_err());
    client.shutdown().expect("shutdown");
}

#[test]
fn a49_b157_reconnect_snapshot_mismatch_closes_second_socket_before_shutdown() {
    let snapshot_identity = Arc::new(Mutex::new(IDENTITY_A.to_string()));
    let (base, sockets, frames_after_mismatch, events_rx) =
        spawn_reconnect_mismatch_server(Arc::clone(&snapshot_identity));
    let (client, updates) = start_client(base.clone(), None);
    let connected = recv_state(&updates, ConnectionState::Connected);
    assert_eq!(connected.identity.as_deref(), Some(IDENTITY_A));
    assert_eq!(sockets.load(Ordering::SeqCst), FIRST_SOCKET_INDEX);
    client.set_server_not_ready().expect("set server not ready");
    *snapshot_identity.lock().expect("snapshot identity") = IDENTITY_B.to_string();
    client
        .set_server_ready_at(&base)
        .expect("set server ready again");
    let failed = recv_state(&updates, ConnectionState::Failed);
    assert_mismatch_failed(&failed);
    // Verify the client closes the mismatched second socket before shutdown.
    recv_socket_closed(&events_rx, SECOND_SOCKET_INDEX);
    assert!(frames_after_mismatch.lock().expect("frames").is_empty());
    assert!(updates.recv_timeout(QUIET).is_err());
    client.shutdown().expect("shutdown");
}

// Companion to b144_e46_send_message_try_reaches_its_limit_and_reports_unconfirmed in commands.rs.
// That test proves a try ends at its limit, and connection/driver.rs passes SEND_MESSAGE_TIME_LIMIT.
#[test]
fn a42_b144_e46_send_message_time_limit_is_60_seconds() {
    assert_eq!(SEND_MESSAGE_TIME_LIMIT, EXPECTED_SEND_MESSAGE_LIMIT);
}
