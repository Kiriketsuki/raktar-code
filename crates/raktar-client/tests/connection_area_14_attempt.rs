//! Client attempt time limit checks for spec 14 rules 14-A41-03 and 14-A44-02.

mod common;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{
    CARD_IDENTITY, TestWebSocket, accept_websocket, answer_environment_card, answer_http,
    peek_request_line, read_envelope, send_envelope, spawn_scripted,
};
use raktar_client::{
    ATTEMPT_TIME_LIMIT, AttemptTiming, ConnectionClient, ConnectionConfig, ConnectionState,
    ConnectionUpdate, FIRST_LIVE_TIME_LIMIT, FailureReason, KeepAliveTiming,
    SESSION_START_RETRY_DELAY,
};
use raktar_wire::{
    ENVIRONMENT_STREAM, Envelope, EnvelopeKind, ErrorPayload, ErrorTag, SESSION_START,
    StartupToken, decode_http, encode_http,
};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

const SOCKET_REQUEST_PREFIX: &str = "GET /v1/socket";
const STARTUP_TOKEN_TEXT: &str = "startup-token";
const EXPECTED_ATTEMPT_LIMIT: Duration = Duration::from_secs(15);
const EXPECTED_FIRST_LIVE_LIMIT: Duration = Duration::from_secs(75);
const EXPECTED_SESSION_RETRY_DELAY: Duration = Duration::from_millis(500);
const SHORT_RETRY_DELAY: Duration = Duration::from_millis(50);
const SHORT_SETUP_LIMIT: Duration = Duration::from_millis(600);
const SHORT_FIRST_LIVE_LIMIT: Duration = Duration::from_millis(400);
const GENEROUS_LIMIT: Duration = Duration::from_secs(30);
const TEST_WAIT: Duration = Duration::from_secs(30);
const SEPARATE_SETUP_LIMIT: Duration = Duration::from_secs(3);
const PAST_SETUP_HOLD: Duration = Duration::from_millis(3_500);
const MIN_SESSION_START_TRIES: usize = 2;
const HTTP_UNAVAILABLE: &str = "503 Service Unavailable";
const UNAVAILABLE_MESSAGE: &str = "the server is not ready";
const READ_CHUNK: usize = 1024;
const HEAD_END: &[u8; 4] = b"\r\n\r\n";

fn start_client_with_attempt_timing(
    base: String,
    attempt_timing: AttemptTiming,
) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    let config = ConnectionConfig {
        base_url: base.clone(),
        startup_token_source: Box::new(|| Ok(StartupToken::new(STARTUP_TOKEN_TEXT))),
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: None,
    };
    let (client, updates) =
        ConnectionClient::start_with_attempt_timing(config, attempt_timing).expect("start client");
    client.set_server_ready_at(&base).expect("set server ready");
    (client, updates)
}

fn wait_for_state(
    updates: &Receiver<ConnectionUpdate>,
    state: ConnectionState,
) -> ConnectionUpdate {
    let deadline = Instant::now() + TEST_WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for {state:?}");
        let update = updates.recv_timeout(remaining).expect("connection update");
        if update.state == state {
            return update;
        }
    }
}

fn assert_time_limit_reconnecting(update: &ConnectionUpdate) {
    let failure = update.failure.as_ref().expect("time limit failure");
    assert!(!failure.is_blocking());
    assert_eq!(failure.reason(), Some(FailureReason::TimeLimit));
    assert!(update.retry_delay.is_some());
}

fn write_unavailable_error(stream: &mut TcpStream, request: &Envelope) {
    let payload = serde_json::to_value(ErrorPayload::new(
        ErrorTag::Unavailable,
        UNAVAILABLE_MESSAGE,
    ))
    .expect("error payload");
    let envelope = Envelope::new(
        EnvelopeKind::Error,
        request.id.clone(),
        request.name.clone(),
        payload,
    )
    .expect("error envelope");
    let body = encode_http(&envelope).expect("encode error envelope");
    let head = format!(
        "HTTP/1.1 {HTTP_UNAVAILABLE}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&body);
    let _ = stream.flush();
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

fn drain_until_close(ws: &mut TestWebSocket) {
    loop {
        match ws.read() {
            Ok(Message::Close(_)) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

fn try_read_http_request(stream: &mut TcpStream) -> Option<Envelope> {
    let mut raw = Vec::new();
    let mut buffer = [0_u8; READ_CHUNK];
    let header_end = loop {
        let count = stream.read(&mut buffer).ok()?;
        if count == 0 {
            return None;
        }
        raw.extend_from_slice(&buffer[..count]);
        if let Some(pos) = raw.windows(HEAD_END.len()).position(|w| w == HEAD_END) {
            break pos + HEAD_END.len();
        }
    };
    let head = std::str::from_utf8(&raw[..header_end]).ok()?;
    let length = head
        .split("\r\n")
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    while raw.len() < header_end + length {
        let count = stream.read(&mut buffer).ok()?;
        if count == 0 {
            return None;
        }
        raw.extend_from_slice(&buffer[..count]);
    }
    decode_http(&raw[header_end..header_end + length]).ok()
}

fn spawn_session_retry_server(answer_503: bool) -> (String, Arc<AtomicUsize>) {
    let tries = Arc::new(AtomicUsize::new(0));
    let server_tries = Arc::clone(&tries);
    let base = spawn_scripted(move |mut stream| {
        if answer_environment_card(&mut stream, CARD_IDENTITY) {
            return;
        }
        let Some(request) = try_read_http_request(&mut stream) else {
            return;
        };
        if request.name == SESSION_START {
            server_tries.fetch_add(1, Ordering::SeqCst);
            if answer_503 {
                write_unavailable_error(&mut stream, &request);
            }
        }
    });
    (base, tries)
}

fn spawn_silent_snapshot_server() -> (String, Receiver<()>, Receiver<()>) {
    let (subscribed_tx, subscribed_rx) = mpsc::channel();
    let (closed_tx, closed_rx) = mpsc::channel();
    let base = spawn_scripted(move |mut stream| {
        if !peek_request_line(&stream).starts_with(SOCKET_REQUEST_PREFIX) {
            answer_http(&mut stream);
            return;
        }
        let mut ws = accept_websocket(stream);
        let subscribe = read_envelope(&mut ws);
        assert_eq!(subscribe.kind, EnvelopeKind::Subscribe);
        assert_eq!(subscribe.name, ENVIRONMENT_STREAM);
        let _ = subscribed_tx.send(());
        drain_until_close(&mut ws);
        let _ = closed_tx.send(());
    });
    (base, subscribed_rx, closed_rx)
}

fn spawn_held_snapshot_server() -> (String, Receiver<()>, Sender<()>) {
    let (subscribed_tx, subscribed_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let release_rx = Arc::new(Mutex::new(release_rx));
    let base = spawn_scripted(move |mut stream| {
        if !peek_request_line(&stream).starts_with(SOCKET_REQUEST_PREFIX) {
            answer_http(&mut stream);
            return;
        }
        let mut ws = accept_websocket(stream);
        let subscribe = read_envelope(&mut ws);
        assert_eq!(subscribe.kind, EnvelopeKind::Subscribe);
        assert_eq!(subscribe.name, ENVIRONMENT_STREAM);
        let id = subscribe.id.expect("environment subscription id");
        let _ = subscribed_tx.send(());
        let receiver = release_rx.lock().expect("release receiver");
        let _ = receiver.recv_timeout(TEST_WAIT);
        drop(receiver);
        send_envelope(&mut ws, &environment_snapshot(&id, CARD_IDENTITY));
        let unsubscribe = read_envelope(&mut ws);
        assert_eq!(unsubscribe.kind, EnvelopeKind::Unsubscribe);
        assert_eq!(unsubscribe.name, ENVIRONMENT_STREAM);
        drain_until_close(&mut ws);
    });
    (base, subscribed_rx, release_tx)
}

fn short_retry_timing() -> AttemptTiming {
    AttemptTiming {
        setup_limit: SHORT_SETUP_LIMIT,
        first_live_limit: GENEROUS_LIMIT,
        session_start_retry_delay: SHORT_RETRY_DELAY,
    }
}

#[test]
fn a41_a44_attempt_timing_constants_and_defaults_match_spec() {
    assert_eq!(ATTEMPT_TIME_LIMIT, EXPECTED_ATTEMPT_LIMIT);
    assert_eq!(FIRST_LIVE_TIME_LIMIT, EXPECTED_FIRST_LIVE_LIMIT);
    assert_eq!(SESSION_START_RETRY_DELAY, EXPECTED_SESSION_RETRY_DELAY);
    let defaults = AttemptTiming::default();
    assert_eq!(defaults.setup_limit, EXPECTED_ATTEMPT_LIMIT);
    assert_eq!(defaults.first_live_limit, EXPECTED_FIRST_LIVE_LIMIT);
    assert_eq!(
        defaults.session_start_retry_delay,
        EXPECTED_SESSION_RETRY_DELAY
    );
}

#[test]
fn a41_b143_session_start_503_retries_stop_at_attempt_limit() {
    let (base, tries) = spawn_session_retry_server(true);
    let (client, updates) = start_client_with_attempt_timing(base, short_retry_timing());
    let first = updates.recv_timeout(TEST_WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    let reconnecting = wait_for_state(&updates, ConnectionState::Reconnecting);
    client.set_server_not_ready().expect("stop next attempt");
    assert_time_limit_reconnecting(&reconnecting);
    let count = tries.load(Ordering::SeqCst);
    assert!(
        count >= MIN_SESSION_START_TRIES,
        "expected repeated 503 retries before time limit, saw {count}"
    );
    client.shutdown().expect("shutdown");
}

#[test]
fn a41_b143_session_start_no_answer_retries_stop_at_attempt_limit() {
    let (base, tries) = spawn_session_retry_server(false);
    let (client, updates) = start_client_with_attempt_timing(base, short_retry_timing());
    let first = updates.recv_timeout(TEST_WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    let reconnecting = wait_for_state(&updates, ConnectionState::Reconnecting);
    client.set_server_not_ready().expect("stop next attempt");
    assert_time_limit_reconnecting(&reconnecting);
    let count = tries.load(Ordering::SeqCst);
    assert!(
        count >= MIN_SESSION_START_TRIES,
        "expected repeated no-answer retries before time limit, saw {count}"
    );
    client.shutdown().expect("shutdown");
}

#[test]
fn a44_b146_first_live_snapshot_gets_its_own_limit_and_times_out() {
    let (base, subscribed_rx, closed_rx) = spawn_silent_snapshot_server();
    let timing = AttemptTiming {
        setup_limit: GENEROUS_LIMIT,
        first_live_limit: SHORT_FIRST_LIVE_LIMIT,
        session_start_retry_delay: SHORT_RETRY_DELAY,
    };
    let (client, updates) = start_client_with_attempt_timing(base, timing);
    let first = updates.recv_timeout(TEST_WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    subscribed_rx
        .recv_timeout(TEST_WAIT)
        .expect("environment subscribe on open socket");
    let reconnecting = wait_for_state(&updates, ConnectionState::Reconnecting);
    client.set_server_not_ready().expect("stop next attempt");
    assert_time_limit_reconnecting(&reconnecting);
    closed_rx
        .recv_timeout(TEST_WAIT)
        .expect("timed-out socket must close");
    client.shutdown().expect("shutdown");
}

#[test]
fn a44_b146_first_live_snapshot_survives_past_setup_limit_within_live_limit() {
    let (base, subscribed_rx, release_tx) = spawn_held_snapshot_server();
    let timing = AttemptTiming {
        setup_limit: SEPARATE_SETUP_LIMIT,
        first_live_limit: GENEROUS_LIMIT,
        session_start_retry_delay: SHORT_RETRY_DELAY,
    };
    let (client, updates) = start_client_with_attempt_timing(base, timing);
    let first = updates.recv_timeout(TEST_WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    subscribed_rx
        .recv_timeout(TEST_WAIT)
        .expect("environment subscribe on open socket");
    let wait_outcome = updates.recv_timeout(PAST_SETUP_HOLD);
    assert!(
        matches!(wait_outcome, Err(RecvTimeoutError::Timeout)),
        "open socket must not time out at setup limit: {wait_outcome:?}"
    );
    release_tx.send(()).expect("release first live snapshot");
    let connected = wait_for_state(&updates, ConnectionState::Connected);
    assert!(connected.failure.is_none());
    client.shutdown().expect("shutdown");
}
