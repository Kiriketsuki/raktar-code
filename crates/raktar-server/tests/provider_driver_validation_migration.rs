mod common;
mod provider_driver_validation_support;

use common::http::send_command;
use common::{TempHome, WAIT_TIMEOUT};
use provider_driver_validation_support::{
    SAVED_NAME, SECOND_PROVIDER_ID, UPDATED_NAME, WARNING_EVENT, card_name, encode_record,
    ensure_schema, http_session, seed_good_display_name, seed_row, spawn_server, stored_row,
};
use raktar_core::{ACP_DRIVER_NAME, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID};
use raktar_messages::{
    LocalAgentEnvironmentVariable, LocalAgentSettings, ToValue, Value as MessageValue,
    read as read_message, record_field, to_text,
};
use raktar_store::Store;
use raktar_wire::{SERVER_SETTINGS_SAVE, SETTINGS_FILE_REJECTED};
use serde_json::{Value, json};

const PROVIDER_DRIVER_MIGRATION_MARKER: &str = "provider-driver-default-v1";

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

fn assert_migrated_settings_fields(value: &MessageValue, expected: &LocalAgentSettings) {
    assert_eq!(
        record_field(value, "enabled").expect("enabled field"),
        &MessageValue::Bool(expected.enabled)
    );
    let args = expected.arguments.iter().cloned().map(MessageValue::Text);
    assert_eq!(
        record_field(value, "arguments").expect("arguments field"),
        &MessageValue::List(args.collect())
    );
    let env = expected.environment.iter().map(ToValue::to_value);
    assert_eq!(
        record_field(value, "environment").expect("environment field"),
        &MessageValue::List(env.collect())
    );
}

fn assert_migrated_row_fields(home: &TempHome) -> String {
    let expected = legacy_main_settings();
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
    assert_migrated_settings_fields(&decoded.value, &expected);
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

fn save_updated_display_name_on_first_boot(home: &TempHome) {
    let (first, port, token) = spawn_server(home);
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
    save_updated_display_name_on_first_boot(&home);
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
