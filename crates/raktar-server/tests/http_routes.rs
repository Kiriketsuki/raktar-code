mod common;

use common::http::{request, request_with_declared_length, send_command, start_session};
use common::{TempHome, derive_token, free_loopback_port, spawn_ready_with_token, unique_secret};
use raktar_server::profile::build_environment_profile;
use raktar_wire::{MAX_HTTP_BODY_BYTES, SERVER_SETTINGS_SAVE};
use serde_json::{Value, json};

const HOST: &str = "127.0.0.1";
const CARD_PATH: &str = "/v1/environment/card";

fn spawn_test_server(home: &TempHome) -> (common::ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret("http-secret");
    let token = derive_token(&secret);
    let process = spawn_ready_with_token(&home.path, HOST, port, &secret, &token);
    (process, port, token)
}

fn assert_error_envelope(response: &common::http::Response, tag: &str) -> Value {
    let envelope = response.json();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["payload"]["tag"], tag);
    assert_eq!(envelope["payload"]["retryable"], tag == "unavailable");
    assert!(
        envelope["payload"]["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty())
    );
    envelope
}

fn json_request(port: u16, method: &str, path: &str, body: &Value) -> common::http::Response {
    let bytes = serde_json::to_vec(body).expect("request JSON");
    request(
        port,
        method,
        path,
        &[("Content-Type", "application/json")],
        Some(&bytes),
    )
}

#[test]
fn a1_card_ready_returns_reply_envelope_and_unknown_path_suffix_is_not_found() {
    let home = TempHome::new("http-card");
    let (process, port, _token) = spawn_test_server(&home);
    let response = request(port, "GET", CARD_PATH, &[], None);
    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-type"), Some("application/json"));
    let envelope = response.json();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kind"], "reply");
    assert_eq!(envelope["id"], Value::Null);
    assert_eq!(envelope["name"], "environment/card");
    let profile = build_environment_profile(&home.path).expect("profile");
    assert_eq!(
        envelope["payload"],
        serde_json::to_value(&profile).expect("profile JSON")
    );
    for path in ["/environment/card", "/v2/environment/card"] {
        let missing = request(port, "GET", path, &[], None);
        assert_eq!(missing.status, 404, "path {path}");
        assert_error_envelope(&missing, "not-found");
    }
    let _ = process.finish();
}

#[test]
fn a1_malformed_json_gets_400_invalid_request() {
    let home = TempHome::new("http-version");
    let (process, port, _token) = spawn_test_server(&home);
    let malformed = request(
        port,
        "POST",
        "/v1/commands",
        &[("Content-Type", "application/json")],
        Some(b"{not json"),
    );
    assert_eq!(malformed.status, 400);
    assert_error_envelope(&malformed, "invalid-request");
    let _ = process.finish();
}

#[test]
fn e9_wrong_version_gets_426_version_unsupported() {
    let home = TempHome::new("http-e9");
    let (process, port, _token) = spawn_test_server(&home);
    let wrong_version = json!({
        "version": 2,
        "kind": "command",
        "id": "session-1",
        "name": "session/start",
        "payload": {"startup_token": "token"},
    });
    let response = json_request(port, "POST", "/v1/session/start", &wrong_version);
    assert_eq!(response.status, 426);
    let envelope = assert_error_envelope(&response, "version-unsupported");
    assert_eq!(envelope["payload"]["retryable"], false);
    let _ = process.finish();
}

#[test]
fn e8_body_over_limit_gets_413_payload_too_large_before_reading_it() {
    let home = TempHome::new("http-limit");
    let (process, port, _token) = spawn_test_server(&home);
    for path in ["/v1/commands", "/v1/session/start"] {
        let response = request_with_declared_length(
            port,
            "POST",
            path,
            &[("Content-Type", "application/json")],
            MAX_HTTP_BODY_BYTES + 1,
            b"{\"version\":1",
        );
        assert_eq!(response.status, 413, "path {path}");
        assert_error_envelope(&response, "payload-too-large");
    }
    let _ = process.finish();
}

#[test]
fn e2_bad_or_missing_session_token_gets_401() {
    let home = TempHome::new("http-auth");
    let (process, port, _token) = spawn_test_server(&home);
    let pass_body = serde_json::to_vec(&json!({
        "version": 1, "kind": "command", "id": "pass-1", "name": "session/pass", "payload": {}
    }))
    .expect("pass JSON");
    for headers in [
        vec![("Content-Type", "application/json")],
        vec![
            ("Content-Type", "application/json"),
            ("Authorization", "Bearer bad-token"),
        ],
    ] {
        let response = request(port, "POST", "/v1/session/pass", &headers, Some(&pass_body));
        assert_eq!(response.status, 401);
        assert_error_envelope(&response, "unauthenticated");
    }
    let response = send_command(
        port,
        "bad-token",
        "cmd-1",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": "Desk"}),
    );
    assert_eq!(response.status, 401);
    let envelope = assert_error_envelope(&response, "unauthenticated");
    assert_eq!(envelope["id"], "cmd-1");
    assert_eq!(envelope["name"], SERVER_SETTINGS_SAVE);

    let good = start_session(port, "").json();
    assert_eq!(good["payload"]["tag"], "unauthenticated");
    let _ = process.finish();
}
