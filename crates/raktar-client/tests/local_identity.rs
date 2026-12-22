//! Local connection identity, card read and address change checks of spec 14.

mod common;

use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{
    PASS_TEXT, SESSION_TEXT, TIMESTAMP_TEXT, WAIT, accept_environment_handshake_for,
    accept_websocket, peek_request_line, read_http_head, read_http_request, reply_for,
    spawn_scripted, write_card_reply, write_http,
};
use raktar_client::{
    ClientError, ConnectionClient, ConnectionConfig, ConnectionState, ConnectionUpdate,
    ENVIRONMENT_CARD_TIME_LIMIT, KeepAliveTiming, SESSION_START_RETRY_DELAY,
};
use raktar_wire::{SESSION_START, StartupToken};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

const QUIET: Duration = Duration::from_millis(400);
const FIRST_CARD_INDEX: usize = 0;
const FIRST_SOCKET_INDEX: usize = 1;

#[derive(Clone, Default)]
struct Counts {
    cards: Arc<AtomicUsize>,
    sessions: Arc<AtomicUsize>,
    passes: Arc<AtomicUsize>,
    sockets: Arc<AtomicUsize>,
}

fn start_client_with_source(
    base_url: String,
    expected: Option<&str>,
    source: impl Fn() -> Result<StartupToken, ClientError> + Send + Sync + 'static,
) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    let config = ConnectionConfig {
        base_url,
        startup_token_source: Box::new(source),
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: expected.map(str::to_string),
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    client.set_server_ready(true).expect("set server ready");
    (client, updates)
}

fn start_client(
    base_url: String,
    expected: Option<&str>,
) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    start_client_with_source(base_url, expected, || {
        Ok(StartupToken::new("startup-token"))
    })
}

fn recv_until(
    updates: &Receiver<ConnectionUpdate>,
    mut accept: impl FnMut(&ConnectionUpdate) -> bool,
) -> ConnectionUpdate {
    let deadline = Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for update");
        let update = updates.recv_timeout(remaining).expect("update");
        if accept(&update) {
            return update;
        }
    }
}

fn serve_identity_http(
    stream: &mut TcpStream,
    card_identity: &Arc<Mutex<String>>,
    counts: &Counts,
    events: &Sender<String>,
) {
    if peek_request_line(stream).starts_with("GET /v1/environment/card") {
        counts.cards.fetch_add(1, Ordering::SeqCst);
        let _ = events.send("card".to_string());
        let _head = read_http_head(stream);
        let identity = card_identity.lock().expect("card identity").clone();
        write_card_reply(stream, &identity);
        return;
    }
    let request = read_http_request(stream);
    let payload = if request.name == SESSION_START {
        counts.sessions.fetch_add(1, Ordering::SeqCst);
        let _ = events.send(SESSION_START.to_string());
        json!({
            "session_token": SESSION_TEXT,
            "scopes": ["state-read"],
            "expires_at": TIMESTAMP_TEXT,
        })
    } else {
        counts.passes.fetch_add(1, Ordering::SeqCst);
        let _ = events.send("connection-pass".to_string());
        json!({"pass": PASS_TEXT, "expires_at": TIMESTAMP_TEXT})
    };
    write_http(stream, &reply_for(&request, payload));
}

fn spawn_identity_server(
    card_identity: Arc<Mutex<String>>,
    snapshot_identity: Arc<Mutex<String>>,
    first_close_card: Option<&'static str>,
) -> (String, Counts, Receiver<String>) {
    let counts = Counts::default();
    let server_counts = counts.clone();
    let (events_tx, events_rx) = mpsc::channel();
    let base = spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            let socket_index = server_counts.sockets.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = events_tx.send("socket".to_string());
            let mut ws = accept_websocket(stream);
            let identity = snapshot_identity.lock().expect("snapshot identity").clone();
            let _ = accept_environment_handshake_for(&mut ws, &identity);
            if socket_index == FIRST_SOCKET_INDEX {
                if let Some(next_card) = first_close_card {
                    *card_identity.lock().expect("card identity") = next_card.to_string();
                }
                return;
            }
            loop {
                match ws.read() {
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            let _ = events_tx.send("socket-closed".to_string());
            return;
        }
        serve_identity_http(&mut stream, &card_identity, &server_counts, &events_tx);
    });
    (base, counts, events_rx)
}

#[test]
fn a48_b156_card_read_has_three_second_limit_and_next_attempt_reads_again() {
    let cards = Arc::new(AtomicUsize::new(0));
    let (card_tx, card_rx) = mpsc::channel();
    let base = spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/environment/card") {
            let index = cards.fetch_add(1, Ordering::SeqCst);
            let _ = read_http_head(&mut stream);
            let _ = card_tx.send(index);
            if index == FIRST_CARD_INDEX {
                std::thread::sleep(ENVIRONMENT_CARD_TIME_LIMIT + Duration::from_secs(1));
                return;
            }
            write_card_reply(&mut stream, "env-a");
            return;
        }
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            let mut ws = accept_websocket(stream);
            let _ = accept_environment_handshake_for(&mut ws, "env-a");
            loop {
                match ws.read() {
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            return;
        }
        let request = read_http_request(&mut stream);
        let payload = if request.name == SESSION_START {
            json!({
                "session_token": SESSION_TEXT,
                "scopes": ["state-read"],
                "expires_at": TIMESTAMP_TEXT,
            })
        } else {
            json!({"pass": PASS_TEXT, "expires_at": TIMESTAMP_TEXT})
        };
        write_http(&mut stream, &reply_for(&request, payload));
    });
    let config = ConnectionConfig {
        base_url: base,
        startup_token_source: Box::new(|| Ok(StartupToken::new("startup-token"))),
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: None,
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    let started = Instant::now();
    client.set_server_ready(true).expect("set server ready");
    assert_eq!(card_rx.recv_timeout(WAIT).expect("first card"), 0);
    let reconnecting = recv_until(&updates, |update| {
        update.state == ConnectionState::Reconnecting
    });
    let elapsed = started.elapsed();
    assert!(elapsed >= ENVIRONMENT_CARD_TIME_LIMIT.saturating_sub(Duration::from_millis(100)));
    assert!(elapsed < ENVIRONMENT_CARD_TIME_LIMIT + Duration::from_secs(2));
    let failure = reconnecting.failure.expect("time limit reason");
    assert!(failure.message().contains("time limit"));
    assert_eq!(card_rx.recv_timeout(WAIT).expect("next card"), 1);
    let connected = recv_until(&updates, |update| {
        update.state == ConnectionState::Connected
    });
    assert!(connected.failure.is_none());
    client.shutdown().expect("shutdown");
}

#[test]
fn b156_b157_b158_b159_retry_reads_card_before_token_and_keeps_identity() {
    let card_identity = Arc::new(Mutex::new("env-a".to_string()));
    let snapshot_identity = Arc::new(Mutex::new("env-a".to_string()));
    let (base, counts, events) = spawn_identity_server(
        Arc::clone(&card_identity),
        Arc::clone(&snapshot_identity),
        Some("env-b"),
    );
    let token_calls = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&token_calls);
    let (client, updates) = start_client_with_source(base, None, move || {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(StartupToken::new("startup-token"))
    });
    let failed = recv_until(&updates, |update| update.state == ConnectionState::Failed);
    let failure = failed.failure.expect("route mismatch");
    assert!(failure.is_blocking());
    assert!(failure.message().contains("environment mismatch"));
    assert_eq!(counts.sockets.load(Ordering::SeqCst), 1);
    assert_eq!(counts.cards.load(Ordering::SeqCst), 2);
    assert_eq!(counts.sessions.load(Ordering::SeqCst), 1);
    assert_eq!(token_calls.load(Ordering::SeqCst), 1);
    while events.try_recv().is_ok() {}
    client.retry().expect("retry mismatch");
    assert_eq!(events.recv_timeout(WAIT).expect("second card"), "card");
    assert!(events.recv_timeout(QUIET).is_err());
    assert_eq!(counts.cards.load(Ordering::SeqCst), 3);
    assert_eq!(counts.sessions.load(Ordering::SeqCst), 1);
    assert_eq!(counts.sockets.load(Ordering::SeqCst), 1);
    assert_eq!(token_calls.load(Ordering::SeqCst), 1);
    *card_identity.lock().expect("card identity") = "env-a".to_string();
    while events.try_recv().is_ok() {}
    client.retry().expect("retry kept identity");
    let connected = recv_until(&updates, |update| {
        update.state == ConnectionState::Connected
    });
    assert!(connected.failure.is_none());
    assert_eq!(counts.cards.load(Ordering::SeqCst), 4);
    assert_eq!(counts.sessions.load(Ordering::SeqCst), 2);
    assert_eq!(counts.sockets.load(Ordering::SeqCst), 2);
    assert_eq!(token_calls.load(Ordering::SeqCst), 2);
    client.shutdown().expect("shutdown");
}

#[test]
fn b160_b161_new_address_takes_card_identity_after_failed_and_connected() {
    let card_a = Arc::new(Mutex::new("env-a".to_string()));
    let snapshot_a = Arc::new(Mutex::new("env-a".to_string()));
    let (base_a, counts_a, _events_a) = spawn_identity_server(card_a, snapshot_a, None);
    let token_calls = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&token_calls);
    let (client, updates) = start_client_with_source(base_a, Some("env-b"), move || {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(StartupToken::new("startup-token"))
    });
    let failed = recv_until(&updates, |update| update.state == ConnectionState::Failed);
    assert!(
        failed
            .failure
            .expect("card mismatch")
            .message()
            .contains("environment mismatch")
    );
    assert_eq!(counts_a.cards.load(Ordering::SeqCst), 1);
    assert_eq!(counts_a.sessions.load(Ordering::SeqCst), 0);
    assert_eq!(token_calls.load(Ordering::SeqCst), 0);

    let card_b = Arc::new(Mutex::new("env-c".to_string()));
    let snapshot_b = Arc::new(Mutex::new("env-c".to_string()));
    let (base_b, counts_b, events_b) = spawn_identity_server(card_b, snapshot_b, None);
    client.set_server_address(&base_b).expect("set address b");
    let connected_b = recv_until(&updates, |update| {
        update.state == ConnectionState::Connected
    });
    assert!(connected_b.failure.is_none());
    assert_eq!(counts_b.cards.load(Ordering::SeqCst), 1);
    assert_eq!(counts_b.sessions.load(Ordering::SeqCst), 1);
    assert_eq!(counts_b.sockets.load(Ordering::SeqCst), 1);
    assert_eq!(token_calls.load(Ordering::SeqCst), 1);
    while events_b.try_recv().is_ok() {}

    let card_c = Arc::new(Mutex::new("env-d".to_string()));
    let snapshot_c = Arc::new(Mutex::new("env-d".to_string()));
    let (base_c, counts_c, _events_c) = spawn_identity_server(card_c, snapshot_c, None);
    client.set_server_address(&base_c).expect("set address c");
    let connected_c = recv_until(&updates, |update| {
        update.state == ConnectionState::Connected
    });
    assert!(connected_c.failure.is_none());
    assert_eq!(counts_c.cards.load(Ordering::SeqCst), 1);
    assert_eq!(counts_c.sessions.load(Ordering::SeqCst), 1);
    assert_eq!(counts_c.sockets.load(Ordering::SeqCst), 1);
    assert_eq!(token_calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        events_b.recv_timeout(WAIT).expect("old socket closed"),
        "socket-closed"
    );
    client.shutdown().expect("shutdown");
}

#[test]
fn b143_session_start_retries_after_no_answer() {
    let starts = Arc::new(AtomicUsize::new(0));
    let times = Arc::new(Mutex::new(Vec::new()));
    let server_starts = Arc::clone(&starts);
    let server_times = Arc::clone(&times);
    let base = spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/environment/card") {
            let _head = read_http_head(&mut stream);
            write_card_reply(&mut stream, "env-a");
            return;
        }
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            let mut ws = accept_websocket(stream);
            let _ = accept_environment_handshake_for(&mut ws, "env-a");
            loop {
                match ws.read() {
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            return;
        }
        let request = read_http_request(&mut stream);
        if request.name == SESSION_START {
            let index = server_starts.fetch_add(1, Ordering::SeqCst);
            server_times.lock().expect("times").push(Instant::now());
            if index < 2 {
                return;
            }
            write_http(
                &mut stream,
                &reply_for(
                    &request,
                    json!({
                        "session_token": SESSION_TEXT,
                        "scopes": ["state-read"],
                        "expires_at": TIMESTAMP_TEXT,
                    }),
                ),
            );
            return;
        }
        write_http(
            &mut stream,
            &reply_for(
                &request,
                json!({"pass": PASS_TEXT, "expires_at": TIMESTAMP_TEXT}),
            ),
        );
    });
    let (client, updates) = start_client(base, None);
    let connected = recv_until(&updates, |update| {
        update.state == ConnectionState::Connected
    });
    assert!(connected.failure.is_none());
    assert_eq!(starts.load(Ordering::SeqCst), 3);
    let times = times.lock().expect("times").clone();
    assert_eq!(times.len(), 3);
    for pair in times.windows(2) {
        let gap = pair[1].saturating_duration_since(pair[0]);
        assert!(gap >= SESSION_START_RETRY_DELAY);
        assert!(gap < SESSION_START_RETRY_DELAY + Duration::from_secs(1));
    }
    client.shutdown().expect("shutdown");
}
