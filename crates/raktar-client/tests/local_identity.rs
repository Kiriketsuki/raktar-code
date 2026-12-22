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
    ENVIRONMENT_CARD_TIME_LIMIT, FailureReason, KeepAliveTiming, SESSION_START_RETRY_DELAY,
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
        base_url: base_url.clone(),
        startup_token_source: Box::new(source),
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: expected.map(str::to_string),
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    client
        .set_server_ready_at(&base_url)
        .expect("set server ready");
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

fn start_client_unready(
    base_url: String,
    expected: Option<&str>,
) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    let config = ConnectionConfig {
        base_url,
        startup_token_source: Box::new(|| Ok(StartupToken::new("startup-token"))),
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: expected.map(str::to_string),
    };
    ConnectionClient::start(config).expect("start client")
}

fn assert_environment_mismatch(update: &ConnectionUpdate) {
    let failure = update.failure.as_ref().expect("mismatch reason");
    assert!(failure.is_blocking());
    assert_eq!(failure.reason(), Some(FailureReason::EnvironmentMismatch));
    assert!(failure.message().contains("environment mismatch"));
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
            if socket_index == FIRST_SOCKET_INDEX
                && let Some(next_card) = first_close_card
            {
                *card_identity.lock().expect("card identity") = next_card.to_string();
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

fn identity_pair(identity: &str) -> (Arc<Mutex<String>>, Arc<Mutex<String>>) {
    (
        Arc::new(Mutex::new(identity.to_string())),
        Arc::new(Mutex::new(identity.to_string())),
    )
}

fn spawn_identity_pair_server(identity: &str) -> (String, Counts, Receiver<String>) {
    let (card_identity, snapshot_identity) = identity_pair(identity);
    spawn_identity_server(card_identity, snapshot_identity, None)
}

fn serve_environment_socket(stream: TcpStream, identity: &str) {
    let mut ws = accept_websocket(stream);
    let _ = accept_environment_handshake_for(&mut ws, identity);
    loop {
        match ws.read() {
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

fn assert_identity_counts(counts: &Counts, cards: usize, sessions: usize, sockets: usize) {
    assert_eq!(counts.cards.load(Ordering::SeqCst), cards);
    assert_eq!(counts.sessions.load(Ordering::SeqCst), sessions);
    assert_eq!(counts.sockets.load(Ordering::SeqCst), sockets);
}

fn spawn_card_timeout_server() -> (String, Receiver<usize>) {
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
            serve_environment_socket(stream, "env-a");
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
    (base, card_rx)
}

fn spawn_no_answer_server() -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<Instant>>>) {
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
            serve_environment_socket(stream, "env-a");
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
    (base, starts, times)
}

#[test]
fn a48_b156_card_read_has_three_second_limit_and_next_attempt_reads_again() {
    let (base, card_rx) = spawn_card_timeout_server();
    let (client, updates) = start_client_unready(base.clone(), None);
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    let started = Instant::now();
    client.set_server_ready_at(&base).expect("set server ready");
    assert_eq!(card_rx.recv_timeout(WAIT).expect("first card"), 0);
    let reconnecting = recv_until(&updates, |update| {
        update.state == ConnectionState::Reconnecting
    });
    let elapsed = started.elapsed();
    assert!(elapsed >= ENVIRONMENT_CARD_TIME_LIMIT.saturating_sub(Duration::from_millis(100)));
    assert!(elapsed < ENVIRONMENT_CARD_TIME_LIMIT + Duration::from_secs(2));
    let failure = reconnecting.failure.expect("time limit reason");
    assert_eq!(failure.reason(), Some(FailureReason::TimeLimit));
    assert!(failure.message().contains("time limit"));
    assert_eq!(card_rx.recv_timeout(WAIT).expect("next card"), 1);
    let connected = recv_until(&updates, |update| {
        update.state == ConnectionState::Connected
    });
    assert!(connected.failure.is_none());
    client.shutdown().expect("shutdown");
}

#[test]
fn b156_b157_b158_b159_e49_retry_reads_card_before_token_and_keeps_identity() {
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
    assert_environment_mismatch(&failed);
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
fn a50_b160_b161_new_address_takes_card_identity_after_failed_and_connected() {
    let (base_a, counts_a, _events_a) = spawn_identity_pair_server("env-a");
    let token_calls = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&token_calls);
    let (client, updates) = start_client_with_source(base_a, Some("env-b"), move || {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(StartupToken::new("startup-token"))
    });
    let failed = recv_until(&updates, |update| update.state == ConnectionState::Failed);
    assert_environment_mismatch(&failed);
    assert_identity_counts(&counts_a, 1, 0, 0);
    assert_eq!(token_calls.load(Ordering::SeqCst), 0);
    let (base_b, counts_b, events_b) = spawn_identity_pair_server("env-c");
    client.set_server_address(&base_b).expect("set address b");
    let connected_b = recv_until(&updates, |update| {
        update.state == ConnectionState::Connected
    });
    assert!(connected_b.failure.is_none());
    assert_eq!(connected_b.identity.as_deref(), Some("env-c"));
    assert_identity_counts(&counts_b, 1, 1, 1);
    assert_eq!(token_calls.load(Ordering::SeqCst), 1);
    while events_b.try_recv().is_ok() {}
    let (base_c, counts_c, _events_c) = spawn_identity_pair_server("env-d");
    client.set_server_address(&base_c).expect("set address c");
    let connected_c = recv_until(&updates, |update| {
        update.state == ConnectionState::Connected
    });
    assert!(connected_c.failure.is_none());
    assert_eq!(connected_c.identity.as_deref(), Some("env-d"));
    assert_identity_counts(&counts_c, 1, 1, 1);
    assert_eq!(token_calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        events_b.recv_timeout(WAIT).expect("old socket closed"),
        "socket-closed"
    );
    client.shutdown().expect("shutdown");
}

#[test]
fn b143_session_start_retries_after_no_answer() {
    let (base, starts, times) = spawn_no_answer_server();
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

#[test]
fn b154_b155_first_card_identity_is_new_for_each_app_run() {
    let (base_a, counts_a, _events_a) = spawn_identity_pair_server("env-a");
    let (client_a, updates_a) = start_client(base_a, None);
    let connected_a = recv_until(&updates_a, |update| {
        update.state == ConnectionState::Connected
    });
    assert!(connected_a.failure.is_none());
    assert_identity_counts(&counts_a, 1, 1, 1);
    client_a.shutdown().expect("shutdown a");
    let (base_b, counts_b, _events_b) = spawn_identity_pair_server("env-b");
    let (client_b, updates_b) = start_client(base_b, None);
    let connected_b = recv_until(&updates_b, |update| {
        update.state == ConnectionState::Connected
    });
    assert!(connected_b.failure.is_none());
    assert_identity_counts(&counts_b, 1, 1, 1);
    client_b.shutdown().expect("shutdown b");
}

#[test]
fn a49_local_identity_retry_and_app_restart() {
    let (card, snapshot) = identity_pair("env-a");
    let (base, counts, _events) =
        spawn_identity_server(Arc::clone(&card), Arc::clone(&snapshot), None);
    let token_calls = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&token_calls);
    let (client, updates) = start_client_with_source(base.clone(), None, move || {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(StartupToken::new("startup-token"))
    });
    let _ = recv_until(&updates, |update| {
        update.state == ConnectionState::Connected
    });
    client.set_server_ready(false).expect("turn readiness off");
    *snapshot.lock().expect("snapshot identity") = "env-b".to_string();
    client
        .set_server_ready_at(&base)
        .expect("turn readiness on");
    let failed = recv_until(&updates, |update| update.state == ConnectionState::Failed);
    assert_environment_mismatch(&failed);
    let cards = counts.cards.load(Ordering::SeqCst);
    let sessions = counts.sessions.load(Ordering::SeqCst);
    let sockets = counts.sockets.load(Ordering::SeqCst);
    let tokens = token_calls.load(Ordering::SeqCst);
    *card.lock().expect("card identity") = "env-b".to_string();
    client.set_server_ready(false).expect("turn readiness off");
    client
        .set_server_ready_at(&base)
        .expect("turn readiness on");
    assert!(updates.recv_timeout(QUIET).is_err());
    assert_identity_counts(&counts, cards, sessions, sockets);
    client.retry().expect("retry from failed");
    let failed_again = recv_until(&updates, |update| update.state == ConnectionState::Failed);
    assert_environment_mismatch(&failed_again);
    assert_identity_counts(&counts, cards + 1, sessions, sockets);
    assert_eq!(token_calls.load(Ordering::SeqCst), tokens);
    let (restarted, restarted_updates) = start_client(base, None);
    let connected = recv_until(&restarted_updates, |update| {
        update.state == ConnectionState::Connected
    });
    assert!(connected.failure.is_none());
    restarted.shutdown().expect("shutdown restarted");
    client.shutdown().expect("shutdown");
}

#[test]
fn b161_client_reports_the_identity_it_holds_after_address_change() {
    let (base_a, counts_a, _events_a) = spawn_identity_pair_server("env-a");
    let (client, updates) = start_client(base_a, None);
    let connected_a = recv_until(&updates, |update| {
        update.state == ConnectionState::Connected
    });
    assert_eq!(connected_a.identity.as_deref(), Some("env-a"));
    let (base_b, counts_b, _events_b) = spawn_identity_pair_server("env-b");
    client.set_server_address(&base_b).expect("set address b");
    let connected_b = recv_until(&updates, |update| {
        update.state == ConnectionState::Connected
    });
    assert_eq!(connected_b.identity.as_deref(), Some("env-b"));
    assert_identity_counts(&counts_b, 1, 1, 1);
    assert_identity_counts(&counts_a, 1, 1, 1);
    client.shutdown().expect("shutdown");
}
