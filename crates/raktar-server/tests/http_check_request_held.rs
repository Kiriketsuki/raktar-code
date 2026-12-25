mod common;
mod engine_support;
mod http_check_request_support;

use std::io::Write;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use engine_support::{
    BASE_SECONDS, FIXED_TIME, FRAME_TIMEOUT, assert_error, command_response, count_log_lines,
    fake_agent_path, wait_until,
};
use http_check_request_support::{
    HTTP_OK, MODEL_PAIR_ARG, assert_check_reply_ready, configure_agent, local_provider_payload,
};
use raktar_server::command_task::CommandSystem;
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_ready::ReadyCheckConfig;
use raktar_server::runtime::RuntimeState;
use raktar_server::state_home;
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::Store;
use raktar_wire::{CHECK_REQUEST, PAYLOAD_FIELD_DISPLAY_NAME};
use serde_json::{Value, json};

const MODEL_UPDATE_WAIT_MS: u64 = 200;
const BINDING_POLL_MS: u64 = 10;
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

async fn assert_failed_pair_not_stored(
    rig: &ClockRig,
    command_id: &str,
    request_log: &str,
    before_sessions: usize,
    first_task: std::thread::JoinHandle<common::http::Response>,
    second_task: std::thread::JoinHandle<common::http::Response>,
) {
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
    assert_eq!(rig.state.in_flight_check_waiter_count(command_id), 0);
    assert_eq!(
        count_log_lines(request_log, "session/new"),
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
    assert_failed_pair_not_stored(
        &rig,
        command_id,
        &request_log,
        before_sessions,
        first_task,
        second_task,
    )
    .await;
    assert_eq!(rig.http_clock.calls(), calls_while_waiting + 1);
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
