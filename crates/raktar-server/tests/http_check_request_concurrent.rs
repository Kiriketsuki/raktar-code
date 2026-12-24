mod common;
mod engine_support;

use std::io::Write;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use engine_support::{
    BASE_SECONDS, FIXED_TIME, FRAME_TIMEOUT, QUIET_WAIT, assert_error, command_payload,
    command_response, count_log_lines, expect_frame, fake_agent_path, open_socket, process_session,
    rig_session, spawn_process, spawn_rig, subscribe, wait_until,
};
use raktar_core::LOCAL_PROVIDER_ID;
use raktar_server::command_task::CommandSystem;
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_ready::ReadyCheckConfig;
use raktar_server::runtime::RuntimeState;
use raktar_server::state_home;
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::Store;
use raktar_wire::{
    CHECK_REQUEST, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE, PAYLOAD_FIELD_DISPLAY_NAME,
    SERVER_SETTINGS_SAVE,
};
use serde_json::{Value, json};

const SLOW_HANDSHAKE_MS: &str = "1000";
const SIMULTANEOUS_HANDSHAKE_MS: &str = "600";
const MODEL_PAIR_ARG: &str = "a=Alpha,b=Beta";
const MODEL_UPDATE_WAIT_MS: u64 = 200;
const BINDING_POLL_MS: u64 = 10;
const HTTP_OK: u16 = 200;
const HTTP_FORBIDDEN: u16 = 403;
const HTTP_INTERNAL_ERROR: u16 = 500;
const SCOPE_STATE_READ: &str = "state-read";
const SCOPE_STATE_OPERATE: &str = "state-operate";
const SCOPE_PROVIDERS_CONFIGURE: &str = "providers-configure";
const SESSION_TTL_SECONDS: i64 = 1_000;
const FULL_SESSION: &str = "full-session";
const READ_ONLY_SESSION: &str = "read-only-session";

struct ToggleClock {
    seconds: i64,
    fail: AtomicBool,
    calls: AtomicUsize,
}

impl ToggleClock {
    fn new(seconds: i64) -> Arc<Self> {
        Arc::new(Self {
            seconds,
            fail: AtomicBool::new(false),
            calls: AtomicUsize::new(0),
        })
    }

    fn reset_calls(&self) {
        self.calls.store(0, Ordering::SeqCst);
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn set_fail(&self, fail: bool) {
        self.fail.store(fail, Ordering::SeqCst);
    }
}

impl Clock for ToggleClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.fail.load(Ordering::SeqCst) {
            return Err(ClockError);
        }
        Ok(ServerTime {
            unix_seconds: self.seconds,
            unix_millis: self.seconds * 1_000,
            timestamp: FIXED_TIME.to_string(),
        })
    }
}

struct ClockRig {
    home: common::TempHome,
    state: HttpState,
    server: HttpServer,
    port: u16,
    system: CommandSystem,
    http_clock: Arc<ToggleClock>,
}

impl ClockRig {
    async fn spawn(name: &str) -> Self {
        let home = common::TempHome::new(name);
        let identity = load_or_create_environment_identity(&home.path).expect("identity");
        let store = Store::open(state_home::database_path(&home.path)).expect("open store");
        let mut system = CommandSystem::start(store, identity.clone()).expect("command system");
        let ready_clock = common::rig::TestClock::new(BASE_SECONDS);
        let ready_handle = system.start_ready_check(ready_check_config(ready_clock));
        let http_clock = ToggleClock::new(BASE_SECONDS);
        let state = HttpState::new(
            home.path.clone(),
            identity,
            RuntimeState::new(common::rig::RIG_SECRET.to_string()),
            http_clock.clone(),
        );
        state.set_ready_check(ready_handle);
        state.mark_ready(system.handle());
        let listener = tokio::net::TcpListener::bind((common::rig::HOST, 0))
            .await
            .expect("bind listener");
        let port = listener.local_addr().expect("local addr").port();
        let server = HttpServer::spawn(listener, state.clone());
        Self {
            home,
            state,
            server,
            port,
            system,
            http_clock,
        }
    }

    async fn shutdown(mut self) {
        self.server.shutdown().await;
        self.system.shutdown().await;
    }
}

fn ready_check_config(clock: Arc<dyn Clock>) -> ReadyCheckConfig {
    ReadyCheckConfig {
        clock,
        model_update_wait: Duration::from_millis(MODEL_UPDATE_WAIT_MS),
        ..ReadyCheckConfig::default()
    }
}

fn slow_agent_settings(request_log: &str, handshake_ms: &str) -> Value {
    let binary_text = fake_agent_path().to_string_lossy().into_owned();
    json!({
        "enabled": true,
        PAYLOAD_FIELD_DISPLAY_NAME: "Local Agent",
        "executable": binary_text,
        "arguments": [
            "--strict-ready-check",
            "--models",
            MODEL_PAIR_ARG,
            "--request-log",
            request_log,
            "--slow-handshake-ms",
            handshake_ms,
        ],
        "environment_variables": [],
    })
}

fn held_agent_settings(request_log: &str, gate_path: &str) -> Value {
    let binary_text = fake_agent_path().to_string_lossy().into_owned();
    json!({
        "enabled": true,
        PAYLOAD_FIELD_DISPLAY_NAME: "Local Agent",
        "executable": binary_text,
        "arguments": [
            "--strict-ready-check",
            "--models",
            MODEL_PAIR_ARG,
            "--request-log",
            request_log,
            "--handshake-wait-for",
            gate_path,
        ],
        "environment_variables": [],
    })
}

fn open_gate(path: &Path) {
    std::fs::write(path, b"go").expect("open handshake gate");
}

fn close_gate(path: &Path) {
    std::fs::remove_file(path).expect("close handshake gate");
}

fn wait_provider_ready(client: &mut common::ws::WebSocketClient) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "timed out waiting for ready");
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Update
            && frame.name == "environment"
            && frame.payload["part"] == "provider_records"
            && frame.payload["value"][0]["status"] == "ready"
        {
            return;
        }
    }
}

fn configure_agent(port: u16, session: &str, settings: Value) {
    let mut client = open_socket(port, session);
    subscribe(&mut client, "env-sub", "environment", json!({}));
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    let saved = command_response(
        port,
        session,
        "cmd-settings-agent",
        LOCAL_AGENT_SETTINGS_UPDATE,
        settings,
    );
    assert_eq!(saved.status, HTTP_OK);
    wait_provider_ready(&mut client);
}

async fn wait_socket_bindings_zero(state: &HttpState) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        if state.live_socket_binding_count().await == 0 {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for socket binding release"
        );
        tokio::time::sleep(Duration::from_millis(BINDING_POLL_MS)).await;
    }
}

async fn install_full_session(state: &HttpState) {
    state
        .install_test_session(
            FULL_SESSION,
            &[
                SCOPE_STATE_READ,
                SCOPE_STATE_OPERATE,
                SCOPE_PROVIDERS_CONFIGURE,
            ],
            BASE_SECONDS + SESSION_TTL_SECONDS,
        )
        .await;
}

async fn setup_held_rig(name: &str) -> (ClockRig, String, PathBuf) {
    let rig = ClockRig::spawn(name).await;
    let request_log = rig
        .home
        .path
        .join("agent-requests.txt")
        .to_string_lossy()
        .into_owned();
    let gate_path = rig.home.path.join("handshake-release.txt");
    let gate_text = gate_path.to_string_lossy().into_owned();
    open_gate(&gate_path);
    install_full_session(&rig.state).await;
    configure_agent(
        rig.port,
        FULL_SESSION,
        held_agent_settings(&request_log, &gate_text),
    );
    wait_socket_bindings_zero(&rig.state).await;
    close_gate(&gate_path);
    (rig, request_log, gate_path)
}

fn open_check_request_stream(
    port: u16,
    session: &str,
    command_id: &str,
    payload: Value,
) -> TcpStream {
    let host = common::rig::HOST;
    let body = common::http::envelope("command", Some(command_id), CHECK_REQUEST, payload);
    // Keep-alive lets the server detect client socket close while the handler waits.
    let head = format!(
        "POST /v1/commands HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nAuthorization: Bearer {session}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    let mut stream = TcpStream::connect((host, port)).expect("connect to server");
    stream
        .set_write_timeout(Some(FRAME_TIMEOUT))
        .expect("write timeout");
    stream.write_all(head.as_bytes()).expect("write head");
    stream.write_all(&body).expect("write body");
    stream.flush().expect("flush");
    stream
}

fn assert_check_reply_ready(envelope: &Value) {
    assert!(envelope["payload"]["cursor"].as_i64().is_some());
    assert_eq!(
        envelope["payload"]["provider_records"][0]["provider_id"],
        LOCAL_PROVIDER_ID
    );
    assert_eq!(
        envelope["payload"]["provider_records"][0]["status"],
        "ready"
    );
}

fn local_provider_payload() -> Value {
    json!({"provider_id": LOCAL_PROVIDER_ID})
}

fn spawn_local_check(
    port: u16,
    command_id: &'static str,
) -> std::thread::JoinHandle<common::http::Response> {
    std::thread::spawn(move || {
        command_response(
            port,
            FULL_SESSION,
            command_id,
            CHECK_REQUEST,
            local_provider_payload(),
        )
    })
}

fn run_held_repeat_case(test_name: &str, command_id: &str, payload: Value) {
    let home = common::TempHome::new(test_name);
    let request_log_text = home
        .path
        .join("agent-requests.txt")
        .to_string_lossy()
        .into_owned();
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    configure_agent(
        port,
        &session,
        slow_agent_settings(&request_log_text, SLOW_HANDSHAKE_MS),
    );
    let before_init = count_log_lines(&request_log_text, "initialize");
    let before_sessions = count_log_lines(&request_log_text, "session/new");
    let first_session = session.clone();
    let first_id = command_id.to_string();
    let first_payload = payload.clone();
    let first_task = std::thread::spawn(move || {
        command_response(
            port,
            &first_session,
            &first_id,
            CHECK_REQUEST,
            first_payload,
        )
    });
    wait_until(
        || count_log_lines(&request_log_text, "initialize") > before_init,
        "first check did not reach initialize",
    );
    let second = command_response(port, &session, command_id, CHECK_REQUEST, payload);
    let first = first_task.join().expect("first request thread");
    assert_eq!(first.status, HTTP_OK);
    assert_eq!(second.status, HTTP_OK);
    let first_envelope = first.json();
    assert_eq!(second.json(), first_envelope);
    assert_check_reply_ready(&first_envelope);
    std::thread::sleep(QUIET_WAIT);
    assert_eq!(
        count_log_lines(&request_log_text, "initialize"),
        before_init + 1
    );
    assert_eq!(
        count_log_lines(&request_log_text, "session/new"),
        before_sessions + 1
    );
    process.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b46_a22_concurrent_check_with_provider_id_runs_one_check_and_returns_equal_replies() {
    run_held_repeat_case(
        "engine-check-held-local",
        "cmd-check-held-local",
        local_provider_payload(),
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b46_a22_concurrent_check_without_provider_id_runs_one_check_and_returns_equal_replies() {
    run_held_repeat_case(
        "engine-check-held-shared",
        "cmd-check-held-shared",
        json!({}),
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b46_a22_simultaneous_check_requests_with_one_command_id_run_one_check() {
    let home = common::TempHome::new("engine-check-simultaneous");
    let request_log = home
        .path
        .join("agent-requests.txt")
        .to_string_lossy()
        .into_owned();
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    configure_agent(
        port,
        &session,
        slow_agent_settings(&request_log, SIMULTANEOUS_HANDSHAKE_MS),
    );
    let before_init = count_log_lines(&request_log, "initialize");
    let before_sessions = count_log_lines(&request_log, "session/new");
    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let barrier = Arc::clone(&barrier);
        let session = session.clone();
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            command_response(
                port,
                &session,
                "cmd-check-same-time",
                CHECK_REQUEST,
                local_provider_payload(),
            )
        }));
    }
    let first = handles.remove(0).join().expect("first thread");
    let second = handles.remove(0).join().expect("second thread");
    assert_eq!(first.status, HTTP_OK);
    assert_eq!(second.status, HTTP_OK);
    let first_envelope = first.json();
    assert_eq!(second.json(), first_envelope);
    assert_check_reply_ready(&first_envelope);
    std::thread::sleep(QUIET_WAIT);
    assert_eq!(count_log_lines(&request_log, "initialize"), before_init + 1);
    assert_eq!(
        count_log_lines(&request_log, "session/new"),
        before_sessions + 1
    );
    process.finish();
}

fn wait_held_initialize(rig: &ClockRig, request_log: &str, before_init: usize, command_id: &str) {
    wait_until(
        || {
            count_log_lines(request_log, "initialize") > before_init
                && rig.state.in_flight_check_waiter_count(command_id) == 1
        },
        "first check did not hold in initialize",
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b46_a22_scope_check_runs_before_waiting_and_dropped_waiter_does_not_block() {
    let (rig, request_log, gate_path) = setup_held_rig("engine-check-scope-drop").await;
    let command_id = "cmd-check-scope-drop";
    let before_init = count_log_lines(&request_log, "initialize");
    let before_sessions = count_log_lines(&request_log, "session/new");
    let first_task = spawn_local_check(rig.port, command_id);
    wait_held_initialize(&rig, &request_log, before_init, command_id);
    assert_scope_denied_while_running(&rig, command_id, &first_task, &request_log, before_sessions)
        .await;
    install_full_session(&rig.state).await;
    let dropped_waiter =
        open_check_request_stream(rig.port, FULL_SESSION, command_id, local_provider_payload());
    wait_until(
        || rig.state.in_flight_check_waiter_count(command_id) == 2,
        "waiter did not enter check wait",
    );
    drop(dropped_waiter);
    wait_until(
        || rig.state.in_flight_check_waiter_count(command_id) == 1,
        "dropped waiter did not leave check wait",
    );
    assert!(!first_task.is_finished());
    assert_eq!(
        count_log_lines(&request_log, "session/new"),
        before_sessions
    );
    open_gate(&gate_path);
    let first = first_task.join().expect("first request thread");
    assert_eq!(first.status, HTTP_OK);
    assert_check_reply_ready(&first.json());
    assert_eq!(rig.state.in_flight_check_waiter_count(command_id), 0);
    assert_eq!(
        count_log_lines(&request_log, "session/new"),
        before_sessions + 1
    );
    rig.shutdown().await;
}

async fn assert_scope_denied_while_running(
    rig: &ClockRig,
    command_id: &str,
    first_task: &std::thread::JoinHandle<common::http::Response>,
    request_log: &str,
    before_sessions: usize,
) {
    rig.state
        .install_test_session(
            READ_ONLY_SESSION,
            &[SCOPE_STATE_READ],
            BASE_SECONDS + SESSION_TTL_SECONDS,
        )
        .await;
    let denied = command_response(
        rig.port,
        READ_ONLY_SESSION,
        command_id,
        CHECK_REQUEST,
        local_provider_payload(),
    );
    let denied_envelope = assert_error(&denied, HTTP_FORBIDDEN, "scope-denied");
    assert_eq!(
        denied_envelope["payload"]["details"]["required_scope"],
        SCOPE_STATE_OPERATE
    );
    assert!(!first_task.is_finished());
    assert_eq!(rig.state.in_flight_check_waiter_count(command_id), 1);
    assert_eq!(count_log_lines(request_log, "session/new"), before_sessions);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b46_a22_dropped_first_client_still_lets_repeat_share_running_check() {
    let (rig, request_log, gate_path) = setup_held_rig("engine-check-leader-drop").await;
    let command_id = "cmd-check-leader-drop";
    let before_init = count_log_lines(&request_log, "initialize");
    let before_sessions = count_log_lines(&request_log, "session/new");
    let dropped_leader =
        open_check_request_stream(rig.port, FULL_SESSION, command_id, local_provider_payload());
    wait_held_initialize(&rig, &request_log, before_init, command_id);
    drop(dropped_leader);
    wait_until(
        || rig.state.in_flight_check_waiter_count(command_id) == 0,
        "dropped leader did not leave check wait",
    );
    let retry_task = spawn_local_check(rig.port, command_id);
    wait_until(
        || rig.state.in_flight_check_waiter_count(command_id) == 1,
        "repeat did not join running check",
    );
    assert_eq!(
        count_log_lines(&request_log, "session/new"),
        before_sessions
    );
    open_gate(&gate_path);
    let retry = retry_task.join().expect("retry thread");
    assert_eq!(retry.status, HTTP_OK);
    assert_check_reply_ready(&retry.json());
    assert_eq!(rig.state.in_flight_check_waiter_count(command_id), 0);
    assert_eq!(
        count_log_lines(&request_log, "session/new"),
        before_sessions + 1
    );
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b46_a22_failed_running_check_returns_same_failure_and_allows_later_retry() {
    let (rig, request_log, gate_path) = setup_held_rig("engine-check-fail-retry").await;
    let command_id = "cmd-check-fail-retry";
    let before_init = count_log_lines(&request_log, "initialize");
    let before_sessions = count_log_lines(&request_log, "session/new");
    rig.http_clock.reset_calls();
    let first_task = spawn_local_check(rig.port, command_id);
    wait_held_initialize(&rig, &request_log, before_init, command_id);
    let second_task = spawn_local_check(rig.port, command_id);
    wait_until(
        || rig.state.in_flight_check_waiter_count(command_id) == 2,
        "second request did not enter check wait",
    );
    assert!(!first_task.is_finished());
    assert!(!second_task.is_finished());
    let calls_while_waiting = rig.http_clock.calls();
    assert_eq!(calls_while_waiting, 2);
    rig.http_clock.set_fail(true);
    open_gate(&gate_path);
    let first_error = assert_error(
        &first_task.join().expect("first thread"),
        HTTP_INTERNAL_ERROR,
        "internal-error",
    );
    let second_error = assert_error(
        &second_task.join().expect("second thread"),
        HTTP_INTERNAL_ERROR,
        "internal-error",
    );
    assert_eq!(second_error, first_error);
    assert_eq!(rig.http_clock.calls(), calls_while_waiting + 1);
    assert_eq!(rig.state.in_flight_check_waiter_count(command_id), 0);
    assert_eq!(
        count_log_lines(&request_log, "session/new"),
        before_sessions + 1
    );
    assert!(
        rig.system
            .store_handle()
            .read_command_record(command_id)
            .await
            .expect("read missing record")
            .is_none()
    );
    assert_retry_succeeds_after_failure(&rig, &request_log, before_sessions).await;
    rig.shutdown().await;
}

async fn assert_retry_succeeds_after_failure(
    rig: &ClockRig,
    request_log: &str,
    before_sessions: usize,
) {
    rig.http_clock.set_fail(false);
    let retry = command_response(
        rig.port,
        FULL_SESSION,
        "cmd-check-fail-retry",
        CHECK_REQUEST,
        local_provider_payload(),
    );
    assert_eq!(retry.status, HTTP_OK);
    assert_check_reply_ready(&retry.json());
    assert_eq!(
        count_log_lines(request_log, "session/new"),
        before_sessions + 2
    );
    let stored = rig
        .system
        .store_handle()
        .read_command_record("cmd-check-fail-retry")
        .await
        .expect("read stored record")
        .expect("stored check record");
    assert_eq!(stored.command_id, "cmd-check-fail-retry");
    assert_eq!(stored.command_name, CHECK_REQUEST);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b46_store_handle_read_command_record_returns_matching_record_only() {
    let rig = spawn_rig("store-single-command-record").await;
    let session = rig_session(rig.port);
    command_payload(
        rig.port,
        &session,
        "cmd-record-one",
        SERVER_SETTINGS_SAVE,
        json!({ PAYLOAD_FIELD_DISPLAY_NAME: "First Name" }),
    );
    command_payload(
        rig.port,
        &session,
        "cmd-record-two",
        SERVER_SETTINGS_SAVE,
        json!({ PAYLOAD_FIELD_DISPLAY_NAME: "Second Name" }),
    );
    let store = rig.system.store_handle();
    assert!(
        store
            .read_command_record("cmd-record-missing")
            .await
            .expect("read missing")
            .is_none()
    );
    let first = store
        .read_command_record("cmd-record-one")
        .await
        .expect("read first")
        .expect("first record");
    assert_eq!(first.command_id, "cmd-record-one");
    assert_eq!(first.command_name, SERVER_SETTINGS_SAVE);
    let second = store
        .read_command_record("cmd-record-two")
        .await
        .expect("read second")
        .expect("second record");
    assert_eq!(second.command_id, "cmd-record-two");
    assert_eq!(second.command_name, SERVER_SETTINGS_SAVE);
    rig.shutdown().await;
}
