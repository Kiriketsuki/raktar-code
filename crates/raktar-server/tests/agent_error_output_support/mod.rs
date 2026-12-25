#![allow(dead_code)]

use std::fs;
use std::time::Instant;

use crate::common::ws::WebSocketClient;
use crate::common::{TempHome, parse_logs};
use crate::conversation_support::{RunningServer, THREAD_ID, THREAD_STREAM};
use crate::engine_support::{
    FRAME_TIMEOUT, command_response, expect_frame, fake_agent_path, open_socket_with_pass,
    send_payload, subscribe, wait_run_status, wait_snapshot,
};
use raktar_core::binding_rules::BINDING_RULE_KIND;
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_ERROR, APPROVAL_REQUEST_RECORD_KIND,
    ATTEMPT_RECORD_KIND, ENVIRONMENT_SETTING_KIND, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID,
    PENDING_REQUEST_MARK_RECORD_KIND, PROJECT_RECORD_KIND, PROVIDER_RECORD_KIND, RUN_RECORD_KIND,
    STARTUP_REPORT_KIND, THREAD_CAPABILITIES_RECORD_KIND, THREAD_CATALOG_RECORD_KIND,
    THREAD_CONVERSATION_RECORD_KIND, THREAD_RECORD_KIND,
};
use raktar_server::state_home;
use raktar_store::{EventFilter, Store};
use raktar_wire::{EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE, SEND_MESSAGE};
use serde_json::{Value, json};

pub const EVENT_AGENT_START_FAILED: &str = "agent_start_failed";
pub const EVENT_HOST_EVENT_DROPPED: &str = "provider_worker_host_event_dropped";
pub const STEP_INITIALIZE: &str = "initialize";
pub const PROVIDER_STATUS_READY: &str = "ready";
pub const PROVIDER_STATUS_WARNING: &str = "warning";
pub const RUN_STATUS_FAILED: &str = "failed";
pub const MODELS_ARG: &str = "a=Alpha";
pub const HTTP_OK: u16 = 200;

const ENVIRONMENT_STREAM: &str = "environment";
const ENV_SUB_ID: &str = "a34-env-sub";
const THREAD_SUB_ID: &str = "a34-thread-sub";
const PART_LOCAL_AGENT_SETTINGS: &str = "local_agent_settings";
const PART_PROVIDER_RECORDS: &str = "provider_records";
const STORE_RECORD_KINDS: [&str; 14] = [
    PROVIDER_RECORD_KIND,
    THREAD_RECORD_KIND,
    RUN_RECORD_KIND,
    ACTIVITY_ITEM_RECORD_KIND,
    ATTEMPT_RECORD_KIND,
    THREAD_CONVERSATION_RECORD_KIND,
    THREAD_CAPABILITIES_RECORD_KIND,
    THREAD_CATALOG_RECORD_KIND,
    APPROVAL_REQUEST_RECORD_KIND,
    PENDING_REQUEST_MARK_RECORD_KIND,
    PROJECT_RECORD_KIND,
    STARTUP_REPORT_KIND,
    ENVIRONMENT_SETTING_KIND,
    BINDING_RULE_KIND,
];

pub struct CheckedSurfaces<'a> {
    pub stderr: &'a [String],
    pub provider_frame: Option<&'a Value>,
    pub reply_body: Option<&'a str>,
    pub projection: Option<&'a Value>,
}

pub fn run_warning_start_failure(
    home: &TempHome,
    command_id: &str,
    arguments: &[&str],
    env_vars: &[Value],
) -> (Vec<String>, Value) {
    let server = RunningServer::start(home);
    let mut env_client = subscribe_environment(&server);
    configure_agent_with_env(
        &server,
        &mut env_client,
        command_id,
        arguments,
        env_vars,
        PROVIDER_STATUS_WARNING,
    );
    let output = server.stop_in_order();
    let entry = first_start_failure_log(&output.stderr);
    (output.stderr, entry)
}

pub fn subscribe_environment(server: &RunningServer) -> WebSocketClient {
    let (mut client, pass) = open_socket_with_pass(server.port, &server.session);
    server.process.register_secret(&pass);
    subscribe(&mut client, ENV_SUB_ID, ENVIRONMENT_STREAM, json!({}));
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "environment snapshot timeout");
        let frame = expect_frame(&mut client);
        if frame.kind == EnvelopeKind::Snapshot && frame.name == ENVIRONMENT_STREAM {
            return client;
        }
    }
}

pub fn configure_agent_with_env(
    server: &RunningServer,
    env_client: &mut WebSocketClient,
    command_id: &str,
    arguments: &[&str],
    env_vars: &[Value],
    expected_status: &str,
) -> Value {
    let executable = fake_agent_path().to_string_lossy().into_owned();
    let response = command_response(
        server.port,
        &server.session,
        command_id,
        LOCAL_AGENT_SETTINGS_UPDATE,
        json!({ "enabled": true, "executable": executable, "arguments": arguments, "environment_variables": env_vars }),
    );
    assert_eq!(response.status, HTTP_OK);
    wait_for_env_part(env_client, PART_LOCAL_AGENT_SETTINGS, |_| true);
    let record = wait_for_env_part(env_client, PART_PROVIDER_RECORDS, |v| v[0]["found"] == true);
    assert_eq!(record["value"][0]["status"], expected_status);
    record
}

pub fn wait_for_env_part(
    client: &mut WebSocketClient,
    part: &str,
    pred: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "timed out waiting for {part}");
        let frame = expect_frame(client);
        let matches = frame.kind == EnvelopeKind::Update
            && frame.name == ENVIRONMENT_STREAM
            && frame.payload["part"] == part
            && pred(&frame.payload["value"]);
        if matches {
            return frame.payload;
        }
    }
}

pub fn send_message_expect_failed(
    server: &RunningServer,
    command_id: &str,
    message_id: &str,
) -> (String, String) {
    let (mut thread_ws, pass) = open_socket_with_pass(server.port, &server.session);
    server.process.register_secret(&pass);
    let sub = json!({"thread_id": THREAD_ID, "stream_text": false});
    subscribe(&mut thread_ws, THREAD_SUB_ID, THREAD_STREAM, sub);
    wait_snapshot(&mut thread_ws, THREAD_SUB_ID);
    let payload = send_payload(THREAD_ID, message_id, "Trigger start failure", "automatic");
    let response = command_response(
        server.port,
        &server.session,
        command_id,
        SEND_MESSAGE,
        payload,
    );
    assert_eq!(response.status, HTTP_OK);
    let reply_body = String::from_utf8_lossy(&response.body).into_owned();
    (
        reply_body,
        wait_run_status(&mut thread_ws, RUN_STATUS_FAILED),
    )
}

pub fn assert_error_item_exists(projection: &Value, run_id: &str) {
    let found = projection["items"].as_array().is_some_and(|items| {
        items
            .iter()
            .any(|item| item["type"] == ACTIVITY_ITEM_TYPE_ERROR && item["run_id"] == run_id)
    });
    assert!(found, "expected an error item for failed run {run_id}");
}

const ALLOWED_START_FAILURE_KEYS: [&str; 8] = [
    "timestamp",
    "level",
    "component",
    "event",
    "agent",
    "step",
    "exit_code",
    "message",
];

pub fn assert_start_failure_entry(entry: &Value, expected_step: &str, expected_exit_code: i64) {
    assert_eq!(entry["event"], EVENT_AGENT_START_FAILED);
    assert_eq!(entry["agent"], LOCAL_PROVIDER_ID);
    assert_eq!(entry["step"], expected_step);
    assert_eq!(entry["exit_code"], expected_exit_code);
    assert!(entry.get("excerpt").is_none(), "unexpected excerpt field");
    let keys = entry.as_object().expect("json object");
    for key in keys.keys() {
        assert!(
            ALLOWED_START_FAILURE_KEYS.contains(&key.as_str()),
            "unexpected field {key:?} on agent_start_failed log"
        );
    }
}

pub fn assert_no_agent_text_anywhere(
    surfaces: &CheckedSurfaces<'_>,
    home: &TempHome,
    forbidden: &[&str],
    home_text: Option<&str>,
    label: &str,
) {
    assert_surfaces_exclude(surfaces, forbidden, home_text, label);
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    for event in store.read_events(&EventFilter::default()).expect("events") {
        assert_text_excludes(&event.payload, forbidden, home_text, "event", label);
    }
    for record in store.command_records().expect("command records") {
        for text in [record.reply_text, record.error].into_iter().flatten() {
            assert_text_excludes(&text, forbidden, home_text, "command record", label);
        }
    }
    for action in store.actions().expect("follow up actions") {
        assert_text_excludes(
            &action.request_body,
            forbidden,
            home_text,
            "follow up action request",
            label,
        );
        if let Some(error) = action.last_error {
            assert_text_excludes(
                &error,
                forbidden,
                home_text,
                "follow up action error",
                label,
            );
        }
    }
    assert_read_models_exclude(&store, forbidden, home_text, label);
    // Check settings here only because assert_settings_secrets_absent checks unflagged inputs.
    assert_kind_excludes(
        &store,
        LOCAL_AGENT_SETTINGS_KIND,
        forbidden,
        home_text,
        label,
    );
}

pub fn assert_settings_secrets_absent(
    surfaces: &CheckedSurfaces<'_>,
    home: &TempHome,
    forbidden: &[&str],
    label: &str,
) {
    assert_surfaces_exclude(surfaces, forbidden, None, label);
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    assert_read_models_exclude(&store, forbidden, None, label);
}

fn assert_read_models_exclude(
    store: &Store,
    forbidden: &[&str],
    home_text: Option<&str>,
    label: &str,
) {
    for kind in STORE_RECORD_KINDS {
        assert_kind_excludes(store, kind, forbidden, home_text, label);
    }
}

fn assert_kind_excludes(
    store: &Store,
    kind: &str,
    forbidden: &[&str],
    home_text: Option<&str>,
    label: &str,
) {
    for row in store.read_model_rows(kind).expect("read model rows") {
        assert_text_excludes(&row.record_text, forbidden, home_text, kind, label);
    }
}

fn assert_surfaces_exclude(
    surfaces: &CheckedSurfaces<'_>,
    forbidden: &[&str],
    home_text: Option<&str>,
    label: &str,
) {
    for line in surfaces.stderr {
        assert_text_excludes(line, forbidden, home_text, "server stderr", label);
    }
    let provider_text = surfaces.provider_frame.map(Value::to_string);
    let projection_text = surfaces.projection.map(Value::to_string);
    let pairs = [
        ("provider record", provider_text.as_deref()),
        ("http reply", surfaces.reply_body),
        ("thread projection", projection_text.as_deref()),
    ];
    for (name, text) in pairs.into_iter().filter_map(|(n, v)| v.map(|t| (n, t))) {
        assert_text_excludes(text, forbidden, home_text, name, label);
    }
}

fn assert_text_excludes(
    text: &str,
    forbidden: &[&str],
    home_text: Option<&str>,
    surface: &str,
    label: &str,
) {
    for value in forbidden {
        assert!(!text.contains(value), "{label}: {surface} leaked {value}");
    }
    if let Some(path_text) = home_text {
        assert!(
            !contains_home_path(text, path_text),
            "{label}: {surface} leaked home path"
        );
    }
}

pub fn env_var_json(name: &str, value: &str, sensitive: bool) -> Value {
    json!({"name": name, "value": value, "sensitive": sensitive, "redacted": false})
}

pub fn write_temp_file(home: &TempHome, name: &str, content: &str) -> String {
    let path = home.path.join(name);
    fs::write(&path, content).expect("write stderr fixture");
    path.to_string_lossy().into_owned()
}

pub fn start_failure_logs(stderr: &[String]) -> Vec<Value> {
    logs_by_event(stderr, EVENT_AGENT_START_FAILED)
}

pub fn first_start_failure_log(stderr: &[String]) -> Value {
    start_failure_logs(stderr)
        .into_iter()
        .next()
        .expect("expected agent_start_failed log entry")
}

pub fn host_event_dropped_logs(stderr: &[String]) -> Vec<Value> {
    logs_by_event(stderr, EVENT_HOST_EVENT_DROPPED)
}

fn logs_by_event(stderr: &[String], event_name: &str) -> Vec<Value> {
    parse_logs(stderr)
        .into_iter()
        .filter(|log| log["event"] == event_name)
        .collect()
}

pub fn contains_home_path(line: &str, home_text: &str) -> bool {
    let escaped = home_text.replace('\\', "\\\\");
    if cfg!(windows) {
        let lower = line.to_ascii_lowercase();
        lower.contains(&home_text.to_ascii_lowercase())
            || lower.contains(&escaped.to_ascii_lowercase())
    } else {
        line.contains(home_text) || line.contains(&escaped)
    }
}
