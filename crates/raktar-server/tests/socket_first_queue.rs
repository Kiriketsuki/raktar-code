mod common;

use std::thread;
use std::time::Duration;

use common::http::{issue_pass, send_command, start_session};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use common::{TempHome, derive_token, free_loopback_port, spawn_ready_with_token, unique_secret};
use raktar_messages::{Event, VALUE_VERSION, Value, to_text};
use raktar_server::state_home;
use raktar_store::{CommandStatus, CommitRequest, NewEvent, Store, TargetKind};
use raktar_wire::{CATALOG_REPLAY_MAX_EVENTS, Envelope, EnvelopeKind, SERVER_SETTINGS_SAVE};
use serde_json::json;

const HOST: &str = "127.0.0.1";
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const SETTLE_WAIT: Duration = Duration::from_millis(500);
/// A fresh start commits the checking record and the not configured record.
const STARTUP_PROVIDER_RECORD_EVENTS: usize = 2;

fn seed_event(index: usize) -> NewEvent {
    let event_id = format!("seed-event-{index}");
    let stream_position = u64::try_from(index + 1).expect("position");
    let event = Event {
        event_sequence: 0,
        event_id: event_id.clone(),
        command_id: None,
        stream: "environment:seed".to_string(),
        stream_position,
        event_type: raktar_core::DISPLAY_NAME_SET_EVENT.to_string(),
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

fn seed_catalog_events(home: &TempHome, count: usize) {
    let mut store = Store::open(state_home::database_path(&home.path)).expect("open seed store");
    let events: Vec<NewEvent> = (0..count).map(seed_event).collect();
    store
        .commit(CommitRequest {
            command_id: "seed-command".to_string(),
            target_kind: TargetKind::Project,
            target: "seed".to_string(),
            target_stream: "environment:seed".to_string(),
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
    let secret = unique_secret("first-queue-secret");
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

fn expect_frame(client: &mut WebSocketClient) -> Envelope {
    match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed while waiting for a frame"),
        WsRead::Timeout => panic!("timed out waiting for a frame"),
    }
}

fn assert_update(envelope: &Envelope, id: &str, cursor: u64) {
    assert_eq!(envelope.kind, EnvelopeKind::Update);
    assert_eq!(envelope.id.as_deref(), Some(id));
    assert_eq!(envelope.name, "catalog");
    assert_eq!(envelope.payload, json!({"cursor": cursor}));
}

fn assert_marker(envelope: &Envelope, id: &str, cursor: u64) {
    assert_eq!(envelope.kind, EnvelopeKind::Marker);
    assert_eq!(envelope.id.as_deref(), Some(id));
    assert_eq!(envelope.name, "catalog");
    assert_eq!(envelope.payload, json!({"cursor": cursor}));
}

fn set_display_name(port: u16, session: &str, command_id: &str, name: &str) -> u64 {
    let response = send_command(
        port,
        session,
        command_id,
        SERVER_SETTINGS_SAVE,
        json!({"display_name": name}),
    );
    assert_eq!(response.status, 200);
    response.json()["payload"]["cursor"]
        .as_u64()
        .expect("reply cursor")
}

fn start_catalog_client(home: &TempHome) -> (common::ServerProcess, u16, String, WebSocketClient) {
    let (process, port, startup_token) = spawn_test_server(home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    let client = open_socket(port, &pass);
    (process, port, session, client)
}

#[test]
fn a36_b183_b184_catalog_replay_at_bound_with_marker_succeeds() {
    let home = TempHome::new("socket-a36");
    seed_catalog_events(
        &home,
        CATALOG_REPLAY_MAX_EVENTS - STARTUP_PROVIDER_RECORD_EVENTS,
    );
    let (process, _port, _session, mut client) = start_catalog_client(&home);
    let limit = u64::try_from(CATALOG_REPLAY_MAX_EVENTS).expect("limit");
    let id = "replay";
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some(id),
        "catalog",
        json!({"cursor": 0, "wait_for_marker": true}),
    );
    thread::sleep(SETTLE_WAIT);
    for cursor in 1..=limit {
        assert_update(&expect_frame(&mut client), id, cursor);
    }
    assert_marker(&expect_frame(&mut client), id, limit);
    let _ = process.finish();
}

#[test]
fn a37_b185_live_updates_wait_behind_replay_and_marker_in_cursor_order() {
    let home = TempHome::new("socket-a37");
    seed_catalog_events(
        &home,
        CATALOG_REPLAY_MAX_EVENTS - STARTUP_PROVIDER_RECORD_EVENTS,
    );
    let (process, port, session, mut client) = start_catalog_client(&home);
    let limit = u64::try_from(CATALOG_REPLAY_MAX_EVENTS).expect("limit");
    let id = "replay";
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some(id),
        "catalog",
        json!({"cursor": 0, "wait_for_marker": true}),
    );
    assert_update(&expect_frame(&mut client), id, 1);
    assert_eq!(set_display_name(port, &session, "cmd-1", "One"), limit + 1);
    assert_eq!(set_display_name(port, &session, "cmd-2", "Two"), limit + 2);
    for cursor in 2..=limit {
        assert_update(&expect_frame(&mut client), id, cursor);
    }
    assert_marker(&expect_frame(&mut client), id, limit);
    assert_update(&expect_frame(&mut client), id, limit + 1);
    assert_update(&expect_frame(&mut client), id, limit + 2);
    let _ = process.finish();
}
