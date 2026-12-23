mod common;
mod provider_worker_support;
mod turn_support;

use std::io;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::WAIT_TIMEOUT;
use common::http::{issue_pass, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, save_agent, simple_turn,
    start_rig, stop_rig, turn_request,
};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_ERROR, DeliveryChoice, LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED,
    ProviderCheckResult, RecordProviderCheck, RunReply, THREAD_STATUS_FAILED, WORK_STYLE_NORMAL,
};
use raktar_messages::{
    ActivityItemRecord, FailureItem, LocalAgentSettings, PermissionMode, Value, WorkStyle,
};
use raktar_server::command_task::{
    CommandOutcome, CreateThreadInput, SettingsSaveOutcome, ThreadCreateOutcome,
};
use raktar_server::provider_worker::{
    ActivityBody, ProviderActivityItem, ProviderTurnStatus, SECRET_MARK,
};
use raktar_server::thread_parts::{ThreadProjection, thread_projection};
use raktar_wire::{Envelope, EnvelopeKind};
use serde_json::{Value as JsonValue, json};
use tracing_subscriber::fmt::MakeWriter;

const BASE_SECONDS: i64 = 1_798_761_600;
const FRAME_TIMEOUT: Duration = Duration::from_secs(10);
const AGENT_WAIT: Duration = Duration::from_millis(10);
const THREAD_ID: &str = "thread-error-463";
const FIELDS_THREAD_ID: &str = "thread-fields-463";
const PROJECT_ID: &str = "project-error-463";
const SUBSCRIPTION_ID: &str = "sub-error-463";
const PROVIDER_TIME: &str = "2027-01-01T00:00:00Z";
const AGENT_FOLDER: &str = "work";
const CONTROL_CHAR: char = '\u{0007}';
const ESCAPED_CONTROL_CHAR: &str = "\\u0007";
const RAW_URL: &str =
    "https://url-user-463:url-pass-463@example.com:8443/keep?query-463=yes#frag-463";
const CLEAN_URL: &str = "https://example.com:8443/keep";
const DATA_PAYLOAD: &str = "data-payload-463";
const DATA_NESTED: &str = "data-nested-463";
const SECRET_FIELDS: [(&str, &str); 7] = [
    ("access token", "value-access-token-463"),
    ("API key", "value-api-key-463"),
    ("authorization", "value-authorization-463"),
    ("credential", "value-credential-463"),
    ("password", "value-password-463"),
    ("secret", "value-secret-463"),
    ("token", "value-token-463"),
];
const FORBIDDEN_VALUES: [&str; 16] = [
    "url-user-463",
    "url-pass-463",
    "query-463",
    "frag-463",
    "bearer-463",
    "basic-463",
    "sk-live-463",
    "access-463",
    "api-463",
    "auth-463",
    "cred-463",
    "pass-463",
    "sec-463",
    "tok-463",
    "data-payload-463",
    "data-nested-463",
];

static CAPTURED_LOGS: Mutex<String> = Mutex::new(String::new());

#[derive(Clone, Copy)]
struct CaptureWriter;

impl<'a> MakeWriter<'a> for CaptureWriter {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        CaptureWriter
    }
}

impl io::Write for CaptureWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(bytes);
        match CAPTURED_LOGS.lock() {
            Ok(mut logs) => logs.push_str(&text),
            Err(poisoned) => poisoned.into_inner().push_str(&text),
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn install_log_capture() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        let subscriber = tracing_subscriber::fmt()
            .json()
            .flatten_event(true)
            .with_current_span(false)
            .with_span_list(false)
            .with_target(false)
            .with_ansi(false)
            .with_writer(CaptureWriter)
            .finish();
        tracing::subscriber::set_global_default(subscriber)
            .expect("the log capture subscriber must install");
    });
}

fn captured_logs() -> String {
    match CAPTURED_LOGS.lock() {
        Ok(logs) => logs.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

async fn start_server_rig(name: &str) -> Rig {
    let clock = TestClock::new(BASE_SECONDS);
    let mut rig = Rig::spawn(name, Arc::clone(&clock)).await;
    let _ = rig.system.start_provider_workers(fast_config());
    rig.ready().await
}

async fn save_server_agent(rig: &Rig, command_id: &str, settings: LocalAgentSettings) {
    let outcome = tokio::time::timeout(
        WAIT_TIMEOUT,
        rig.system
            .handle()
            .save_local_agent_settings(command_id, settings),
    )
    .await
    .expect("settings save timeout")
    .expect("settings save result");
    assert!(
        matches!(outcome, SettingsSaveOutcome::Saved(_)),
        "settings save must be accepted: {outcome:?}"
    );
}

async fn record_provider_ready(rig: &Rig) {
    let check = RecordProviderCheck {
        command_id: "cmd-provider-463".to_string(),
        event_id: "evt-provider-463".to_string(),
        stream: String::new(),
        occurred_at: PROVIDER_TIME.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: PROVIDER_TIME.to_string(),
        result: ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    };
    tokio::time::timeout(
        WAIT_TIMEOUT,
        rig.system.handle().record_provider_check(check),
    )
    .await
    .expect("provider check timeout")
    .expect("provider check result");
}

async fn seed_server_ready(rig: &Rig, thread_id: &str) {
    let folder = rig.home.path.join(AGENT_FOLDER);
    std::fs::create_dir_all(&folder).expect("create work folder");
    record_provider_ready(rig).await;
    let handle = rig.system.handle();
    let folder_text = folder.to_string_lossy();
    let project_reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.create_project(
            "cmd-project-463",
            PROJECT_ID,
            "Project",
            folder_text.as_ref(),
            false,
        ),
    )
    .await
    .expect("project timeout")
    .expect("project result");
    assert!(matches!(
        project_reply.outcome,
        CommandOutcome::Accepted { .. }
    ));
    let thread_reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.create_thread(CreateThreadInput {
            command_id: "cmd-thread-463",
            thread_id: Some(thread_id),
            project_id: PROJECT_ID,
            title: "Thread",
            provider: LOCAL_PROVIDER_ID,
            model: "default",
            permission_mode: PERMISSION_MODE_UNRESTRICTED,
            work_style: WORK_STYLE_NORMAL,
        }),
    )
    .await
    .expect("thread timeout")
    .expect("thread result");
    assert!(matches!(
        thread_reply.outcome,
        ThreadCreateOutcome::Accepted { .. }
    ));
}

fn session_token(port: u16) -> String {
    let response = start_session(port, &token_for_seconds(BASE_SECONDS));
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn open_socket(port: u16, session: &str) -> WebSocketClient {
    let response = issue_pass(port, session);
    assert_eq!(response.status, 200);
    let pass = response.json()["payload"]["pass"]
        .as_str()
        .expect("pass")
        .to_string();
    match connect(port, &format!("/v1/socket?pass={pass}")) {
        Handshake::Open(client) => client,
        Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
    }
}

fn expect_frame(client: &mut WebSocketClient) -> Envelope {
    match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed while waiting for a frame"),
        WsRead::Timeout => panic!("timed out waiting for a frame"),
    }
}

fn open_thread_stream(rig: &Rig, thread_id: &str) -> WebSocketClient {
    let session = session_token(rig.port);
    let mut client = open_socket(rig.port, &session);
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some(SUBSCRIPTION_ID),
        "thread",
        json!({"thread_id": thread_id, "wait_for_marker": true}),
    );
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    let marker = expect_frame(&mut client);
    assert_eq!(marker.kind, EnvelopeKind::Marker);
    client
}

fn error_update_body(payload: &JsonValue) -> Option<&JsonValue> {
    let event = payload.get("event")?;
    if event.get("type")?.as_str()? != "activity_item.changed" {
        return None;
    }
    let item = event.get("payload")?.get("item")?;
    if item.get("type")?.as_str()? != ACTIVITY_ITEM_TYPE_ERROR {
        return None;
    }
    let body = item.get("body")?;
    (body.get("tag")?.as_str()? == "prompt-error").then_some(body)
}

fn collect_error_update(client: &mut WebSocketClient) -> (Vec<String>, String) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    let mut frames = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for error update");
        match client.recv(remaining) {
            WsRead::Frame(envelope) => {
                let body = error_update_body(&envelope.payload);
                frames.push(serde_json::to_string(&envelope).expect("frame json"));
                if let Some(body) = body {
                    assert!(
                        body.get("data").is_none(),
                        "stream error item holds a data field"
                    );
                    let message = body
                        .get("message")
                        .and_then(JsonValue::as_str)
                        .expect("stream error message")
                        .to_string();
                    return (frames, message);
                }
            }
            WsRead::Closed => panic!("socket closed before error update"),
            WsRead::Timeout => panic!("timed out waiting for error update"),
        }
    }
}

fn rich_error_message() -> String {
    [
        "start",
        "\u{0007}",
        "end\ttab\nline ",
        RAW_URL,
        " Bearer bearer-463 Basic basic-463 sk-live-463",
        " access token: access-463",
        " api_key=api-463",
        " authorization: auth-463",
        " credential=cred-463",
        " password: pass-463",
        " secret=sec-463",
        " token: tok-463",
    ]
    .concat()
}

fn cleaned_rich_error() -> String {
    [
        "start end\ttab\nline ",
        CLEAN_URL,
        " Bearer ",
        SECRET_MARK,
        " Basic ",
        SECRET_MARK,
        " ",
        SECRET_MARK,
        " access token: ",
        SECRET_MARK,
        " api_key=",
        SECRET_MARK,
        " authorization: ",
        SECRET_MARK,
        " credential=",
        SECRET_MARK,
        " password: ",
        SECRET_MARK,
        " secret=",
        SECRET_MARK,
        " token: ",
        SECRET_MARK,
    ]
    .concat()
}

async fn save_rich_error_agent(rig: &Rig) {
    let raw = rich_error_message();
    let data = json!({"leak": DATA_PAYLOAD, "nested": {"detail": DATA_NESTED}}).to_string();
    let settings = agent_settings(
        &fake_agent_path(),
        &args(&[
            "--turn-script",
            "prompt-error",
            "--prompt-error-message",
            raw.as_str(),
            "--prompt-error-data",
            data.as_str(),
        ]),
    );
    save_server_agent(rig, "cmd-agent-error-463", settings).await;
}

fn assert_forbidden_absent(text: &str, surface: &str) {
    for value in FORBIDDEN_VALUES {
        assert!(!text.contains(value), "{surface} holds {value}");
    }
    assert!(
        !text.contains(CONTROL_CHAR),
        "{surface} holds a control character"
    );
    assert!(
        !text.contains(ESCAPED_CONTROL_CHAR),
        "{surface} holds an escaped control character"
    );
}

fn find_error_item<'a>(projection: &'a ThreadProjection, run_id: &str) -> &'a ActivityItemRecord {
    projection
        .items
        .iter()
        .find(|item| {
            item.item_type == ACTIVITY_ITEM_TYPE_ERROR && item.run_id.as_deref() == Some(run_id)
        })
        .expect("stored error item")
}

fn assert_error_item_body(item: &ActivityItemRecord, expected: &str) {
    assert_eq!(turn_support::body_text(item, "tag"), Some("prompt-error"));
    assert_eq!(turn_support::body_text(item, "code"), Some("-32603"));
    assert_eq!(turn_support::body_text(item, "message"), Some(expected));
    if let Value::Record(fields) = &item.body {
        assert!(
            fields.iter().all(|(name, _)| name != "data"),
            "stored error item body holds a data field"
        );
    }
}

async fn wait_run_failed(rig: &Rig, thread_id: &str, run_id: &str) -> ThreadProjection {
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        let store = rig.system.store_handle();
        let projection = thread_projection(&store, thread_id)
            .await
            .expect("thread projection result")
            .expect("stored thread");
        if projection
            .runs
            .iter()
            .any(|run| run.run_id == run_id && run.status == THREAD_STATUS_FAILED)
        {
            return projection;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for failed run"
        );
        tokio::time::sleep(AGENT_WAIT).await;
    }
}

fn named_field_message() -> String {
    SECRET_FIELDS
        .iter()
        .map(|&(name, value)| format!("{name}: {value}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn expected_named_field_message() -> String {
    SECRET_FIELDS
        .iter()
        .map(|&(name, _)| format!("{name}: {SECRET_MARK}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_named_fields_marked(message: &str) {
    for &(_, value) in SECRET_FIELDS.iter() {
        assert!(!message.contains(value), "message holds {value}");
    }
    assert_eq!(
        message.matches(SECRET_MARK).count(),
        SECRET_FIELDS.len(),
        "each named field value must have a mark"
    );
}

fn assert_named_field_error(error: &FailureItem, items: &[ProviderActivityItem], expected: &str) {
    assert_eq!(error.tag, "prompt-error");
    assert_eq!(error.code.as_deref(), Some("-32603"));
    assert_eq!(error.message, expected);
    assert_named_fields_marked(&error.message);
    let item_message = items
        .iter()
        .find_map(|item| match &item.body {
            ActivityBody::Error { tag, message, .. } if tag == "prompt-error" => {
                Some(message.as_str())
            }
            _ => None,
        })
        .expect("error activity item");
    assert_eq!(item_message, expected);
    assert_named_fields_marked(item_message);
}

async fn wait_stored_error_message(rig: &WorkerRig, thread_id: &str) -> String {
    let projection = turn_support::wait_projection(rig, thread_id, |projection| {
        projection
            .items
            .iter()
            .any(|item| item.item_type == ACTIVITY_ITEM_TYPE_ERROR)
    })
    .await;
    let stored_error = projection
        .items
        .iter()
        .find(|item| item.item_type == ACTIVITY_ITEM_TYPE_ERROR)
        .expect("stored error item");
    turn_support::body_text(stored_error, "message")
        .expect("stored error message")
        .to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a39_a40_b129_b130_b131_agent_error_keeps_no_secret_or_data() {
    install_log_capture();
    let rig = start_server_rig("provider-error-cleaning-463").await;
    save_rich_error_agent(&rig).await;
    seed_server_ready(&rig, THREAD_ID).await;
    let mut client = open_thread_stream(&rig, THREAD_ID);
    let reply = turn_support::send_message(
        &rig.system.handle(),
        "cmd-send-463",
        THREAD_ID,
        "message-463",
        "Trigger the scripted error",
        DeliveryChoice::Automatic,
    )
    .await;
    let RunReply::MessageSent { run_id, .. } = reply else {
        panic!("expected MessageSent reply, got {reply:?}");
    };
    let (frames, stream_message) = collect_error_update(&mut client);
    drop(client);
    assert_forbidden_absent(&frames.join("\n"), "thread stream");
    let expected = cleaned_rich_error();
    assert_eq!(stream_message, expected);
    let projection = wait_run_failed(&rig, THREAD_ID, &run_id).await;
    let stored_text = serde_json::to_string(&projection).expect("stored thread json");
    assert_forbidden_absent(&stored_text, "stored thread");
    let error_item = find_error_item(&projection, &run_id);
    assert_error_item_body(error_item, &expected);
    rig.shutdown().await;
    let logs = captured_logs();
    assert!(
        logs.lines()
            .any(|line| line.contains("access_session_opened")),
        "the log capture holds no line from this turn: {logs}"
    );
    assert_forbidden_absent(&logs, "log");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a40_b131_each_named_field_value_gets_the_mark() {
    let rig = start_rig("provider-error-fields-463", fast_config()).await;
    let raw = named_field_message();
    let settings = agent_settings(
        &fake_agent_path(),
        &args(&[
            "--turn-script",
            "prompt-error",
            "--prompt-error-message",
            raw.as_str(),
        ]),
    );
    save_agent(&rig, "cmd-agent-fields-463", settings).await;
    let request = turn_request(
        FIELDS_THREAD_ID,
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (status, error, items) = simple_turn(&rig, request).await;
    assert_eq!(status, ProviderTurnStatus::Failed);
    let expected = expected_named_field_message();
    let error = error.expect("failure item");
    assert_named_field_error(&error, &items, &expected);
    assert_eq!(
        wait_stored_error_message(&rig, FIELDS_THREAD_ID).await,
        expected
    );
    stop_rig(rig).await;
}
