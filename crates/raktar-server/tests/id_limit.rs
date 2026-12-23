mod common;

use std::time::Duration;

use common::http::{Response, envelope, request, send_command, start_session};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use common::{TempHome, derive_token, free_loopback_port, spawn_ready_with_token, unique_secret};
use raktar_wire::{
    CONNECTION_PASS, Envelope, EnvelopeKind, HISTORY_PAGE, SERVER_SETTINGS_SAVE, SESSION_START,
};
use serde_json::json;

const HOST: &str = "127.0.0.1";
const ID_LIMIT: usize = 256;
const OVER_LIMIT: usize = 257;
const CARD_PATH: &str = "/v1/environment/card";
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);

fn spawn_test_server(home: &TempHome) -> (common::ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret("id-secret");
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
    let response = common::http::issue_pass(port, session);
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

fn id_of(length: usize) -> String {
    "a".repeat(length)
}

fn card_display_name(port: u16) -> String {
    let response = request(port, "GET", CARD_PATH, &[], None);
    assert_eq!(response.status, 200);
    response.json()["payload"]["display_name"]
        .as_str()
        .expect("display name")
        .to_string()
}

fn assert_invalid_request_response(response: &Response, id: Option<&str>, name: &str) {
    assert_eq!(response.status, 400);
    let envelope = response.json();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kind"], "error");
    match id {
        Some(id) => assert_eq!(envelope["id"], id),
        None => assert!(envelope["id"].is_null()),
    }
    assert_eq!(envelope["name"], name);
    assert_eq!(envelope["payload"]["tag"], "invalid-request");
    assert_eq!(envelope["payload"]["retryable"], false);
    assert!(
        envelope["payload"].get("details").is_none(),
        "an id over the limit has no details.reason"
    );
}

fn assert_invalid_request_envelope(frame: &Envelope, id: Option<&str>, name: &str) {
    assert_eq!(frame.kind, EnvelopeKind::Error);
    assert_eq!(frame.id.as_deref(), id);
    assert_eq!(frame.name, name);
    assert_eq!(frame.payload["tag"], "invalid-request");
    assert_eq!(frame.payload["retryable"], false);
    assert!(
        frame.payload.get("details").is_none(),
        "an id over the limit has no details.reason"
    );
}

fn post_json(port: u16, path: &str, body: &[u8], session: Option<&str>) -> Response {
    let mut headers = vec![("Content-Type", "application/json")];
    let authorization = session.map(|token| format!("Bearer {token}"));
    if let Some(value) = authorization.as_deref() {
        headers.push(("Authorization", value));
    }
    request(port, "POST", path, &headers, Some(body))
}

fn start_with_id(port: u16, startup_token: &str, id: &str) -> Response {
    let body = envelope(
        "command",
        Some(id),
        SESSION_START,
        json!({"startup_token": startup_token}),
    );
    post_json(port, "/v1/session/start", &body, None)
}

fn pass_with_id(port: u16, session: &str, id: &str) -> Response {
    let body = envelope("command", Some(id), CONNECTION_PASS, json!({}));
    post_json(port, "/v1/session/pass", &body, Some(session))
}

fn get_history(port: u16, session: &str, thread_id: &str) -> Response {
    let path = format!("/v1/threads/{thread_id}/history");
    let authorization = format!("Bearer {session}");
    request(
        port,
        "GET",
        &path,
        &[("Authorization", authorization.as_str())],
        None,
    )
}

fn set_name_with_id(port: u16, session: &str, id: &str, display_name: &str) -> Response {
    send_command(
        port,
        session,
        id,
        SERVER_SETTINGS_SAVE,
        json!({"display_name": display_name}),
    )
}

#[test]
fn a40_fixed_route_envelope_id_limit_is_256_characters() {
    let home = TempHome::new("id-fixed-routes");
    let (process, port, startup_token) = spawn_test_server(&home);
    let limit_id = id_of(ID_LIMIT);
    let started = start_with_id(port, &startup_token, &limit_id);
    assert_eq!(started.status, 200);
    let started_json = started.json();
    assert_eq!(started_json["id"], limit_id.as_str());
    let session = started_json["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();

    let passed = pass_with_id(port, &session, &limit_id);
    assert_eq!(passed.status, 200);
    assert_eq!(passed.json()["id"], limit_id.as_str());
    assert!(
        passed.json()["payload"]["pass"]
            .as_str()
            .is_some_and(|pass| !pass.is_empty())
    );

    let over_id = id_of(OVER_LIMIT);
    let over_start = start_with_id(port, &startup_token, &over_id);
    assert_invalid_request_response(&over_start, Some(&over_id), SESSION_START);
    assert_eq!(pass_with_id(port, &session, "pass-after-start").status, 200);

    let over_pass = pass_with_id(port, &session, &over_id);
    assert_invalid_request_response(&over_pass, Some(&over_id), CONNECTION_PASS);
    assert!(over_pass.json()["payload"].get("pass").is_none());

    let padded_id = format!("  {}  ", id_of(ID_LIMIT));
    let padded_start = start_with_id(port, &startup_token, &padded_id);
    assert_eq!(padded_start.status, 200);
    assert_eq!(padded_start.json()["id"], padded_id.as_str());
    let _ = process.finish();
}

#[test]
fn a40_command_id_limit_is_256_characters() {
    let home = TempHome::new("id-commands");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_token(port, &startup_token);
    let limit_id = id_of(ID_LIMIT);
    let within = set_name_with_id(port, &session, &limit_id, "Within");
    assert_eq!(within.status, 200);
    assert_eq!(within.json()["id"], limit_id.as_str());
    assert_eq!(card_display_name(port), "Within");

    let over_id = id_of(OVER_LIMIT);
    let over = set_name_with_id(port, &session, &over_id, "Over");
    assert_invalid_request_response(&over, Some(&over_id), SERVER_SETTINGS_SAVE);
    assert_eq!(card_display_name(port), "Within");

    let padded = format!("\t{} ", id_of(ID_LIMIT));
    let trimmed = set_name_with_id(port, &session, &padded, "Trimmed");
    assert_eq!(trimmed.status, 200);
    assert_eq!(trimmed.json()["id"], padded.as_str());
    assert_eq!(card_display_name(port), "Trimmed");

    let wide = "\u{1F600}".repeat(ID_LIMIT / 2);
    let wide_ok = set_name_with_id(port, &session, &wide, "Wide");
    assert_eq!(wide_ok.status, 200);
    assert_eq!(card_display_name(port), "Wide");
    let wide_over = format!("{wide}x");
    let rejected = set_name_with_id(port, &session, &wide_over, "Wide Over");
    assert_invalid_request_response(&rejected, Some(&wide_over), SERVER_SETTINGS_SAVE);
    assert_eq!(card_display_name(port), "Wide");
    let _ = process.finish();
}

#[test]
fn a40_history_path_thread_id_limit_is_256_characters() {
    let home = TempHome::new("id-history-path");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_token(port, &startup_token);
    let limit_id = id_of(ID_LIMIT);
    let within = get_history(port, &session, &limit_id);
    assert_eq!(within.status, 404);
    let within_json = within.json();
    assert_eq!(within_json["name"], HISTORY_PAGE);
    assert_eq!(within_json["payload"]["tag"], "not-found");
    assert_eq!(
        within_json["payload"]["details"]["reason"],
        "unknown-thread"
    );

    let over_id = id_of(OVER_LIMIT);
    let over = get_history(port, &session, &over_id);
    assert_invalid_request_response(&over, None, HISTORY_PAGE);
    let _ = process.finish();
}

fn send_thread_subscribe(client: &mut WebSocketClient, id: &str, thread_id: &str) {
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some(id),
        "thread",
        json!({"thread_id": thread_id}),
    );
}

#[test]
fn a40_subscribe_payload_thread_id_limit_is_256_characters() {
    let home = TempHome::new("id-subscribe-thread");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);

    let limit_id = id_of(ID_LIMIT);
    send_thread_subscribe(&mut client, "sub-limit", &limit_id);
    let within = expect_frame(&mut client);
    assert_eq!(within.kind, EnvelopeKind::Error);
    assert_eq!(within.id.as_deref(), Some("sub-limit"));
    assert_eq!(within.name, "thread");
    assert_eq!(within.payload["tag"], "not-found");
    assert_eq!(within.payload["details"]["reason"], "unknown-thread");

    let over_id = id_of(OVER_LIMIT);
    send_thread_subscribe(&mut client, "sub-over", &over_id);
    let over = expect_frame(&mut client);
    assert_invalid_request_envelope(&over, Some("sub-over"), "thread");

    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some("sub-over"),
        "catalog",
        json!({}),
    );
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(snapshot.id.as_deref(), Some("sub-over"));
    let _ = process.finish();
}

#[test]
fn a40_subscription_id_limit_is_256_characters() {
    let home = TempHome::new("id-subscription");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);

    let limit_id = id_of(ID_LIMIT);
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some(&limit_id),
        "catalog",
        json!({}),
    );
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(snapshot.id.as_deref(), Some(limit_id.as_str()));

    let padded_id = format!(" {} ", id_of(ID_LIMIT));
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some(&padded_id),
        "catalog",
        json!({}),
    );
    let padded = expect_frame(&mut client);
    assert_eq!(padded.kind, EnvelopeKind::Snapshot);
    assert_eq!(padded.id.as_deref(), Some(padded_id.as_str()));

    let over_id = id_of(OVER_LIMIT);
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some(&over_id),
        "catalog",
        json!({}),
    );
    let over = expect_frame(&mut client);
    assert_invalid_request_envelope(&over, Some(over_id.as_str()), "catalog");

    client.send_envelope(EnvelopeKind::Subscribe, Some("after"), "catalog", json!({}));
    let after = expect_frame(&mut client);
    assert_eq!(after.kind, EnvelopeKind::Snapshot);
    assert_eq!(after.id.as_deref(), Some("after"));
    let _ = process.finish();
}
