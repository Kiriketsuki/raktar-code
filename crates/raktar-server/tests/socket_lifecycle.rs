mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::WAIT_TIMEOUT;
use common::http::{issue_pass, request, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use raktar_wire::EnvelopeKind;
use serde_json::json;

const BASE_SECONDS: i64 = 1_798_761_600;
const SESSION_LIFETIME_SECONDS: i64 = 30 * 24 * 60 * 60;
const PASS_LIFETIME_SECONDS: i64 = 5 * 60;
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);

fn start_token(rig: &Rig) -> String {
    let token = token_for_seconds(BASE_SECONDS);
    let response = start_session(rig.port, &token);
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn pass_for(rig: &Rig, session: &str) -> String {
    let response = issue_pass(rig.port, session);
    assert_eq!(response.status, 200);
    response.json()["payload"]["pass"]
        .as_str()
        .expect("pass")
        .to_string()
}

fn open_socket(port: u16, pass: &str) -> WebSocketClient {
    match connect(port, &format!("/v1/socket?pass={pass}")) {
        Handshake::Open(client) => client,
        Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
    }
}

fn subscribe_and_read_snapshot(client: &mut WebSocketClient, id: &str) {
    client.send_envelope(EnvelopeKind::Subscribe, Some(id), "catalog", json!({}));
    match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(envelope) => {
            assert_eq!(envelope.kind, EnvelopeKind::Snapshot);
            assert_eq!(envelope.id.as_deref(), Some(id));
        }
        WsRead::Closed => panic!("socket closed before snapshot"),
        WsRead::Timeout => panic!("timed out waiting for snapshot"),
    }
}

fn expect_closed(client: &mut WebSocketClient, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for socket close");
        match client.recv(remaining) {
            WsRead::Closed => return,
            WsRead::Frame(_) => {}
            WsRead::Timeout => panic!("timed out waiting for socket close"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a6_session_expiry_closes_the_bound_socket() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("socket-expiry", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let session = start_token(&rig);
    let pass = pass_for(&rig, &session);
    let mut client = open_socket(rig.port, &pass);
    subscribe_and_read_snapshot(&mut client, "sub-first");
    clock.set(BASE_SECONDS + SESSION_LIFETIME_SECONDS);
    expect_closed(&mut client, WAIT_TIMEOUT);
    assert_eq!(issue_pass(rig.port, &session).status, 401);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a7_pass_lifetime_allows_two_sockets_then_refuses_new_handshakes() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("socket-pass-life", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let session = start_token(&rig);
    let pass = pass_for(&rig, &session);
    let mut first = open_socket(rig.port, &pass);
    let mut second = open_socket(rig.port, &pass);
    subscribe_and_read_snapshot(&mut first, "sub-one");
    subscribe_and_read_snapshot(&mut second, "sub-two");

    clock.set(BASE_SECONDS + PASS_LIFETIME_SECONDS);
    match connect(rig.port, &format!("/v1/socket?pass={pass}")) {
        Handshake::Rejected(response) => {
            assert_eq!(response.status, 401);
            let envelope = response.json();
            assert_eq!(envelope["kind"], "error");
            assert_eq!(envelope["payload"]["tag"], "unauthenticated");
        }
        Handshake::Open(_) => panic!("expired pass opened a socket"),
    }
    let fresh_pass = pass_for(&rig, &session);
    let _fresh = open_socket(rig.port, &fresh_pass);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a8_history_requires_the_state_read_scope() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("socket-history-scope", Arc::clone(&clock))
        .await
        .ready()
        .await;
    rig.state
        .install_test_session("narrowed-token", &["state-operate"], BASE_SECONDS + 1_000)
        .await;
    let authorization = "Bearer narrowed-token";
    let response = request(
        rig.port,
        "GET",
        "/v1/threads/thread-1/history",
        &[("Authorization", authorization)],
        None,
    );
    assert_eq!(response.status, 403);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["payload"]["tag"], "scope-denied");
    assert_eq!(
        envelope["payload"]["details"]["required_scope"],
        "state-read"
    );
    rig.shutdown().await;
}
