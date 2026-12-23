mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::http::Response;
use common::http::{request, send_command, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::{
    TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port, parse_logs, spawn_ready_with_token,
    unique_secret,
};
use raktar_core::{
    DISPLAY_NAME_KEY, DISPLAY_NAME_LIMIT, ENVIRONMENT_SETTING_KIND, LOCAL_PROVIDER_ID,
    PROVIDER_NOT_CONFIGURED_MESSAGE, PROVIDER_RECORD_SAVED_EVENT,
};
use raktar_messages::{
    Event, FromValue, ProviderRecordChanged, ProviderStatus, SignInStatus, VALUE_VERSION,
    Value as MessageValue, write as write_message,
};
use raktar_server::command_task::{CommandOutcome, CommandSystem};
use raktar_server::environment_parts::read_server_settings;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_store::{EventFilter, Store};
use raktar_wire::{KEYBOARD_BINDING_SAVE, SERVER_SETTINGS_SAVE, SETTINGS_FILE_REJECTED};
use serde_json::{Value, json};

const HOST: &str = "127.0.0.1";
const CARD_PATH: &str = "/v1/environment/card";
const BASE_SECONDS: i64 = 1_798_761_600;
const SAVED_NAME: &str = "Work Desk";
const OTHER_NAME: &str = "Other Desk";
// Spec 15 B160 and B167: a malformed stored record rejects the file.
const BAD_RECORD: &str = "SECRET-BAD-DISPLAY-NAME";
const WARNING_EVENT: &str = "settings_file_rejected";
const NARROW_SCOPES: &[&str] = &["state-read", "state-operate"];
const DISPLAY_NAME_UPSERT: &str = "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text";
const DISPLAY_NAME_SELECT: &str =
    "SELECT record_text FROM read_models WHERE kind = ?1 AND \"key\" = ?2";

fn spawn_settings_server(home: &TempHome) -> (common::ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret("settings-file-secret");
    let token = derive_token(&secret);
    let process = spawn_ready_with_token(&home.path, HOST, port, &secret, &token);
    let port = process.port();
    (process, port, token)
}

fn http_session(port: u16, startup_token: &str) -> String {
    let response = start_session(port, startup_token);
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn rig_session(rig: &Rig) -> String {
    let response = start_session(rig.port, &token_for_seconds(BASE_SECONDS));
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("rig session token")
        .to_string()
}

fn save_name(port: u16, session: &str, command_id: &str, name: &str) -> Response {
    send_command(
        port,
        session,
        command_id,
        SERVER_SETTINGS_SAVE,
        json!({"display_name": name}),
    )
}

fn card_name(port: u16) -> String {
    let response = request(port, "GET", CARD_PATH, &[], None);
    assert_eq!(response.status, 200);
    response.json()["payload"]["display_name"]
        .as_str()
        .expect("display name")
        .to_string()
}

fn raw_connection(home: &TempHome) -> rusqlite::Connection {
    let path = state_home::database_path(&home.path);
    let connection = rusqlite::Connection::open(path).expect("open raw database");
    connection
        .busy_timeout(Duration::from_secs(10))
        .expect("busy timeout");
    connection
}

fn ensure_store_schema(home: &TempHome) {
    let path = state_home::database_path(&home.path);
    drop(Store::open(path).expect("create store schema"));
}

fn write_display_name_row(home: &TempHome, record_text: &str) {
    let connection = raw_connection(home);
    connection
        .execute(
            DISPLAY_NAME_UPSERT,
            rusqlite::params![ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY, record_text],
        )
        .expect("write display name row");
}

fn stored_display_name_row(home: &TempHome) -> String {
    let connection = raw_connection(home);
    connection
        .query_row(
            DISPLAY_NAME_SELECT,
            rusqlite::params![ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY],
            |row| row.get(0),
        )
        .expect("read display name row")
}

fn display_name_record(name: &str) -> String {
    let payload = MessageValue::Record(vec![(
        DISPLAY_NAME_KEY.to_string(),
        MessageValue::Text(name.to_string()),
    )]);
    write_message(&payload, VALUE_VERSION).expect("encode display name record")
}

fn seed_saved_name(home: &TempHome) {
    let (process, port, startup_token) = spawn_settings_server(home);
    let session = http_session(port, &startup_token);
    let response = save_name(port, &session, "cmd-seed", SAVED_NAME);
    assert_eq!(response.status, 200);
    let _ = process.finish();
}

fn assert_warning_log(line: &str, home: &Path) {
    let log: Value = serde_json::from_str(line).expect("warning log JSON");
    assert_eq!(log["level"], "WARN");
    assert_eq!(log["event"], WARNING_EVENT);
    assert_eq!(log["error_tag"], SETTINGS_FILE_REJECTED);
    let message = log["message"].as_str().expect("warning message");
    assert!(message.contains("rejected"));
    assert!(message.contains("default"));
    let serialized = log.to_string();
    let home_text = home.to_string_lossy();
    assert!(!serialized.contains(BAD_RECORD));
    assert!(!serialized.contains(SAVED_NAME));
    assert!(!serialized.contains(home_text.as_ref()));
}

fn assert_settings_conflict(response: &Response, home: &Path) {
    assert_eq!(response.status, 409);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["payload"]["tag"], "conflict");
    assert_eq!(envelope["payload"]["retryable"], false);
    assert_eq!(
        envelope["payload"]["details"]["reason"],
        SETTINGS_FILE_REJECTED
    );
    let message = envelope["payload"]["message"].as_str().expect("message");
    assert!(!message.is_empty());
    let serialized = envelope.to_string();
    let home_text = home.to_string_lossy();
    assert!(!serialized.contains(BAD_RECORD));
    assert!(!serialized.contains(SAVED_NAME));
    assert!(!serialized.contains(home_text.as_ref()));
}

async fn seed_saved_name_state(home: &TempHome) -> String {
    let identity = load_or_create_environment_identity(&home.path).expect("seed identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let mut system = CommandSystem::start(store, identity.clone()).expect("start seed system");
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        system
            .handle()
            .save_server_settings("cmd-seed", Some(SAVED_NAME)),
    )
    .await
    .expect("seed save timeout")
    .expect("seed save reply");
    assert!(matches!(reply.outcome, CommandOutcome::Accepted { .. }));
    system.shutdown().await;
    identity
}

fn start_system(home: &TempHome, identity: &str) -> CommandSystem {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    CommandSystem::start(store, identity.to_string()).expect("start command system")
}

#[test]
fn a45_start_check_logs_one_warning_uses_defaults_and_keeps_row() {
    let home = TempHome::new("a45-start");
    seed_saved_name(&home);
    write_display_name_row(&home, BAD_RECORD);
    let (process, port, _startup_token) = spawn_settings_server(&home);
    let warning_line = process.wait_for_stderr_line(WARNING_EVENT, WAIT_TIMEOUT);
    assert_warning_log(&warning_line, &home.path);
    assert_ne!(card_name(port), SAVED_NAME);
    assert_eq!(stored_display_name_row(&home), BAD_RECORD);
    let output = process.finish();
    let mut lines = vec![warning_line];
    lines.extend(output.stderr);
    let logs = parse_logs(&lines);
    let warnings = logs
        .iter()
        .filter(|log| log["event"] == WARNING_EVENT)
        .count();
    assert_eq!(warnings, 1);
}

#[test]
fn a45_rejected_save_returns_conflict_and_keeps_row() {
    let home = TempHome::new("a45-conflict");
    seed_saved_name(&home);
    write_display_name_row(&home, BAD_RECORD);
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let before = store
        .read_events(&EventFilter::default())
        .expect("events")
        .len();
    let (process, port, startup_token) = spawn_settings_server(&home);
    let session = http_session(port, &startup_token);
    let too_long = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let payloads = [
        json!({"display_name": OTHER_NAME}),
        json!({"display_name": too_long}),
        json!({}),
    ];
    for (index, payload) in payloads.into_iter().enumerate() {
        let id = format!("cmd-rejected-{index}");
        let response = send_command(port, &session, &id, SERVER_SETTINGS_SAVE, payload);
        assert_settings_conflict(&response, &home.path);
    }
    assert_eq!(stored_display_name_row(&home), BAD_RECORD);
    let _ = process.finish();
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let events = store.read_events(&EventFilter::default()).expect("events");
    assert_eq!(events.len(), before + 1);
    let record_event = events.last().expect("provider record event");
    assert_eq!(record_event.event_type, PROVIDER_RECORD_SAVED_EVENT);
    let decoded =
        raktar_messages::from_text::<Event>(&record_event.payload).expect("decode record event");
    let changed =
        ProviderRecordChanged::from_value(decoded.payload).expect("provider record payload");
    assert_eq!(changed.provider_id, LOCAL_PROVIDER_ID);
    assert_eq!(changed.record.status, ProviderStatus::Warning);
    assert!(!changed.record.found);
    assert_eq!(
        changed.record.message.as_deref(),
        Some(PROVIDER_NOT_CONFIGURED_MESSAGE)
    );
    assert_eq!(changed.record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(changed.record.models.len(), 1);
    assert_eq!(changed.record.models[0].id, "default");
}

#[test]
fn a45_repair_while_running_applies_only_after_restart() {
    let home = TempHome::new("a45-repair");
    seed_saved_name(&home);
    write_display_name_row(&home, BAD_RECORD);
    let (process, port, startup_token) = spawn_settings_server(&home);
    let session = http_session(port, &startup_token);
    write_display_name_row(&home, &display_name_record(SAVED_NAME));
    assert_ne!(card_name(port), SAVED_NAME);
    let blocked = save_name(port, &session, "cmd-blocked", OTHER_NAME);
    assert_settings_conflict(&blocked, &home.path);
    let _ = process.finish();
    let (process, port, startup_token) = spawn_settings_server(&home);
    let session = http_session(port, &startup_token);
    assert_eq!(card_name(port), SAVED_NAME);
    let saved = save_name(port, &session, "cmd-works", OTHER_NAME);
    assert_eq!(saved.status, 200);
    assert_eq!(card_name(port), OTHER_NAME);
    let _ = process.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a45_read_server_settings_reports_problem_with_no_value_or_path() {
    let home = TempHome::new("a45-problem");
    ensure_store_schema(&home);
    write_display_name_row(&home, BAD_RECORD);
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn_in(home, Arc::clone(&clock)).await.ready().await;
    let state = rig.system.handle().decision_state().await.expect("state");
    assert!(state.settings_file_rejected());
    assert_eq!(state.display_name(), None);
    let settings = read_server_settings(&rig.system.store_handle())
        .await
        .expect("server settings");
    assert_eq!(settings.display_name, "");
    let problem = settings.problem.expect("settings file problem");
    assert_eq!(problem.kind, SETTINGS_FILE_REJECTED);
    assert!(problem.message.contains("rejected"));
    assert!(problem.message.contains("default"));
    let serialized = serde_json::to_string(&problem).expect("problem JSON");
    let home_text = rig.home.path.to_string_lossy();
    assert!(!serialized.contains(BAD_RECORD));
    assert!(!serialized.contains(SAVED_NAME));
    assert!(!serialized.contains(home_text.as_ref()));
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a45_rejected_start_resets_replayed_name_and_restart_clears_problem() {
    let home = TempHome::new("a45-restart");
    let identity = seed_saved_name_state(&home).await;
    write_display_name_row(&home, BAD_RECORD);
    let mut system = start_system(&home, &identity);
    let state = system
        .handle()
        .decision_state()
        .await
        .expect("rejected state");
    assert!(state.settings_file_rejected());
    assert_eq!(state.display_name(), None);
    let problem = read_server_settings(&system.store_handle())
        .await
        .expect("rejected settings")
        .problem
        .expect("settings file problem");
    assert_eq!(problem.kind, SETTINGS_FILE_REJECTED);
    system.shutdown().await;
    write_display_name_row(&home, &display_name_record(SAVED_NAME));
    let mut system = start_system(&home, &identity);
    let state = system
        .handle()
        .decision_state()
        .await
        .expect("restored state");
    assert!(!state.settings_file_rejected());
    assert_eq!(state.display_name(), Some(SAVED_NAME));
    let settings = read_server_settings(&system.store_handle())
        .await
        .expect("restored settings");
    assert_eq!(settings.display_name, SAVED_NAME);
    assert!(settings.problem.is_none());
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a45_save_checks_scope_then_rejection_and_keyboard_saves_still_work() {
    let home = TempHome::new("a45-order");
    ensure_store_schema(&home);
    write_display_name_row(&home, BAD_RECORD);
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn_in(home, Arc::clone(&clock)).await.ready().await;
    rig.state
        .install_test_session("narrow-token", NARROW_SCOPES, BASE_SECONDS + 1_000)
        .await;
    let denied = send_command(
        rig.port,
        "narrow-token",
        "cmd-denied",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": OTHER_NAME}),
    );
    assert_eq!(denied.status, 403);
    assert_eq!(denied.json()["payload"]["tag"], "scope-denied");
    let session = rig_session(&rig);
    let too_long = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let saves = [
        ("cmd-too-long", json!({"display_name": too_long})),
        ("cmd-save", json!({"display_name": OTHER_NAME})),
    ];
    for (id, payload) in saves {
        let response = send_command(rig.port, &session, id, SERVER_SETTINGS_SAVE, payload);
        assert_settings_conflict(&response, &rig.home.path);
    }
    let binding = send_command(
        rig.port,
        &session,
        "cmd-binding",
        KEYBOARD_BINDING_SAVE,
        json!({"binding": {"action": "new_thread", "chord": "primary+m"}}),
    );
    assert_eq!(binding.status, 200);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a46_a48_b160_b166_b168_start_row_check_trims_then_counts() {
    let at_limit = "a".repeat(DISPLAY_NAME_LIMIT);
    let cases = [
        (format!("  {at_limit}  "), Some(at_limit.clone())),
        (" \t\n ".to_string(), Some(String::new())),
        ("a".repeat(DISPLAY_NAME_LIMIT + 1), None),
    ];
    for (index, (stored, expected)) in cases.into_iter().enumerate() {
        let home = TempHome::new(&format!("b160-row-{index}"));
        ensure_store_schema(&home);
        write_display_name_row(&home, &display_name_record(&stored));
        let clock = TestClock::new(BASE_SECONDS);
        let rig = Rig::spawn_in(home, Arc::clone(&clock)).await.ready().await;
        let state = rig.system.handle().decision_state().await.expect("state");
        let settings = read_server_settings(&rig.system.store_handle())
            .await
            .expect("server settings");
        match expected {
            Some(name) => {
                assert!(!state.settings_file_rejected());
                assert_eq!(settings.display_name, name);
                assert!(settings.problem.is_none());
            }
            None => {
                assert!(state.settings_file_rejected());
                assert_eq!(state.display_name(), None);
                assert_eq!(settings.display_name, "");
                let problem = settings.problem.expect("settings file problem");
                assert_eq!(problem.kind, SETTINGS_FILE_REJECTED);
            }
        }
        rig.shutdown().await;
    }
}
