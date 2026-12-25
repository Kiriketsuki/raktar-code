mod common;
mod provider_worker_support;
mod ready_check_support;
mod turn_support;

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::http::{Response, issue_pass, request, send_command, start_session};
use common::rig::{HOST, RIG_SECRET, Rig, TestClock, token_for_seconds};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use common::{
    TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port, parse_logs, spawn_ready_with_token,
    unique_secret,
};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, APPROVAL_REQUEST_RECORD_KIND, DISPLAY_NAME_SET_EVENT,
    LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, PROVIDER_CHECK_FAILED_MESSAGE,
    read_approval_request_record,
};
use raktar_launch::{STARTUP_WINDOW_SECONDS, derive_startup_token};
use raktar_messages::{
    Event, LocalAgentEnvironmentVariable, LocalAgentSettings, ProviderStatus, SignInStatus,
    VALUE_VERSION, Value as MessageValue, to_text,
};
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::runtime::RuntimeState;
use raktar_server::state_home;
use raktar_store::{CommandStatus, CommitRequest, NewEvent, Store, TargetKind};
use raktar_wire::{
    ANSWER_APPROVAL_REQUEST, CATALOG_REPLAY_MAX_EVENTS, Envelope, EnvelopeKind, SEND_MESSAGE,
    SERVER_SETTINGS_SAVE, SESSION_START, SETTINGS_FILE_REJECTED, SOCKET_LABEL,
};
use serde_json::{Value as JsonValue, json};

const BASE_SECONDS: i64 = 1_798_761_600;
const FRAME_TIMEOUT: Duration = WAIT_TIMEOUT;
const SQLITE_BUSY_TIMEOUT: Duration = Duration::from_secs(10);
const ENV_SUB_ID: &str = "env-sub";
const ENVIRONMENT_STREAM: &str = "environment";
const CATALOG_STREAM: &str = "catalog";
const SETTINGS_REJECTED_EVENT: &str = "settings_file_rejected";
const NOT_RUNNABLE_MESSAGE: &str = "executable file is not runnable";
#[cfg(windows)]
const BATCH_FILE_MESSAGE: &str = "batch file is not supported. Use the underlying executable";
#[cfg(windows)]
const NOT_RUNNABLE_NAME: &str = "not-runnable.txt";
#[cfg(not(windows))]
const NOT_RUNNABLE_NAME: &str = "not-runnable";
const INVALID_ACP_ENV: &str = "RAKTAR_TEST_INVALID_ACP";
const INVALID_ACP_HELPER: &str = "helper_agent_writes_invalid_acp";
const WRONG_SECRET: &str = "wrong-startup-secret-0123456789abcdef";
const AHEAD_CURSOR_OFFSET: u64 = 100;
const UPSERT_ROW: &str = "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text";
const SELECT_ROW: &str = "SELECT record_text FROM read_models WHERE kind = ?1 AND \"key\" = ?2";

/// Helper executable mode that writes invalid non-JSON data to stdout and exits.
#[test]
#[ignore]
fn helper_agent_writes_invalid_acp() {
    use std::io::Write;

    if std::env::var(INVALID_ACP_ENV).is_err() {
        return;
    }
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(b"not-json-acp-data\n")
        .expect("write invalid acp data");
    stdout.flush().expect("flush invalid acp data");
}

/// 06 A2 (B4, B5, B6, B8, E2): non-runnable file records error and found false.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a2_e2_non_runnable_file_records_error_and_not_found() {
    let rig = ready_check_support::start_default("task476-a2-not-runnable").await;
    let file_path = rig.home.path.join(NOT_RUNNABLE_NAME);
    create_non_runnable_file(&file_path);
    let settings = ready_check_support::agent_settings(&file_path, &[]);
    ready_check_support::save_agent(&rig, "cmd-a2-file", settings).await;
    let record =
        ready_check_support::wait_for_record(&rig, |record| record.status == ProviderStatus::Error)
            .await;
    assert!(!record.found);
    assert_eq!(record.message.as_deref(), Some(NOT_RUNNABLE_MESSAGE));
    ready_check_support::stop_rig(rig).await;
}

/// 06 A2 (B4, B5, B6, B8, E2): Windows batch file asks for the underlying executable.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a2_e2_windows_batch_file_asks_for_underlying_executable() {
    let rig = ready_check_support::start_default("task476-a2-bat").await;
    let batch_path = rig.home.path.join("agent.bat");
    fs::write(&batch_path, "@echo off\r\n").expect("write batch file");
    let settings = ready_check_support::agent_settings(&batch_path, &[]);
    ready_check_support::save_agent(&rig, "cmd-a2-bat", settings).await;
    let record =
        ready_check_support::wait_for_record(&rig, |record| record.status == ProviderStatus::Error)
            .await;
    assert!(!record.found);
    assert_eq!(record.message.as_deref(), Some(BATCH_FILE_MESSAGE));
    ready_check_support::stop_rig(rig).await;
}

/// 06 A6 (B18, B19, B22, E3): agent exit or invalid stdout records warning failure.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a6_e3_agent_exit_and_invalid_acp_record_warning_session_failed() {
    let exit_rig = ready_check_support::start_default("task476-a6-exit").await;
    let fake = ready_check_support::fake_agent_path();
    let exit_settings = ready_check_support::agent_settings(
        &fake,
        &["--fail-stderr", "boom", "--fail-exit-code", "1"],
    );
    ready_check_support::save_agent(&exit_rig, "cmd-a6-exit", exit_settings).await;
    let exit_record = wait_check_failed(&exit_rig).await;
    assert_failed_check_record(&exit_record);
    ready_check_support::stop_rig(exit_rig).await;

    let bad_rig = ready_check_support::start_default("task476-a6-bad-acp").await;
    let bad_settings = invalid_acp_settings();
    ready_check_support::save_agent(&bad_rig, "cmd-a6-bad", bad_settings).await;
    let bad_record = wait_check_failed(&bad_rig).await;
    assert_failed_check_record(&bad_record);
    ready_check_support::stop_rig(bad_rig).await;
}

/// 06 A15 (B40, B41, B43, E11): bad stored local agent setting rejects file and warns once.
#[test]
fn a15_e11_invalid_stored_local_agent_setting_rejects_file_and_warns_once() {
    let home = TempHome::new("task476-a15-bad-setting");
    let bad_text = seed_bad_local_agent_settings(&home);
    let (process, port, token) = spawn_real_server(&home, "task476-a15-secret");
    let session = session_token(port, &token);
    let mut client = open_socket(port, &session);
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some(ENV_SUB_ID),
        ENVIRONMENT_STREAM,
        json!({}),
    );
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(snapshot.payload["local_agent_settings"], json!([]));
    assert_eq!(snapshot.payload["provider_records"], json!([]));
    assert_eq!(snapshot.payload["server_settings"]["display_name"], "");
    assert_eq!(
        snapshot.payload["server_settings"]["problem"]["kind"],
        SETTINGS_FILE_REJECTED
    );

    let output = process.stop_in_order_expect_zero(WAIT_TIMEOUT);
    let logs = parse_logs(&output.stderr);
    let warnings: Vec<&JsonValue> = logs
        .iter()
        .filter(|entry| entry["event"] == SETTINGS_REJECTED_EVENT)
        .collect();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0]["level"], "WARN");
    assert_eq!(warnings[0]["error_tag"], SETTINGS_FILE_REJECTED);
    assert_eq!(
        stored_row(&home, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID),
        bad_text
    );
}

/// 02 A5 (E1): missing, wrong, and expired startup tokens create no session.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a5_e1_missing_wrong_and_expired_startup_token_creates_no_session() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("task476-a5-e1", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let valid_session = session_token(rig.port, &token_for_seconds(BASE_SECONDS));
    let window = u64::try_from(BASE_SECONDS).expect("non-negative") / STARTUP_WINDOW_SECONDS;
    let wrong = derive_startup_token(WRONG_SECRET, window).expect("wrong token");
    let expired_past = derive_startup_token(RIG_SECRET, window - 2).expect("past token");
    let expired_future = derive_startup_token(RIG_SECRET, window + 2).expect("future token");

    assert_session_start_rejected(&post_missing_startup_token(rig.port));
    for bad_token in [wrong, expired_past, expired_future] {
        assert_session_start_rejected(&start_session(rig.port, &bad_token));
    }
    assert_eq!(issue_pass(rig.port, &valid_session).status, 200);
    rig.shutdown().await;
}

/// 02 A7: refused socket returns error envelope with name socket and null id.
#[test]
fn a7_refused_socket_returns_error_envelope_with_socket_name_and_null_id() {
    let home = TempHome::new("task476-a7-refused");
    let (process, port, _token) = spawn_real_server(&home, "task476-a7-refused-secret");
    for path in ["/v1/socket", "/v1/socket?pass=wrong-pass"] {
        assert_socket_refused(port, path);
    }
    let _ = process.stop_in_order_expect_zero(WAIT_TIMEOUT);
}

/// 02 A7: connection pass of a replaced session gets 401 and opens no socket.
#[test]
fn a7_replaced_session_pass_is_refused_and_new_session_pass_opens_socket() {
    let home = TempHome::new("task476-a7-replaced");
    let (process, port, token) = spawn_real_server(&home, "task476-a7-replaced-secret");
    let first_session = session_token(port, &token);
    let old_pass = issue_pass_token(port, &first_session);
    let second_session = session_token(port, &token);
    assert_ne!(first_session, second_session);

    assert_socket_refused(port, &format!("/v1/socket?pass={old_pass}"));
    let mut client = open_socket(port, &second_session);
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some("sub-open"),
        CATALOG_STREAM,
        json!({}),
    );
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(snapshot.name, CATALOG_STREAM);
    let _ = process.stop_in_order_expect_zero(WAIT_TIMEOUT);
}

/// 02 A11: replay fallback sends fresh snapshot and live updates continue after it.
#[test]
fn a11_resume_snapshot_fallback_continues_with_live_updates() {
    let home = TempHome::new("task476-a11-live");
    seed_display_name_events(&home, CATALOG_REPLAY_MAX_EVENTS + 1);
    let (process, port, token) = spawn_real_server(&home, "task476-a11-secret");
    let latest = latest_sequence(&home);
    let session = session_token(port, &token);
    let mut client = open_socket(port, &session);

    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some("old"),
        CATALOG_STREAM,
        json!({"cursor": 0}),
    );
    assert_catalog_snapshot(&expect_frame(&mut client), "old", latest);
    assert_eq!(
        save_display_name(port, &session, "cmd-live-1", "Live One"),
        latest + 1
    );
    assert_catalog_update(&expect_frame(&mut client), "old", latest + 1);

    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some("ahead"),
        CATALOG_STREAM,
        json!({"cursor": latest + AHEAD_CURSOR_OFFSET}),
    );
    assert_catalog_snapshot(&expect_frame(&mut client), "ahead", latest + 1);
    assert_eq!(
        save_display_name(port, &session, "cmd-live-2", "Live Two"),
        latest + 2
    );
    let mut ids = Vec::new();
    for _ in 0..2 {
        let frame = expect_frame(&mut client);
        assert_eq!(frame.kind, EnvelopeKind::Update);
        assert_eq!(frame.name, CATALOG_STREAM);
        assert_eq!(frame.payload, json!({"cursor": latest + 2}));
        ids.push(frame.id.expect("subscription id"));
    }
    ids.sort();
    assert_eq!(ids, vec!["ahead", "old"]);
    let _ = process.stop_in_order_expect_zero(WAIT_TIMEOUT);
}

/// 02 A8 (E5): missing state-operate scope names state-operate and keeps request pending.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a8_e5_answer_approval_request_denied_names_required_scope() {
    let rig = start_route_rig("task476-a8-scope").await;
    let request_id = seed_pending_approval_request(&rig).await;
    rig.state
        .install_test_session("read-only", &["state-read"], BASE_SECONDS + 1_000)
        .await;
    let denied = send_command(
        rig.port,
        "read-only",
        "cmd-denied",
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": "thread-1",
            "request_id": request_id,
            "approval_decision": "approve",
        }),
    );
    assert_eq!(denied.status, 403);
    let envelope = denied.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["name"], ANSWER_APPROVAL_REQUEST);
    assert_eq!(envelope["payload"]["tag"], "scope-denied");
    assert_eq!(
        envelope["payload"]["details"]["required_scope"],
        "state-operate"
    );
    assert_request_still_pending(&rig.workers, &request_id).await;
    rig.shutdown().await;
}

async fn seed_pending_approval_request(rig: &RouteRig) -> String {
    save_ask_first_agent(&rig.workers).await;
    turn_support::seed_ready_with_mode(&rig.workers, "project-1", "thread-1", "ask_first").await;
    let sent = send_command(
        rig.port,
        &rig.session,
        "cmd-send-1",
        SEND_MESSAGE,
        json!({
            "thread_id": "thread-1",
            "message_id": "message-1",
            "text": "Run one turn",
            "delivery": "automatic",
        }),
    );
    assert_eq!(sent.status, 200);
    let projection = turn_support::wait_projection(&rig.workers, "thread-1", |projection| {
        !projection.pending_requests.is_empty()
            && projection
                .items
                .iter()
                .any(|item| item.item_type == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST)
    })
    .await;
    projection.pending_requests[0].request_id.clone()
}

#[cfg(unix)]
fn create_non_runnable_file(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    fs::write(path, "plain text\n").expect("write non-runnable file");
    fs::set_permissions(path, fs::Permissions::from_mode(0o644)).expect("set mode 0644");
}

#[cfg(not(unix))]
fn create_non_runnable_file(path: &Path) {
    fs::write(path, "plain text\n").expect("write non-runnable file");
}

fn invalid_acp_settings() -> LocalAgentSettings {
    let exe = std::env::current_exe()
        .expect("current exe")
        .to_string_lossy()
        .into_owned();
    LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: exe,
        arguments: vec![
            "--ignored".to_string(),
            "--exact".to_string(),
            INVALID_ACP_HELPER.to_string(),
            "--nocapture".to_string(),
        ],
        environment: vec![LocalAgentEnvironmentVariable {
            name: INVALID_ACP_ENV.to_string(),
            value: "1".to_string(),
            sensitive: false,
            redacted: false,
        }],
    }
}

async fn wait_check_failed(rig: &ready_check_support::ReadyRig) -> raktar_messages::ProviderRecord {
    ready_check_support::wait_for_record(rig, |record| {
        record.status == ProviderStatus::Warning && record.found
    })
    .await
}

fn assert_failed_check_record(record: &raktar_messages::ProviderRecord) {
    assert_eq!(record.status, ProviderStatus::Warning);
    assert!(record.found);
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    assert_eq!(
        record.message.as_deref(),
        Some(PROVIDER_CHECK_FAILED_MESSAGE)
    );
}

fn seed_bad_local_agent_settings(home: &TempHome) -> String {
    let db_path = state_home::database_path(&home.path);
    drop(Store::open(&db_path).expect("create schema"));
    let bad_settings = LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: "agent".to_string(),
        arguments: Vec::new(),
        environment: vec![LocalAgentEnvironmentVariable {
            name: "1BAD".to_string(),
            value: "value".to_string(),
            sensitive: false,
            redacted: false,
        }],
    };
    let text = to_text(&bad_settings).expect("encode bad settings");
    let connection = rusqlite::Connection::open(db_path).expect("open raw db");
    connection
        .busy_timeout(SQLITE_BUSY_TIMEOUT)
        .expect("busy timeout");
    connection
        .execute(
            UPSERT_ROW,
            rusqlite::params![LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, text],
        )
        .expect("seed bad settings");
    text
}

fn stored_row(home: &TempHome, kind: &str, key: &str) -> String {
    let connection =
        rusqlite::Connection::open(state_home::database_path(&home.path)).expect("open raw db");
    connection
        .busy_timeout(SQLITE_BUSY_TIMEOUT)
        .expect("busy timeout");
    connection
        .query_row(SELECT_ROW, rusqlite::params![kind, key], |row| row.get(0))
        .expect("stored row")
}

fn spawn_real_server(home: &TempHome, label: &str) -> (common::ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret(label);
    let token = derive_token(&secret);
    let process = spawn_ready_with_token(&home.path, HOST, port, &secret, &token);
    let port = process.port();
    (process, port, token)
}

fn post_missing_startup_token(port: u16) -> Response {
    let body = json!({
        "version": 1,
        "kind": "command",
        "id": "session-missing",
        "name": SESSION_START,
        "payload": {}
    });
    request(
        port,
        "POST",
        "/v1/session/start",
        &[("Content-Type", "application/json")],
        Some(&serde_json::to_vec(&body).expect("missing token JSON")),
    )
}

fn assert_session_start_rejected(response: &Response) {
    assert_eq!(response.status, 401);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["name"], SESSION_START);
    assert_eq!(envelope["payload"]["tag"], "unauthenticated");
    assert!(envelope["payload"].get("session_token").is_none());
}

fn assert_socket_refused(port: u16, path: &str) {
    match connect(port, path) {
        Handshake::Rejected(response) => {
            assert_eq!(response.status, 401);
            let envelope = response.json();
            assert_eq!(envelope["kind"], "error");
            assert_eq!(envelope["name"], SOCKET_LABEL);
            assert_eq!(envelope.get("id"), Some(&JsonValue::Null));
            assert_eq!(envelope["payload"]["tag"], "unauthenticated");
            assert_eq!(envelope["payload"]["retryable"], false);
        }
        Handshake::Open(_) => panic!("refused socket opened for {path}"),
    }
}

fn session_token(port: u16, startup_token: &str) -> String {
    let response = start_session(port, startup_token);
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn issue_pass_token(port: u16, session: &str) -> String {
    let response = issue_pass(port, session);
    assert_eq!(response.status, 200);
    response.json()["payload"]["pass"]
        .as_str()
        .expect("pass")
        .to_string()
}

fn open_socket(port: u16, session: &str) -> WebSocketClient {
    let pass = issue_pass_token(port, session);
    match connect(port, &format!("/v1/socket?pass={pass}")) {
        Handshake::Open(client) => client,
        Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
    }
}

fn expect_frame(client: &mut WebSocketClient) -> Envelope {
    match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed while waiting for frame"),
        WsRead::Timeout => panic!("timed out waiting for frame"),
    }
}

fn assert_catalog_snapshot(envelope: &Envelope, id: &str, cursor: u64) {
    assert_eq!(envelope.kind, EnvelopeKind::Snapshot);
    assert_eq!(envelope.id.as_deref(), Some(id));
    assert_eq!(envelope.name, CATALOG_STREAM);
    assert_eq!(
        envelope.payload,
        json!({"cursor": cursor, "projects": [], "threads": [], "retired_threads": []})
    );
}

fn assert_catalog_update(envelope: &Envelope, id: &str, cursor: u64) {
    assert_eq!(envelope.kind, EnvelopeKind::Update);
    assert_eq!(envelope.id.as_deref(), Some(id));
    assert_eq!(envelope.name, CATALOG_STREAM);
    assert_eq!(envelope.payload, json!({"cursor": cursor}));
}

fn save_display_name(port: u16, session: &str, command_id: &str, name: &str) -> u64 {
    let response = send_command(
        port,
        session,
        command_id,
        SERVER_SETTINGS_SAVE,
        json!({"display_name": name}),
    );
    assert_eq!(response.status, 200);
    response.json()["payload"]["cursor"]
        .as_u64()
        .expect("reply cursor")
}

fn latest_sequence(home: &TempHome) -> u64 {
    let connection =
        rusqlite::Connection::open(state_home::database_path(&home.path)).expect("open raw db");
    connection
        .busy_timeout(SQLITE_BUSY_TIMEOUT)
        .expect("busy timeout");
    let latest: i64 = connection
        .query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |row| {
            row.get(0)
        })
        .expect("latest sequence");
    u64::try_from(latest).expect("non-negative sequence")
}

fn seed_display_name_events(home: &TempHome, count: usize) {
    let mut store = Store::open(state_home::database_path(&home.path)).expect("open seed store");
    let events: Vec<NewEvent> = (0..count).map(make_seed_event).collect();
    store
        .commit(CommitRequest {
            command_id: "seed-command".to_string(),
            target_kind: TargetKind::Project,
            target: "seed".to_string(),
            target_stream: "environment:seed".to_string(),
            command_name: "seed".to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events,
            read_model_changes: Vec::new(),
            queued_actions: Vec::new(),
        })
        .expect("seed commit");
}

fn make_seed_event(index: usize) -> NewEvent {
    let event_id = format!("seed-event-{index}");
    let stream_position = u64::try_from(index + 1).expect("position");
    let event = Event {
        event_sequence: 0,
        event_id: event_id.clone(),
        command_id: None,
        stream: "environment:seed".to_string(),
        stream_position,
        event_type: DISPLAY_NAME_SET_EVENT.to_string(),
        occurred_at: "2027-01-01T00:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload: MessageValue::Record(vec![(
            "display_name".to_string(),
            MessageValue::Text(format!("Desk {index}")),
        )]),
    };
    NewEvent {
        event_id,
        stream: event.stream.clone(),
        stream_position: i64::try_from(stream_position).expect("position fits"),
        event_type: event.event_type.clone(),
        occurred_at: 1,
        run_id: None,
        turn_step_id: None,
        payload: to_text(&event).expect("event text"),
        schema_version: i64::try_from(VALUE_VERSION).expect("version fits"),
    }
}

struct RouteRig {
    workers: provider_worker_support::WorkerRig,
    server: HttpServer,
    state: HttpState,
    port: u16,
    session: String,
    _clock: Arc<TestClock>,
}

impl RouteRig {
    async fn shutdown(self) {
        let mut server = self.server;
        server.shutdown().await;
        provider_worker_support::stop_rig(self.workers).await;
    }
}

async fn start_route_rig(name: &str) -> RouteRig {
    let workers =
        provider_worker_support::start_rig(name, provider_worker_support::fast_config()).await;
    let clock = TestClock::new(BASE_SECONDS);
    let identity = load_or_create_environment_identity(&workers.home.path).expect("identity");
    let state = HttpState::new(
        workers.home.path.clone(),
        identity,
        RuntimeState::new(RIG_SECRET.to_string()),
        clock.clone(),
    );
    state.mark_ready(workers.system.handle());
    let listener = tokio::net::TcpListener::bind((HOST, 0))
        .await
        .expect("bind listener");
    let port = listener.local_addr().expect("local addr").port();
    let server = HttpServer::spawn(listener, state.clone());
    let session = session_token(port, &token_for_seconds(BASE_SECONDS));
    RouteRig {
        workers,
        server,
        state,
        port,
        session,
        _clock: clock,
    }
}

async fn save_ask_first_agent(rig: &provider_worker_support::WorkerRig) {
    let binary = provider_worker_support::fake_agent_path();
    let full_args = provider_worker_support::args(&["--turn-script", "full"]);
    provider_worker_support::save_agent(
        rig,
        "cmd-agent",
        provider_worker_support::agent_settings(&binary, &full_args),
    )
    .await;
}

async fn assert_request_still_pending(rig: &provider_worker_support::WorkerRig, request_id: &str) {
    let projection = turn_support::projection_of(rig, "thread-1")
        .await
        .expect("projection");
    assert_eq!(projection.pending_requests.len(), 1);
    assert_eq!(projection.pending_requests[0].request_id, request_id);
    assert_eq!(projection.pending_requests[0].state, "pending");
    assert_eq!(projection.pending_requests[0].answer_state, "live");

    let text = rig
        .system
        .store_handle()
        .read_model_row(APPROVAL_REQUEST_RECORD_KIND, request_id)
        .await
        .expect("request row read")
        .expect("request row present");
    let record = read_approval_request_record(&text).expect("request record decode");
    assert_eq!(record.state, "pending");
    assert_eq!(record.answer_state, "live");
}
