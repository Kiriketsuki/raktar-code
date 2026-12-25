use std::path::Path;

use raktar_core::LOCAL_PROVIDER_ID;
use raktar_server::value_records::read_value_record;
use serde_json::{Value, json};

use super::{
    EXPECTED_DATA_MIGRATIONS, EXPECTED_MIGRATION_HEAD, EXPECTED_SCHEMA_ROWS, MAIN_98E8_AGENT_ARGS,
    MAIN_98E8_AGENT_BIN, MAIN_98E8_AGENT_NAME, MAIN_98E8_MESSAGES, MAIN_98E8_MODEL_ID,
    MAIN_98E8_PLAIN_VALUE, MAIN_98E8_PLAIN_VAR, MAIN_98E8_PROJECT_ID, MAIN_98E8_PROJECT_TITLE,
    MAIN_98E8_SECRET_VALUE, MAIN_98E8_SECRET_VAR, MAIN_98E8_THREAD_ID, MAIN_98E8_THREAD_TITLE,
};

pub fn assert_card(card: &Value, expected_identity: &str, expected_display_name: &str) {
    assert_eq!(card["environment_identity"], expected_identity);
    assert_eq!(card["display_name"], expected_display_name);
    assert_eq!(card["migration_head"], EXPECTED_MIGRATION_HEAD);
}

pub fn assert_environment_server_settings(snapshot: &Value, expected_display_name: &str) {
    let settings = &snapshot["server_settings"];
    assert!(
        settings.get("problem").is_none(),
        "server settings reported a rejection problem"
    );
    assert_eq!(settings["display_name"], expected_display_name);
}

pub fn assert_main_local_agent_settings(snapshot: &Value) {
    let entries = snapshot["local_agent_settings"]
        .as_array()
        .expect("local_agent_settings array");
    assert_eq!(entries.len(), 1);
    let settings = &entries[0];
    assert_eq!(settings["provider_id"], LOCAL_PROVIDER_ID);
    assert_eq!(settings["enabled"], true);
    assert_eq!(settings["display_name"], MAIN_98E8_AGENT_NAME);
    assert_eq!(settings["executable"], MAIN_98E8_AGENT_BIN);
    assert_eq!(settings["arguments"], json!(MAIN_98E8_AGENT_ARGS));
    assert_main_environment_variables(&settings["environment_variables"]);
}

fn assert_main_environment_variables(value: &Value) {
    let vars = value.as_array().expect("environment_variables array");
    assert_eq!(vars.len(), 2);
    let plain = find_by_field(vars, "name", MAIN_98E8_PLAIN_VAR);
    assert_eq!(plain["value"], MAIN_98E8_PLAIN_VALUE);
    assert_eq!(plain["sensitive"], false);
    assert_eq!(plain["redacted"], false);
    let secret = find_by_field(vars, "name", MAIN_98E8_SECRET_VAR);
    assert!(
        secret.get("value").is_none(),
        "sensitive variable must omit its value field"
    );
    assert_eq!(secret["sensitive"], true);
    assert_eq!(secret["redacted"], true);
}

pub fn assert_empty_catalog(snapshot: &Value) {
    assert_eq!(snapshot["projects"], json!([]));
    assert_eq!(snapshot["threads"], json!([]));
}

pub fn assert_main_catalog(snapshot: &Value, workspace: &Path) {
    let workspace_text = workspace.to_string_lossy();
    let projects = snapshot["projects"].as_array().expect("projects array");
    let project = find_by_field(projects, "id", MAIN_98E8_PROJECT_ID);
    assert_eq!(project["title"], MAIN_98E8_PROJECT_TITLE);
    assert_eq!(project["workspace_root"], workspace_text.as_ref());

    let threads = snapshot["threads"].as_array().expect("threads array");
    let thread = find_by_field(threads, "id", MAIN_98E8_THREAD_ID);
    assert_eq!(thread["project_id"], MAIN_98E8_PROJECT_ID);
    assert_eq!(thread["title"], MAIN_98E8_THREAD_TITLE);
}

pub fn assert_main_thread_messages(snapshot: &Value) {
    let items = snapshot["projection"]["items"]
        .as_array()
        .expect("projection items array");
    let messages: Vec<(&str, &str)> = items
        .iter()
        .filter(|item| item["type"] == "message")
        .map(|item| {
            let role = item["body"]["role"].as_str().expect("message role");
            let text = item["body"]["text"].as_str().expect("message text");
            (role, text)
        })
        .collect();
    assert_eq!(messages, MAIN_98E8_MESSAGES);
}

pub fn assert_check_request_ready(reply: &Value) {
    assert_eq!(reply["kind"], "reply");
    let records = reply["payload"]["provider_records"]
        .as_array()
        .expect("provider_records array");
    let record = find_by_field(records, "provider_id", LOCAL_PROVIDER_ID);
    assert_eq!(record["status"], "ready");
    let models = record["models"].as_array().expect("models array");
    let has_model = models.iter().any(|model| model["id"] == MAIN_98E8_MODEL_ID);
    assert!(has_model, "expected model {MAIN_98E8_MODEL_ID} in record");
}

pub fn assert_secret_value_record(home: &Path) {
    let stored = read_value_record(home, LOCAL_PROVIDER_ID, MAIN_98E8_SECRET_VAR)
        .expect("read secret value record");
    assert_eq!(stored.as_deref(), Some(MAIN_98E8_SECRET_VALUE));
}

pub fn assert_expected_migrations(snapshot: &str) {
    let schema_rows = table_section_rows(snapshot, "schema_migrations");
    assert_eq!(schema_rows, EXPECTED_SCHEMA_ROWS);
    let data_rows = table_section_rows(snapshot, "data_migrations");
    for expected in EXPECTED_DATA_MIGRATIONS {
        assert!(
            data_rows.contains(&expected),
            "missing data migration row {expected}"
        );
    }
}

fn table_section_rows<'a>(snapshot: &'a str, table_name: &str) -> Vec<&'a str> {
    let header = format!("TABLE {table_name}");
    let mut in_section = false;
    let mut rows = Vec::new();
    for line in snapshot.lines() {
        if line == header {
            in_section = true;
            continue;
        }
        if in_section {
            if line.starts_with("TABLE ") {
                break;
            }
            rows.push(line);
        }
    }
    rows
}

fn find_by_field<'a>(items: &'a [Value], field: &str, expected: &str) -> &'a Value {
    items
        .iter()
        .find(|item| item[field].as_str() == Some(expected))
        .unwrap_or_else(|| panic!("missing entry with {field} == {expected}"))
}
