mod common;

use std::sync::Arc;

use common::http::{request, send_command, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::{
    TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port, spawn_ready_with_token, unique_secret,
};
use raktar_core::binding_rules::{
    BINDING_LIST_LIMIT, BINDING_RULE_KIND, BindingRule, CHORD_LENGTH_LIMIT, STOP_WORK_ACTION,
    STOP_WORK_DEFAULT_CHORD, STOP_WORK_DEFAULT_CONDITION,
};
use raktar_server::state_home;
use raktar_store::{CommandStatus, CommitRequest, Store, TargetKind};
use raktar_wire::{KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE, SERVER_SETTINGS_SAVE};
use serde_json::{Value, json};

const HOST: &str = "127.0.0.1";
const CARD_PATH: &str = "/v1/environment/card";
const THREAD_ACTION: &str = "new_thread";
const PRIMARY_CHORD: &str = "primary+n";
const SECONDARY_CHORD: &str = "primary+shift+o";
const OTHER_CHORD: &str = "primary+m";
const THIRD_CHORD: &str = "primary+k";
const THREAD_CONDITION: &str = "terminal_not_focused";
const BASE_SECONDS: i64 = 1_798_761_600;
const SEEDED_STOP_RULES: usize = BINDING_LIST_LIMIT - 1;

fn spawn_test_server(home: &TempHome) -> (common::ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret("command-secret");
    let token = derive_token(&secret);
    let process = spawn_ready_with_token(&home.path, HOST, port, &secret, &token);
    let port = process.port();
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

fn baseline_cursor(port: u16, session: &str) -> i64 {
    // The server start commits provider ready records, so read its cursor first.
    let response = send_command(
        port,
        session,
        "cmd-baseline",
        SERVER_SETTINGS_SAVE,
        json!({}),
    );
    assert_eq!(response.status, 200);
    response.json()["payload"]["cursor"]
        .as_i64()
        .expect("baseline cursor")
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
    let base = baseline_cursor(port, &session);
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
        json!({"cursor": base + 1, "settings": {"display_name": "Work Desk"}})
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
        json!({"cursor": base + 2, "settings": {"display_name": "Studio Desk"}})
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
        (SERVER_SETTINGS_SAVE, json!({"display_name": 7})),
        (SERVER_SETTINGS_SAVE, json!({"display_name": ["Desk"]})),
        (SERVER_SETTINGS_SAVE, json!({"display_name": null})),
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

fn rule(action: &str, chord: &str, condition: &str) -> Value {
    json!({"action": action, "chord": chord, "condition": condition})
}

#[test]
fn a22_omitted_display_name_keeps_saved_value_and_refused_changes_nothing() {
    let home = TempHome::new("command-a22-omit");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_http_session(port, &startup_token);
    let base = baseline_cursor(port, &session);
    let saved = set_name(port, &session, "cmd-1", "  Work Desk  ");
    assert_eq!(saved.status, 200);
    let omitted = send_command(
        port,
        &session,
        "cmd-2",
        SERVER_SETTINGS_SAVE,
        json!({"future_field": true}),
    );
    assert_eq!(omitted.status, 200);
    assert_eq!(
        omitted.json()["payload"],
        json!({"cursor": base + 1, "settings": {"display_name": "Work Desk"}})
    );
    let too_long = "a".repeat(raktar_core::DISPLAY_NAME_LIMIT + 1);
    let refused = send_command(
        port,
        &session,
        "cmd-3",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": too_long}),
    );
    assert_eq!(refused.status, 400);
    assert_error_tag(&refused, "invalid-request");
    let after = send_command(port, &session, "cmd-4", SERVER_SETTINGS_SAVE, json!({}));
    assert_eq!(after.status, 200);
    assert_eq!(
        after.json()["payload"],
        json!({"cursor": base + 1, "settings": {"display_name": "Work Desk"}})
    );
    assert_eq!(card_display_name(port), "Work Desk");
    let _ = process.finish();
}

fn save_payload(binding: Value, replaced: Option<Value>) -> Value {
    match replaced {
        Some(replaced) => json!({"binding": binding, "replaced_binding": replaced}),
        None => json!({"binding": binding}),
    }
}

fn reset_payload(default: Value, replaced: Value) -> Value {
    json!({"default_binding": default, "replaced_binding": replaced})
}

fn assert_binding_reply(
    payload: &Value,
    cursor: i64,
    len: usize,
    present: &[Value],
    absent: &[Value],
) {
    assert_eq!(payload["cursor"], cursor);
    let effective = payload["effective"].as_array().expect("effective list");
    assert_eq!(effective.len(), len);
    assert!(payload["problems"].as_array().expect("problems").is_empty());
    for rule in present {
        assert!(effective.contains(rule), "missing {rule}");
    }
    for rule in absent {
        assert!(!effective.contains(rule), "unexpected {rule}");
    }
}

fn binding_rule(chord: &str) -> Value {
    rule(THREAD_ACTION, chord, THREAD_CONDITION)
}

fn send_binding_save(
    port: u16,
    session: &str,
    id: &str,
    binding: Value,
    replaced: Option<Value>,
) -> common::http::Response {
    send_command(
        port,
        session,
        id,
        KEYBOARD_BINDING_SAVE,
        save_payload(binding, replaced),
    )
}

fn send_binding_reset(
    port: u16,
    session: &str,
    id: &str,
    default: Value,
    replaced: Value,
) -> common::http::Response {
    send_command(
        port,
        session,
        id,
        KEYBOARD_BINDING_RESET,
        reset_payload(default, replaced),
    )
}

fn assert_binding_reply_ok(
    response: &common::http::Response,
    cursor: i64,
    len: usize,
    present: &[Value],
    absent: &[Value],
) {
    assert_eq!(response.status, 200);
    assert_binding_reply(&response.json()["payload"], cursor, len, present, absent);
}

#[test]
fn keyboard_binding_save_replace_over_the_commands_route() {
    let home = TempHome::new("command-keyboard-save");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_http_session(port, &startup_token);
    let base = baseline_cursor(port, &session);
    let default = binding_rule(PRIMARY_CHORD);
    let secondary = binding_rule(SECONDARY_CHORD);
    let binding = binding_rule(OTHER_CHORD);
    let response = send_binding_save(
        port,
        &session,
        "cmd-k1",
        binding.clone(),
        Some(default.clone()),
    );
    assert_binding_reply_ok(
        &response,
        base + 1,
        6,
        &[binding.clone(), secondary.clone()],
        std::slice::from_ref(&default),
    );
    let replacement = binding_rule(THIRD_CHORD);
    let response = send_binding_save(
        port,
        &session,
        "cmd-k2",
        replacement.clone(),
        Some(binding.clone()),
    );
    assert_binding_reply_ok(
        &response,
        base + 2,
        6,
        &[replacement.clone(), secondary.clone()],
        &[binding, default.clone()],
    );
    let _ = process.finish();
}

#[test]
fn keyboard_binding_reset_and_invalid_save_over_the_commands_route() {
    let home = TempHome::new("command-keyboard-reset");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_http_session(port, &startup_token);
    let base = baseline_cursor(port, &session);
    let default = binding_rule(PRIMARY_CHORD);
    let secondary = binding_rule(SECONDARY_CHORD);
    let binding = binding_rule(OTHER_CHORD);
    let saved = send_binding_save(
        port,
        &session,
        "cmd-k1",
        binding.clone(),
        Some(default.clone()),
    );
    assert_eq!(saved.status, 200);
    let replacement = binding_rule(THIRD_CHORD);
    let replaced = send_binding_save(port, &session, "cmd-k2", replacement.clone(), Some(binding));
    assert_eq!(replaced.status, 200);
    let response = send_binding_reset(
        port,
        &session,
        "cmd-k3",
        default.clone(),
        replacement.clone(),
    );
    assert_binding_reply_ok(
        &response,
        base + 3,
        6,
        &[default.clone(), secondary],
        &[replacement],
    );
    let refused = send_binding_save(
        port,
        &session,
        "cmd-k4",
        rule(THREAD_ACTION, "", THREAD_CONDITION),
        None,
    );
    assert_eq!(refused.status, 400);
    assert_error_tag(&refused, "invalid-request");
    let _ = process.finish();
}

fn rig_session(rig: &Rig) -> String {
    let response = start_session(rig.port, &token_for_seconds(BASE_SECONDS));
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn assert_invalid_response(response: &common::http::Response) {
    assert_eq!(response.status, 400);
    let envelope = assert_error_tag(response, "invalid-request");
    let reason = envelope["payload"]["details"]["reason"]
        .as_str()
        .expect("reason");
    assert!(!reason.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e21_invalid_binding_save_and_reset_return_400_and_change_nothing() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("http-e21", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let session = rig_session(&rig);
    let before = rig.system.handle().decision_state().await.expect("before");
    let long_chord = "a".repeat(CHORD_LENGTH_LIMIT + 1);
    let long_rule = rule(THREAD_ACTION, &long_chord, THREAD_CONDITION);
    let good = rule(THREAD_ACTION, OTHER_CHORD, THREAD_CONDITION);
    let cases = [
        (KEYBOARD_BINDING_SAVE, save_payload(long_rule.clone(), None)),
        (
            KEYBOARD_BINDING_SAVE,
            save_payload(rule("unknown_action", "primary+k", THREAD_CONDITION), None),
        ),
        (
            KEYBOARD_BINDING_SAVE,
            save_payload(rule(THREAD_ACTION, "   ", THREAD_CONDITION), None),
        ),
        (KEYBOARD_BINDING_SAVE, save_payload(good, Some(long_rule))),
        (
            KEYBOARD_BINDING_RESET,
            reset_payload(
                rule(THREAD_ACTION, PRIMARY_CHORD, THREAD_CONDITION),
                rule(THREAD_ACTION, "", THREAD_CONDITION),
            ),
        ),
    ];
    for (index, (name, payload)) in cases.into_iter().enumerate() {
        let command_id = format!("cmd-bad-{index}");
        let response = send_command(rig.port, &session, &command_id, name, payload);
        assert_invalid_response(&response);
    }
    assert_eq!(
        rig.system.handle().decision_state().await.expect("after"),
        before
    );
    let rows = rig
        .system
        .store_handle()
        .read_model_rows(BINDING_RULE_KIND)
        .await
        .expect("rows");
    assert!(rows.is_empty());
    rig.shutdown().await;
}

async fn seed_stop_rules(rig: &Rig, count: usize) {
    let handle = rig.system.handle();
    let default = BindingRule {
        action: STOP_WORK_ACTION.to_string(),
        chord: STOP_WORK_DEFAULT_CHORD.to_string(),
        condition: Some(STOP_WORK_DEFAULT_CONDITION.to_string()),
    };
    for index in 0..count {
        let binding = BindingRule {
            action: STOP_WORK_ACTION.to_string(),
            chord: format!("primary+f{index}"),
            condition: None,
        };
        let replaced = if index == 0 {
            Some(default.clone())
        } else {
            None
        };
        let command_id = format!("cmd-seed-{index}");
        handle
            .save_keyboard_binding(&command_id, binding, replaced)
            .await
            .expect("seed stop rule");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e22_full_binding_list_returns_409_conflict_with_reason() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("http-e22", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let session = rig_session(&rig);
    tokio::time::timeout(WAIT_TIMEOUT, seed_stop_rules(&rig, SEEDED_STOP_RULES))
        .await
        .expect("seed timeout");
    let before = rig.system.handle().decision_state().await.expect("before");
    let payload = save_payload(
        rule(THREAD_ACTION, THIRD_CHORD, THREAD_CONDITION),
        Some(rule(THREAD_ACTION, PRIMARY_CHORD, THREAD_CONDITION)),
    );
    let response = send_command(
        rig.port,
        &session,
        "cmd-full",
        KEYBOARD_BINDING_SAVE,
        payload,
    );
    assert_eq!(response.status, 409);
    let envelope = assert_error_tag(&response, "conflict");
    assert_eq!(
        envelope["payload"]["details"]["reason"],
        "binding-list-full"
    );
    assert_eq!(
        rig.system.handle().decision_state().await.expect("after"),
        before
    );
    rig.shutdown().await;
}

fn assert_unreadable_problem(payload: &Value, place: usize) {
    let problems = payload["problems"].as_array().expect("problems");
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0]["kind"], "unreadable-rule");
    assert_eq!(problems[0]["place"], place);
    let message = problems[0]["message"].as_str().expect("message");
    assert!(message.contains(THREAD_ACTION));
    assert!(message.contains("primary+n+o"));
    assert!(message.contains("chord"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binding_save_and_reset_replies_carry_effective_list_and_problems() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("http-problems", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let session = rig_session(&rig);
    let unreadable = rule(THREAD_ACTION, "primary+n+o", THREAD_CONDITION);
    let save = send_command(
        rig.port,
        &session,
        "cmd-1",
        KEYBOARD_BINDING_SAVE,
        save_payload(unreadable.clone(), None),
    );
    assert_eq!(save.status, 200);
    let payload = save.json()["payload"].clone();
    assert_eq!(payload["cursor"], 1);
    assert_unreadable_problem(&payload, 0);
    let effective = payload["effective"].as_array().expect("effective");
    assert!(effective.contains(&rule(THREAD_ACTION, PRIMARY_CHORD, THREAD_CONDITION)));
    let reset = send_command(
        rig.port,
        &session,
        "cmd-2",
        KEYBOARD_BINDING_RESET,
        reset_payload(
            rule(THREAD_ACTION, PRIMARY_CHORD, THREAD_CONDITION),
            unreadable,
        ),
    );
    assert_eq!(reset.status, 200);
    let payload = reset.json()["payload"].clone();
    assert_eq!(payload["cursor"], 2);
    assert_unreadable_problem(&payload, 1);
    let effective = payload["effective"].as_array().expect("effective");
    assert!(effective.contains(&rule(THREAD_ACTION, PRIMARY_CHORD, THREAD_CONDITION)));
    rig.shutdown().await;
}
