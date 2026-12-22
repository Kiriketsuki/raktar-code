//! Keep-alive checks of spec 14 A37, A38, A39 and E47 against a scripted server.

mod common;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use raktar_client::{
    ConnectionClient, ConnectionConfig, ConnectionState, ConnectionUpdate, KeepAliveTiming,
};
use raktar_wire::{
    ENVIRONMENT_CARD_REQUEST, Envelope, EnvelopeKind, ErrorPayload, ErrorTag, StartupToken,
    UNKNOWN_LABEL, decode_http, encode_http, encode_socket,
};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use common::accept_environment_handshake;

const HOST: &str = "127.0.0.1";
const WAIT: Duration = Duration::from_secs(10);
const TEST_PING: Duration = Duration::from_millis(300);
const TEST_IDLE: Duration = Duration::from_millis(600);
const TEST_GUARD: Duration = Duration::from_millis(400);
const SLACK: Duration = Duration::from_millis(80);
const FRAME_GAP: Duration = Duration::from_millis(150);
const PASS_TEXT: &str = "pass-one";
const SESSION_TEXT: &str = "session-one";
const TIMESTAMP_TEXT: &str = "2026-12-22T00:00:00Z";

type TestWebSocket = tokio_tungstenite::tungstenite::WebSocket<TcpStream>;

#[derive(Debug)]
enum ServerEvent {
    Connected {
        attempt: usize,
        at: Instant,
    },
    Ping {
        attempt: usize,
        at: Instant,
        payload: Vec<u8>,
    },
    FrameSent {
        attempt: usize,
        at: Instant,
        kind: &'static str,
    },
}

fn test_timing() -> KeepAliveTiming {
    KeepAliveTiming {
        ping_after: TEST_PING,
        idle_close: TEST_IDLE,
        ping_guard: TEST_GUARD,
    }
}

fn spawn_scripted<F>(handler: F) -> String
where
    F: Fn(TcpStream) + Send + Sync + 'static,
{
    let listener = TcpListener::bind((HOST, 0)).expect("bind scripted server");
    let port = listener.local_addr().expect("local addr").port();
    let handler = Arc::new(handler);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let handler = Arc::clone(&handler);
            thread::spawn(move || handler(stream));
        }
    });
    format!("http://{HOST}:{port}")
}

fn peek_request_line(stream: &TcpStream) -> String {
    let mut buffer = [0_u8; 4096];
    for _ in 0..100 {
        let length = stream.peek(&mut buffer).unwrap_or(0);
        if let Some(end) = buffer[..length].windows(2).position(|pair| pair == b"\r\n") {
            return String::from_utf8_lossy(&buffer[..end]).to_string();
        }
        thread::sleep(Duration::from_millis(5));
    }
    String::new()
}

struct Request {
    target: String,
    body: Vec<u8>,
}

fn read_http_request(stream: &mut TcpStream) -> Request {
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 1024];
    let header_end = loop {
        let length = stream.read(&mut buffer).expect("read request");
        assert!(length > 0, "request ended early");
        raw.extend_from_slice(&buffer[..length]);
        if let Some(end) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
            break end + 4;
        }
    };
    let head = String::from_utf8(raw[..header_end].to_vec()).expect("request head");
    let target = head
        .split("\r\n")
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .expect("request target")
        .to_string();
    let content_length = head
        .split("\r\n")
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    while raw.len() < header_end + content_length {
        let count = stream.read(&mut buffer).expect("read body");
        assert!(count > 0, "request body ended early");
        raw.extend_from_slice(&buffer[..count]);
    }
    Request {
        target,
        body: raw[header_end..header_end + content_length].to_vec(),
    }
}

fn write_http(stream: &mut TcpStream, status: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).expect("write head");
    stream.write_all(body).expect("write body");
    stream.flush().expect("flush response");
}

fn error_body(name: &str, tag: ErrorTag, message: &str) -> Vec<u8> {
    let payload = serde_json::to_value(ErrorPayload::new(tag, message)).expect("error payload");
    let envelope = Envelope::new(EnvelopeKind::Error, None, name, payload).expect("envelope");
    encode_http(&envelope).expect("encode envelope")
}

fn reply_for(request: &Request, payload: Value) -> Vec<u8> {
    let envelope = decode_http(&request.body).expect("request envelope");
    let reply = Envelope::new(EnvelopeKind::Reply, envelope.id, envelope.name, payload)
        .expect("reply envelope");
    encode_http(&reply).expect("encode reply")
}

fn handle_http(mut stream: TcpStream) {
    let request = read_http_request(&mut stream);
    let (status, response) = match request.target.as_str() {
        "/v1/environment/card" => ("200 OK", environment_card_reply()),
        "/v1/session/start" => (
            "200 OK",
            reply_for(
                &request,
                json!({
                    "session_token": SESSION_TEXT,
                    "scopes": ["state-read"],
                    "expires_at": TIMESTAMP_TEXT,
                }),
            ),
        ),
        "/v1/session/pass" => (
            "200 OK",
            reply_for(
                &request,
                json!({"pass": PASS_TEXT, "expires_at": TIMESTAMP_TEXT}),
            ),
        ),
        _ => (
            "404 Not Found",
            error_body(UNKNOWN_LABEL, ErrorTag::NotFound, "the route was not found"),
        ),
    };
    write_http(&mut stream, status, &response);
}

fn environment_card_reply() -> Vec<u8> {
    let reply = Envelope::new(
        EnvelopeKind::Reply,
        None,
        ENVIRONMENT_CARD_REQUEST,
        json!({"environment_identity": "env-1"}),
    )
    .expect("card reply");
    encode_http(&reply).expect("encode card reply")
}

fn spawn_keep_alive_server<F>(handler: F) -> (String, Receiver<ServerEvent>)
where
    F: Fn(TcpStream, usize, Sender<ServerEvent>) + Send + Sync + 'static,
{
    let attempts = Arc::new(AtomicUsize::new(0));
    let (events_tx, events_rx) = mpsc::channel();
    let handler = Arc::new(handler);
    let base = spawn_scripted(move |stream| {
        let line = peek_request_line(&stream);
        if line.starts_with("GET /v1/socket") {
            let attempt = attempts.fetch_add(1, Ordering::SeqCst) + 1;
            handler(stream, attempt, events_tx.clone());
        } else {
            handle_http(stream);
        }
    });
    (base, events_rx)
}

fn accept_websocket(stream: TcpStream) -> TestWebSocket {
    tokio_tungstenite::tungstenite::accept(stream).expect("accept websocket")
}

fn start_client(
    base_url: String,
    keep_alive: KeepAliveTiming,
) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    let config = ConnectionConfig {
        base_url: base_url.clone(),
        startup_token_source: Box::new(|| Ok(StartupToken::new("startup-token"))),
        keep_alive,
        expected_environment_identity: None,
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    client
        .set_server_ready_at(&base_url)
        .expect("set server ready");
    (client, updates)
}

fn recv_event(events: &Receiver<ServerEvent>, timeout: Duration) -> ServerEvent {
    events.recv_timeout(timeout).expect("server event")
}

fn send_text_envelope(ws: &mut TestWebSocket, cursor: u64) {
    let envelope = Envelope::new(
        EnvelopeKind::Snapshot,
        Some("sub".to_string()),
        "catalog",
        json!({"cursor": cursor, "projects": [], "threads": [], "retired_threads": []}),
    )
    .expect("snapshot envelope");
    let bytes = encode_socket(&envelope).expect("encode snapshot");
    ws.send(Message::Text(
        String::from_utf8(bytes).expect("utf8").into(),
    ))
    .expect("send text frame");
}

fn drain_until_close(ws: &mut TestWebSocket) {
    loop {
        match ws.read() {
            Ok(Message::Close(_)) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

fn handle_quiet(
    stream: TcpStream,
    attempt: usize,
    events: Sender<ServerEvent>,
    stop: Arc<Mutex<Receiver<()>>>,
    send_frame_after_ping: bool,
) {
    let mut ws = accept_websocket(stream);
    let _ = accept_environment_handshake(&mut ws);
    // The test channel may already be closed at cleanup.
    let _ = events.send(ServerEvent::Connected {
        attempt,
        at: Instant::now(),
    });
    let mut sent = false;
    loop {
        match ws.read() {
            Ok(Message::Ping(payload)) => {
                let at = Instant::now();
                // The test channel may already be closed at cleanup.
                let _ = events.send(ServerEvent::Ping {
                    attempt,
                    at,
                    payload: payload.to_vec(),
                });
                if attempt == 1 && send_frame_after_ping {
                    if !sent {
                        send_text_envelope(&mut ws, 1);
                        // The test channel may already be closed at cleanup.
                        let _ = events.send(ServerEvent::FrameSent {
                            attempt,
                            at: Instant::now(),
                            kind: "text",
                        });
                        sent = true;
                    }
                } else if attempt == 1 {
                    break;
                }
            }
            Ok(Message::Close(_)) | Err(_) => return,
            Ok(_) => {}
        }
    }
    let receiver = stop.lock().expect("stop lock");
    // The stop signal only ends the held socket early.
    let _ = receiver.recv_timeout(WAIT);
}

#[test]
fn a37_ping_comes_after_silence_and_a_frame_restarts_the_wait() {
    let (_stop_tx, stop_rx) = mpsc::channel();
    let stop_rx = Arc::new(Mutex::new(stop_rx));
    let stop_for_handler = Arc::clone(&stop_rx);
    let (base, events) = spawn_keep_alive_server(move |stream, attempt, tx| {
        handle_quiet(stream, attempt, tx, Arc::clone(&stop_for_handler), true);
    });
    let (client, _updates) = start_client(base, test_timing());
    let connected_at = match recv_event(&events, WAIT) {
        ServerEvent::Connected { attempt: 1, at } => at,
        other => panic!("unexpected event: {other:?}"),
    };
    let first_at = match recv_event(&events, WAIT) {
        ServerEvent::Ping {
            attempt: 1,
            at,
            payload,
        } => {
            assert!(payload.is_empty(), "client ping carried a payload");
            at
        }
        other => panic!("unexpected event: {other:?}"),
    };
    assert!(
        first_at.saturating_duration_since(connected_at) >= TEST_PING.saturating_sub(SLACK),
        "client ping came too early"
    );
    let sent_at = match recv_event(&events, WAIT) {
        ServerEvent::FrameSent {
            attempt: 1,
            at,
            kind: "text",
        } => at,
        other => panic!("unexpected event: {other:?}"),
    };
    let second_at = match recv_event(&events, WAIT) {
        ServerEvent::Ping { attempt: 1, at, .. } => at,
        other => panic!("unexpected event: {other:?}"),
    };
    assert!(
        second_at.saturating_duration_since(sent_at) >= TEST_PING.saturating_sub(SLACK),
        "next ping did not wait after the frame"
    );
    client.shutdown().expect("shutdown");
}

fn handle_a38(
    stream: TcpStream,
    attempt: usize,
    events: Sender<ServerEvent>,
    stop: Arc<Mutex<Receiver<()>>>,
) {
    let mut ws = accept_websocket(stream);
    let _ = accept_environment_handshake(&mut ws);
    // The test channel may already be closed at cleanup.
    let _ = events.send(ServerEvent::Connected {
        attempt,
        at: Instant::now(),
    });
    if attempt != 1 {
        drain_until_close(&mut ws);
        return;
    }
    thread::sleep(FRAME_GAP);
    send_text_envelope(&mut ws, 1);
    // The test channel may already be closed at cleanup.
    let _ = events.send(ServerEvent::FrameSent {
        attempt,
        at: Instant::now(),
        kind: "text",
    });
    thread::sleep(FRAME_GAP);
    ws.send(Message::Ping(b"server-ping".to_vec().into()))
        .expect("send ping");
    // The test channel may already be closed at cleanup.
    let _ = events.send(ServerEvent::FrameSent {
        attempt,
        at: Instant::now(),
        kind: "ping",
    });
    thread::sleep(FRAME_GAP);
    ws.send(Message::Pong(b"server-pong".to_vec().into()))
        .expect("send pong");
    // The test channel may already be closed at cleanup.
    let _ = events.send(ServerEvent::FrameSent {
        attempt,
        at: Instant::now(),
        kind: "pong",
    });
    loop {
        match ws.read() {
            Ok(Message::Ping(payload)) => {
                // The test channel may already be closed at cleanup.
                let _ = events.send(ServerEvent::Ping {
                    attempt,
                    at: Instant::now(),
                    payload: payload.to_vec(),
                });
                break;
            }
            Ok(Message::Close(_)) | Err(_) => {
                return;
            }
            Ok(_) => {}
        }
    }
    let receiver = stop.lock().expect("stop lock");
    // The stop signal only ends the held socket early.
    let _ = receiver.recv_timeout(WAIT);
}

fn wait_for_state(
    updates: &Receiver<ConnectionUpdate>,
    state: ConnectionState,
    timeout: Duration,
) -> Instant {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for {state:?}");
        let update = updates.recv_timeout(remaining).expect("state update");
        if update.state == state {
            return Instant::now();
        }
    }
}

#[test]
fn a38_each_frame_kind_resets_the_idle_close() {
    let (stop_tx, stop_rx) = mpsc::channel();
    let stop_rx = Arc::new(Mutex::new(stop_rx));
    let stop_for_handler = Arc::clone(&stop_rx);
    let (base, events) = spawn_keep_alive_server(move |stream, attempt, tx| {
        handle_a38(stream, attempt, tx, Arc::clone(&stop_for_handler));
    });
    let (client, updates) = start_client(base, test_timing());
    match recv_event(&events, WAIT) {
        ServerEvent::Connected { attempt: 1, .. } => {}
        other => panic!("unexpected event: {other:?}"),
    }
    let mut last_frame_at = None;
    for expected in ["text", "ping", "pong"] {
        match recv_event(&events, WAIT) {
            ServerEvent::FrameSent {
                attempt: 1,
                at,
                kind,
            } if kind == expected => last_frame_at = Some(at),
            other => panic!("unexpected event while waiting for {expected}: {other:?}"),
        }
    }
    let pong_at = last_frame_at.expect("pong frame");
    let ping_at = match recv_event(&events, WAIT) {
        ServerEvent::Ping { attempt: 1, at, .. } => at,
        other => panic!("unexpected event: {other:?}"),
    };
    assert!(
        ping_at.saturating_duration_since(pong_at) >= TEST_PING.saturating_sub(SLACK),
        "ping did not wait after the pong frame"
    );
    let reconnecting_at = wait_for_state(&updates, ConnectionState::Reconnecting, WAIT);
    assert!(
        reconnecting_at.saturating_duration_since(pong_at) >= TEST_IDLE.saturating_sub(SLACK),
        "idle close did not wait after the last frame"
    );
    // The handler may have already stopped.
    let _ = stop_tx.send(());
    client.shutdown().expect("shutdown");
}

#[test]
fn a39_e47_no_pong_waits_the_guard_then_closes_and_reconnects() {
    let (stop_tx, stop_rx) = mpsc::channel();
    let stop_rx = Arc::new(Mutex::new(stop_rx));
    let stop_for_handler = Arc::clone(&stop_rx);
    let (base, events) = spawn_keep_alive_server(move |stream, attempt, tx| {
        handle_quiet(stream, attempt, tx, Arc::clone(&stop_for_handler), false);
    });
    let (client, updates) = start_client(base, test_timing());
    match recv_event(&events, WAIT) {
        ServerEvent::Connected { attempt: 1, .. } => {}
        other => panic!("unexpected event: {other:?}"),
    }
    let ping_at = match recv_event(&events, WAIT) {
        ServerEvent::Ping { attempt: 1, at, .. } => at,
        other => panic!("unexpected event: {other:?}"),
    };
    let reconnecting_at = wait_for_state(&updates, ConnectionState::Reconnecting, WAIT);
    assert!(
        reconnecting_at.saturating_duration_since(ping_at) >= TEST_GUARD.saturating_sub(SLACK),
        "close came before the post-ping guard"
    );
    match recv_event(&events, WAIT) {
        ServerEvent::Connected { attempt: 2, .. } => {}
        other => panic!("unexpected event after reconnect: {other:?}"),
    }
    // The handler may have already stopped.
    let _ = stop_tx.send(());
    client.shutdown().expect("shutdown");
}
