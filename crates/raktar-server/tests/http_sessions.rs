mod common;

use common::http::{request, send_command, start_session};
use common::{TempHome, derive_token, free_loopback_port, spawn_ready_with_token, unique_secret};
use raktar_wire::{CONNECTION_PASS, SERVER_SETTINGS_SAVE, SESSION_START, Timestamp};
use serde_json::{Value, json};

const HOST: &str = "127.0.0.1";
const SCOPES: [&str; 5] = [
    "state-read",
    "state-operate",
    "settings-update",
    "providers-configure",
    "files-read",
];

fn spawn_test_server(home: &TempHome) -> (common::ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret("session-secret");
    let token = derive_token(&secret);
    let process = spawn_ready_with_token(&home.path, HOST, port, &secret, &token);
    let port = process.port();
    (process, port, token)
}

fn start_with_unknown_fields(port: u16, token: &str) -> common::http::Response {
    let body = json!({
        "version": 1,
        "kind": "command",
        "id": "session-1",
        "name": SESSION_START,
        "payload": {"startup_token": token, "future_field": true},
        "future_field": {"ignored": true},
    });
    request(
        port,
        "POST",
        "/v1/session/start",
        &[("Content-Type", "application/json")],
        Some(&serde_json::to_vec(&body).expect("request JSON")),
    )
}

fn assert_timestamp(value: &Value) -> String {
    let text = value.as_str().expect("timestamp text");
    Timestamp::new(text).expect("valid timestamp");
    text.to_string()
}

fn pass_with_envelope(port: u16, session_token: &str) -> common::http::Response {
    let body = json!({
        "version": 1,
        "kind": "command",
        "id": "pass-1",
        "name": CONNECTION_PASS,
        "payload": {},
    });
    let authorization = format!("Bearer {session_token}");
    request(
        port,
        "POST",
        "/v1/session/pass",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", authorization.as_str()),
        ],
        Some(&serde_json::to_vec(&body).expect("pass JSON")),
    )
}

#[test]
fn a5_session_start_returns_scopes_and_expiry_and_issues_a_pass() {
    let home = TempHome::new("session-a5");
    let (process, port, startup_token) = spawn_test_server(&home);
    let response = start_with_unknown_fields(port, &startup_token);
    assert_eq!(response.status, 200);
    let envelope = response.json();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kind"], "reply");
    assert_eq!(envelope["id"], "session-1");
    assert_eq!(envelope["name"], SESSION_START);
    let session_token = envelope["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    assert!(!session_token.is_empty());
    let scopes: Vec<String> =
        serde_json::from_value(envelope["payload"]["scopes"].clone()).expect("scopes");
    assert_eq!(scopes, SCOPES);
    let expires_at = assert_timestamp(&envelope["payload"]["expires_at"]);

    let pass_response = pass_with_envelope(port, &session_token);
    assert_eq!(pass_response.status, 200);
    let pass_envelope = pass_response.json();
    assert_eq!(pass_envelope["version"], 1);
    assert_eq!(pass_envelope["kind"], "reply");
    assert_eq!(pass_envelope["id"], "pass-1");
    assert_eq!(pass_envelope["name"], CONNECTION_PASS);
    let pass = pass_envelope["payload"]["pass"].as_str().expect("pass");
    assert!(!pass.is_empty());
    assert_ne!(pass, session_token);
    let pass_expiry = assert_timestamp(&pass_envelope["payload"]["expires_at"]);
    assert_ne!(pass_expiry, expires_at);
    let _ = process.finish();
}

#[test]
fn e1_wrong_missing_and_empty_startup_token_returns_401() {
    let home = TempHome::new("session-e1");
    let (process, port, startup_token) = spawn_test_server(&home);
    let wrong = derive_token(&unique_secret("wrong-secret"));
    let wrong_response = start_session(port, &wrong);
    assert_eq!(wrong_response.status, 401);
    let envelope = wrong_response.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["name"], SESSION_START);
    assert_eq!(envelope["payload"]["tag"], "unauthenticated");
    assert!(envelope["payload"].get("session_token").is_none());

    for token in ["", &startup_token[..startup_token.len() - 1]] {
        let response = start_session(port, token);
        assert_eq!(response.status, 401);
        assert_eq!(response.json()["payload"]["tag"], "unauthenticated");
    }
    let missing = json!({
        "version": 1, "kind": "command", "id": "session-1", "name": SESSION_START, "payload": {}
    });
    let missing_response = request(
        port,
        "POST",
        "/v1/session/start",
        &[("Content-Type", "application/json")],
        Some(&serde_json::to_vec(&missing).expect("missing JSON")),
    );
    assert_eq!(missing_response.status, 401);
    assert_eq!(missing_response.json()["payload"]["tag"], "unauthenticated");
    let _ = process.finish();
}

#[test]
fn a6_new_session_replaces_the_old_token_and_old_pass_requests_fail() {
    let home = TempHome::new("session-replace");
    let (process, port, startup_token) = spawn_test_server(&home);
    let first = start_with_unknown_fields(port, &startup_token).json();
    let first_token = first["payload"]["session_token"]
        .as_str()
        .expect("first token")
        .to_string();
    let second = start_with_unknown_fields(port, &startup_token).json();
    let second_token = second["payload"]["session_token"]
        .as_str()
        .expect("second token")
        .to_string();
    assert_ne!(first_token, second_token);

    let old_pass = pass_with_envelope(port, &first_token);
    assert_eq!(old_pass.status, 401);
    assert_eq!(old_pass.json()["payload"]["tag"], "unauthenticated");
    let old_command = send_command(
        port,
        &first_token,
        "cmd-1",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": "Desk"}),
    );
    assert_eq!(old_command.status, 401);
    assert_eq!(old_command.json()["payload"]["tag"], "unauthenticated");

    let new_pass = pass_with_envelope(port, &second_token);
    assert_eq!(new_pass.status, 200);
    assert_eq!(new_pass.json()["kind"], "reply");
    let _ = process.finish();
}

#[test]
fn e6_non_string_startup_token_gets_400_invalid_request() {
    let home = TempHome::new("session-e6");
    let (process, port, _startup_token) = spawn_test_server(&home);
    let body = json!({
        "version": 1,
        "kind": "command",
        "id": "session-1",
        "name": SESSION_START,
        "payload": {"startup_token": 7},
    });
    let response = request(
        port,
        "POST",
        "/v1/session/start",
        &[("Content-Type", "application/json")],
        Some(&serde_json::to_vec(&body).expect("request JSON")),
    );
    assert_eq!(response.status, 400);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["id"], "session-1");
    assert_eq!(envelope["payload"]["tag"], "invalid-request");
    assert_eq!(envelope["payload"]["retryable"], false);
    let _ = process.finish();
}

#[test]
fn a14_e19_pass_limit_returns_conflict_too_many_passes() {
    let home = TempHome::new("session-limit");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session_token =
        start_with_unknown_fields(port, &startup_token).json()["payload"]["session_token"]
            .as_str()
            .expect("session token")
            .to_string();
    for _ in 0..raktar_server::http::session::MAX_LIVE_PASSES_PER_SESSION {
        assert_eq!(pass_with_envelope(port, &session_token).status, 200);
    }
    let refused = pass_with_envelope(port, &session_token);
    assert_eq!(refused.status, 409);
    let envelope = refused.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["id"], "pass-1");
    assert_eq!(envelope["name"], CONNECTION_PASS);
    assert_eq!(envelope["payload"]["tag"], "conflict");
    assert_eq!(envelope["payload"]["retryable"], false);
    assert_eq!(envelope["payload"]["details"]["reason"], "too-many-passes");
    let _ = process.finish();
}
