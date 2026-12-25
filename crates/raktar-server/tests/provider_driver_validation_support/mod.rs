use std::time::Duration;

use crate::common::http::{request, start_session};
use crate::common::{
    ServerProcess, TempHome, derive_token, free_loopback_port, spawn_ready_with_token,
    unique_secret,
};
use raktar_core::{DISPLAY_NAME_KEY, DISPLAY_NAME_SET_EVENT, ENVIRONMENT_SETTING_KIND};
use raktar_messages::{
    Event, VALUE_VERSION, Value as MessageValue, to_text, write as write_message,
};
use raktar_store::{CommandStatus, CommitRequest, NewEvent, ReadModelChange, Store, TargetKind};

const HOST: &str = "127.0.0.1";
const CARD_PATH: &str = "/v1/environment/card";
const BUSY_TIMEOUT: Duration = Duration::from_secs(10);
const UPSERT_ROW: &str = "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text";
const SELECT_ROW: &str = "SELECT record_text FROM read_models WHERE kind = ?1 AND \"key\" = ?2";

pub const SAVED_NAME: &str = "Work Desk";
pub const UPDATED_NAME: &str = "Updated Desk";
pub const WARNING_EVENT: &str = "settings_file_rejected";
pub const SECOND_PROVIDER_ID: &str = "extra-provider";

pub fn spawn_server(home: &TempHome) -> (ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret("driver-validation-secret");
    let token = derive_token(&secret);
    let process = spawn_ready_with_token(&home.path, HOST, port, &secret, &token);
    let port = process.port();
    (process, port, token)
}

pub fn http_session(port: u16, startup_token: &str) -> String {
    let response = start_session(port, startup_token);
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

pub fn card_name(port: u16) -> String {
    let response = request(port, "GET", CARD_PATH, &[], None);
    assert_eq!(response.status, 200);
    response.json()["payload"]["display_name"]
        .as_str()
        .expect("display name")
        .to_string()
}

fn raw_connection(home: &TempHome) -> rusqlite::Connection {
    let path = raktar_server::state_home::database_path(&home.path);
    let connection = rusqlite::Connection::open(path).expect("open raw database");
    connection.busy_timeout(BUSY_TIMEOUT).expect("busy timeout");
    connection
}

pub fn ensure_schema(home: &TempHome) {
    let path = raktar_server::state_home::database_path(&home.path);
    drop(Store::open(path).expect("open store schema"));
}

pub fn seed_row(home: &TempHome, kind: &str, key: &str, record_text: &str) {
    raw_connection(home)
        .execute(UPSERT_ROW, rusqlite::params![kind, key, record_text])
        .expect("seed read model row");
}

pub fn stored_row(home: &TempHome, kind: &str, key: &str) -> String {
    raw_connection(home)
        .query_row(SELECT_ROW, rusqlite::params![kind, key], |row| row.get(0))
        .expect("read stored row")
}

pub fn encode_record(fields: Vec<(&str, MessageValue)>) -> String {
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

pub fn seed_good_display_name(home: &TempHome) {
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
