mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::http::{issue_pass, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use common::{TempHome, derive_token, free_loopback_port, spawn_ready_with_token, unique_secret};
use raktar_messages::{Event, VALUE_VERSION, Value, to_text};
use raktar_server::state_home;
use raktar_store::{CommandStatus, CommitRequest, NewEvent, Store, TargetKind};
use raktar_wire::{Envelope, EnvelopeKind};
use serde_json::{Value as JsonValue, json};

const HOST: &str = "127.0.0.1";
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const BASE_SECONDS: i64 = 1_798_761_600;
const RELEASE_LIMIT: Duration = Duration::from_secs(2);
const RELEASE_POLL: Duration = Duration::from_millis(20);
const STALL_SETTLE: Duration = Duration::from_millis(500);
const BURST_EVENTS: usize = 200;
const STARTUP_PROVIDER_RECORD_EVENTS: usize = 2;
const BURST_SUBSCRIPTIONS: usize = 41;
const REPLAY_EVENTS: usize = 1_000;
const REPLAY_SUBSCRIPTIONS: usize = 128;
const ID_PADDING: usize = 200;

fn seed_event(index: usize, stream: &str, event_type: &str) -> NewEvent {
    let event_id = format!("seed-event-{index}");
    let stream_position = u64::try_from(index + 1).expect("position");
    let event = Event {
        event_sequence: 0,
        event_id: event_id.clone(),
        command_id: None,
        stream: stream.to_string(),
        stream_position,
        event_type: event_type.to_string(),
        occurred_at: "2027-01-01T00:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload: Value::Record(vec![(
            "display_name".to_string(),
            Value::Text(format!("Desk {index}")),
        )]),
    };
    let payload = to_text(&event).expect("event text");
    NewEvent {
        event_id,
        stream: event.stream,
        stream_position: i64::try_from(stream_position).expect("position fits"),
        event_type: event.event_type,
        occurred_at: 1,
        run_id: None,
        turn_step_id: None,
        payload,
        schema_version: i64::try_from(VALUE_VERSION).expect("version fits"),
    }
}

fn seed_events(home: &TempHome, count: usize, stream: &str, event_type: &str) {
    let mut store = Store::open(state_home::database_path(&home.path)).expect("open seed store");
    let events: Vec<NewEvent> = (0..count)
        .map(|index| seed_event(index, stream, event_type))
        .collect();
    store
        .commit(CommitRequest {
            command_id: "seed-command".to_string(),
            target_kind: TargetKind::Project,
            target: "seed".to_string(),
            target_stream: stream.to_string(),
            command_name: "seed".to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events,
            read_model_changes: Vec::new(),
            queued_actions: Vec::new(),
        })
        .expect("seed commit");
}

fn spawn_test_server(home: &TempHome) -> (common::ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret("wait-cycle-secret");
    let token = derive_token(&secret);
    let process = spawn_ready_with_token(&home.path, HOST, port, &secret, &token);
    let port = process.port();
    (process, port, token)
}

fn start_token(port: u16, startup_token: &str) -> String {
    let response = start_session(port, startup_token);
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn pass_for(port: u16, session: &str) -> String {
    let response = issue_pass(port, session);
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

fn expect_frame(client: &mut WebSocketClient, timeout: Duration) -> Envelope {
    match client.recv(timeout) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed while waiting for a frame"),
        WsRead::Timeout => panic!("timed out waiting for a frame"),
    }
}

fn send_catalog_subscribe(client: &mut WebSocketClient, id: &str, payload: JsonValue) {
    client.send_envelope(EnvelopeKind::Subscribe, Some(id), "catalog", payload);
}

#[test]
fn a1_wait_cycle_a_subscribe_burst_all_gets_replies_and_later_snapshot() {
    let home = TempHome::new("socket-wait-cycle-a");
    seed_events(
        &home,
        BURST_EVENTS - STARTUP_PROVIDER_RECORD_EVENTS,
        "environment:seed",
        raktar_core::DISPLAY_NAME_SET_EVENT,
    );
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);
    let mut ids = Vec::with_capacity(BURST_SUBSCRIPTIONS);
    for index in 0..BURST_SUBSCRIPTIONS {
        let id = format!("burst-{index:02}");
        send_catalog_subscribe(&mut client, &id, json!({"cursor": 0}));
        ids.push(id);
    }

    let mut counts = vec![0_usize; BURST_SUBSCRIPTIONS];
    for _ in 0..BURST_SUBSCRIPTIONS * BURST_EVENTS {
        let frame = expect_frame(&mut client, FRAME_TIMEOUT);
        assert_eq!(frame.version, 1);
        assert_eq!(frame.kind, EnvelopeKind::Update);
        assert_eq!(frame.name, "catalog");
        let id = frame.id.expect("subscription id");
        let index = ids
            .iter()
            .position(|known| known == &id)
            .unwrap_or_else(|| panic!("unexpected subscription id {id}"));
        counts[index] += 1;
        assert_eq!(
            frame.payload["cursor"],
            u64::try_from(counts[index]).expect("cursor")
        );
    }
    assert!(counts.iter().all(|&count| count == BURST_EVENTS));

    send_catalog_subscribe(&mut client, "later", json!({}));
    let snapshot = expect_frame(&mut client, FRAME_TIMEOUT);
    assert_eq!(snapshot.version, 1);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(snapshot.id.as_deref(), Some("later"));
    assert_eq!(snapshot.name, "catalog");
    assert_eq!(
        snapshot.payload,
        json!({
            "cursor": BURST_EVENTS,
            "projects": [],
            "threads": [],
            "retired_threads": [],
        })
    );
    let _ = process.finish();
}

async fn wait_for_binding_release(rig: &Rig) -> bool {
    let deadline = Instant::now() + RELEASE_LIMIT;
    loop {
        if rig.state.live_socket_binding_count().await == 0 {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(RELEASE_POLL).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a1_wait_cycle_b_replacement_releases_a_stalled_socket_binding() {
    let home = TempHome::new("socket-wait-cycle-b");
    seed_events(
        &home,
        REPLAY_EVENTS,
        "thread:seed",
        raktar_core::DISPLAY_NAME_SET_EVENT,
    );
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn_in(home, Arc::clone(&clock)).await.ready().await;
    let startup_token = token_for_seconds(BASE_SECONDS);
    let response = start_session(rig.port, &startup_token);
    assert_eq!(response.status, 200);
    let session = response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    let pass = pass_for(rig.port, &session);
    let mut client = open_socket(rig.port, &pass);
    for index in 0..REPLAY_SUBSCRIPTIONS {
        let id = format!("stalled-{index:03}-{}", "x".repeat(ID_PADDING));
        send_catalog_subscribe(&mut client, &id, json!({"cursor": 0}));
    }
    assert_eq!(rig.state.live_socket_binding_count().await, 1);
    tokio::time::sleep(STALL_SETTLE).await;

    let replacement = start_session(rig.port, &startup_token);
    assert_eq!(replacement.status, 200);
    assert!(
        wait_for_binding_release(&rig).await,
        "socket binding was not released within two seconds"
    );
    drop(client);
    rig.shutdown().await;
}

fn expect_closed_with_close_frame(client: &mut WebSocketClient, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for close");
        match client.recv(remaining) {
            WsRead::Closed => break,
            WsRead::Frame(_) => {}
            WsRead::Timeout => panic!("timed out waiting for close"),
        }
    }
    assert!(
        client.close_frame_seen(),
        "server closed the socket without a close frame"
    );
}

#[test]
fn b2_protocol_error_sends_a_close_frame_before_the_socket_ends() {
    let home = TempHome::new("socket-b2-close");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);
    client.send_raw_text("{not json");
    for _ in 0..8 {
        client.send_raw_text("unread client data");
    }
    let frame = expect_frame(&mut client, FRAME_TIMEOUT);
    assert_eq!(frame.kind, EnvelopeKind::Error);
    assert_eq!(frame.payload["tag"], "invalid-request");
    expect_closed_with_close_frame(&mut client, FRAME_TIMEOUT);
    let _ = process.finish();
}
