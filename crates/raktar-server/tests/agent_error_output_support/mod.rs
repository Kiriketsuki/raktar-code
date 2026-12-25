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
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_ERROR, PROVIDER_RECORD_KIND, RUN_RECORD_KIND,
    THREAD_RECORD_KIND,
};
use raktar_server::state_home;
use raktar_store::{EventFilter, Store};
use raktar_wire::{EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE, SEND_MESSAGE};
use serde_json::{Value, json};

pub const EVENT_AGENT_START_ERROR_OUTPUT: &str = "agent_start_error_output";
pub const AGENT_ERROR_OUTPUT_MAX_CHARS: usize = 4_096;
pub const SECRET_MARK: &str = "[redacted]";
pub const HOME_MARK: &str = "~";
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
const STORE_RECORD_KINDS: [&str; 4] = [
    PROVIDER_RECORD_KIND,
    THREAD_RECORD_KIND,
    RUN_RECORD_KIND,
    ACTIVITY_ITEM_RECORD_KIND,
];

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
    let entry = first_start_error_log(&output.stderr);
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
        json!({
            "enabled": true,
            "executable": executable,
            "arguments": arguments,
            "environment_variables": env_vars,
        }),
    );
    assert_eq!(response.status, HTTP_OK);
    wait_for_env_part(env_client, PART_LOCAL_AGENT_SETTINGS, |_| true);
    let record = wait_for_env_part(env_client, PART_PROVIDER_RECORDS, |value| {
        value[0]["found"] == true
    });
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
        if frame.kind == EnvelopeKind::Update
            && frame.name == ENVIRONMENT_STREAM
            && frame.payload["part"] == part
            && pred(&frame.payload["value"])
        {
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
    subscribe(
        &mut thread_ws,
        THREAD_SUB_ID,
        THREAD_STREAM,
        json!({"thread_id": THREAD_ID, "stream_text": false}),
    );
    wait_snapshot(&mut thread_ws, THREAD_SUB_ID);
    let response = command_response(
        server.port,
        &server.session,
        command_id,
        SEND_MESSAGE,
        send_payload(THREAD_ID, message_id, "Trigger start failure", "automatic"),
    );
    assert_eq!(response.status, HTTP_OK);
    let reply_body = String::from_utf8_lossy(&response.body).into_owned();
    let run_id = wait_run_status(&mut thread_ws, RUN_STATUS_FAILED);
    (reply_body, run_id)
}

pub fn assert_error_item_exists(projection: &Value, run_id: &str) {
    let found = projection["items"].as_array().is_some_and(|items| {
        items
            .iter()
            .any(|item| item["type"] == ACTIVITY_ITEM_TYPE_ERROR && item["run_id"] == run_id)
    });
    assert!(found, "expected an error item for failed run {run_id}");
}

pub fn assert_excerpt_logged_only_in_stderr(
    stderr: &[String],
    provider_frame: &Value,
    reply_body: &str,
    projection: &Value,
    home: &TempHome,
    expected_exit_code: i64,
    marker: &str,
) {
    let logs = start_error_logs(stderr);
    assert!(
        logs.iter().any(|entry| entry["cause"] == "check-failed"),
        "expected ready check start error log"
    );
    assert!(
        logs.iter()
            .any(|entry| entry["cause"] == "transport-closed"),
        "expected worker start error log"
    );
    for entry in &logs {
        assert_eq!(entry["exit_code"], expected_exit_code);
        let excerpt = entry["excerpt"].as_str().expect("excerpt text");
        assert!(excerpt.contains(marker));
    }
    assert!(!provider_frame.to_string().contains(marker));
    assert!(!reply_body.contains(marker));
    assert!(!projection.to_string().contains(marker));
    assert_store_excludes(home, marker);
}

pub fn assert_store_excludes(home: &TempHome, marker: &str) {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    for event in store
        .read_events(&EventFilter::default())
        .expect("read events")
    {
        assert!(!event.payload.contains(marker), "event leaked excerpt");
    }
    for record in store.command_records().expect("read command records") {
        if let Some(reply) = record.reply_text.as_deref() {
            assert!(!reply.contains(marker), "command reply leaked excerpt");
        }
        if let Some(error) = record.error.as_deref() {
            assert!(!error.contains(marker), "command error leaked excerpt");
        }
    }
    for kind in STORE_RECORD_KINDS {
        for row in store.read_model_rows(kind).expect("read model rows") {
            assert!(!row.record_text.contains(marker), "{kind} leaked excerpt");
        }
    }
}

pub fn env_var_json(name: &str, value: &str, sensitive: bool) -> Value {
    json!({
        "name": name,
        "value": value,
        "sensitive": sensitive,
        "redacted": false,
    })
}

pub fn write_temp_file(home: &TempHome, name: &str, content: &str) -> String {
    let path = home.path.join(name);
    fs::write(&path, content).expect("write stderr fixture");
    path.to_string_lossy().into_owned()
}

pub fn start_error_logs(stderr: &[String]) -> Vec<Value> {
    parse_logs(stderr)
        .into_iter()
        .filter(|log| log["event"] == EVENT_AGENT_START_ERROR_OUTPUT)
        .collect()
}

pub fn first_start_error_log(stderr: &[String]) -> Value {
    start_error_logs(stderr)
        .into_iter()
        .next()
        .expect("expected agent_start_error_output log entry")
}

pub fn assert_stderr_excludes(stderr: &[String], forbidden: &[&str], case_label: &str) {
    for line in stderr {
        for value in forbidden {
            assert!(
                !line.contains(value),
                "{case_label}: server stderr leaked {value}"
            );
        }
    }
}

pub fn assert_home_path_redacted(
    excerpt: &str,
    stderr: &[String],
    home_text: &str,
    case_label: &str,
) {
    assert!(
        !contains_home_path(excerpt, home_text),
        "{case_label}: excerpt leaked home path"
    );
    for line in stderr {
        assert!(
            !contains_home_path(line, home_text),
            "{case_label}: server stderr leaked home path"
        );
    }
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
