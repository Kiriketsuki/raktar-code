mod common;

use std::time::{Duration, Instant};

use common::http::{envelope, request, send_command, start_session};
use common::{
    TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port, spawn_ready_with_token, unique_secret,
};
use raktar_core::{
    ACP_DRIVER_NAME, DISPLAY_NAME_KEY, DISPLAY_NAME_SET_EVENT, ENVIRONMENT_SETTING_KIND,
    LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, PROVIDER_DRIVER_MAX_CHARS,
};
use raktar_messages::{
    Event, LocalAgentEnvironmentVariable, LocalAgentSettings, VALUE_VERSION, Value as MessageValue,
    read as read_message, record_field, to_text, write as write_message,
};
use raktar_store::{CommandStatus, CommitRequest, NewEvent, ReadModelChange, Store, TargetKind};
use raktar_wire::{PROVIDER_RECORD_READ, SERVER_SETTINGS_SAVE, SETTINGS_FILE_REJECTED};
use serde_json::{Value, json};

const HOST: &str = "127.0.0.1";
const CARD_PATH: &str = "/v1/environment/card";
const PROVIDER_RECORDS_PATH: &str = "/v1/providers/records";
const SAVED_NAME: &str = "Work Desk";
const UPDATED_NAME: &str = "Updated Desk";
const WARNING_EVENT: &str = "settings_file_rejected";
const SECOND_PROVIDER_ID: &str = "extra-provider";
const UNKNOWN_DRIVER_NAME: &str = "future_proto-2";
const BAD_SOURCE_VALUE: &str = "remote-cloud";
const BAD_DISTRIBUTION_VALUE: &str = "pip-pkg";
const BAD_EXECUTABLE_NUMBER: i64 = 42;
const POLL_DELAY: Duration = Duration::from_millis(25);
const BUSY_TIMEOUT: Duration = Duration::from_secs(10);
const PROVIDER_DRIVER_MIGRATION_MARKER: &str = "provider-driver-default-v1";
const UPSERT_ROW: &str = "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text";
const SELECT_ROW: &str = "SELECT record_text FROM read_models WHERE kind = ?1 AND \"key\" = ?2";

fn spawn_server(home: &TempHome) -> (common::ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret("driver-validation-secret");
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

fn card_name(port: u16) -> String {
    let response = request(port, "GET", CARD_PATH, &[], None);
    assert_eq!(response.status, 200);
    response.json()["payload"]["display_name"]
        .as_str()
        .expect("display name")
        .to_string()
}

fn read_provider_records(port: u16, session: &str) -> Vec<Value> {
    let body = envelope(
        "command",
        Some("cmd-read-providers"),
        PROVIDER_RECORD_READ,
        json!({}),
    );
    let auth = format!("Bearer {session}");
    let response = request(
        port,
        "POST",
        PROVIDER_RECORDS_PATH,
        &[
            ("Content-Type", "application/json"),
            ("Authorization", auth.as_str()),
        ],
        Some(&body),
    );
    assert_eq!(response.status, 200);
    response.json()["payload"]["provider_records"]
        .as_array()
        .expect("provider_records array")
        .clone()
}

fn wait_provider_record(
    port: u16,
    session: &str,
    provider_id: &str,
    expected_status: &str,
) -> Value {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let records = read_provider_records(port, session);
        if let Some(record) = records
            .into_iter()
            .find(|entry| entry["provider_id"] == provider_id && entry["status"] == expected_status)
        {
            return record;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for provider {provider_id} to reach status {expected_status}"
        );
        std::thread::sleep(POLL_DELAY);
    }
}

fn raw_connection(home: &TempHome) -> rusqlite::Connection {
    let path = raktar_server::state_home::database_path(&home.path);
    let connection = rusqlite::Connection::open(path).expect("open raw database");
    connection.busy_timeout(BUSY_TIMEOUT).expect("busy timeout");
    connection
}

fn ensure_schema(home: &TempHome) {
    let path = raktar_server::state_home::database_path(&home.path);
    drop(Store::open(path).expect("open store schema"));
}

fn seed_row(home: &TempHome, kind: &str, key: &str, record_text: &str) {
    raw_connection(home)
        .execute(UPSERT_ROW, rusqlite::params![kind, key, record_text])
        .expect("seed read model row");
}

fn stored_row(home: &TempHome, kind: &str, key: &str) -> String {
    raw_connection(home)
        .query_row(SELECT_ROW, rusqlite::params![kind, key], |row| row.get(0))
        .expect("read stored row")
}

fn encode_record(fields: Vec<(&str, MessageValue)>) -> String {
    let pairs = fields
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect();
    write_message(&MessageValue::Record(pairs), VALUE_VERSION).expect("encode record")
}

fn display_name_event(name: &str) -> Event {
    let payload = MessageValue::Record(vec![(
        DISPLAY_NAME_KEY.to_string(),
        MessageValue::Text(name.to_string()),
    )]);
    Event {
        event_sequence: 0,
        event_id: "evt-seed-display-name".to_string(),
        command_id: Some("cmd-seed-display-name".to_string()),
        stream: "environment:settings".to_string(),
        stream_position: 1,
        event_type: DISPLAY_NAME_SET_EVENT.to_string(),
        occurred_at: "2026-12-25T00:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload,
    }
}

fn seed_good_display_name(home: &TempHome) {
    let event = display_name_event(SAVED_NAME);
    let record = encode_record(vec![(
        DISPLAY_NAME_KEY,
        MessageValue::Text(SAVED_NAME.to_string()),
    )]);
    let request = CommitRequest {
        command_id: "cmd-seed-display-name".to_string(),
        target_kind: TargetKind::Project,
        target: "environment".to_string(),
        target_stream: "environment:settings".to_string(),
        command_name: "seed".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: vec![NewEvent {
            event_id: event.event_id.clone(),
            stream: event.stream.clone(),
            stream_position: 1,
            event_type: event.event_type.clone(),
            occurred_at: 1,
            run_id: None,
            turn_step_id: None,
            payload: to_text(&event).expect("encode display name event"),
            schema_version: i64::try_from(VALUE_VERSION).expect("value version"),
        }],
        read_model_changes: vec![ReadModelChange::Put {
            kind: ENVIRONMENT_SETTING_KIND.to_string(),
            key: DISPLAY_NAME_KEY.to_string(),
            record_text: record,
            thread_id: None,
            place: None,
        }],
        queued_actions: Vec::new(),
    };
    let mut store =
        Store::open(raktar_server::state_home::database_path(&home.path)).expect("open seed store");
    store.commit(request).expect("commit display name seed");
}

fn assert_file_rejected_and_kept(home: &TempHome, provider_id: &str, expected_row: &str) {
    let (process, port, startup_token) = spawn_server(home);
    let warning = process.wait_for_stderr_line(WARNING_EVENT, WAIT_TIMEOUT);
    let parsed: Value = serde_json::from_str(&warning).expect("warning JSON");
    assert_eq!(parsed["error_tag"], SETTINGS_FILE_REJECTED);
    assert_ne!(card_name(port), SAVED_NAME);
    let session = http_session(port, &startup_token);
    let save = send_command(
        port,
        &session,
        "cmd-rejected-save",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": UPDATED_NAME}),
    );
    assert_eq!(save.status, 409);
    assert_eq!(
        save.json()["payload"]["details"]["reason"],
        SETTINGS_FILE_REJECTED
    );
    assert_eq!(
        stored_row(home, LOCAL_AGENT_SETTINGS_KIND, provider_id),
        expected_row
    );
    let _ = process.finish();
}

#[test]
fn a46_b159_b160_b167_missing_driver_rejects_file_and_keeps_row() {
    let home = TempHome::new("drv-663-missing");
    ensure_schema(&home);
    seed_good_display_name(&home);
    let (first_process, first_port, _first_token) = spawn_server(&home);
    assert_eq!(card_name(first_port), SAVED_NAME);
    let _ = first_process.finish();
    let row = encode_record(vec![
        ("enabled", MessageValue::Bool(true)),
        ("executable", MessageValue::Text("agent".to_string())),
    ]);
    seed_row(&home, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, &row);
    assert_file_rejected_and_kept(&home, LOCAL_PROVIDER_ID, &row);
}

#[test]
fn a46_a48_b152_b153_b159_b160_b166_driver_length_64_vs_65_units() {
    let driver_64 = format!("a{}", "b".repeat(PROVIDER_DRIVER_MAX_CHARS - 1));
    let padded_64 = format!("  {driver_64}  ");
    let home_ok = TempHome::new("drv-663-len-64");
    ensure_schema(&home_ok);
    seed_good_display_name(&home_ok);
    let ok_row = encode_record(vec![("driver", MessageValue::Text(padded_64))]);
    seed_row(
        &home_ok,
        LOCAL_AGENT_SETTINGS_KIND,
        LOCAL_PROVIDER_ID,
        &ok_row,
    );
    let (process, port, startup_token) = spawn_server(&home_ok);
    assert_eq!(card_name(port), SAVED_NAME);
    let session = http_session(port, &startup_token);
    let record = wait_provider_record(port, &session, LOCAL_PROVIDER_ID, "error");
    assert_eq!(record["found"], false);
    let message = record["message"].as_str().expect("error message");
    assert!(message.contains(&driver_64), "message was: {message}");
    let _ = process.finish();

    let driver_65 = format!("a{}", "b".repeat(PROVIDER_DRIVER_MAX_CHARS));
    let home_bad = TempHome::new("drv-663-len-65");
    ensure_schema(&home_bad);
    seed_good_display_name(&home_bad);
    let bad_row = encode_record(vec![("driver", MessageValue::Text(driver_65))]);
    seed_row(
        &home_bad,
        LOCAL_AGENT_SETTINGS_KIND,
        LOCAL_PROVIDER_ID,
        &bad_row,
    );
    assert_file_rejected_and_kept(&home_bad, LOCAL_PROVIDER_ID, &bad_row);
}

#[test]
fn a46_b152_b153_b159_b160_b166_invalid_driver_characters_reject_file_and_keep_row() {
    let cases = [
        ("digit", "1acp"),
        ("underscore", "_acp"),
        ("hyphen", "-acp"),
        ("space", "acp bad"),
        ("slash", "acp/1"),
        ("blank", "   "),
    ];
    for (label, bad_driver) in cases {
        let home = TempHome::new(&format!("drv-663-char-{label}"));
        ensure_schema(&home);
        seed_good_display_name(&home);
        let row = encode_record(vec![("driver", MessageValue::Text(bad_driver.to_string()))]);
        seed_row(&home, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, &row);
        assert_file_rejected_and_kept(&home, LOCAL_PROVIDER_ID, &row);
    }
}

#[test]
fn a46_b152_b153_b159_b160_b166_blank_accent_color_rejects_file_and_keeps_row() {
    let home_bad = TempHome::new("drv-663-blank-accent");
    ensure_schema(&home_bad);
    seed_good_display_name(&home_bad);
    let bad_row = encode_record(vec![
        ("driver", MessageValue::Text(ACP_DRIVER_NAME.to_string())),
        (
            "accent_color",
            MessageValue::Text(" \t\u{00A0} ".to_string()),
        ),
    ]);
    seed_row(
        &home_bad,
        LOCAL_AGENT_SETTINGS_KIND,
        LOCAL_PROVIDER_ID,
        &bad_row,
    );
    assert_file_rejected_and_kept(&home_bad, LOCAL_PROVIDER_ID, &bad_row);

    let home_ok = TempHome::new("drv-663-good-accent");
    ensure_schema(&home_ok);
    seed_good_display_name(&home_ok);
    let ok_row = encode_record(vec![
        ("driver", MessageValue::Text(ACP_DRIVER_NAME.to_string())),
        (
            "accent_color",
            MessageValue::Text("  #224466  ".to_string()),
        ),
    ]);
    seed_row(
        &home_ok,
        LOCAL_AGENT_SETTINGS_KIND,
        LOCAL_PROVIDER_ID,
        &ok_row,
    );
    let (process, port, startup_token) = spawn_server(&home_ok);
    assert_eq!(card_name(port), SAVED_NAME);
    let session = http_session(port, &startup_token);
    let save = send_command(
        port,
        &session,
        "cmd-ok-save",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": UPDATED_NAME}),
    );
    assert_eq!(save.status, 200);
    let _ = process.finish();
}

fn assert_bad_config_marks_only_provider_unavailable(
    home_label: &str,
    bad_row: &str,
    expected_terms: &[&str],
) {
    let home = TempHome::new(home_label);
    ensure_schema(&home);
    seed_good_display_name(&home);
    let good_local = encode_record(vec![(
        "driver",
        MessageValue::Text(ACP_DRIVER_NAME.to_string()),
    )]);
    seed_row(
        &home,
        LOCAL_AGENT_SETTINGS_KIND,
        LOCAL_PROVIDER_ID,
        &good_local,
    );
    seed_row(
        &home,
        LOCAL_AGENT_SETTINGS_KIND,
        SECOND_PROVIDER_ID,
        bad_row,
    );
    let (process, port, startup_token) = spawn_server(&home);
    assert_eq!(card_name(port), SAVED_NAME);
    let session = http_session(port, &startup_token);
    let bad_record = wait_provider_record(port, &session, SECOND_PROVIDER_ID, "error");
    assert_eq!(bad_record["found"], false);
    let message = bad_record["message"].as_str().expect("error message");
    for term in expected_terms {
        assert!(
            message.contains(term),
            "expected {term:?} in provider error message: {message}"
        );
    }
    let local_record = wait_provider_record(port, &session, LOCAL_PROVIDER_ID, "warning");
    assert_eq!(local_record["status"], "warning");
    let save = send_command(
        port,
        &session,
        "cmd-save-after-bad-config",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": UPDATED_NAME}),
    );
    assert_eq!(save.status, 200);
    assert_eq!(card_name(port), UPDATED_NAME);
    let _ = process.finish();
}

#[test]
fn a48_b159_b170_bad_driver_configuration_marks_only_provider_unavailable() {
    let numeric_exec = encode_record(vec![
        ("driver", MessageValue::Text(ACP_DRIVER_NAME.to_string())),
        ("executable", MessageValue::I64(BAD_EXECUTABLE_NUMBER)),
    ]);
    assert_bad_config_marks_only_provider_unavailable(
        "drv-663-num-exec",
        &numeric_exec,
        &["executable", "42"],
    );

    let bad_source = encode_record(vec![
        ("driver", MessageValue::Text(ACP_DRIVER_NAME.to_string())),
        (
            "driver_config",
            MessageValue::Record(vec![(
                "source".to_string(),
                MessageValue::Text(BAD_SOURCE_VALUE.to_string()),
            )]),
        ),
    ]);
    assert_bad_config_marks_only_provider_unavailable(
        "drv-663-bad-src",
        &bad_source,
        &["source", BAD_SOURCE_VALUE],
    );

    let bad_dist = encode_record(vec![
        ("driver", MessageValue::Text(ACP_DRIVER_NAME.to_string())),
        (
            "driver_config",
            MessageValue::Record(vec![(
                "distribution_preference".to_string(),
                MessageValue::Text(BAD_DISTRIBUTION_VALUE.to_string()),
            )]),
        ),
    ]);
    assert_bad_config_marks_only_provider_unavailable(
        "drv-663-bad-dist",
        &bad_dist,
        &["distribution_preference", BAD_DISTRIBUTION_VALUE],
    );
}

#[test]
fn a48_b159_b170_local_provider_numeric_executable_marks_only_local_unavailable() {
    let home = TempHome::new("drv-663-local-num-exec");
    ensure_schema(&home);
    seed_good_display_name(&home);
    let numeric_exec = encode_record(vec![
        ("driver", MessageValue::Text(ACP_DRIVER_NAME.to_string())),
        ("executable", MessageValue::I64(BAD_EXECUTABLE_NUMBER)),
    ]);
    seed_row(
        &home,
        LOCAL_AGENT_SETTINGS_KIND,
        LOCAL_PROVIDER_ID,
        &numeric_exec,
    );
    let (process, port, startup_token) = spawn_server(&home);
    assert_eq!(card_name(port), SAVED_NAME);
    let session = http_session(port, &startup_token);
    let record = wait_provider_record(port, &session, LOCAL_PROVIDER_ID, "error");
    assert_eq!(record["found"], false);
    let message = record["message"].as_str().expect("error message");
    assert!(message.contains("executable"), "message was: {message}");
    assert!(message.contains("42"), "message was: {message}");
    let save = send_command(
        port,
        &session,
        "cmd-save-local-bad-exec",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": UPDATED_NAME}),
    );
    assert_eq!(save.status, 200);
    let _ = process.finish();
}

#[test]
fn a48_b170_unknown_driver_marks_only_provider_unavailable_and_names_driver() {
    let home = TempHome::new("drv-663-unknown-driver");
    ensure_schema(&home);
    seed_good_display_name(&home);
    let good_local = encode_record(vec![(
        "driver",
        MessageValue::Text(ACP_DRIVER_NAME.to_string()),
    )]);
    let unknown_driver = encode_record(vec![(
        "driver",
        MessageValue::Text(UNKNOWN_DRIVER_NAME.to_string()),
    )]);
    seed_row(
        &home,
        LOCAL_AGENT_SETTINGS_KIND,
        LOCAL_PROVIDER_ID,
        &good_local,
    );
    seed_row(
        &home,
        LOCAL_AGENT_SETTINGS_KIND,
        SECOND_PROVIDER_ID,
        &unknown_driver,
    );
    let (process, port, startup_token) = spawn_server(&home);
    assert_eq!(card_name(port), SAVED_NAME);
    let session = http_session(port, &startup_token);
    let bad_record = wait_provider_record(port, &session, SECOND_PROVIDER_ID, "error");
    assert_eq!(bad_record["found"], false);
    let message = bad_record["message"].as_str().expect("error message");
    assert!(
        message.contains(UNKNOWN_DRIVER_NAME),
        "expected driver name in message: {message}"
    );
    let local_record = wait_provider_record(port, &session, LOCAL_PROVIDER_ID, "warning");
    assert_eq!(local_record["status"], "warning");
    let save = send_command(
        port,
        &session,
        "cmd-save-after-unknown-driver",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": UPDATED_NAME}),
    );
    assert_eq!(save.status, 200);
    assert_eq!(card_name(port), UPDATED_NAME);
    let _ = process.finish();
}

fn sensitive_row(driver: &str, accent_color: &str, secret_value: &str) -> String {
    let env_entry = MessageValue::Record(vec![
        (
            "name".to_string(),
            MessageValue::Text("API_TOKEN".to_string()),
        ),
        (
            "value".to_string(),
            MessageValue::Text(secret_value.to_string()),
        ),
        ("sensitive".to_string(), MessageValue::Bool(true)),
        ("redacted".to_string(), MessageValue::Bool(false)),
    ]);
    encode_record(vec![
        ("driver", MessageValue::Text(driver.to_string())),
        ("accent_color", MessageValue::Text(accent_color.to_string())),
        ("enabled", MessageValue::Bool(true)),
        ("environment", MessageValue::List(vec![env_entry])),
    ])
}

#[test]
fn b199_b159_sensitive_migration_keeps_bad_driver_and_accent_color() {
    const MIGRATE_SECRET: &str = "migrate-secret-663-token";
    let home = TempHome::new("drv-663-migration-keep");
    ensure_schema(&home);
    seed_good_display_name(&home);
    let bad_row = sensitive_row("1bad", "   ", MIGRATE_SECRET);
    seed_row(
        &home,
        LOCAL_AGENT_SETTINGS_KIND,
        LOCAL_PROVIDER_ID,
        &bad_row,
    );
    let (process, port, _startup_token) = spawn_server(&home);
    let warning = process.wait_for_stderr_line(WARNING_EVENT, WAIT_TIMEOUT);
    let parsed: Value = serde_json::from_str(&warning).expect("warning JSON");
    assert_eq!(parsed["error_tag"], SETTINGS_FILE_REJECTED);
    assert_ne!(card_name(port), SAVED_NAME);
    let _ = process.finish();

    let after = stored_row(&home, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID);
    assert!(!after.contains(MIGRATE_SECRET));
    let decoded = read_message(&after).expect("decode migrated row");
    assert_eq!(
        record_field(&decoded.value, "driver").expect("driver field"),
        &MessageValue::Text("1bad".to_string())
    );
    assert_eq!(
        record_field(&decoded.value, "accent_color").expect("accent_color field"),
        &MessageValue::Text("   ".to_string())
    );
}

fn legacy_main_settings() -> LocalAgentSettings {
    LocalAgentSettings {
        enabled: true,
        display_name: Some("Legacy Agent".to_string()),
        executable: "legacy-agent".to_string(),
        arguments: vec!["--stdio".to_string()],
        environment: vec![LocalAgentEnvironmentVariable {
            name: "PLAIN_VAR".to_string(),
            value: "keep-value".to_string(),
            sensitive: false,
            redacted: false,
        }],
    }
}

fn assert_migrated_row_fields(home: &TempHome) -> String {
    let migrated = stored_row(home, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID);
    let decoded = read_message(&migrated).expect("decode migrated row");
    assert_eq!(
        record_field(&decoded.value, "driver").expect("driver field"),
        &MessageValue::Text(ACP_DRIVER_NAME.to_string())
    );
    assert_eq!(
        record_field(&decoded.value, "display_name").expect("display_name field"),
        &MessageValue::Text("Legacy Agent".to_string())
    );
    assert_eq!(
        record_field(&decoded.value, "executable").expect("executable field"),
        &MessageValue::Text("legacy-agent".to_string())
    );
    let store = Store::open(raktar_server::state_home::database_path(&home.path)).expect("store");
    assert!(
        store
            .data_migration_done(PROVIDER_DRIVER_MIGRATION_MARKER)
            .expect("marker check")
    );
    migrated
}

fn assert_migrated_extra_row(home: &TempHome) -> String {
    let extra_after = stored_row(home, LOCAL_AGENT_SETTINGS_KIND, SECOND_PROVIDER_ID);
    let extra_decoded = read_message(&extra_after).expect("decode extra row");
    assert_eq!(
        record_field(&extra_decoded.value, "driver").expect("extra driver"),
        &MessageValue::Text(ACP_DRIVER_NAME.to_string())
    );
    assert_eq!(
        record_field(&extra_decoded.value, "accent_color").expect("extra accent_color"),
        &MessageValue::Text("#336699".to_string())
    );
    assert_eq!(
        record_field(&extra_decoded.value, "unknown_future").expect("extra unknown field"),
        &MessageValue::Bool(true)
    );
    extra_after
}

#[test]
fn b167_upgrade_from_main_row_adds_driver_once_and_keeps_other_fields() {
    let home = TempHome::new("drv-663-upgrade-main");
    ensure_schema(&home);
    seed_good_display_name(&home);
    let legacy_row = to_text(&legacy_main_settings()).expect("encode main-format settings");
    let extra_row = encode_record(vec![
        ("enabled", MessageValue::Bool(true)),
        ("accent_color", MessageValue::Text("#336699".to_string())),
        ("unknown_future", MessageValue::Bool(true)),
    ]);
    seed_row(
        &home,
        LOCAL_AGENT_SETTINGS_KIND,
        LOCAL_PROVIDER_ID,
        &legacy_row,
    );
    seed_row(
        &home,
        LOCAL_AGENT_SETTINGS_KIND,
        SECOND_PROVIDER_ID,
        &extra_row,
    );
    let (first, port, token) = spawn_server(&home);
    assert_eq!(card_name(port), SAVED_NAME);
    let session = http_session(port, &token);
    let save = send_command(
        port,
        &session,
        "cmd-upgrade-save",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": UPDATED_NAME}),
    );
    assert_eq!(save.status, 200);
    let _ = first.finish();
    let after_first = assert_migrated_row_fields(&home);
    let extra_after = assert_migrated_extra_row(&home);
    let (second, second_port, _second_token) = spawn_server(&home);
    assert_eq!(card_name(second_port), UPDATED_NAME);
    let _ = second.finish();
    assert_eq!(
        stored_row(&home, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID),
        after_first
    );
    assert_eq!(
        stored_row(&home, LOCAL_AGENT_SETTINGS_KIND, SECOND_PROVIDER_ID),
        extra_after
    );
}
