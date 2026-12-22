//! Local connection rules for the public card read and server readiness input.

mod common;

use std::io::Read;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use common::{
    PASS_TEXT, SESSION_TEXT, TIMESTAMP_TEXT, WAIT, accept_environment_handshake_for,
    accept_websocket, answer_environment_card, answer_http, peek_request_line, read_http_request,
    reply_for, spawn_scripted, write_http,
};
use raktar_client::{
    ClientError, ConnectionClient, ConnectionConfig, ConnectionState, ConnectionUpdate, HttpClient,
    KeepAliveTiming,
};
use raktar_wire::{
    ENVIRONMENT_CARD_REQUEST, Envelope, EnvelopeKind, ErrorPayload, ErrorTag, SESSION_START,
    StartupToken, encode_http,
};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

const QUIET: Duration = Duration::from_millis(400);

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
        .block_on(future)
}

fn read_http_head(stream: &mut TcpStream) -> String {
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 1024];
    loop {
        let count = stream.read(&mut buffer).expect("read request");
        assert!(count > 0, "request ended early");
        raw.extend_from_slice(&buffer[..count]);
        if raw.windows(4).any(|window| window == b"\r\n\r\n") {
            return String::from_utf8(raw).expect("request head UTF-8");
        }
    }
}

fn start_client_with_source(
    base_url: String,
    ready: bool,
    source: impl Fn() -> Result<StartupToken, ClientError> + Send + Sync + 'static,
) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    start_client_full(base_url, ready, None, source)
}

fn start_client_full(
    base_url: String,
    ready: bool,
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
    if ready {
        client
            .set_server_ready_at(&base_url)
            .expect("set server ready");
    }
    (client, updates)
}

fn block_on_shutdown(client: ConnectionClient) {
    client.shutdown().expect("shutdown");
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

fn spawn_ready_server(identity: &'static str) -> (String, Arc<AtomicUsize>) {
    let contacts = Arc::new(AtomicUsize::new(0));
    let server_contacts = Arc::clone(&contacts);
    let base = spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            let mut ws = accept_websocket(stream);
            let _ = accept_environment_handshake_for(&mut ws, identity);
            loop {
                match ws.read() {
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            return;
        }
        server_contacts.fetch_add(1, Ordering::SeqCst);
        if answer_environment_card(&mut stream, identity) {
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
    (base, contacts)
}

fn spawn_internal_error_server() -> (String, Receiver<String>, Arc<AtomicUsize>) {
    let (request_tx, request_rx) = mpsc::channel();
    let contacts = Arc::new(AtomicUsize::new(0));
    let server_contacts = Arc::clone(&contacts);
    let base = spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            let mut ws = accept_websocket(stream);
            let _ = accept_environment_handshake_for(&mut ws, "env-1");
            loop {
                match ws.read() {
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            return;
        }
        server_contacts.fetch_add(1, Ordering::SeqCst);
        if answer_environment_card(&mut stream, "env-1") {
            return;
        }
        let request = read_http_request(&mut stream);
        let _ = request_tx.send(request.name.clone());
        let payload =
            serde_json::to_value(ErrorPayload::new(ErrorTag::InternalError, "server error"))
                .expect("error payload");
        let envelope = Envelope::new(EnvelopeKind::Error, None, request.name.clone(), payload)
            .expect("error envelope");
        let body = encode_http(&envelope).expect("encode error reply");
        write_http(&mut stream, &body);
    });
    (base, request_rx, contacts)
}

#[test]
fn a51_b163_environment_card_read_sends_no_authorization_header() {
    let (head_tx, head_rx) = mpsc::channel();
    let base = spawn_scripted(move |mut stream| {
        let _ = head_tx.send(read_http_head(&mut stream));
        let reply = Envelope::new(
            EnvelopeKind::Reply,
            None,
            ENVIRONMENT_CARD_REQUEST,
            json!({"environment_identity": "env-1"}),
        )
        .expect("card reply");
        let body = encode_http(&reply).expect("encode card reply");
        write_http(&mut stream, &body);
    });
    let card = block_on(async {
        HttpClient::new(&base)
            .expect("http client")
            .environment_card()
            .await
            .expect("environment card")
    });
    assert_eq!(card["environment_identity"], "env-1");
    let head = head_rx.recv_timeout(WAIT).expect("card request head");
    let lower = head.to_ascii_lowercase();
    assert!(lower.starts_with("get /v1/environment/card "));
    assert!(!lower.contains("\r\nauthorization:"));
    assert!(!lower.contains("bearer"));
    assert!(!lower.contains("session_token"));
}

#[test]
fn b164_b165_no_attempt_and_no_token_while_readiness_is_off() {
    let requests = Arc::new(AtomicUsize::new(0));
    let server_requests = Arc::clone(&requests);
    let base = spawn_scripted(move |mut stream| {
        server_requests.fetch_add(1, Ordering::SeqCst);
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            return;
        }
        answer_http(&mut stream);
    });
    let token_calls = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&token_calls);
    let (client, updates) = start_client_with_source(base.clone(), false, move || {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(StartupToken::new("startup-token"))
    });
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    assert!(
        updates.recv_timeout(QUIET).is_err(),
        "unexpected update while readiness is off"
    );
    assert_eq!(token_calls.load(Ordering::SeqCst), 0);
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    block_on_shutdown(client);
}

#[test]
fn b165_turning_readiness_off_stops_the_attempt_at_once() {
    let (base, request_rx, requests) = spawn_internal_error_server();
    let token_calls = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&token_calls);
    let (client, updates) = start_client_with_source(base, true, move || {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(StartupToken::new("startup-token"))
    });
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    let name = request_rx
        .recv_timeout(WAIT)
        .expect("session start request");
    assert_eq!(name, SESSION_START);
    let reconnecting = recv_until(&updates, |update| {
        update.state == ConnectionState::Reconnecting
    });
    let retry_delay = reconnecting.retry_delay.expect("retry delay");
    let contacts = requests.load(Ordering::SeqCst);
    assert_eq!(contacts, 2);
    assert_eq!(token_calls.load(Ordering::SeqCst), 1);
    let started = Instant::now();
    client.set_server_ready(false).expect("turn readiness off");
    let stopped = recv_until(&updates, |update| update.retry_delay.is_none());
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(stopped.state, ConnectionState::Reconnecting);
    assert!(
        updates.recv_timeout(retry_delay + QUIET).is_err(),
        "attempt ran while readiness was off"
    );
    assert_eq!(requests.load(Ordering::SeqCst), contacts);
    assert_eq!(token_calls.load(Ordering::SeqCst), 1);
    block_on_shutdown(client);
}

fn serve_failed_session_start(mut stream: TcpStream, request_tx: Sender<Instant>) {
    let request = read_http_request(&mut stream);
    let _ = request_tx.send(Instant::now());
    let payload = serde_json::to_value(ErrorPayload::new(
        ErrorTag::Unauthenticated,
        "the startup token is not valid",
    ))
    .expect("error payload");
    let envelope = Envelope::new(EnvelopeKind::Error, None, request.name.clone(), payload)
        .expect("error envelope");
    let body = encode_http(&envelope).expect("encode error reply");
    write_http(&mut stream, &body);
}

#[test]
fn b165_turning_readiness_on_starts_an_attempt_at_once() {
    let (request_tx, request_rx) = mpsc::channel();
    let base = spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            return;
        }
        if answer_environment_card(&mut stream, "env-1") {
            return;
        }
        serve_failed_session_start(stream, request_tx.clone());
    });
    let token_calls = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&token_calls);
    let (client, updates) = start_client_with_source(base.clone(), false, move || {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(StartupToken::new("startup-token"))
    });
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    assert!(request_rx.try_recv().is_err());
    let started = Instant::now();
    client
        .set_server_ready_at(&base)
        .expect("turn readiness on");
    let request_at = request_rx.recv_timeout(WAIT).expect("attempt request");
    assert!(request_at.saturating_duration_since(started) < Duration::from_secs(1));
    assert_eq!(token_calls.load(Ordering::SeqCst), 1);
    block_on_shutdown(client);
}

#[test]
fn a52_b164_b165_e50_server_end_waits_for_next_report() {
    let (base, contacts) = spawn_ready_server("env-1");
    let token_calls = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&token_calls);
    let (client, updates) = start_client_with_source(base.clone(), true, move || {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(StartupToken::new("startup-token"))
    });
    let connected = recv_until(&updates, |update| {
        update.state == ConnectionState::Connected
    });
    assert!(connected.failure.is_none());
    let connected_contacts = contacts.load(Ordering::SeqCst);
    assert_eq!(connected_contacts, 3);
    assert_eq!(token_calls.load(Ordering::SeqCst), 1);
    client.set_server_ready(false).expect("turn readiness off");
    let waiting = recv_until(&updates, |update| {
        update.state == ConnectionState::Reconnecting
    });
    assert!(waiting.failure.is_none());
    assert!(updates.recv_timeout(QUIET).is_err());
    assert_eq!(contacts.load(Ordering::SeqCst), connected_contacts);
    client.retry().expect("retry while off");
    assert!(updates.recv_timeout(QUIET).is_err());
    assert_eq!(contacts.load(Ordering::SeqCst), connected_contacts);
    assert_eq!(token_calls.load(Ordering::SeqCst), 1);
    client
        .set_server_ready_at(&base)
        .expect("turn readiness on");
    let connected_again = recv_until(&updates, |update| {
        update.state == ConnectionState::Connected
    });
    assert!(connected_again.failure.is_none());
    assert!(contacts.load(Ordering::SeqCst) > connected_contacts);
    assert_eq!(token_calls.load(Ordering::SeqCst), 2);
    block_on_shutdown(client);
}

#[test]
fn b165_failed_state_new_report_at_same_address_starts_no_attempt() {
    let (base, contacts) = spawn_ready_server("env-other");
    let token_calls = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&token_calls);
    let (client, updates) = start_client_full(base.clone(), true, Some("env-1"), move || {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(StartupToken::new("startup-token"))
    });
    let failed = recv_until(&updates, |update| update.state == ConnectionState::Failed);
    assert!(
        failed
            .failure
            .as_ref()
            .is_some_and(|error| error.message().contains("environment mismatch"))
    );
    assert_eq!(contacts.load(Ordering::SeqCst), 1);
    assert_eq!(token_calls.load(Ordering::SeqCst), 0);
    client.set_server_ready(false).expect("turn readiness off");
    client
        .set_server_ready_at(&base)
        .expect("turn readiness on");
    assert!(updates.recv_timeout(QUIET).is_err(), "state changed");
    assert_eq!(contacts.load(Ordering::SeqCst), 1);
    assert_eq!(token_calls.load(Ordering::SeqCst), 0);
    client.retry().expect("retry from failed");
    let failed_again = recv_until(&updates, |update| update.state == ConnectionState::Failed);
    assert!(
        failed_again
            .failure
            .as_ref()
            .is_some_and(|error| error.message().contains("environment mismatch"))
    );
    assert_eq!(contacts.load(Ordering::SeqCst), 2);
    assert_eq!(token_calls.load(Ordering::SeqCst), 0);
    block_on_shutdown(client);
}

#[test]
fn b165_manual_retry_waits_for_readiness_report() {
    let (base, session_rx, contacts) = spawn_internal_error_server();
    let token_calls = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&token_calls);
    let (client, updates) = start_client_with_source(base.clone(), true, move || {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(StartupToken::new("startup-token"))
    });
    let _first = updates.recv_timeout(WAIT).expect("first update");
    let _ = session_rx.recv_timeout(WAIT).expect("first session start");
    let _reconnecting = recv_until(&updates, |update| {
        update.state == ConnectionState::Reconnecting
    });
    let contacts_before = contacts.load(Ordering::SeqCst);
    client.set_server_ready(false).expect("turn readiness off");
    let _ = recv_until(&updates, |update| {
        update.state == ConnectionState::Reconnecting && update.retry_delay.is_none()
    });
    client.retry().expect("retry while off");
    let _ = recv_until(&updates, |update| {
        update.state == ConnectionState::Reconnecting && update.failure.is_none()
    });
    assert!(updates.recv_timeout(QUIET).is_err());
    assert_eq!(contacts.load(Ordering::SeqCst), contacts_before);
    assert!(session_rx.try_recv().is_err());
    client
        .set_server_ready_at(&base)
        .expect("turn readiness on");
    let _ = session_rx.recv_timeout(WAIT).expect("attempt after report");
    assert!(contacts.load(Ordering::SeqCst) > contacts_before);
    block_on_shutdown(client);
}

#[test]
fn b160_b164_readiness_report_address_is_used_before_ready_starts_attempt() {
    let (old_base, old_contacts) = spawn_ready_server("env-old");
    let (new_base, new_contacts) = spawn_ready_server("env-new");
    let (client, updates) =
        start_client_with_source(old_base, false, || Ok(StartupToken::new("startup-token")));
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    client
        .set_server_ready_at(&new_base)
        .expect("readiness report with address");
    let connected = recv_until(&updates, |update| {
        update.state == ConnectionState::Connected
    });
    assert_eq!(connected.identity.as_deref(), Some("env-new"));
    assert_eq!(
        old_contacts.load(Ordering::SeqCst),
        0,
        "the client attempted the old address"
    );
    assert!(new_contacts.load(Ordering::SeqCst) >= 1);
    block_on_shutdown(client);
}

#[test]
fn b164_set_server_ready_true_without_address_starts_no_attempt() {
    let (base, contacts) = spawn_ready_server("env-1");
    let (client, updates) =
        start_client_with_source(base, false, || Ok(StartupToken::new("startup-token")));
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    client
        .set_server_ready(true)
        .expect("ready signal with no address");
    assert!(
        updates.recv_timeout(QUIET).is_err(),
        "ready signal with no address started an attempt"
    );
    assert_eq!(contacts.load(Ordering::SeqCst), 0);
    block_on_shutdown(client);
}
