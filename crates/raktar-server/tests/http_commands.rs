mod common;

use common::http::{request, send_command, start_session};
use common::{TempHome, derive_token, free_loopback_port, spawn_ready_with_token, unique_secret};
use raktar_server::state_home;
use raktar_store::{CommandStatus, CommitRequest, Store, TargetKind};
use raktar_wire::SERVER_SETTINGS_SAVE;
use serde_json::{Value, json};

const HOST: &str = "127.0.0.1";
const CARD_PATH: &str = "/v1/environment/card";

fn spawn_test_server(home: &TempHome) -> (common::ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret("command-secret");
    let token = derive_token(&secret);
    let process = spawn_ready_with_token(&home.path, HOST, port, &secret, &token);
    (process, port, token)
}

fn start_http_session(port: u16, startup_token: &str) -> String {
    let response = start_session(port, startup_token);
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn card_display_name(port: u16) -> String {
    let response = request(port, "GET", CARD_PATH, &[], None);
    assert_eq!(response.status, 200);
    response.json()["payload"]["display_name"]
        .as_str()
        .expect("display name")
        .to_string()
}

fn set_name(
    port: u16,
    session: &str,
    command_id: &str,
    display_name: &str,
) -> common::http::Response {
    send_command(
        port,
        session,
        command_id,
        SERVER_SETTINGS_SAVE,
        json!({"display_name": display_name}),
    )
}

fn assert_error_tag(response: &common::http::Response, tag: &str) -> Value {
    let envelope = response.json();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["payload"]["tag"], tag);
    assert_eq!(envelope["payload"]["retryable"], false);
    assert!(
        envelope["payload"]["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty())
    );
    envelope
}

#[test]
fn a3_set_display_name_reply_repeat_and_card_update() {
    let home = TempHome::new("command-a3");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_http_session(port, &startup_token);
    let body = json!({"display_name": "  Work Desk  ", "future_field": true});
    let response = send_command(port, &session, "cmd-1", SERVER_SETTINGS_SAVE, body);
    assert_eq!(response.status, 200);
    let envelope = response.json();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kind"], "reply");
    assert_eq!(envelope["id"], "cmd-1");
    assert_eq!(envelope["name"], SERVER_SETTINGS_SAVE);
    assert_eq!(
        envelope["payload"],
        json!({"cursor": 1, "display_name": "Work Desk"})
    );
    assert_eq!(card_display_name(port), "Work Desk");

    let repeated = set_name(port, &session, "cmd-1", "Other Name");
    assert_eq!(repeated.status, 200);
    assert_eq!(repeated.json(), envelope);
    assert_eq!(card_display_name(port), "Work Desk");

    let second = set_name(port, &session, "cmd-2", "Studio Desk");
    assert_eq!(second.status, 200);
    assert_eq!(
        second.json()["payload"],
        json!({"cursor": 2, "display_name": "Studio Desk"})
    );
    assert_eq!(card_display_name(port), "Studio Desk");
    let _ = process.finish();
}

#[test]
fn a3_domain_rejection_repeats_and_changes_no_state() {
    let home = TempHome::new("command-reject");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_http_session(port, &startup_token);
    let before = card_display_name(port);
    let too_long = "a".repeat(raktar_core::DISPLAY_NAME_LIMIT + 1);
    let response = set_name(port, &session, "cmd-bad", &too_long);
    assert_eq!(response.status, 400);
    let envelope = assert_error_tag(&response, "invalid-request");
    assert_eq!(envelope["id"], "cmd-bad");
    assert_eq!(envelope["name"], SERVER_SETTINGS_SAVE);
    assert!(
        envelope["payload"]["details"]["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty())
    );
    assert_eq!(card_display_name(port), before);

    let repeated = set_name(port, &session, "cmd-bad", "Work Desk");
    assert_eq!(repeated.status, 400);
    assert_eq!(repeated.json(), envelope);
    assert_eq!(card_display_name(port), before);
    let _ = process.finish();
}

#[test]
fn a3_conflict_from_another_target_gets_409() {
    let home = TempHome::new("command-conflict");
    {
        let mut store = Store::open(state_home::database_path(&home.path)).expect("open store");
        store
            .commit(CommitRequest {
                command_id: "cmd-conflict".to_string(),
                target_kind: TargetKind::Project,
                target: "other-target".to_string(),
                target_stream: "environment:other-target".to_string(),
                command_name: SERVER_SETTINGS_SAVE.to_string(),
                accepted_at: 1,
                status: CommandStatus::Accepted,
                error: None,
                reply_text: None,
                events: Vec::new(),
                read_model_changes: Vec::new(),
                queued_actions: Vec::new(),
            })
            .expect("seed command record");
    }
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_http_session(port, &startup_token);
    let before = card_display_name(port);
    let response = set_name(port, &session, "cmd-conflict", "Work Desk");
    assert_eq!(response.status, 409);
    let envelope = assert_error_tag(&response, "conflict");
    assert_eq!(envelope["id"], "cmd-conflict");
    assert_eq!(envelope["name"], SERVER_SETTINGS_SAVE);
    assert_eq!(card_display_name(port), before);
    let _ = process.finish();
}

#[test]
fn e6_unknown_operation_and_malformed_payload_get_400_and_change_no_state() {
    let home = TempHome::new("command-e6");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_http_session(port, &startup_token);
    let before = card_display_name(port);
    let cases = [
        ("unknown.operation", json!({})),
        (SERVER_SETTINGS_SAVE, json!({})),
        (SERVER_SETTINGS_SAVE, json!({"display_name": 7})),
    ];
    for (name, payload) in cases {
        let response = send_command(port, &session, "cmd-bad", name, payload);
        assert_eq!(response.status, 400, "case {name}");
        let envelope = assert_error_tag(&response, "invalid-request");
        assert_eq!(envelope["id"], "cmd-bad");
        assert_eq!(envelope["name"], name);
    }
    let wrong_kind = json!({
        "version": 1, "kind": "reply", "id": "cmd-bad", "name": SERVER_SETTINGS_SAVE,
        "payload": {"display_name": "Desk"},
    });
    let authorization = format!("Bearer {session}");
    let body = serde_json::to_vec(&wrong_kind).expect("envelope JSON");
    let headers = [
        ("Content-Type", "application/json"),
        ("Authorization", authorization.as_str()),
    ];
    let response = request(port, "POST", "/v1/commands", &headers, Some(&body));
    assert_eq!(response.status, 400);
    assert_error_tag(&response, "invalid-request");
    assert_eq!(card_display_name(port), before);
    let _ = process.finish();
}
