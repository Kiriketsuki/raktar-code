mod common;
mod ready_check_support;

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use common::http::{Response, request, send_command, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::{
    TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port, parse_logs, spawn_ready_with_token,
    unique_secret,
};
use raktar_core::binding_rules::BindingRule;
use raktar_core::{
    DISPLAY_NAME_KEY, DISPLAY_NAME_LIMIT, DISPLAY_NAME_SET_EVENT, DecisionState,
    ENVIRONMENT_SETTING_KIND, LOCAL_PROVIDER_ID, ProviderCheckResult, RecordProviderCheck, Reply,
    SETTINGS_FILE_RESET_EVENT,
};
use raktar_messages::{
    Event, LocalAgentSettings, VALUE_VERSION, Value as MessageValue, to_text,
    write as write_message,
};
use raktar_server::command_task::{
    CommandError, CommandHandle, CommandOutcome, CommandReply, CommandSystem, SettingsSaveOutcome,
};
use raktar_server::environment_parts::{
    local_agent_settings as read_local_agent_settings, read_keyboard_bindings, read_server_settings,
};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_server::store_task::StoreTaskError;
use raktar_store::{
    CommandStatus, CommitRequest, ErrorKind as StoreErrorKind, EventFilter, NewEvent, Store,
    StoreOptions, TargetKind,
};
use raktar_wire::{
    SERVER_SETTINGS_RESET, SERVER_SETTINGS_SAVE, SETTINGS_FILE_NOT_REJECTED, SETTINGS_FILE_REJECTED,
};
use serde_json::{Value, json};

const HOST: &str = "127.0.0.1";
const CARD_PATH: &str = "/v1/environment/card";
const BASE_SECONDS: i64 = 1_798_761_600;
const SAVED_NAME: &str = "Work Desk";
const OTHER_NAME: &str = "Other Desk";
const BAD_RECORD: &str = "SECRET-BAD-DISPLAY-NAME";
const RESET_LOG_EVENT: &str = "settings_file_reset";
const DISPLAY_NAME_SELECT: &str =
    "SELECT record_text FROM read_models WHERE kind = ?1 AND \"key\" = ?2";

async fn wait_for<F: Future>(future: F) -> F::Output {
    tokio::time::timeout(WAIT_TIMEOUT, future)
        .await
        .expect("operation timed out")
}

fn spawn_reset_server(home: &TempHome) -> (common::ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret("reset-secret");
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
        .expect("rig session")
        .to_string()
}

fn send_reset(port: u16, session: &str, command_id: &str) -> Response {
    send_command(port, session, command_id, SERVER_SETTINGS_RESET, json!({}))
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
    let connection =
        rusqlite::Connection::open(state_home::database_path(&home.path)).expect("raw database");
    connection
        .busy_timeout(Duration::from_secs(10))
        .expect("busy timeout");
    connection
}

fn ensure_store_schema(home: &TempHome) {
    drop(Store::open(state_home::database_path(&home.path)).expect("create store schema"));
}

fn write_display_name_row(home: &TempHome, record_text: &str) {
    raw_connection(home)
        .execute(
            "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text",
            rusqlite::params![ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY, record_text],
        )
        .expect("write display name row");
}

fn stored_display_name_row(home: &TempHome) -> Option<String> {
    raw_connection(home)
        .query_row(
            DISPLAY_NAME_SELECT,
            rusqlite::params![ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY],
            |row| row.get(0),
        )
        .ok()
}

fn display_name_record(name: &str) -> String {
    let payload = MessageValue::Record(vec![(
        DISPLAY_NAME_KEY.to_string(),
        MessageValue::Text(name.to_string()),
    )]);
    write_message(&payload, VALUE_VERSION).expect("encode display name record")
}

fn assert_scope_denied(response: &Response, required_scope: &str) {
    assert_eq!(response.status, 403);
    let envelope = response.json();
    assert_eq!(envelope["payload"]["tag"], "scope-denied");
    assert_eq!(
        envelope["payload"]["details"]["required_scope"],
        required_scope
    );
    assert!(!response.json().to_string().contains(BAD_RECORD));
}

fn assert_conflict_reason(response: &Response, reason: &str) {
    assert_eq!(response.status, 409);
    let envelope = response.json();
    assert_eq!(envelope["payload"]["tag"], "conflict");
    assert_eq!(envelope["payload"]["retryable"], false);
    assert_eq!(envelope["payload"]["details"]["reason"], reason);
    assert!(!response.json().to_string().contains(BAD_RECORD));
}

fn start_system_with(home: &TempHome, identity: &str, options: StoreOptions) -> CommandSystem {
    let store =
        Store::open_with_options(state_home::database_path(&home.path), options).expect("store");
    CommandSystem::start(store, identity.to_string()).expect("command system")
}

fn start_system(home: &TempHome, identity: &str) -> CommandSystem {
    start_system_with(home, identity, StoreOptions::default())
}

async fn current_state(handle: &CommandHandle) -> DecisionState {
    wait_for(handle.decision_state())
        .await
        .expect("decision state")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a50_b176_e26_reset_checks_settings_update_then_providers_configure() {
    let home = TempHome::new("reset-scopes");
    ensure_store_schema(&home);
    write_display_name_row(&home, BAD_RECORD);
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn_in(home, Arc::clone(&clock)).await.ready().await;
    rig.state
        .install_test_session("no-scope", &["state-read"], BASE_SECONDS + 1_000)
        .await;
    let none = send_reset(rig.port, "no-scope", "cmd-none");
    assert_scope_denied(&none, "settings-update");
    rig.state
        .install_test_session(
            "settings-only",
            &["state-read", "settings-update"],
            BASE_SECONDS + 1_000,
        )
        .await;
    let half = send_reset(rig.port, "settings-only", "cmd-half");
    assert_scope_denied(&half, "providers-configure");
    assert!(
        current_state(&rig.system.handle())
            .await
            .settings_file_rejected()
    );
    let session = rig_session(&rig);
    let allowed = send_reset(rig.port, &session, "cmd-both");
    assert_eq!(allowed.status, 200);
    assert_eq!(
        allowed.json()["payload"]["settings"],
        json!({"display_name": ""})
    );
    assert!(
        !current_state(&rig.system.handle())
            .await
            .settings_file_rejected()
    );
    rig.shutdown().await;
}

fn assert_reset_commit_busy(error: CommandError) {
    match error {
        CommandError::Store(StoreTaskError::Store(store_error)) => {
            assert_eq!(store_error.kind(), StoreErrorKind::Busy);
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

fn assert_reset_accepted(reply: &CommandReply) {
    assert!(!reply.repeat);
    match &reply.outcome {
        CommandOutcome::Accepted { reply: boxed, .. } => match boxed.as_ref() {
            Reply::ServerSettingsSaved { display_name } => assert_eq!(display_name, ""),
            other => panic!("unexpected reply: {other:?}"),
        },
        other => panic!("unexpected outcome: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a50_b177_b182_e26_failed_reset_keeps_rejected_file_and_problem() {
    let home = TempHome::new("reset-fail");
    ensure_store_schema(&home);
    write_display_name_row(&home, BAD_RECORD);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let db_path = state_home::database_path(&home.path);
    let options = StoreOptions {
        busy_timeout: Duration::from_millis(100),
    };
    let mut system = start_system_with(&home, &identity, options);
    let handle = system.handle();
    let blocker = rusqlite::Connection::open(&db_path).expect("blocker");
    blocker
        .execute_batch("BEGIN IMMEDIATE")
        .expect("lock write");
    let error = wait_for(handle.reset_server_settings("cmd-fail"))
        .await
        .expect_err("reset commit fails");
    assert_reset_commit_busy(error);
    assert!(current_state(&handle).await.settings_file_rejected());
    assert!(system.store_handle().settings_file_rejected());
    let settings = read_server_settings(&system.store_handle())
        .await
        .expect("settings");
    assert_eq!(settings.display_name, "");
    assert_eq!(
        settings.problem.expect("problem").kind,
        SETTINGS_FILE_REJECTED
    );
    assert_eq!(stored_display_name_row(&home).as_deref(), Some(BAD_RECORD));
    blocker.execute_batch("ROLLBACK").expect("unlock");
    drop(blocker);
    let reply = wait_for(handle.reset_server_settings("cmd-fail"))
        .await
        .expect("reset retry");
    assert_reset_accepted(&reply);
    assert!(!current_state(&handle).await.settings_file_rejected());
    assert!(!system.store_handle().settings_file_rejected());
    assert!(
        read_server_settings(&system.store_handle())
            .await
            .expect("settings")
            .problem
            .is_none()
    );
    system.shutdown().await;
}

fn assert_reset_response(response: &Response) -> Value {
    assert_eq!(response.status, 200);
    let envelope = response.json();
    assert_eq!(envelope["name"], SERVER_SETTINGS_RESET);
    assert_eq!(envelope["payload"]["settings"], json!({"display_name": ""}));
    assert!(envelope["payload"]["settings"].get("problem").is_none());
    assert!(!envelope.to_string().contains(BAD_RECORD));
    envelope
}

fn assert_reset_log_line(line: &str) {
    let log: Value = serde_json::from_str(line).expect("reset log json");
    assert_eq!(log["event"], RESET_LOG_EVENT);
    assert!(!line.contains(BAD_RECORD));
}

fn assert_one_reset_log(reset_line: &str, output: common::ProcessOutput) {
    let mut lines = vec![reset_line.to_string()];
    lines.extend(output.stderr);
    let logs = parse_logs(&lines);
    assert_eq!(
        logs.iter()
            .filter(|entry| entry["event"] == RESET_LOG_EVENT)
            .count(),
        1
    );
}

#[test]
fn a50_b181_b183_b188_e25_reset_success_log_repeat_and_restart() {
    let home = TempHome::new("reset-http");
    ensure_store_schema(&home);
    write_display_name_row(&home, BAD_RECORD);
    let (process, port, startup_token) = spawn_reset_server(&home);
    let session = http_session(port, &startup_token);
    let first = send_reset(port, &session, "cmd-reset");
    let first_json = assert_reset_response(&first);
    let reset_line = process.wait_for_stderr_line(RESET_LOG_EVENT, WAIT_TIMEOUT);
    assert_reset_log_line(&reset_line);
    let saved = save_name(port, &session, "cmd-save", OTHER_NAME);
    assert_eq!(saved.status, 200);
    assert_eq!(card_name(port), OTHER_NAME);
    let repeat = send_reset(port, &session, "cmd-reset");
    assert_eq!(repeat.status, 200);
    assert_eq!(repeat.json(), first_json);
    assert_eq!(card_name(port), OTHER_NAME);
    assert_one_reset_log(&reset_line, process.finish());

    let (process, port, startup_token) = spawn_reset_server(&home);
    let session = http_session(port, &startup_token);
    assert_eq!(card_name(port), OTHER_NAME);
    let repeat_after = send_reset(port, &session, "cmd-reset");
    assert_eq!(repeat_after.status, 200);
    assert_eq!(repeat_after.json(), first_json);
    assert_eq!(card_name(port), OTHER_NAME);
    let new_id = send_reset(port, &session, "cmd-new");
    assert_conflict_reason(&new_id, SETTINGS_FILE_NOT_REJECTED);
    let new_id_again = send_reset(port, &session, "cmd-new");
    assert_conflict_reason(&new_id_again, SETTINGS_FILE_NOT_REJECTED);
    assert_eq!(new_id_again.json(), new_id.json());
    assert_eq!(card_name(port), OTHER_NAME);
    let _ = process.finish();
}

fn events_stream_position(events: &[raktar_store::StoredEvent]) -> u64 {
    events
        .iter()
        .filter_map(|event| u64::try_from(event.stream_position).ok())
        .max()
        .unwrap_or(0)
}

fn append_setting_event(
    home: &TempHome,
    event_type: &str,
    stream_position: u64,
    payload: MessageValue,
) {
    let event = Event {
        event_sequence: 0,
        event_id: format!("evt-append-{stream_position}"),
        command_id: Some(format!("cmd-append-{stream_position}")),
        stream: "environment:seed".to_string(),
        stream_position,
        event_type: event_type.to_string(),
        occurred_at: "2027-01-01T00:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload,
    };
    let schema_version = i64::try_from(VALUE_VERSION).expect("value version");
    let request = CommitRequest {
        command_id: format!("cmd-append-{stream_position}"),
        target_kind: TargetKind::Project,
        target: "seed".to_string(),
        target_stream: "environment:seed".to_string(),
        command_name: "seed".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: vec![NewEvent {
            event_id: event.event_id.clone(),
            stream: event.stream.clone(),
            stream_position: i64::try_from(event.stream_position).expect("position fits"),
            event_type: event.event_type.clone(),
            occurred_at: 1,
            run_id: None,
            turn_step_id: None,
            payload: to_text(&event).expect("encode event"),
            schema_version,
        }],
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
    };
    let mut store = Store::open(state_home::database_path(&home.path)).expect("store");
    store.commit(request).expect("append setting event");
}

#[derive(Debug, PartialEq, Eq)]
struct EventSignature {
    seq: i64,
    event_id: String,
    stream_position: u64,
    event_type: String,
}

#[derive(Debug, PartialEq, Eq)]
struct OldEventSnapshot {
    old_len: usize,
    old_signatures: Vec<EventSignature>,
    base: u64,
}

fn event_signatures(events: &[raktar_store::StoredEvent]) -> Vec<EventSignature> {
    events
        .iter()
        .map(|event| EventSignature {
            seq: event.seq,
            event_id: event.event_id.clone(),
            stream_position: u64::try_from(event.stream_position).expect("position fits"),
            event_type: event.event_type.clone(),
        })
        .collect()
}

fn default_agent_settings() -> LocalAgentSettings {
    LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: "agent".to_string(),
        arguments: Vec::new(),
        environment: Vec::new(),
    }
}

fn assert_a52_binding_and_project(state: &DecisionState) {
    assert!(
        state
            .saved_binding_rules()
            .iter()
            .any(|saved| saved.chord == "primary+m")
    );
    assert!(state.project("project-1").is_some());
}

async fn assert_a52_default_settings(system: &CommandSystem) {
    let settings = read_server_settings(&system.store_handle())
        .await
        .expect("settings");
    assert_eq!(settings.display_name, "");
    assert!(settings.problem.is_none());
    assert!(
        read_local_agent_settings(&system.store_handle())
            .await
            .expect("agent settings")
            .is_empty()
    );
}

async fn assert_a52_binding_rows(system: &CommandSystem) {
    let bindings = read_keyboard_bindings(&system.store_handle())
        .await
        .expect("bindings");
    assert!(
        bindings
            .effective
            .iter()
            .any(|binding| binding.chord == "primary+m")
    );
}

async fn seed_a52_saved_state(home: &TempHome, identity: &str) {
    let project_root = home.path.join("project-root");
    std::fs::create_dir_all(&project_root).expect("project root");
    let project_root_text = project_root.to_string_lossy().into_owned();
    let mut system = start_system(home, identity);
    let handle = system.handle();
    let saved = wait_for(handle.save_server_settings("cmd-name", Some(SAVED_NAME)))
        .await
        .expect("save name");
    assert!(matches!(saved.outcome, CommandOutcome::Accepted { .. }));
    let agent = wait_for(handle.save_local_agent_settings("cmd-agent", default_agent_settings()))
        .await
        .expect("save agent");
    assert!(matches!(agent, SettingsSaveOutcome::Saved(_)));
    let rule = BindingRule {
        action: "new_thread".to_string(),
        chord: "primary+m".to_string(),
        condition: Some("terminal_not_focused".to_string()),
    };
    let binding = wait_for(handle.save_keyboard_binding("cmd-bind", rule, None))
        .await
        .expect("save binding");
    assert!(matches!(binding.outcome, CommandOutcome::Accepted { .. }));
    let project =
        wait_for(handle.create_project("cmd-proj", "project-1", "Work", &project_root_text, false))
            .await
            .expect("create project");
    assert!(matches!(project.outcome, CommandOutcome::Accepted { .. }));
    system.shutdown().await;
}

fn old_event_snapshot(home: &TempHome) -> OldEventSnapshot {
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let events = store.read_events(&EventFilter::default()).expect("events");
    let base = events_stream_position(&events);
    OldEventSnapshot {
        old_len: events.len(),
        old_signatures: event_signatures(&events),
        base,
    }
}

fn bad_display_payload(name: &str) -> MessageValue {
    MessageValue::Record(vec![(
        DISPLAY_NAME_KEY.to_string(),
        MessageValue::Text(name.to_string()),
    )])
}

fn append_a52_bad_tail(home: &TempHome, base: u64, too_long: &str) {
    let unknown_type = format!("{}future_value", raktar_core::SETTING_EVENT_PREFIX);
    append_setting_event(
        home,
        &unknown_type,
        base + 1,
        MessageValue::Record(Vec::new()),
    );
    append_setting_event(
        home,
        DISPLAY_NAME_SET_EVENT,
        base + 2,
        bad_display_payload(too_long),
    );
    write_display_name_row(home, &display_name_record(too_long));
}

async fn reset_a52_rejected_home(home: &TempHome, identity: &str) -> u64 {
    seed_a52_saved_state(home, identity).await;
    let snapshot = old_event_snapshot(home);
    let too_long = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    append_a52_bad_tail(home, snapshot.base, &too_long);
    let mut system = start_system(home, identity);
    assert!(
        current_state(&system.handle())
            .await
            .settings_file_rejected()
    );
    let reset = wait_for(system.handle().reset_server_settings("cmd-reset"))
        .await
        .expect("reset");
    assert!(matches!(reset.outcome, CommandOutcome::Accepted { .. }));
    system.shutdown().await;
    snapshot.base
}

fn assert_a52_reset_events(home: &TempHome, old: &OldEventSnapshot) {
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let events = store.read_events(&EventFilter::default()).expect("events");
    assert_eq!(event_signatures(&events[..old.old_len]), old.old_signatures);
    assert_eq!(events.len(), old.old_len + 3);
    let reset_event = events.last().expect("reset event");
    assert_eq!(reset_event.event_type, SETTINGS_FILE_RESET_EVENT);
}

fn latest_stream_position(home: &TempHome) -> u64 {
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    events_stream_position(&store.read_events(&EventFilter::default()).expect("events"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a52_b177_b178_b179_b180_reset_keeps_old_events_and_keeps_other_data() {
    let home = TempHome::new("reset-events-keep");
    ensure_store_schema(&home);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    seed_a52_saved_state(&home, &identity).await;
    let snapshot = old_event_snapshot(&home);
    let too_long = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    append_a52_bad_tail(&home, snapshot.base, &too_long);
    let mut system = start_system(&home, &identity);
    let handle = system.handle();
    let rejected = current_state(&handle).await;
    assert!(rejected.settings_file_rejected());
    assert_eq!(rejected.display_name(), None);
    assert_a52_binding_and_project(&rejected);
    let reset = wait_for(handle.reset_server_settings("cmd-reset"))
        .await
        .expect("reset");
    assert!(matches!(reset.outcome, CommandOutcome::Accepted { .. }));
    let state = current_state(&handle).await;
    assert!(!state.settings_file_rejected());
    assert_eq!(state.display_name(), None);
    assert_a52_binding_and_project(&state);
    assert_a52_reset_events(&home, &snapshot);
    assert_eq!(stored_display_name_row(&home), None);
    assert_a52_default_settings(&system).await;
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a52_b180_reset_restart_uses_defaults_and_counts_later_settings() {
    let home = TempHome::new("reset-events-restart");
    ensure_store_schema(&home);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let base = reset_a52_rejected_home(&home, &identity).await;
    let mut system = start_system(&home, &identity);
    let handle = system.handle();
    let state = current_state(&handle).await;
    assert!(!state.settings_file_rejected());
    assert_eq!(state.display_name(), None);
    assert_eq!(state.environment_stream_position(), base + 3);
    assert_a52_binding_and_project(&state);
    assert_a52_binding_rows(&system).await;
    assert_a52_default_settings(&system).await;
    let saved_after = wait_for(handle.save_server_settings("cmd-after", Some(OTHER_NAME)))
        .await
        .expect("save after reset");
    assert!(matches!(
        saved_after.outcome,
        CommandOutcome::Accepted { .. }
    ));
    system.shutdown().await;

    let mut system = start_system(&home, &identity);
    let state = current_state(&system.handle()).await;
    assert!(!state.settings_file_rejected());
    assert_eq!(state.display_name(), Some(OTHER_NAME));
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a52_b160_b177_b180_reset_drops_manual_repair_and_counts_bad_last_event() {
    let home = TempHome::new("reset-events-repair");
    ensure_store_schema(&home);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    reset_a52_rejected_home(&home, &identity).await;
    let mut system = start_system(&home, &identity);
    let saved = wait_for(
        system
            .handle()
            .save_server_settings("cmd-after", Some(OTHER_NAME)),
    )
    .await
    .expect("save after reset");
    assert!(matches!(saved.outcome, CommandOutcome::Accepted { .. }));
    system.shutdown().await;
    let too_long = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let base = latest_stream_position(&home);
    append_setting_event(
        &home,
        DISPLAY_NAME_SET_EVENT,
        base + 1,
        bad_display_payload(&too_long),
    );
    let mut system = start_system(&home, &identity);
    assert!(
        current_state(&system.handle())
            .await
            .settings_file_rejected()
    );
    write_display_name_row(&home, &display_name_record("Repaired Name"));
    let reset = wait_for(system.handle().reset_server_settings("cmd-reset-2"))
        .await
        .expect("reset after manual repair");
    assert!(matches!(reset.outcome, CommandOutcome::Accepted { .. }));
    system.shutdown().await;
    let mut system = start_system(&home, &identity);
    let state = current_state(&system.handle()).await;
    assert!(!state.settings_file_rejected());
    assert_eq!(state.display_name(), None);
    assert_eq!(stored_display_name_row(&home), None);
    assert!(
        read_server_settings(&system.store_handle())
            .await
            .expect("settings")
            .problem
            .is_none()
    );
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e26_b181_b7_ready_check_uses_saved_executable_after_reset() {
    let home = TempHome::new("reset-ready-check");
    ensure_store_schema(&home);
    write_display_name_row(&home, BAD_RECORD);
    let clock = ready_check_support::AdvanceClock::new();
    let config = ready_check_support::base_config(clock.clone());
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start_with_follow_up(
        store,
        identity,
        ready_check_support::follow_up(clock.clone()),
    )
    .expect("command system");
    let handle = system.start_ready_check(config);
    let rig = ready_check_support::ReadyRig {
        home,
        system,
        clock,
        handle,
    };
    ready_check_support::wait_initial_record(&rig).await;
    let reset = wait_for(rig.system.handle().reset_server_settings("cmd-reset"))
        .await
        .expect("reset");
    assert!(matches!(reset.outcome, CommandOutcome::Accepted { .. }));
    let binary = ready_check_support::fake_agent_path();
    let settings = ready_check_support::agent_settings(&binary, &["--models", "a=Alpha"]);
    ready_check_support::save_agent(&rig, "cmd-agent", settings).await;
    let record = ready_check_support::wait_ready(&rig).await;
    assert!(record.models.iter().any(|model| model.id == "a"));
    ready_check_support::stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b178_b180_reset_restart_keeps_saved_provider_record() {
    let home = TempHome::new("reset-provider-record");
    ensure_store_schema(&home);
    write_display_name_row(&home, BAD_RECORD);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let mut system = start_system(&home, &identity);
    let input = RecordProviderCheck {
        command_id: "cmd-check".to_string(),
        event_id: "evt-check".to_string(),
        stream: String::new(),
        occurred_at: "2027-01-01T00:00:00Z".to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: "2027-01-01T00:00:00Z".to_string(),
        result: ProviderCheckResult::NotConfigured,
    };
    let record = wait_for(system.handle().record_provider_check(input))
        .await
        .expect("provider check");
    let reset = wait_for(system.handle().reset_server_settings("cmd-reset"))
        .await
        .expect("reset");
    assert!(matches!(reset.outcome, CommandOutcome::Accepted { .. }));
    let state = current_state(&system.handle()).await;
    assert_eq!(state.provider_record(LOCAL_PROVIDER_ID), Some(&record));
    system.shutdown().await;
    let mut system = start_system(&home, &identity);
    let state = current_state(&system.handle()).await;
    assert!(!state.settings_file_rejected());
    assert_eq!(state.provider_record(LOCAL_PROVIDER_ID), Some(&record));
    system.shutdown().await;
}
