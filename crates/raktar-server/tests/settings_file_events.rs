mod common;

use std::path::Path;
use std::sync::Arc;

use common::http::{Response, request, send_command, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::{
    TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port, parse_logs, spawn_ready_with_token,
    unique_secret,
};
use raktar_core::binding_rules::{BindingRule, SaveBindingRule};
use raktar_core::{
    Command, CoreError, DISPLAY_NAME_KEY, DISPLAY_NAME_LIMIT, DISPLAY_NAME_SET_EVENT,
    DecisionState, ENVIRONMENT_SETTING_KIND, SETTING_EVENT_PREFIX, decide,
};
use raktar_messages::{
    Event, VALUE_VERSION, Value as MessageValue, to_text, write as write_message,
};
use raktar_server::command_task::{CommandOutcome, CommandSystem, CommandSystemError};
use raktar_server::environment_parts::read_server_settings;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_store::{
    CommandStatus, CommitRequest, EventFilter, NewEvent, ReadModelChange, Store, TargetKind,
};
use raktar_wire::{SERVER_SETTINGS_SAVE, SETTINGS_FILE_REJECTED};
use serde_json::{Value, json};

const HOST: &str = "127.0.0.1";
const CARD_PATH: &str = "/v1/environment/card";
const BASE_SECONDS: i64 = 1_798_761_600;
const SAVED_NAME: &str = "Work Desk";
const OTHER_NAME: &str = "Other Desk";
// Spec 15 B160 and B167: a malformed stored record rejects the file.
const BAD_RECORD: &str = "SECRET-BAD-DISPLAY-NAME";
const WARNING_EVENT: &str = "settings_file_rejected";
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
        .busy_timeout(std::time::Duration::from_secs(10))
        .expect("busy timeout");
    connection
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

fn start_system(home: &TempHome, identity: &str) -> CommandSystem {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    CommandSystem::start(store, identity.to_string()).expect("start command system")
}

// Spec 15 A46 to A48: B160, B166 to B170, B171 to B174.
// The tests cover stored values, unknown setting events and the last value.
fn setting_event(event_type: &str, stream_position: u64, payload: MessageValue) -> Event {
    Event {
        event_sequence: 0,
        event_id: format!("evt-settings-{stream_position}"),
        command_id: Some(format!("cmd-settings-{stream_position}")),
        stream: "environment:settings".to_string(),
        stream_position,
        event_type: event_type.to_string(),
        occurred_at: "2026-12-22T00:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload,
    }
}

fn raw_event(event_type: &str, stream_position: u64) -> Event {
    setting_event(
        event_type,
        stream_position,
        MessageValue::Record(Vec::new()),
    )
}

fn display_name_event(name: &str, stream_position: u64) -> Event {
    let payload = MessageValue::Record(vec![(
        DISPLAY_NAME_KEY.to_string(),
        MessageValue::Text(name.to_string()),
    )]);
    setting_event(DISPLAY_NAME_SET_EVENT, stream_position, payload)
}

fn unknown_setting_event(event_type: &str, stream_position: u64) -> Event {
    raw_event(event_type, stream_position)
}

fn binding_event(stream_position: u64) -> Event {
    let command = Command::SaveBindingRule(SaveBindingRule {
        command_id: "cmd-settings-binding".to_string(),
        event_id: "evt-settings-binding".to_string(),
        stream: "environment:settings".to_string(),
        occurred_at: "2026-12-22T00:00:00Z".to_string(),
        binding: BindingRule {
            action: "new_thread".to_string(),
            chord: "primary+k".to_string(),
            condition: Some("terminal_not_focused".to_string()),
        },
        replaced_binding: None,
    });
    let decision = decide(&DecisionState::default(), &command).expect("binding decision");
    let mut event = decision.events[0].clone();
    event.stream_position = stream_position;
    event
}

fn new_event(event: &Event, schema_version: i64) -> NewEvent {
    NewEvent {
        event_id: event.event_id.clone(),
        stream: event.stream.clone(),
        stream_position: i64::try_from(event.stream_position).expect("stream position fits"),
        event_type: event.event_type.clone(),
        occurred_at: 1,
        run_id: None,
        turn_step_id: None,
        payload: to_text(event).expect("encode event"),
        schema_version,
    }
}

fn seed_settings_file(home: &TempHome, events: &[Event], row_name: &str) {
    let schema_version = i64::try_from(VALUE_VERSION).expect("value version");
    let request = CommitRequest {
        command_id: "cmd-settings-seed".to_string(),
        target_kind: TargetKind::Project,
        target: "environment".to_string(),
        target_stream: "environment:settings".to_string(),
        command_name: "seed".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: events
            .iter()
            .map(|event| new_event(event, schema_version))
            .collect(),
        read_model_changes: vec![ReadModelChange::Put {
            kind: ENVIRONMENT_SETTING_KIND.to_string(),
            key: DISPLAY_NAME_KEY.to_string(),
            record_text: display_name_record(row_name),
            thread_id: None,
            place: None,
        }],
        queued_actions: Vec::new(),
    };
    let mut store = Store::open(state_home::database_path(&home.path)).expect("seed store");
    store.commit(request).expect("seed settings file");
}

#[test]
fn a46_b160_b166_too_long_display_name_event_rejects_file_and_server_starts() {
    let home = TempHome::new("b160-event-too-long");
    let too_long = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let events = [display_name_event(&too_long, 1), binding_event(2)];
    seed_settings_file(&home, &events, &too_long);
    let (process, port, startup_token) = spawn_settings_server(&home);
    let warning_line = process.wait_for_stderr_line(WARNING_EVENT, WAIT_TIMEOUT);
    assert_warning_log(&warning_line, &home.path);
    assert_ne!(card_name(port), too_long);
    let session = http_session(port, &startup_token);
    let response = save_name(port, &session, "cmd-rejected", OTHER_NAME);
    assert_settings_conflict(&response, &home.path);
    assert_eq!(
        stored_display_name_row(&home),
        display_name_record(&too_long)
    );
    let output = process.finish();
    let mut lines = vec![warning_line];
    lines.extend(output.stderr);
    let logs = parse_logs(&lines);
    let replay = logs
        .iter()
        .find(|log| log["event"] == "state_replayed")
        .expect("replay log");
    assert_eq!(replay["environment_stream_position"], 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a46_b160_b166_too_long_display_name_event_shows_problem_and_blocks_save() {
    let home = TempHome::new("b160-event-problem");
    let too_long = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let events = [display_name_event(&too_long, 1), binding_event(2)];
    seed_settings_file(&home, &events, &too_long);
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn_in(home, Arc::clone(&clock)).await.ready().await;
    let state = rig.system.handle().decision_state().await.expect("state");
    assert!(state.settings_file_rejected());
    assert_eq!(state.display_name(), None);
    assert_eq!(state.environment_stream_position(), 2);
    assert!(
        state
            .saved_binding_rules()
            .iter()
            .any(|rule| rule.chord == "primary+k")
    );
    let settings = read_server_settings(&rig.system.store_handle())
        .await
        .expect("server settings");
    assert_eq!(settings.display_name, "");
    let problem = settings.problem.expect("settings file problem");
    assert_eq!(problem.kind, SETTINGS_FILE_REJECTED);
    let session = rig_session(&rig);
    let response = save_name(rig.port, &session, "cmd-rejected", OTHER_NAME);
    assert_settings_conflict(&response, &rig.home.path);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a47_b171_b172_b173_unknown_setting_event_ignored_at_start() {
    let home = TempHome::new("b160-unknown-setting");
    let unknown_type = format!("{SETTING_EVENT_PREFIX}future_value");
    let events = [
        display_name_event(SAVED_NAME, 1),
        unknown_setting_event(&unknown_type, 2),
    ];
    seed_settings_file(&home, &events, SAVED_NAME);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let mut system = start_system(&home, &identity);
    let state = system.handle().decision_state().await.expect("state");
    assert!(!state.settings_file_rejected());
    assert_eq!(state.display_name(), Some(SAVED_NAME));
    assert_eq!(state.environment_stream_position(), 2);
    let settings = read_server_settings(&system.store_handle())
        .await
        .expect("server settings");
    assert_eq!(settings.display_name, SAVED_NAME);
    assert!(settings.problem.is_none());
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a47_b173_unknown_setting_event_stays_in_log_after_save_and_restart() {
    let home = TempHome::new("b160-unknown-kept");
    let unknown_type = format!("{SETTING_EVENT_PREFIX}future_value");
    let events = [
        display_name_event(SAVED_NAME, 1),
        unknown_setting_event(&unknown_type, 2),
    ];
    seed_settings_file(&home, &events, SAVED_NAME);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let mut system = start_system(&home, &identity);
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        system
            .handle()
            .save_server_settings("cmd-next", Some(OTHER_NAME)),
    )
    .await
    .expect("save timeout")
    .expect("save reply");
    assert!(matches!(reply.outcome, CommandOutcome::Accepted { .. }));
    system.shutdown().await;
    let mut system = start_system(&home, &identity);
    let state = system.handle().decision_state().await.expect("state");
    assert!(!state.settings_file_rejected());
    assert_eq!(state.display_name(), Some(OTHER_NAME));
    let stored = system
        .handle()
        .read_events(EventFilter::default())
        .await
        .expect("events");
    let types: Vec<&str> = stored
        .iter()
        .map(|event| event.event_type.as_str())
        .collect();
    assert_eq!(
        types,
        vec![
            DISPLAY_NAME_SET_EVENT,
            unknown_type.as_str(),
            DISPLAY_NAME_SET_EVENT
        ]
    );
    assert_eq!(stored[1].stream_position, 2);
    system.shutdown().await;
}

#[test]
fn a47_e12_unknown_non_setting_event_fails_start() {
    let home = TempHome::new("a47-e12-unknown");
    let events = [raw_event("environment.future_value", 1)];
    seed_settings_file(&home, &events, SAVED_NAME);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let error = match CommandSystem::start(store, identity) {
        Ok(_) => panic!("unknown event stops start"),
        Err(error) => error,
    };
    assert_eq!(
        error,
        CommandSystemError::Replay(CoreError::UnknownEventType(
            "environment.future_value".to_string()
        ))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a47_b174_later_good_display_name_event_replaces_bad_one() {
    let home = TempHome::new("b160-replaced");
    let too_long = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let events = [
        display_name_event(&too_long, 1),
        display_name_event(SAVED_NAME, 2),
    ];
    seed_settings_file(&home, &events, SAVED_NAME);
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn_in(home, Arc::clone(&clock)).await.ready().await;
    let state = rig.system.handle().decision_state().await.expect("state");
    assert!(!state.settings_file_rejected());
    assert_eq!(state.display_name(), Some(SAVED_NAME));
    assert_eq!(state.environment_stream_position(), 2);
    let settings = read_server_settings(&rig.system.store_handle())
        .await
        .expect("server settings");
    assert_eq!(settings.display_name, SAVED_NAME);
    assert!(settings.problem.is_none());
    let session = rig_session(&rig);
    let saved = save_name(rig.port, &session, "cmd-save", OTHER_NAME);
    assert_eq!(saved.status, 200);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a48_b166_b168_display_name_event_at_limit_passes_and_whitespace_only_is_empty() {
    let at_limit = "a".repeat(DISPLAY_NAME_LIMIT);
    let cases = [
        (format!("  {at_limit}  "), at_limit.clone()),
        (" \t\n ".to_string(), String::new()),
    ];
    for (index, (stored, expected)) in cases.into_iter().enumerate() {
        let home = TempHome::new(&format!("b160-event-ok-{index}"));
        seed_settings_file(&home, &[display_name_event(&stored, 1)], &stored);
        let clock = TestClock::new(BASE_SECONDS);
        let rig = Rig::spawn_in(home, Arc::clone(&clock)).await.ready().await;
        let state = rig.system.handle().decision_state().await.expect("state");
        assert!(!state.settings_file_rejected());
        assert_eq!(state.display_name(), Some(expected.as_str()));
        let settings = read_server_settings(&rig.system.store_handle())
            .await
            .expect("server settings");
        assert_eq!(settings.display_name, expected);
        assert!(settings.problem.is_none());
        let session = rig_session(&rig);
        let saved = save_name(rig.port, &session, "cmd-valid-save", OTHER_NAME);
        assert_eq!(saved.status, 200);
        rig.shutdown().await;
    }
}
