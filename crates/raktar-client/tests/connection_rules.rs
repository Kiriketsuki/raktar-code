//! Local connection rules for the public card read and server readiness input.

mod common;

use std::io::Read;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use common::{WAIT, answer_http, peek_request_line, read_http_request, spawn_scripted, write_http};
use raktar_client::{
    ClientError, ConnectionClient, ConnectionConfig, ConnectionState, ConnectionUpdate, HttpClient,
    KeepAliveTiming,
};
use raktar_wire::{
    ENVIRONMENT_CARD_REQUEST, Envelope, EnvelopeKind, ErrorPayload, ErrorTag, SESSION_START,
    StartupToken, encode_http,
};
use serde_json::json;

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
    let config = ConnectionConfig {
        base_url,
        startup_token_source: Box::new(source),
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: None,
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    if ready {
        client.set_server_ready(true).expect("set server ready");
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

#[test]
fn b154_environment_card_read_sends_no_authorization_header() {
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
fn b154_no_attempt_and_no_token_while_readiness_is_off() {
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
    let (client, updates) = start_client_with_source(base, false, move || {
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
fn b154_turning_readiness_off_stops_the_attempt_at_once() {
    let (request_tx, request_rx) = mpsc::channel();
    let requests = Arc::new(AtomicUsize::new(0));
    let server_requests = Arc::clone(&requests);
    let base = spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            return;
        }
        server_requests.fetch_add(1, Ordering::SeqCst);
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
    assert_eq!(requests.load(Ordering::SeqCst), 1);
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
    assert_eq!(requests.load(Ordering::SeqCst), 1);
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
fn b154_turning_readiness_on_starts_an_attempt_at_once() {
    let (request_tx, request_rx) = mpsc::channel();
    let base = spawn_scripted(move |stream| {
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            return;
        }
        serve_failed_session_start(stream, request_tx.clone());
    });
    let token_calls = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&token_calls);
    let (client, updates) = start_client_with_source(base, false, move || {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(StartupToken::new("startup-token"))
    });
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    assert!(request_rx.try_recv().is_err());
    let started = Instant::now();
    client.set_server_ready(true).expect("turn readiness on");
    let request_at = request_rx.recv_timeout(WAIT).expect("attempt request");
    assert!(request_at.saturating_duration_since(started) < Duration::from_secs(1));
    assert_eq!(token_calls.load(Ordering::SeqCst), 1);
    block_on_shutdown(client);
}
