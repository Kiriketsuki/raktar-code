mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use common::WAIT_TIMEOUT;
use common::http::{issue_pass, send_command, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::ws::{
    Handshake, WebSocketClient, WsControl, WsRead, WsReadRaw, connect, write_ping_frame,
};
use raktar_wire::{EnvelopeKind, SERVER_SETTINGS_SAVE};
use serde_json::json;

const BASE_SECONDS: i64 = 1_798_761_600;
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const SHORT_KEEP_ALIVE: Duration = Duration::from_millis(300);
const SHORT_FINISH_LIMIT: Duration = Duration::from_millis(250);
const TIMING_SLACK: Duration = Duration::from_millis(100);
const BINDING_POLL: Duration = Duration::from_millis(20);
const BINDING_MARGIN: Duration = Duration::from_millis(500);
const STALL_SETTLE: Duration = Duration::from_millis(500);
const BIG_SUBSCRIPTION_ID_BYTES: usize = 4_500_000;
const BIG_SUBSCRIPTIONS: usize = 2;
// The old notice channel held 16 entries.
const PINGS_OVER_OLD_NOTICE_CAPACITY: usize = 24;
const PING_FLOOD_PREFILL: usize = 64;

async fn ready_rig(name: &str, keep_alive: Duration, finish_limit: Duration) -> Rig {
    let clock = TestClock::new(BASE_SECONDS);
    Rig::spawn_with_socket_timing(name, Arc::clone(&clock), keep_alive, finish_limit)
        .await
        .ready()
        .await
}

fn new_session_and_pass(rig: &Rig) -> (String, String) {
    let startup_token = token_for_seconds(BASE_SECONDS);
    let response = start_session(rig.port, &startup_token);
    assert_eq!(response.status, 200);
    let session = response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    let response = issue_pass(rig.port, &session);
    assert_eq!(response.status, 200);
    let pass = response.json()["payload"]["pass"]
        .as_str()
        .expect("pass")
        .to_string();
    (session, pass)
}

fn session_and_pass(rig: &Rig) -> String {
    new_session_and_pass(rig).1
}

fn open_socket(port: u16, pass: &str) -> WebSocketClient {
    match connect(port, &format!("/v1/socket?pass={pass}")) {
        Handshake::Open(client) => client,
        Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
    }
}

fn expect_control(client: &mut WebSocketClient, timeout: Duration) -> WsControl {
    match client.recv_raw(timeout) {
        WsReadRaw::Control(control) => control,
        WsReadRaw::Frame(envelope) => panic!("unexpected envelope: {envelope:?}"),
        WsReadRaw::Closed => panic!("socket closed while waiting for a control frame"),
        WsReadRaw::Timeout => panic!("timed out waiting for a control frame"),
    }
}

fn expect_snapshot(client: &mut WebSocketClient) {
    let mut received = None;
    for _ in 0..8 {
        match client.recv_raw(FRAME_TIMEOUT) {
            WsReadRaw::Control(_) => {}
            WsReadRaw::Frame(envelope) => {
                received = Some(envelope);
                break;
            }
            WsReadRaw::Closed => panic!("socket closed before snapshot"),
            WsReadRaw::Timeout => panic!("timed out waiting for snapshot"),
        }
    }
    let snapshot = received.expect("snapshot frame");
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a31_ping_is_answered_at_once_with_a_pong() {
    let rig = ready_rig("socket-a31", Duration::from_secs(20), SHORT_FINISH_LIMIT).await;
    let pass = session_and_pass(&rig);
    let mut client = open_socket(rig.port, &pass);
    let started = Instant::now();
    client.send_ping(b"a31-payload");
    match expect_control(&mut client, FRAME_TIMEOUT) {
        WsControl::Pong(payload) => assert_eq!(payload, b"a31-payload"),
        WsControl::Ping(_) => panic!("server answered a ping with a ping"),
    }
    assert!(started.elapsed() < FRAME_TIMEOUT);
    assert!(
        matches!(
            client.recv_raw(Duration::from_millis(100)),
            WsReadRaw::Timeout
        ),
        "server sent a second frame for one ping"
    );
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a32_server_sends_a_frame_after_no_write_and_waits_after_a_write() {
    let rig = ready_rig("socket-a32", SHORT_KEEP_ALIVE, SHORT_FINISH_LIMIT).await;
    let pass = session_and_pass(&rig);
    let mut client = open_socket(rig.port, &pass);
    let connected_at = Instant::now();
    match expect_control(&mut client, WAIT_TIMEOUT) {
        WsControl::Ping(_) | WsControl::Pong(_) => {}
    }
    let elapsed = connected_at.elapsed();
    assert!(
        elapsed >= SHORT_KEEP_ALIVE.saturating_sub(TIMING_SLACK),
        "server keep-alive came too early: {elapsed:?}"
    );

    client.send_envelope(EnvelopeKind::Subscribe, Some("sub"), "catalog", json!({}));
    expect_snapshot(&mut client);
    let snapshot_at = Instant::now();
    assert!(
        matches!(client.recv_raw(SHORT_KEEP_ALIVE / 2), WsReadRaw::Timeout),
        "server wrote a keep-alive before the idle interval"
    );
    match expect_control(&mut client, WAIT_TIMEOUT) {
        WsControl::Ping(_) | WsControl::Pong(_) => {}
    }
    let after_write = snapshot_at.elapsed();
    assert!(
        after_write >= SHORT_KEEP_ALIVE.saturating_sub(TIMING_SLACK),
        "server keep-alive came too soon after a write: {after_write:?}"
    );
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a33_ping_and_pong_are_control_frames_with_no_envelope() {
    let rig = ready_rig("socket-a33", SHORT_KEEP_ALIVE, SHORT_FINISH_LIMIT).await;
    let pass = session_and_pass(&rig);
    let mut client = open_socket(rig.port, &pass);
    client.send_ping(b"a33-ping");
    match expect_control(&mut client, FRAME_TIMEOUT) {
        WsControl::Pong(payload) => assert_eq!(payload, b"a33-ping"),
        WsControl::Ping(_) => panic!("server answered a ping with a ping"),
    }
    client.send_pong(b"a33-pong");
    client.send_envelope(EnvelopeKind::Subscribe, Some("sub"), "catalog", json!({}));
    expect_snapshot(&mut client);
    match expect_control(&mut client, WAIT_TIMEOUT) {
        WsControl::Ping(payload) | WsControl::Pong(payload) => {
            assert!(payload.is_empty(), "keep-alive carried a payload");
        }
    }
    rig.shutdown().await;
}

fn send_big_subscriptions(client: &mut WebSocketClient) {
    for index in 0..BIG_SUBSCRIPTIONS {
        let id = format!("big-{index}-{}", "x".repeat(BIG_SUBSCRIPTION_ID_BYTES));
        client.send_envelope(EnvelopeKind::Subscribe, Some(&id), "catalog", json!({}));
    }
}

async fn wait_for_binding_release(rig: &Rig, deadline: Instant) -> bool {
    loop {
        if rig.state.live_socket_binding_count().await == 0 {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(BINDING_POLL).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn finish_path_limit_releases_a_binding_for_a_client_that_does_not_read() {
    let rig = ready_rig("socket-finish-limit", SHORT_KEEP_ALIVE, SHORT_FINISH_LIMIT).await;
    let pass = session_and_pass(&rig);
    let mut client = open_socket(rig.port, &pass);
    assert_eq!(rig.state.live_socket_binding_count().await, 1);
    send_big_subscriptions(&mut client);
    tokio::time::sleep(STALL_SETTLE).await;
    client.send_raw_text("{not json");
    let malformed_at = Instant::now();
    let deadline = malformed_at + SHORT_FINISH_LIMIT + BINDING_MARGIN;
    assert!(
        wait_for_binding_release(&rig, deadline).await,
        "socket binding stayed live after the finish path limit"
    );
    drop(client);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f3_pings_while_the_client_does_not_read_do_not_block_a_later_text_frame() {
    let rig = ready_rig(
        "socket-ping-backpressure",
        SHORT_KEEP_ALIVE,
        SHORT_FINISH_LIMIT,
    )
    .await;
    let pass = session_and_pass(&rig);
    let mut client = open_socket(rig.port, &pass);
    send_big_subscriptions(&mut client);
    tokio::time::sleep(STALL_SETTLE).await;
    for _ in 0..PINGS_OVER_OLD_NOTICE_CAPACITY {
        client.send_ping(b"");
    }
    client.send_raw_text("{not json");
    let malformed_at = Instant::now();
    let deadline = malformed_at + SHORT_FINISH_LIMIT + BINDING_MARGIN;
    assert!(
        wait_for_binding_release(&rig, deadline).await,
        "a ping flood blocked the later text frame"
    );
    drop(client);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn n1_ping_flood_still_delivers_server_frames() {
    let rig = ready_rig("socket-ping-flood", SHORT_KEEP_ALIVE, SHORT_FINISH_LIMIT).await;
    let (session, pass) = new_session_and_pass(&rig);
    let mut client = open_socket(rig.port, &pass);
    client.send_envelope(EnvelopeKind::Subscribe, Some("sub"), "catalog", json!({}));
    expect_snapshot(&mut client);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let mut writer = client.try_clone_stream();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let ping_thread = thread::spawn(move || {
        let mut sent = 0_usize;
        while !stop_thread.load(Ordering::SeqCst) {
            if write_ping_frame(&mut writer, b"").is_err() {
                break;
            }
            sent = sent.saturating_add(1);
            if sent == PING_FLOOD_PREFILL && started_tx.send(()).is_err() {
                break;
            }
            thread::yield_now();
        }
    });
    started_rx
        .recv_timeout(FRAME_TIMEOUT)
        .expect("ping flood started");
    let response = send_command(
        rig.port,
        &session,
        "cmd-ping-flood",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": "Flood"}),
    );
    assert_eq!(response.status, 200);
    let update = match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed before the update"),
        WsRead::Timeout => panic!("timed out waiting for the update during the ping flood"),
    };
    assert_eq!(update.kind, EnvelopeKind::Update);
    assert_eq!(update.id.as_deref(), Some("sub"));
    assert_eq!(update.payload["cursor"], 1);
    stop.store(true, Ordering::SeqCst);
    ping_thread.join().expect("join ping thread");
    rig.shutdown().await;
}
