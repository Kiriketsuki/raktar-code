mod common;

use std::time::Duration;

use common::http::{issue_pass, send_command, start_session};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use common::{
    QUIET_WAIT, TempHome, derive_token, free_loopback_port, spawn_ready_with_token, unique_secret,
};
use raktar_server::state_home;
use raktar_wire::{Envelope, EnvelopeKind, SERVER_SETTINGS_SAVE};
use serde_json::{Value as JsonValue, json};

const HOST: &str = "127.0.0.1";
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);

fn spawn_test_server(home: &TempHome) -> (common::ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret("marker-secret");
    let token = derive_token(&secret);
    let process = spawn_ready_with_token(&home.path, HOST, port, &secret, &token);
    let port = process.port();
    (process, port, token)
}

fn latest_sequence(home: &TempHome) -> u64 {
    let connection =
        rusqlite::Connection::open(state_home::database_path(&home.path)).expect("raw db");
    connection
        .busy_timeout(Duration::from_secs(10))
        .expect("busy timeout");
    let latest: i64 = connection
        .query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |row| {
            row.get(0)
        })
        .expect("latest event sequence");
    u64::try_from(latest).expect("latest sequence")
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

fn expect_timeout(client: &mut WebSocketClient, timeout: Duration) {
    match client.recv(timeout) {
        WsRead::Timeout => {}
        WsRead::Frame(envelope) => panic!("unexpected frame: {envelope:?}"),
        WsRead::Closed => panic!("socket closed while expecting quiet"),
    }
}

fn send_subscribe(client: &mut WebSocketClient, id: &str, name: &str, payload: JsonValue) {
    client.send_envelope(EnvelopeKind::Subscribe, Some(id), name, payload);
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

fn assert_snapshot(envelope: &Envelope, id: &str, cursor: u64) {
    assert_eq!(envelope.version, 1);
    assert_eq!(envelope.kind, EnvelopeKind::Snapshot);
    assert_eq!(envelope.id.as_deref(), Some(id));
    assert_eq!(envelope.name, "catalog");
    assert_eq!(
        envelope.payload,
        json!({"cursor": cursor, "projects": [], "threads": [], "retired_threads": []})
    );
}

fn assert_update(envelope: &Envelope, id: &str, cursor: u64) {
    assert_eq!(envelope.version, 1);
    assert_eq!(envelope.kind, EnvelopeKind::Update);
    assert_eq!(envelope.id.as_deref(), Some(id));
    assert_eq!(envelope.name, "catalog");
    assert_eq!(envelope.payload, json!({"cursor": cursor}));
}

fn assert_marker(envelope: &Envelope, id: &str, name: &str, cursor: Option<u64>) {
    assert_eq!(envelope.version, 1);
    assert_eq!(envelope.kind, EnvelopeKind::Marker);
    assert_eq!(envelope.id.as_deref(), Some(id));
    assert_eq!(envelope.name, name);
    let expected = match cursor {
        Some(cursor) => json!({"cursor": cursor}),
        None => json!({}),
    };
    assert_eq!(envelope.payload, expected);
}

fn assert_error(
    envelope: &Envelope,
    id: Option<&str>,
    name: &str,
    tag: &str,
    reason: Option<&str>,
) {
    assert_eq!(envelope.kind, EnvelopeKind::Error);
    assert_eq!(envelope.id.as_deref(), id);
    assert_eq!(envelope.name, name);
    assert_eq!(envelope.payload["tag"], tag);
    if let Some(reason) = reason {
        assert_eq!(envelope.payload["details"]["reason"], reason);
    }
}

#[test]
fn a23_b139_b140_catalog_marker_requires_wait_for_marker() {
    let home = TempHome::new("socket-a23-request");
    let (process, port, startup_token) = spawn_test_server(&home);
    let base = latest_sequence(&home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);

    send_subscribe(&mut client, "absent", "catalog", json!({}));
    assert_snapshot(&expect_frame(&mut client, FRAME_TIMEOUT), "absent", base);
    expect_timeout(&mut client, QUIET_WAIT);

    send_subscribe(
        &mut client,
        "false",
        "catalog",
        json!({"wait_for_marker": false}),
    );
    assert_snapshot(&expect_frame(&mut client, FRAME_TIMEOUT), "false", base);
    expect_timeout(&mut client, QUIET_WAIT);

    send_subscribe(
        &mut client,
        "true",
        "catalog",
        json!({"wait_for_marker": true}),
    );
    assert_snapshot(&expect_frame(&mut client, FRAME_TIMEOUT), "true", base);
    assert_marker(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        "true",
        "catalog",
        None,
    );
    expect_timeout(&mut client, QUIET_WAIT);
    let _ = process.finish();
}

#[test]
fn a23_b142_catalog_marker_precedes_live_update_after_snapshot() {
    let home = TempHome::new("socket-a23-order");
    let (process, port, startup_token) = spawn_test_server(&home);
    let base = latest_sequence(&home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);
    send_subscribe(
        &mut client,
        "bad",
        "catalog",
        json!({"wait_for_marker": "yes"}),
    );
    assert_error(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        Some("bad"),
        "catalog",
        "invalid-request",
        None,
    );
    send_subscribe(
        &mut client,
        "live",
        "catalog",
        json!({"wait_for_marker": true}),
    );
    assert_snapshot(&expect_frame(&mut client, FRAME_TIMEOUT), "live", base);
    assert_marker(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        "live",
        "catalog",
        None,
    );
    assert_eq!(set_display_name(port, &session, "cmd-1", "One"), base + 1);
    assert_update(&expect_frame(&mut client, FRAME_TIMEOUT), "live", base + 1);
    expect_timeout(&mut client, QUIET_WAIT);
    let _ = process.finish();
}

#[test]
fn a23_b141_b145_thread_subscription_sends_no_marker() {
    let home = TempHome::new("socket-a23-streams");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);

    send_subscribe(
        &mut client,
        "thread-sub",
        "thread",
        json!({"thread_id": "missing-thread", "wait_for_marker": true}),
    );
    assert_error(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        Some("thread-sub"),
        "thread",
        "not-found",
        Some("unknown-thread"),
    );
    let _ = process.finish();
}

#[test]
fn a23_b141_access_and_environment_send_no_marker() {
    let home = TempHome::new("socket-a23-other-streams");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);

    send_subscribe(
        &mut client,
        "access-sub",
        "access",
        json!({"wait_for_marker": true}),
    );
    assert_error(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        Some("access-sub"),
        "access",
        "invalid-request",
        None,
    );
    send_subscribe(
        &mut client,
        "env-sub",
        "environment",
        json!({"wait_for_marker": true}),
    );
    let snapshot = expect_frame(&mut client, FRAME_TIMEOUT);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(snapshot.id.as_deref(), Some("env-sub"));
    assert_eq!(snapshot.name, "environment");
    expect_timeout(&mut client, QUIET_WAIT);
    let _ = process.finish();
}

#[test]
fn a23_b142_b143_catalog_replay_marker_has_end_cursor_before_live_updates() {
    let home = TempHome::new("socket-a23-replay");
    let (process, port, startup_token) = spawn_test_server(&home);
    let base = latest_sequence(&home);
    let session = start_token(port, &startup_token);
    assert_eq!(set_display_name(port, &session, "cmd-1", "One"), base + 1);
    assert_eq!(set_display_name(port, &session, "cmd-2", "Two"), base + 2);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);

    send_subscribe(
        &mut client,
        "replay",
        "catalog",
        json!({"cursor": base, "wait_for_marker": true}),
    );
    assert_update(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        "replay",
        base + 1,
    );
    assert_update(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        "replay",
        base + 2,
    );
    assert_marker(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        "replay",
        "catalog",
        Some(base + 2),
    );
    expect_timeout(&mut client, QUIET_WAIT);
    assert_eq!(set_display_name(port, &session, "cmd-3", "Three"), base + 3);
    assert_update(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        "replay",
        base + 3,
    );

    send_subscribe(
        &mut client,
        "mid",
        "catalog",
        json!({"cursor": base + 1, "wait_for_marker": true}),
    );
    assert_update(&expect_frame(&mut client, FRAME_TIMEOUT), "mid", base + 2);
    assert_update(&expect_frame(&mut client, FRAME_TIMEOUT), "mid", base + 3);
    assert_marker(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        "mid",
        "catalog",
        Some(base + 3),
    );
    let _ = process.finish();
}

#[test]
fn a23_b144_catalog_snapshot_marker_has_no_cursor() {
    let home = TempHome::new("socket-a23-snapshot");
    let (process, port, startup_token) = spawn_test_server(&home);
    let base = latest_sequence(&home);
    let session = start_token(port, &startup_token);
    assert_eq!(set_display_name(port, &session, "cmd-1", "One"), base + 1);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);

    send_subscribe(
        &mut client,
        "snapshot",
        "catalog",
        json!({"wait_for_marker": true}),
    );
    assert_snapshot(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        "snapshot",
        base + 1,
    );
    assert_marker(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        "snapshot",
        "catalog",
        None,
    );

    send_subscribe(
        &mut client,
        "ahead",
        "catalog",
        json!({"cursor": 99, "wait_for_marker": true}),
    );
    assert_snapshot(&expect_frame(&mut client, FRAME_TIMEOUT), "ahead", base + 1);
    assert_marker(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        "ahead",
        "catalog",
        None,
    );
    let _ = process.finish();
}

#[test]
fn a23_b142_b146_resume_at_cursor_gets_bare_marker_before_live_updates() {
    let home = TempHome::new("socket-a23-bare");
    let (process, port, startup_token) = spawn_test_server(&home);
    let base = latest_sequence(&home);
    let session = start_token(port, &startup_token);
    assert_eq!(set_display_name(port, &session, "cmd-1", "One"), base + 1);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);

    send_subscribe(
        &mut client,
        "at",
        "catalog",
        json!({"cursor": base + 1, "wait_for_marker": true}),
    );
    assert_marker(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        "at",
        "catalog",
        None,
    );
    expect_timeout(&mut client, QUIET_WAIT);
    assert_eq!(set_display_name(port, &session, "cmd-2", "Two"), base + 2);
    assert_update(&expect_frame(&mut client, FRAME_TIMEOUT), "at", base + 2);
    let _ = process.finish();
}
