//! Environment stream and connection-attempt checks of spec 02 and spec 14.

mod common;

use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use common::{
    TestWebSocket, WAIT, accept_websocket, answer_environment_card, answer_http, peek_request_line,
    read_envelope, send_envelope, spawn_scripted,
};
use raktar_client::{
    ClientError, ConnectionClient, ConnectionConfig, ConnectionState, ConnectionUpdate,
    EnvironmentStreamEvent, KeepAliveTiming,
};
use raktar_wire::{Envelope, EnvelopeKind, EnvironmentPart, StartupToken};
use serde_json::{Value, json};

const QUIET: Duration = Duration::from_millis(300);
const IDENTITY: &str = "env-1";

fn environment_snapshot_payload(identity: &str, display_name: &str) -> Value {
    json!({
        "environment_profile": {
            "environment_identity": identity,
            "display_name": display_name,
        },
        "server_settings": {"display_name": display_name},
        "keyboard_bindings": {"effective": [], "problems": []},
        "provider_records": [],
        "local_agent_settings": [],
        "startup_report": null,
    })
}

fn environment_snapshot(id: &str, identity: &str, display_name: &str) -> Envelope {
    Envelope::new(
        EnvelopeKind::Snapshot,
        Some(id.to_string()),
        "environment",
        environment_snapshot_payload(identity, display_name),
    )
    .expect("environment snapshot")
}

fn send_environment_snapshot(ws: &mut TestWebSocket, id: &str, identity: &str, display_name: &str) {
    send_envelope(ws, &environment_snapshot(id, identity, display_name));
}

fn answer_internal_environment(ws: &mut TestWebSocket, identity: &str) -> String {
    let subscribe = read_envelope(ws);
    assert_eq!(subscribe.kind, EnvelopeKind::Subscribe);
    assert_eq!(subscribe.name, "environment");
    let id = subscribe.id.expect("internal subscription id");
    send_environment_snapshot(ws, &id, identity, "");
    let unsubscribe = read_envelope(ws);
    assert_eq!(unsubscribe.kind, EnvelopeKind::Unsubscribe);
    assert_eq!(unsubscribe.name, "environment");
    assert_eq!(unsubscribe.id.as_deref(), Some(id.as_str()));
    id
}

fn answer_http_or_socket(stream: TcpStream, handler: impl FnOnce(&mut TestWebSocket)) {
    if peek_request_line(&stream).starts_with("GET /v1/socket") {
        let mut ws = accept_websocket(stream);
        handler(&mut ws);
    } else {
        let mut stream = stream;
        answer_http(&mut stream);
    }
}

fn start_client_with(
    base_url: String,
    expected_identity: Option<&str>,
    startup_token_source: impl Fn() -> Result<StartupToken, ClientError> + Send + Sync + 'static,
) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    let config = ConnectionConfig {
        base_url: base_url.clone(),
        startup_token_source: Box::new(startup_token_source),
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: expected_identity.map(str::to_string),
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    client
        .set_server_ready_at(&base_url)
        .expect("set server ready");
    (client, updates)
}

fn start_client(
    base_url: String,
    expected_identity: Option<&str>,
) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    start_client_with(base_url, expected_identity, || {
        Ok(StartupToken::new("startup-token"))
    })
}

fn recv_state(updates: &Receiver<ConnectionUpdate>, state: ConnectionState) -> ConnectionUpdate {
    let deadline = Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for {state:?}");
        let update = updates.recv_timeout(remaining).expect("update");
        if update.state == state {
            return update;
        }
    }
}

async fn next_environment_event(
    subscription: &mut raktar_client::Subscription<EnvironmentStreamEvent>,
) -> EnvironmentStreamEvent {
    tokio::time::timeout(WAIT, subscription.next())
        .await
        .expect("environment event wait")
        .expect("environment event")
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
        .block_on(future)
}

fn assert_unsubscribed(unsub_rx: &Receiver<Envelope>, expected_id: &str) {
    let unsubscribe = unsub_rx.recv_timeout(WAIT).expect("unsubscribe frame");
    assert_eq!(unsubscribe.kind, EnvelopeKind::Unsubscribe);
    assert_eq!(unsubscribe.name, "environment");
    assert_eq!(unsubscribe.id.as_deref(), Some(expected_id));
}

#[test]
fn b147_b150_b155_client_environment_subscription_applies_snapshot_and_update() {
    let (unsub_tx, unsub_rx) = mpsc::channel();
    let base = spawn_scripted(move |stream| {
        let unsub_tx = unsub_tx.clone();
        answer_http_or_socket(stream, move |ws| {
            let _ = answer_internal_environment(ws, IDENTITY);
            let subscribe = read_envelope(ws);
            assert_eq!(subscribe.kind, EnvelopeKind::Subscribe);
            assert_eq!(subscribe.name, "environment");
            let id = subscribe.id.expect("public subscription id");
            send_environment_snapshot(ws, &id, IDENTITY, "Old");
            let update = Envelope::new(
                EnvelopeKind::Update,
                Some(id.clone()),
                "environment",
                json!({"part": "server_settings", "value": {"display_name": "New"}}),
            )
            .expect("environment update");
            send_envelope(ws, &update);
            let unsubscribe = read_envelope(ws);
            let _ = unsub_tx.send(unsubscribe);
        });
    });
    let (client, updates) = start_client(base, Some(IDENTITY));
    recv_state(&updates, ConnectionState::Connected);
    let mut subscription = client
        .subscribe_environment()
        .expect("subscribe environment");
    let expected_id = subscription.id().to_string();
    let events = block_on(async {
        let snapshot = next_environment_event(&mut subscription).await;
        let update = next_environment_event(&mut subscription).await;
        (snapshot, update)
    });
    let EnvironmentStreamEvent::Snapshot(snapshot) = events.0 else {
        panic!("expected environment snapshot event");
    };
    assert_eq!(snapshot.server_settings["display_name"], "Old");
    let EnvironmentStreamEvent::Update(update) = events.1 else {
        panic!("expected environment update event");
    };
    assert_eq!(update.part, EnvironmentPart::ServerSettings);
    assert_eq!(update.value["display_name"], "New");
    drop(subscription);
    assert_unsubscribed(&unsub_rx, &expected_id);
    client.shutdown().expect("shutdown");
}

#[test]
fn b147_first_snapshot_wait_unsubscribes_the_environment_stream() {
    let (unsub_tx, unsub_rx) = mpsc::channel();
    let base = spawn_scripted(move |stream| {
        let unsub_tx = unsub_tx.clone();
        answer_http_or_socket(stream, move |ws| {
            let subscribe = read_envelope(ws);
            assert_eq!(subscribe.kind, EnvelopeKind::Subscribe);
            assert_eq!(subscribe.name, "environment");
            let id = subscribe.id.expect("internal subscription id");
            send_environment_snapshot(ws, &id, IDENTITY, "");
            let unsubscribe = read_envelope(ws);
            let _ = unsub_tx.send((id, unsubscribe));
            loop {
                match ws.read() {
                    Ok(tokio_tungstenite::tungstenite::Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        });
    });
    let (client, updates) = start_client(base, Some(IDENTITY));
    recv_state(&updates, ConnectionState::Connected);
    let (id, unsubscribe) = unsub_rx.recv_timeout(WAIT).expect("unsubscribe frame");
    assert_eq!(unsubscribe.kind, EnvelopeKind::Unsubscribe);
    assert_eq!(unsubscribe.name, "environment");
    assert_eq!(unsubscribe.id.as_deref(), Some(id.as_str()));
    client.shutdown().expect("shutdown");
}

#[test]
fn b147_connected_waits_for_the_first_fitting_snapshot() {
    let (subscribed_tx, subscribed_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let release_rx = Arc::new(std::sync::Mutex::new(release_rx));
    let base = spawn_scripted(move |stream| {
        let subscribed_tx = subscribed_tx.clone();
        let release_rx = Arc::clone(&release_rx);
        answer_http_or_socket(stream, move |ws| {
            let subscribe = read_envelope(ws);
            assert_eq!(subscribe.kind, EnvelopeKind::Subscribe);
            assert_eq!(subscribe.name, "environment");
            let id = subscribe.id.expect("internal subscription id");
            let _ = subscribed_tx.send(id.clone());
            let receiver = release_rx.lock().expect("release receiver");
            let _ = receiver.recv_timeout(WAIT);
            drop(receiver);
            send_environment_snapshot(ws, &id, IDENTITY, "");
            loop {
                match ws.read() {
                    Ok(tokio_tungstenite::tungstenite::Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        });
    });
    let (client, updates) = start_client(base, Some(IDENTITY));
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    let _ = subscribed_rx
        .recv_timeout(WAIT)
        .expect("environment subscribe");
    assert!(
        updates.try_recv().is_err(),
        "connection became Connected before the snapshot"
    );
    release_tx.send(()).expect("release snapshot");
    let connected = recv_state(&updates, ConnectionState::Connected);
    assert!(connected.failure.is_none());
    client.shutdown().expect("shutdown");
}

#[test]
fn b147_b157_e49_non_fitting_snapshot_identity_is_a_blocking_failure() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let server_attempts = Arc::clone(&attempts);
    let base = spawn_scripted(move |stream| {
        let attempts = Arc::clone(&server_attempts);
        answer_http_or_socket(stream, move |ws| {
            attempts.fetch_add(1, Ordering::SeqCst);
            let subscribe = read_envelope(ws);
            assert_eq!(subscribe.name, "environment");
            let id = subscribe.id.expect("subscription id");
            send_environment_snapshot(ws, &id, "env-other", "");
            loop {
                match ws.read() {
                    Ok(tokio_tungstenite::tungstenite::Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        });
    });
    let (client, updates) = start_client(base, Some(IDENTITY));
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    let failed = recv_state(&updates, ConnectionState::Failed);
    let failure = failed.failure.expect("failure reason");
    assert!(failure.is_blocking());
    assert_eq!(
        failure.reason(),
        Some(raktar_client::FailureReason::EnvironmentMismatch)
    );
    assert!(
        failure.message().contains("environment mismatch"),
        "unexpected reason: {}",
        failure.message()
    );
    assert!(failed.retry_delay.is_none());
    assert!(updates.recv_timeout(QUIET).is_err(), "mismatch retried");
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    client.shutdown().expect("shutdown");
}

#[test]
fn b50_startup_token_source_failure_is_blocking_no_credential() {
    let base = spawn_scripted(|mut stream| {
        let _ = answer_environment_card(&mut stream, IDENTITY);
    });
    let (client, updates) = start_client_with(base, None, || {
        Err(ClientError::input("could not make the startup token"))
    });
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    let failed = recv_state(&updates, ConnectionState::Failed);
    let failure = failed.failure.expect("failure reason");
    assert!(failure.is_blocking());
    assert_eq!(failure.message(), "no credential");
    assert!(failed.retry_delay.is_none());
    assert!(
        updates.recv_timeout(QUIET).is_err(),
        "no credential retried"
    );
    client.shutdown().expect("shutdown");
}
