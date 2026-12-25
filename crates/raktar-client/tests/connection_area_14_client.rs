//! Client integration tests for spec 14 rules 14-A43-03 and 14-A45-03.

mod common;

use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{
    CARD_IDENTITY, PASS_TEXT, SESSION_TEXT, TIMESTAMP_TEXT, TestWebSocket, WAIT,
    accept_environment_handshake, accept_websocket, answer_environment_card, answer_http, block_on,
    peek_request_line, read_envelope, read_http_request, reply_for, send_envelope, spawn_scripted,
    start_client, wait_connected, write_http,
};
use raktar_client::{
    ClientErrorKind, ConnectionClient, ConnectionConfig, ConnectionState, ConnectionUpdate,
    FailureReason, IDLE_CLOSE, KeepAliveTiming, PING_AFTER_SILENCE, PING_CLOSE_GUARD,
};
use raktar_wire::{
    CONNECTION_PASS, ENVIRONMENT_STREAM, Envelope, EnvelopeKind, ErrorPayload, ErrorTag,
    SERVER_SETTINGS_SAVE, SESSION_START, StartupToken, encode_http,
};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

const SOCKET_REQUEST_PREFIX: &str = "GET /v1/socket";
const STARTUP_TOKEN_TEXT: &str = "startup-token";
const TEST_PING_AFTER: Duration = Duration::from_millis(800);
const TEST_IDLE_CLOSE: Duration = Duration::from_millis(1_300);
const TEST_PING_GUARD: Duration = Duration::from_millis(500);
const DEFAULT_PING_AFTER: Duration = Duration::from_secs(10);
const DEFAULT_IDLE_CLOSE: Duration = Duration::from_secs(15);
const DEFAULT_PING_GUARD: Duration = Duration::from_secs(5);
const PONG_HEARTBEAT: Duration = Duration::from_millis(100);
const IDLE_TEST_WAIT: Duration = Duration::from_secs(20);
const QUIET: Duration = Duration::from_millis(400);
const COMMAND_ID_IDLE_OTHER: &str = "cmd-idle-other";
const DISPLAY_NAME_DESK: &str = "Desk";
const IDLE_WINDOW_TEXT: &str = "idle window";
const DROPPED_TEXT: &str = "dropped";
const INTERNAL_ERROR_TEXT: &str = "server error";
const HTTP_INTERNAL_ERROR: &str = "500 Internal Server Error";

fn start_client_with_timing(
    base: String,
    keep_alive: KeepAliveTiming,
) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    let config = ConnectionConfig {
        base_url: base.clone(),
        startup_token_source: Box::new(|| Ok(StartupToken::new(STARTUP_TOKEN_TEXT))),
        keep_alive,
        expected_environment_identity: None,
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    client.set_server_ready_at(&base).expect("set server ready");
    (client, updates)
}

fn answer_session_or_pass(stream: &mut TcpStream, request: &Envelope) -> bool {
    let payload = match request.name.as_str() {
        SESSION_START => json!({
            "session_token": SESSION_TEXT,
            "scopes": ["state-read", "state-operate"],
            "expires_at": TIMESTAMP_TEXT,
        }),
        CONNECTION_PASS => json!({"pass": PASS_TEXT, "expires_at": TIMESTAMP_TEXT}),
        _ => return false,
    };
    write_http(stream, &reply_for(request, payload));
    true
}

fn write_http_error(stream: &mut TcpStream, request: &Envelope, tag: ErrorTag, message: &str) {
    let payload = serde_json::to_value(ErrorPayload::new(tag, message)).expect("error payload");
    let envelope = Envelope::new(
        EnvelopeKind::Error,
        request.id.clone(),
        request.name.clone(),
        payload,
    )
    .expect("error envelope");
    let body = encode_http(&envelope).expect("encode error envelope");
    let head = format!(
        "HTTP/1.1 {HTTP_INTERNAL_ERROR}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).expect("write error head");
    stream.write_all(&body).expect("write error body");
    stream.flush().expect("flush error response");
}

fn environment_snapshot(id: &str, identity: &str) -> Envelope {
    Envelope::new(
        EnvelopeKind::Snapshot,
        Some(id.to_string()),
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
    .expect("environment snapshot")
}

fn hold_environment_handshake(
    ws: &mut TestWebSocket,
    subscribed: &Sender<()>,
    release: &Mutex<Receiver<()>>,
) {
    let subscribe = read_envelope(ws);
    assert_eq!(subscribe.kind, EnvelopeKind::Subscribe);
    assert_eq!(subscribe.name, ENVIRONMENT_STREAM);
    let id = subscribe.id.expect("environment subscription id");
    // The test receiver may already be dropped during cleanup.
    let _ = subscribed.send(());
    let receiver = release.lock().expect("release receiver");
    // The release signal only lifts the snapshot hold.
    let _ = receiver.recv_timeout(WAIT);
    drop(receiver);
    send_envelope(ws, &environment_snapshot(&id, CARD_IDENTITY));
    let unsubscribe = read_envelope(ws);
    assert_eq!(unsubscribe.kind, EnvelopeKind::Unsubscribe);
    assert_eq!(unsubscribe.name, ENVIRONMENT_STREAM);
    assert_eq!(unsubscribe.id.as_deref(), Some(id.as_str()));
}

fn drain_until_close(ws: &mut TestWebSocket) {
    loop {
        match ws.read() {
            Ok(Message::Close(_)) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

fn wait_for_state(
    updates: &Receiver<ConnectionUpdate>,
    state: ConnectionState,
) -> ConnectionUpdate {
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

fn assert_stays_reconnecting(updates: &Receiver<ConnectionUpdate>, window: Duration) {
    let deadline = Instant::now() + window;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return;
        }
        match updates.recv_timeout(remaining) {
            Ok(update) => assert_eq!(
                update.state,
                ConnectionState::Reconnecting,
                "connection left Reconnecting while waiting for retry snapshot"
            ),
            Err(RecvTimeoutError::Timeout) => return,
            Err(RecvTimeoutError::Disconnected) => {
                panic!("connection update channel disconnected early");
            }
        }
    }
}

struct IdleDropState {
    socket_attempts: AtomicUsize,
    seen_ids: Mutex<Vec<String>>,
    cmd_seen_tx: Sender<()>,
    cmd_seen_rx: Mutex<Receiver<()>>,
    release_http_rx: Mutex<Receiver<()>>,
    release_socket_rx: Mutex<Receiver<()>>,
    ping_seen_tx: Sender<()>,
}

impl IdleDropState {
    fn new(
        cmd_seen_tx: Sender<()>,
        cmd_seen_rx: Receiver<()>,
        release_http_rx: Receiver<()>,
        release_socket_rx: Receiver<()>,
        ping_seen_tx: Sender<()>,
    ) -> Self {
        Self {
            socket_attempts: AtomicUsize::new(0),
            seen_ids: Mutex::new(Vec::new()),
            cmd_seen_tx,
            cmd_seen_rx: Mutex::new(cmd_seen_rx),
            release_http_rx: Mutex::new(release_http_rx),
            release_socket_rx: Mutex::new(release_socket_rx),
            ping_seen_tx,
        }
    }
}

fn serve_idle_drop_connection(mut stream: TcpStream, state: Arc<IdleDropState>) {
    if peek_request_line(&stream).starts_with(SOCKET_REQUEST_PREFIX) {
        serve_idle_drop_socket(stream, &state);
        return;
    }
    if answer_environment_card(&mut stream, CARD_IDENTITY) {
        return;
    }
    let request = read_http_request(&mut stream);
    if answer_session_or_pass(&mut stream, &request) {
        return;
    }
    assert_eq!(request.name, SERVER_SETTINGS_SAVE);
    let id = request.id.expect("command id");
    state.seen_ids.lock().expect("seen ids").push(id);
    // The socket thread may already have stopped during cleanup.
    let _ = state.cmd_seen_tx.send(());
    let receiver = state.release_http_rx.lock().expect("release http receiver");
    // Hold the HTTP call open until the test cleans up.
    let _ = receiver.recv_timeout(IDLE_TEST_WAIT);
}

fn serve_idle_drop_socket(stream: TcpStream, state: &IdleDropState) {
    let attempt = state.socket_attempts.fetch_add(1, Ordering::SeqCst) + 1;
    let mut ws = accept_websocket(stream);
    let _ = accept_environment_handshake(&mut ws);
    if attempt != 1 {
        drain_until_close(&mut ws);
        return;
    }
    if !keep_socket_alive_until_command(&mut ws, &state.cmd_seen_rx) {
        return;
    }
    read_first_ping_then_stay_silent(&mut ws, &state.ping_seen_tx, &state.release_socket_rx);
}

fn keep_socket_alive_until_command(ws: &mut TestWebSocket, cmd_seen: &Mutex<Receiver<()>>) -> bool {
    let receiver = cmd_seen.lock().expect("cmd seen receiver");
    loop {
        match receiver.recv_timeout(PONG_HEARTBEAT) {
            Ok(()) => return ws.send(Message::Pong(Vec::new().into())).is_ok(),
            Err(RecvTimeoutError::Timeout) => {
                if ws.send(Message::Pong(Vec::new().into())).is_err() {
                    return false;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

// Stop reading after the first ping so the socket library sends no pong.
fn read_first_ping_then_stay_silent(
    ws: &mut TestWebSocket,
    ping_seen: &Sender<()>,
    release_socket: &Mutex<Receiver<()>>,
) {
    loop {
        match ws.read() {
            Ok(Message::Ping(_)) => {
                // The test receiver may already be dropped during cleanup.
                let _ = ping_seen.send(());
                break;
            }
            Ok(Message::Close(_)) | Err(_) => return,
            Ok(_) => {}
        }
    }
    let receiver = release_socket.lock().expect("release socket receiver");
    // Keep the TCP socket open without flushing any pong until the test ends.
    let _ = receiver.recv_timeout(IDLE_TEST_WAIT);
}

fn assert_default_keep_alive_constants() {
    assert_eq!(PING_AFTER_SILENCE, DEFAULT_PING_AFTER);
    assert_eq!(IDLE_CLOSE, DEFAULT_IDLE_CLOSE);
    assert_eq!(PING_CLOSE_GUARD, DEFAULT_PING_GUARD);
}

fn test_keep_alive_timing() -> KeepAliveTiming {
    KeepAliveTiming {
        ping_after: TEST_PING_AFTER,
        idle_close: TEST_IDLE_CLOSE,
        ping_guard: TEST_PING_GUARD,
    }
}

fn assert_idle_drop_error(error: &raktar_client::ClientError) {
    assert_eq!(error.kind(), &ClientErrorKind::Transport);
    assert!(!error.is_blocking());
    assert_eq!(error.reason(), Some(FailureReason::ConnectionBreak));
    assert!(error.message().contains(DROPPED_TEXT));
}

fn assert_idle_drop_reconnected(updates: &Receiver<ConnectionUpdate>, state: &IdleDropState) {
    let reconnecting = wait_for_state(updates, ConnectionState::Reconnecting);
    let failure = reconnecting.failure.expect("idle close failure");
    assert!(
        failure.message().contains(IDLE_WINDOW_TEXT),
        "unexpected reconnect failure: {}",
        failure.message()
    );
    assert_eq!(
        state.seen_ids.lock().expect("seen ids").clone(),
        vec![COMMAND_ID_IDLE_OTHER.to_string()]
    );
}

#[test]
fn a43_b145_other_command_ends_when_idle_close_shuts_connection() {
    assert_default_keep_alive_constants();
    let (cmd_seen_tx, cmd_seen_rx) = mpsc::channel();
    let (release_http_tx, release_http_rx) = mpsc::channel();
    let (release_socket_tx, release_socket_rx) = mpsc::channel();
    let (ping_seen_tx, ping_seen_rx) = mpsc::channel();
    let state = Arc::new(IdleDropState::new(
        cmd_seen_tx,
        cmd_seen_rx,
        release_http_rx,
        release_socket_rx,
        ping_seen_tx,
    ));
    let server_state = Arc::clone(&state);
    let base = spawn_scripted(move |stream| {
        serve_idle_drop_connection(stream, Arc::clone(&server_state));
    });
    let (client, updates) = start_client_with_timing(base, test_keep_alive_timing());
    wait_connected(&updates);
    let error = block_on(async {
        tokio::time::timeout(
            IDLE_TEST_WAIT,
            client.command(
                COMMAND_ID_IDLE_OTHER,
                SERVER_SETTINGS_SAVE,
                json!({"display_name": DISPLAY_NAME_DESK}),
            ),
        )
        .await
        .expect("command wait")
        .expect_err("idle close must end the command")
    });
    assert_idle_drop_error(&error);
    assert!(
        ping_seen_rx.recv_timeout(IDLE_TEST_WAIT).is_ok(),
        "client did not send a ping before idle close"
    );
    assert_idle_drop_reconnected(&updates, &state);
    // The server threads may have already timed out during cleanup.
    let _ = release_http_tx.send(());
    let _ = release_socket_tx.send(());
    client.shutdown().expect("shutdown");
}

struct AttemptFailState {
    session_attempts: AtomicUsize,
    retry_subscribed_tx: Sender<()>,
    release_snapshot_rx: Mutex<Receiver<()>>,
}

fn serve_attempt_fail_connection(mut stream: TcpStream, state: Arc<AttemptFailState>) {
    if peek_request_line(&stream).starts_with(SOCKET_REQUEST_PREFIX) {
        let mut ws = accept_websocket(stream);
        hold_environment_handshake(
            &mut ws,
            &state.retry_subscribed_tx,
            &state.release_snapshot_rx,
        );
        drain_until_close(&mut ws);
        return;
    }
    if answer_environment_card(&mut stream, CARD_IDENTITY) {
        return;
    }
    let request = read_http_request(&mut stream);
    if request.name == SESSION_START && state.session_attempts.fetch_add(1, Ordering::SeqCst) == 0 {
        write_http_error(
            &mut stream,
            &request,
            ErrorTag::InternalError,
            INTERNAL_ERROR_TEXT,
        );
        return;
    }
    assert!(
        answer_session_or_pass(&mut stream, &request),
        "unexpected HTTP request: {}",
        request.name
    );
}

#[test]
fn a45_b147_after_attempt_failure_state_stays_reconnecting_until_retry_snapshot() {
    let (retry_subscribed_tx, retry_subscribed_rx) = mpsc::channel();
    let (release_snapshot_tx, release_snapshot_rx) = mpsc::channel();
    let state = Arc::new(AttemptFailState {
        session_attempts: AtomicUsize::new(0),
        retry_subscribed_tx,
        release_snapshot_rx: Mutex::new(release_snapshot_rx),
    });
    let base =
        spawn_scripted(move |stream| serve_attempt_fail_connection(stream, Arc::clone(&state)));
    let (client, updates) = start_client(base);
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    let reconnecting = wait_for_state(&updates, ConnectionState::Reconnecting);
    assert!(reconnecting.failure.is_some());
    assert!(reconnecting.retry_delay.is_some());
    retry_subscribed_rx
        .recv_timeout(WAIT)
        .expect("retry socket subscribed");
    assert_stays_reconnecting(&updates, QUIET);
    release_snapshot_tx.send(()).expect("release snapshot");
    let connected = wait_for_state(&updates, ConnectionState::Connected);
    assert!(connected.failure.is_none());
    client.shutdown().expect("shutdown");
}

struct LiveDropState {
    socket_attempts: AtomicUsize,
    drop_socket1_rx: Mutex<Receiver<()>>,
    retry_subscribed_tx: Sender<()>,
    release_snapshot_rx: Mutex<Receiver<()>>,
}

fn serve_live_drop_connection(mut stream: TcpStream, state: Arc<LiveDropState>) {
    if !peek_request_line(&stream).starts_with(SOCKET_REQUEST_PREFIX) {
        answer_http(&mut stream);
        return;
    }
    let attempt = state.socket_attempts.fetch_add(1, Ordering::SeqCst) + 1;
    let mut ws = accept_websocket(stream);
    if attempt == 1 {
        let _ = accept_environment_handshake(&mut ws);
        let receiver = state.drop_socket1_rx.lock().expect("drop socket receiver");
        // The drop signal closes the first live socket.
        let _ = receiver.recv_timeout(WAIT);
        drop(receiver);
        drop(ws);
        return;
    }
    if attempt == 2 {
        hold_environment_handshake(
            &mut ws,
            &state.retry_subscribed_tx,
            &state.release_snapshot_rx,
        );
    }
    drain_until_close(&mut ws);
}

#[test]
fn a45_b147_after_live_drop_state_stays_reconnecting_until_retry_snapshot() {
    let (drop_socket1_tx, drop_socket1_rx) = mpsc::channel();
    let (retry_subscribed_tx, retry_subscribed_rx) = mpsc::channel();
    let (release_snapshot_tx, release_snapshot_rx) = mpsc::channel();
    let state = Arc::new(LiveDropState {
        socket_attempts: AtomicUsize::new(0),
        drop_socket1_rx: Mutex::new(drop_socket1_rx),
        retry_subscribed_tx,
        release_snapshot_rx: Mutex::new(release_snapshot_rx),
    });
    let base = spawn_scripted(move |stream| serve_live_drop_connection(stream, Arc::clone(&state)));
    let (client, updates) = start_client(base);
    wait_connected(&updates);
    drop_socket1_tx.send(()).expect("drop socket 1");
    let reconnecting = wait_for_state(&updates, ConnectionState::Reconnecting);
    assert!(reconnecting.failure.is_some());
    assert!(reconnecting.retry_delay.is_some());
    retry_subscribed_rx
        .recv_timeout(WAIT)
        .expect("retry socket subscribed");
    assert_stays_reconnecting(&updates, QUIET);
    release_snapshot_tx.send(()).expect("release snapshot");
    let connected = wait_for_state(&updates, ConnectionState::Connected);
    assert!(connected.failure.is_none());
    client.shutdown().expect("shutdown");
}
