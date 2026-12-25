mod common;
mod provider_driver_validation_support;

use std::time::{Duration, Instant};

use common::http::{envelope, request, send_command};
use common::{TempHome, WAIT_TIMEOUT};
use provider_driver_validation_support::{
    SAVED_NAME, SECOND_PROVIDER_ID, UPDATED_NAME, WARNING_EVENT, card_name, encode_record,
    ensure_schema, http_session, seed_good_display_name, seed_row, spawn_server, stored_row,
};
use raktar_core::{
    ACP_DRIVER_NAME, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, PROVIDER_DRIVER_MAX_CHARS,
};
use raktar_messages::Value as MessageValue;
use raktar_wire::{PROVIDER_RECORD_READ, SERVER_SETTINGS_SAVE, SETTINGS_FILE_REJECTED};
use serde_json::{Value, json};

const PROVIDER_RECORDS_PATH: &str = "/v1/providers/records";
const UNKNOWN_DRIVER_NAME: &str = "future_proto-2";
const BAD_SOURCE_VALUE: &str = "remote-cloud";
const BAD_DISTRIBUTION_VALUE: &str = "pip-pkg";
const BAD_EXECUTABLE_NUMBER: i64 = 42;
const POLL_DELAY: Duration = Duration::from_millis(25);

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

fn seed_accent_home(label: &str, accent_color: &str) -> (TempHome, String) {
    let home = TempHome::new(label);
    ensure_schema(&home);
    seed_good_display_name(&home);
    let row = encode_record(vec![
        ("driver", MessageValue::Text(ACP_DRIVER_NAME.to_string())),
        ("accent_color", MessageValue::Text(accent_color.to_string())),
    ]);
    seed_row(&home, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, &row);
    (home, row)
}

#[test]
fn a46_b152_b153_b159_b160_b166_blank_accent_color_rejects_file_and_keeps_row() {
    let (home_bad, bad_row) = seed_accent_home("drv-663-blank-accent", " \t\u{00A0} ");
    assert_file_rejected_and_kept(&home_bad, LOCAL_PROVIDER_ID, &bad_row);

    let (home_ok, _ok_row) = seed_accent_home("drv-663-good-accent", "  #224466  ");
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

fn seed_local_and_extra_rows(home_label: &str, bad_row: &str) -> TempHome {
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
    home
}

fn assert_bad_config_marks_only_provider_unavailable(
    home_label: &str,
    bad_row: &str,
    expected_terms: &[&str],
    save_command_id: &str,
) {
    let home = seed_local_and_extra_rows(home_label, bad_row);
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
        save_command_id,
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
        "cmd-save-after-bad-config",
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
        "cmd-save-after-bad-config",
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
        "cmd-save-after-bad-config",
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
    let unknown_driver = encode_record(vec![(
        "driver",
        MessageValue::Text(UNKNOWN_DRIVER_NAME.to_string()),
    )]);
    assert_bad_config_marks_only_provider_unavailable(
        "drv-663-unknown-driver",
        &unknown_driver,
        &[UNKNOWN_DRIVER_NAME],
        "cmd-save-after-unknown-driver",
    );
}
