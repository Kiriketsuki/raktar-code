mod common;

use std::time::Duration;

use common::TempHome;
use raktar_core::{
    ACP_DRIVER_NAME, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, PROVIDER_RECORD_KIND,
    decode_local_agent_settings, decode_stored_provider_record, encode_local_agent_settings_record,
};
use raktar_messages::{
    LocalAgentEnvironmentVariable, LocalAgentSettings, ProviderRecord, ProviderStatus,
    SignInStatus, ToValue, VALUE_VERSION, Value, to_text, write,
};
use raktar_server::command_task::{CommandSystem, SettingsSaveOutcome};
use raktar_server::environment_parts::{local_agent_settings, provider_records};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_store::Store;

const UPSERT_ROW: &str = "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text";
const SELECT_ROW: &str = "SELECT record_text FROM read_models WHERE kind = ?1 AND \"key\" = ?2";

fn raw_connection(home: &TempHome) -> rusqlite::Connection {
    let path = state_home::database_path(&home.path);
    let connection = rusqlite::Connection::open(path).expect("open raw database");
    connection
        .busy_timeout(Duration::from_secs(10))
        .expect("busy timeout");
    connection
}

fn ensure_schema(home: &TempHome) {
    drop(Store::open(state_home::database_path(&home.path)).expect("schema"));
}

fn seed_row(home: &TempHome, kind: &str, key: &str, record_text: &str) {
    let connection = raw_connection(home);
    connection
        .execute(UPSERT_ROW, rusqlite::params![kind, key, record_text])
        .expect("seed row");
}

fn stored_row(home: &TempHome, kind: &str, key: &str) -> String {
    raw_connection(home)
        .query_row(SELECT_ROW, rusqlite::params![kind, key], |row| row.get(0))
        .expect("stored row")
}

async fn start_system(home: &TempHome) -> CommandSystem {
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    CommandSystem::start(store, identity).expect("command system")
}

fn good_provider_record() -> ProviderRecord {
    ProviderRecord {
        status: ProviderStatus::Ready,
        found: true,
        version: Some("1.0.0".to_string()),
        sign_in_status: SignInStatus::Unknown,
        message: None,
        checked_at: "2027-01-01T00:00:00Z".to_string(),
        models: vec![raktar_core::default_model_entry()],
        permission_modes: Vec::new(),
    }
}

fn good_settings() -> LocalAgentSettings {
    LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: "  agent  ".to_string(),
        arguments: vec!["--models".to_string(), "a=Alpha".to_string()],
        environment: vec![LocalAgentEnvironmentVariable {
            name: "PLAIN".to_string(),
            value: "value".to_string(),
            sensitive: false,
            redacted: false,
        }],
    }
}

fn named_settings(display_name: Option<&str>) -> LocalAgentSettings {
    let mut settings = good_settings();
    settings.display_name = display_name.map(str::to_string);
    settings
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a19_e8_bad_provider_record_row_does_not_reject_settings_file() {
    let home = TempHome::new("settings-provider-bad-record");
    ensure_schema(&home);
    let bad_record = "rkm1 1 broken";
    seed_row(&home, PROVIDER_RECORD_KIND, LOCAL_PROVIDER_ID, bad_record);
    let good_settings_text =
        encode_local_agent_settings_record(&good_settings()).expect("encode settings");
    seed_row(
        &home,
        LOCAL_AGENT_SETTINGS_KIND,
        LOCAL_PROVIDER_ID,
        &good_settings_text,
    );
    let mut system = start_system(&home).await;
    let state = system.handle().decision_state().await.expect("state");
    assert!(!state.settings_file_rejected());
    assert_eq!(
        stored_row(&home, PROVIDER_RECORD_KIND, LOCAL_PROVIDER_ID),
        bad_record
    );
    let settings = local_agent_settings(&system.store_handle())
        .await
        .expect("settings");
    assert_eq!(settings.len(), 1);
    assert_eq!(settings[0].executable, "agent");
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a46_e11_bad_local_agent_settings_row_rejects_file_and_keeps_row() {
    let home = TempHome::new("settings-provider-bad-env");
    ensure_schema(&home);
    let good_provider = to_text(&good_provider_record()).expect("encode provider");
    seed_row(
        &home,
        PROVIDER_RECORD_KIND,
        LOCAL_PROVIDER_ID,
        &good_provider,
    );
    let mut bad_settings = good_settings();
    bad_settings.environment[0].name = "1BAD".to_string();
    let bad_text = encode_local_agent_settings_record(&bad_settings).expect("encode settings");
    seed_row(
        &home,
        LOCAL_AGENT_SETTINGS_KIND,
        LOCAL_PROVIDER_ID,
        &bad_text,
    );
    let mut system = start_system(&home).await;
    let state = system.handle().decision_state().await.expect("state");
    assert!(state.settings_file_rejected());
    assert_eq!(
        stored_row(&home, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID),
        bad_text
    );
    assert!(
        provider_records(&system.store_handle())
            .await
            .expect("records")
            .is_empty()
    );
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a48_b168_absent_flags_take_defaults_and_unknown_fields_are_ignored() {
    let home = TempHome::new("settings-provider-defaults");
    ensure_schema(&home);
    let record_value = Value::Record(vec![
        (
            "driver".to_string(),
            Value::Text(ACP_DRIVER_NAME.to_string()),
        ),
        (
            "executable".to_string(),
            Value::Text("  agent  ".to_string()),
        ),
        ("unknown_setting".to_string(), Value::Bool(true)),
        (
            "environment".to_string(),
            Value::List(vec![Value::Record(vec![(
                "name".to_string(),
                Value::Text("TOKEN".to_string()),
            )])]),
        ),
    ]);
    let settings_text = write(&record_value, VALUE_VERSION).expect("encode settings");
    seed_row(
        &home,
        LOCAL_AGENT_SETTINGS_KIND,
        LOCAL_PROVIDER_ID,
        &settings_text,
    );
    let mut record_value = good_provider_record().to_value();
    if let Value::Record(fields) = &mut record_value {
        fields.push(("unknown_field".to_string(), Value::Text("x".to_string())));
    }
    let provider_text = write(&record_value, VALUE_VERSION).expect("encode provider");
    seed_row(
        &home,
        PROVIDER_RECORD_KIND,
        LOCAL_PROVIDER_ID,
        &provider_text,
    );
    let mut system = start_system(&home).await;
    let state = system.handle().decision_state().await.expect("state");
    assert!(!state.settings_file_rejected());
    let records = provider_records(&system.store_handle())
        .await
        .expect("records");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].provider_id, LOCAL_PROVIDER_ID);
    let expected = good_provider_record();
    assert_eq!(records[0].status, "ready");
    assert_eq!(records[0].found, expected.found);
    assert_eq!(records[0].version, expected.version);
    assert_eq!(records[0].sign_in_status, "unknown");
    assert_eq!(records[0].message, expected.message);
    assert_eq!(records[0].checked_at, expected.checked_at);
    assert_eq!(records[0].models.len(), 1);
    assert_eq!(records[0].models[0].id, expected.models[0].id);
    assert_eq!(records[0].models[0].default_flag, Some(true));
    let settings = local_agent_settings(&system.store_handle())
        .await
        .expect("settings");
    assert_eq!(settings.len(), 1);
    assert_eq!(settings[0].provider_id, LOCAL_PROVIDER_ID);
    assert!(settings[0].enabled);
    assert_eq!(settings[0].display_name, None);
    assert_eq!(settings[0].executable, "agent");
    assert_eq!(settings[0].environment_variables.len(), 1);
    assert_eq!(settings[0].environment_variables[0].name, "TOKEN");
    assert_eq!(
        settings[0].environment_variables[0].value,
        Some(String::new())
    );
    assert!(decode_local_agent_settings(&settings_text).is_ok());
    assert!(decode_stored_provider_record(&provider_text).is_ok());
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b160_restart_keeps_local_agent_display_name() {
    let home = TempHome::new("settings-provider-keep-name");
    ensure_schema(&home);
    let mut system = start_system(&home).await;
    let saved = system
        .handle()
        .save_local_agent_settings("cmd-name", named_settings(Some("  Work Agent  ")))
        .await
        .expect("save name");
    let SettingsSaveOutcome::Saved(saved) = saved else {
        panic!("display name save must pass");
    };
    assert_eq!(saved.display_name.as_deref(), Some("Work Agent"));
    system.shutdown().await;
    let mut restarted = start_system(&home).await;
    let settings = local_agent_settings(&restarted.store_handle())
        .await
        .expect("settings");
    assert_eq!(settings[0].display_name.as_deref(), Some("Work Agent"));
    let state = restarted.handle().decision_state().await.expect("state");
    let stored = state
        .local_agent_settings(LOCAL_PROVIDER_ID)
        .expect("stored settings");
    assert_eq!(stored.display_name.as_deref(), Some("Work Agent"));
    restarted.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b159_blank_display_name_save_rejected_and_changes_nothing() {
    let home = TempHome::new("settings-provider-blank-name-save");
    ensure_schema(&home);
    let mut system = start_system(&home).await;
    let saved = system
        .handle()
        .save_local_agent_settings("cmd-ok", named_settings(Some("Keep")))
        .await
        .expect("save name");
    assert!(matches!(saved, SettingsSaveOutcome::Saved(_)));
    let rejected = system
        .handle()
        .save_local_agent_settings("cmd-bad", named_settings(Some(" \t ")))
        .await
        .expect("save reply");
    let SettingsSaveOutcome::Rejected(rejection) = rejected else {
        panic!("blank display name must be rejected");
    };
    assert_eq!(rejection.tag, "invalid-local-agent-settings");
    let settings = local_agent_settings(&system.store_handle())
        .await
        .expect("settings");
    assert_eq!(settings[0].display_name.as_deref(), Some("Keep"));
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b160_b166_stored_blank_display_name_rejects_settings_file() {
    let home = TempHome::new("settings-provider-blank-name-row");
    ensure_schema(&home);
    let bad_text = encode_local_agent_settings_record(&named_settings(Some(" \u{00A0} ")))
        .expect("encode settings");
    seed_row(
        &home,
        LOCAL_AGENT_SETTINGS_KIND,
        LOCAL_PROVIDER_ID,
        &bad_text,
    );
    let mut system = start_system(&home).await;
    let state = system.handle().decision_state().await.expect("state");
    assert!(state.settings_file_rejected());
    assert_eq!(
        stored_row(&home, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID),
        bad_text
    );
    assert!(
        local_agent_settings(&system.store_handle())
            .await
            .expect("settings")
            .is_empty()
    );
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b159_stored_long_display_name_is_valid() {
    let home = TempHome::new("settings-provider-long-name");
    ensure_schema(&home);
    let long_name = "N".repeat(512);
    let long_text = encode_local_agent_settings_record(&named_settings(Some(&long_name)))
        .expect("encode settings");
    seed_row(
        &home,
        LOCAL_AGENT_SETTINGS_KIND,
        LOCAL_PROVIDER_ID,
        &long_text,
    );
    let mut system = start_system(&home).await;
    let settings = local_agent_settings(&system.store_handle())
        .await
        .expect("settings");
    assert_eq!(
        settings[0].display_name.as_deref(),
        Some(long_name.as_str())
    );
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a19_e8_blank_provider_record_field_does_not_reject_settings_file() {
    let home = TempHome::new("settings-provider-blank");
    ensure_schema(&home);
    let mut record = good_provider_record();
    record.checked_at = "   ".to_string();
    let blank_text = to_text(&record).expect("encode blank record");
    seed_row(&home, PROVIDER_RECORD_KIND, LOCAL_PROVIDER_ID, &blank_text);
    let mut system = start_system(&home).await;
    let state = system.handle().decision_state().await.expect("state");
    assert!(!state.settings_file_rejected());
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b37_provider_records_reads_rows_in_key_order() {
    let home = TempHome::new("settings-provider-order");
    ensure_schema(&home);
    let record_text = to_text(&good_provider_record()).expect("encode provider");
    seed_row(&home, PROVIDER_RECORD_KIND, "zeta", &record_text);
    seed_row(&home, PROVIDER_RECORD_KIND, "alpha", &record_text);
    let mut system = start_system(&home).await;
    let records = provider_records(&system.store_handle())
        .await
        .expect("records");
    let ids: Vec<String> = records.into_iter().map(|entry| entry.provider_id).collect();
    assert_eq!(ids, vec!["alpha".to_string(), "zeta".to_string()]);
    system.shutdown().await;
}
