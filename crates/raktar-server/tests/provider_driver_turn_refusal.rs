mod common;
mod engine_support;

use std::path::Path;
use std::time::{Duration, Instant};

use common::TempHome;
use common::http::{envelope, request};
use engine_support::{
    FRAME_TIMEOUT, command_payload, expect_frame, fake_agent_path, open_socket, process_session,
    project_payload, send_payload, spawn_process, subscribe,
};
use raktar_core::{
    ACP_DRIVER_NAME, ACTIVITY_ITEM_TYPE_ERROR, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID,
    THREAD_STATUS_FAILED,
};
use raktar_messages::{VALUE_VERSION, Value as MessageValue, write as write_message};
use raktar_store::Store;
use raktar_wire::{
    CREATE_THREAD, Envelope, EnvelopeKind, PROJECT_CREATE, PROVIDER_RECORD_READ, SEND_MESSAGE,
};
use serde_json::{Value, json};

const PROVIDER_RECORDS_PATH: &str = "/v1/providers/records";
const SECOND_PROVIDER_ID: &str = "extra-provider";
const UNKNOWN_DRIVER_NAME: &str = "future_proto-2";
const BAD_SOURCE_VALUE: &str = "remote-cloud";
const CREDENTIAL_URL_SOURCE: &str = "https://alice:hunter2@proxy.example.com/agent";
const TOKEN_DISTRIBUTION_VALUE: &str = "ghp_AbCdEf1234567890GhIjKlMnOpQrStUvWx";
const PROVIDER_UNAVAILABLE_TAG: &str = "provider-unavailable";
const POLL_DELAY: Duration = Duration::from_millis(25);
const BUSY_TIMEOUT: Duration = Duration::from_secs(10);
const UPSERT_ROW: &str = "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text";

fn seed_provider_row(home: &TempHome, provider_id: &str, fields: Vec<(&str, MessageValue)>) {
    let path = raktar_server::state_home::database_path(&home.path);
    drop(Store::open(&path).expect("open store schema"));
    let connection = rusqlite::Connection::open(&path).expect("open raw database");
    connection.busy_timeout(BUSY_TIMEOUT).expect("busy timeout");
    let pairs = fields
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect();
    let encoded = write_message(&MessageValue::Record(pairs), VALUE_VERSION).expect("encode row");
    connection
        .execute(
            UPSERT_ROW,
            rusqlite::params![LOCAL_AGENT_SETTINGS_KIND, provider_id, encoded],
        )
        .expect("seed provider row");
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

fn wait_provider_error(port: u16, session: &str, provider_id: &str) -> Value {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        let records = read_provider_records(port, session);
        if let Some(record) = records
            .into_iter()
            .find(|entry| entry["provider_id"] == provider_id && entry["status"] == "error")
        {
            return record;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for provider {provider_id} error record"
        );
        std::thread::sleep(POLL_DELAY);
    }
}

fn thread_event(frame: &Envelope) -> Option<&Value> {
    if frame.kind == EnvelopeKind::Update && frame.name == "thread" {
        frame.payload.get("event")
    } else {
        None
    }
}

fn wait_failed_turn_error(client: &mut common::ws::WebSocketClient) -> (String, String) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    let mut error_item: Option<(String, String)> = None;
    let mut run_failed = false;
    while error_item.is_none() || !run_failed {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for failed turn"
        );
        let frame = expect_frame(client);
        let Some(event) = thread_event(&frame) else {
            continue;
        };
        if event["type"] == "activity_item.changed" {
            let item = &event["payload"]["item"];
            if item["type"] == ACTIVITY_ITEM_TYPE_ERROR {
                let tag = item["body"]["tag"].as_str().expect("error tag").to_string();
                let message = item["body"]["message"]
                    .as_str()
                    .expect("error message")
                    .to_string();
                error_item = Some((tag, message));
            }
        } else if event["type"] == "run.updated"
            && event["payload"]["status"] == THREAD_STATUS_FAILED
        {
            run_failed = true;
        }
    }
    error_item.expect("error item captured")
}

fn run_refused_turn(
    port: u16,
    session: &str,
    workspace: &Path,
    provider_id: &str,
    thread_id: &str,
) -> (String, String) {
    let project_id = format!("project-{thread_id}");
    let workspace_text = workspace.to_string_lossy().into_owned();
    command_payload(
        port,
        session,
        &format!("cmd-project-{thread_id}"),
        PROJECT_CREATE,
        project_payload(&project_id, "Unavailable provider project", &workspace_text),
    );
    command_payload(
        port,
        session,
        &format!("cmd-thread-{thread_id}"),
        CREATE_THREAD,
        json!({
            "thread_id": thread_id,
            "project_id": project_id,
            "title": "Unavailable provider turn",
            "provider_id": provider_id,
            "model": "default",
            "permission_mode": "ask_first",
            "work_style": "normal_work",
        }),
    );
    let mut client = open_socket(port, session);
    subscribe(
        &mut client,
        &format!("sub-{thread_id}"),
        "thread",
        json!({"thread_id": thread_id, "stream_text": false}),
    );
    assert_eq!(expect_frame(&mut client).kind, EnvelopeKind::Snapshot);
    command_payload(
        port,
        session,
        &format!("cmd-send-{thread_id}"),
        SEND_MESSAGE,
        send_payload(thread_id, &format!("msg-{thread_id}"), "Hello", "automatic"),
    );
    wait_failed_turn_error(&mut client)
}

fn fake_agent_fields(driver: &str, counter: &Path) -> Vec<(&'static str, MessageValue)> {
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let counter_text = counter.to_string_lossy().into_owned();
    vec![
        ("driver", MessageValue::Text(driver.to_string())),
        ("enabled", MessageValue::Bool(true)),
        ("executable", MessageValue::Text(binary)),
        (
            "arguments",
            MessageValue::List(vec![
                MessageValue::Text("--turn-script".to_string()),
                MessageValue::Text("end-turn".to_string()),
                MessageValue::Text("--run-counter".to_string()),
                MessageValue::Text(counter_text),
            ]),
        ),
    ]
}

#[test]
fn a48_b159_b170_turn_on_bad_driver_config_fails_unavailable_and_starts_no_agent() {
    let home = TempHome::new("turn-refuse-bad-config");
    let workspace = TempHome::new("turn-refuse-bad-config-ws");
    let counter = home.path.join("agent-runs.txt");
    let mut fields = fake_agent_fields(ACP_DRIVER_NAME, &counter);
    fields.push((
        "driver_config",
        MessageValue::Record(vec![(
            "source".to_string(),
            MessageValue::Text(BAD_SOURCE_VALUE.to_string()),
        )]),
    ));
    seed_provider_row(&home, LOCAL_PROVIDER_ID, fields);
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    let _ = wait_provider_error(port, &session, LOCAL_PROVIDER_ID);
    let (tag, message) = run_refused_turn(
        port,
        &session,
        &workspace.path,
        LOCAL_PROVIDER_ID,
        "thread-bad-config",
    );
    assert_eq!(tag, PROVIDER_UNAVAILABLE_TAG);
    assert!(message.contains("source"), "message was: {message}");
    assert!(message.contains(BAD_SOURCE_VALUE), "message was: {message}");
    assert!(!counter.exists(), "agent process must not start");
    let _ = process.finish();
}

#[test]
fn a48_b170_turn_on_unknown_driver_fails_unavailable_and_starts_no_agent() {
    let home = TempHome::new("turn-refuse-unknown-driver");
    let workspace = TempHome::new("turn-refuse-unknown-driver-ws");
    let counter = home.path.join("agent-runs.txt");
    let fields = fake_agent_fields(UNKNOWN_DRIVER_NAME, &counter);
    seed_provider_row(&home, LOCAL_PROVIDER_ID, fields);
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    let _ = wait_provider_error(port, &session, LOCAL_PROVIDER_ID);
    let (tag, message) = run_refused_turn(
        port,
        &session,
        &workspace.path,
        LOCAL_PROVIDER_ID,
        "thread-unknown-driver",
    );
    assert_eq!(tag, PROVIDER_UNAVAILABLE_TAG);
    assert!(
        message.contains(UNKNOWN_DRIVER_NAME),
        "message was: {message}"
    );
    assert!(!counter.exists(), "agent process must not start");
    let _ = process.finish();
}

fn seed_secret_config_providers(home: &TempHome, counter: &Path) {
    let mut local_fields = fake_agent_fields(ACP_DRIVER_NAME, counter);
    local_fields.push((
        "driver_config",
        MessageValue::Record(vec![(
            "source".to_string(),
            MessageValue::Text(CREDENTIAL_URL_SOURCE.to_string()),
        )]),
    ));
    seed_provider_row(home, LOCAL_PROVIDER_ID, local_fields);
    seed_provider_row(
        home,
        SECOND_PROVIDER_ID,
        vec![
            ("driver", MessageValue::Text(ACP_DRIVER_NAME.to_string())),
            (
                "driver_config",
                MessageValue::Record(vec![(
                    "distribution_preference".to_string(),
                    MessageValue::Text(TOKEN_DISTRIBUTION_VALUE.to_string()),
                )]),
            ),
        ],
    );
}

#[test]
fn r4_2_b159_b170_secret_like_driver_config_stays_out_of_records_and_turn_errors() {
    let home = TempHome::new("turn-refuse-secret-scrub");
    let workspace = TempHome::new("turn-refuse-secret-scrub-ws");
    let second_workspace = TempHome::new("turn-refuse-secret-scrub-ws2");
    let counter = home.path.join("agent-runs.txt");
    seed_secret_config_providers(&home, &counter);
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    let local_record = wait_provider_error(port, &session, LOCAL_PROVIDER_ID);
    let local_msg = local_record["message"].as_str().expect("local message");
    assert!(local_msg.contains("source"), "message was: {local_msg}");
    assert!(!local_msg.contains("hunter2") && !local_msg.contains("alice"));
    let second_record = wait_provider_error(port, &session, SECOND_PROVIDER_ID);
    let second_msg = second_record["message"].as_str().expect("second message");
    assert!(second_msg.contains("distribution_preference"));
    assert!(!second_msg.contains("ghp_AbCdEf"));
    let (tag, turn_msg) = run_refused_turn(
        port,
        &session,
        &workspace.path,
        LOCAL_PROVIDER_ID,
        "thread-secret-scrub",
    );
    assert_eq!(tag, PROVIDER_UNAVAILABLE_TAG);
    assert!(turn_msg.contains("source"), "message was: {turn_msg}");
    assert!(!turn_msg.contains("hunter2") && !turn_msg.contains("alice"));
    let (second_tag, second_turn_msg) = run_refused_turn(
        port,
        &session,
        &second_workspace.path,
        SECOND_PROVIDER_ID,
        "thread-second-secret-scrub",
    );
    assert_eq!(second_tag, PROVIDER_UNAVAILABLE_TAG);
    assert!(second_turn_msg.contains("distribution_preference"));
    assert!(!second_turn_msg.contains("ghp_AbCdEf"));
    assert!(!counter.exists(), "agent process must not start");
    let output = process.finish();
    let logs = output.stderr.join("\n");
    assert!(!logs.contains("hunter2") && !logs.contains("ghp_AbCdEf"));
}
