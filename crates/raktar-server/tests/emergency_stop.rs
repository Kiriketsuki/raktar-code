mod common;
mod provider_worker_support;
mod turn_support;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::WAIT_TIMEOUT;
use common::catalog::BASE_SECONDS;
use common::http::{Response, send_command, start_session};
use common::rig::{HOST, RIG_SECRET, TestClock, token_for_seconds};
use provider_worker_support::{
    WorkerRig, agent_settings, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
    wait_log_line,
};
use raktar_core::{
    ACTIVITY_ITEM_STATUS_INTERRUPTED, ACTIVITY_ITEM_TYPE_ERROR, THREAD_STATUS_INTERRUPTED,
};
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::ProviderWorkerConfig;
use raktar_server::runtime::RuntimeState;
use raktar_server::thread_parts::ThreadProjection;
use raktar_wire::{EMERGENCY_STOP, SEND_MESSAGE, SET_THREAD_PERMISSION_MODE, STOP_THREAD};
use serde_json::{Value, json};

const STATE_OPERATE_SCOPE: &str = "state-operate";
const PROCESS_EXIT_WAIT: Duration = Duration::from_secs(5);
const PROCESS_POLL: Duration = Duration::from_millis(20);

struct RouteRig {
    workers: WorkerRig,
    server: HttpServer,
    state: HttpState,
    port: u16,
    session: String,
    _clock: Arc<TestClock>,
}

impl RouteRig {
    fn send(&self, command_id: &str, name: &str, payload: Value) -> Response {
        send_command(self.port, &self.session, command_id, name, payload)
    }

    async fn shutdown(self) {
        let mut server = self.server;
        server.shutdown().await;
        stop_rig(self.workers).await;
    }
}

async fn start_route_rig(name: &str, config: ProviderWorkerConfig) -> RouteRig {
    let workers = start_rig(name, config).await;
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
    let response = start_session(port, &token_for_seconds(BASE_SECONDS));
    assert_eq!(response.status, 200);
    let session = response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    RouteRig {
        workers,
        server,
        state,
        port,
        session,
        _clock: clock,
    }
}

fn send_payload(thread_id: &str, message_id: &str, delivery: &str) -> Value {
    json!({
        "thread_id": thread_id,
        "message_id": message_id,
        "text": "Run one turn",
        "delivery": delivery,
    })
}

fn assert_error(response: &Response, status: u16, tag: &str) -> Value {
    assert_eq!(
        response.status,
        status,
        "unexpected body: {}",
        String::from_utf8_lossy(&response.body)
    );
    let envelope = response.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["payload"]["tag"], tag);
    envelope
}

async fn save_scripted_agent(rig: &WorkerRig, command_id: &str, script_args: &[&str]) -> String {
    let binary = fake_agent_path();
    let request_log = rig.home.path.join(format!("{command_id}-requests.txt"));
    let log_text = request_log.to_string_lossy().into_owned();
    let mut arguments: Vec<String> = script_args.iter().map(|item| (*item).to_string()).collect();
    arguments.push("--request-log".to_string());
    arguments.push(log_text.clone());
    save_agent(rig, command_id, agent_settings(&binary, &arguments)).await;
    log_text
}

async fn thread_projection(rig: &WorkerRig, thread_id: &str) -> ThreadProjection {
    let store = rig.system.store_handle();
    tokio::time::timeout(
        WAIT_TIMEOUT,
        raktar_server::thread_parts::thread_projection(&store, thread_id),
    )
    .await
    .expect("projection timeout")
    .expect("projection result")
    .expect("projection present")
}

async fn wait_projection<F>(rig: &WorkerRig, thread_id: &str, mut predicate: F) -> ThreadProjection
where
    F: FnMut(&ThreadProjection) -> bool,
{
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        let projection = thread_projection(rig, thread_id).await;
        if predicate(&projection) {
            return projection;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for thread projection"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn wait_pid_file(path: &Path) -> u32 {
    let deadline = Instant::now() + PROCESS_EXIT_WAIT;
    loop {
        if let Ok(text) = std::fs::read_to_string(path)
            && let Ok(pid) = text.trim().parse::<u32>()
        {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for agent pid file"
        );
        tokio::time::sleep(PROCESS_POLL).await;
    }
}

async fn wait_process_ended(pid: u32) {
    let deadline = Instant::now() + PROCESS_EXIT_WAIT;
    loop {
        if !process_alive(pid) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the agent process stayed alive after emergency stop"
        );
        tokio::time::sleep(PROCESS_POLL).await;
    }
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    let filter = format!("PID eq {pid}");
    let output = Command::new("tasklist.exe")
        .args(["/FI", &filter, "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist runs");
    let text = String::from_utf8_lossy(&output.stdout);
    text.contains(&format!("\"{pid}\""))
}

#[cfg(not(windows))]
fn process_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a6_a18_b24_b25_b45_b52_stop_then_emergency_stop_releases_and_holds_queue() {
    let mut config = fast_config();
    config.emergency_stop_wait = Duration::from_secs(3);
    let rig = start_route_rig("emergency-released", config).await;
    let pid_file = rig.workers.home.path.join("agent-released.pid");
    let pid_text = pid_file.to_string_lossy().into_owned();
    let _log = save_scripted_agent(
        &rig.workers,
        "cmd-agent-released",
        &[
            "--turn-script",
            "wait-cancel",
            "--ignore-cancel",
            "--pid-file",
            &pid_text,
        ],
    )
    .await;
    turn_support::seed_ready(&rig.workers, "project-1", "thread-1").await;
    let sent = rig.send(
        "cmd-send-1",
        SEND_MESSAGE,
        send_payload("thread-1", "message-1", "automatic"),
    );
    assert_eq!(sent.status, 200);
    let queued = rig.send(
        "cmd-send-2",
        SEND_MESSAGE,
        send_payload("thread-1", "message-2", "queue"),
    );
    assert_eq!(queued.status, 200);
    let projection = wait_projection(&rig.workers, "thread-1", |projection| {
        projection.runs.iter().any(|run| run.status == "running")
    })
    .await;
    let run_id = projection
        .runs
        .iter()
        .find(|run| run.status == "running")
        .expect("running run")
        .run_id
        .clone();
    let agent_pid = wait_pid_file(&pid_file).await;
    let stopped = rig.send("cmd-stop", STOP_THREAD, json!({"thread_id": "thread-1"}));
    assert_eq!(stopped.status, 200);
    let response = rig.send(
        "cmd-emergency",
        EMERGENCY_STOP,
        json!({"thread_id": "thread-1"}),
    );
    assert_eq!(
        response.status,
        200,
        "unexpected body: {}",
        String::from_utf8_lossy(&response.body)
    );
    let payload = response.json()["payload"].clone();
    assert_eq!(payload["outcome"], "released");
    assert_eq!(payload["shared_thread_ids"], json!([]));
    assert!(payload["cursor"].as_i64().is_some());

    let projection = wait_projection(&rig.workers, "thread-1", |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.run_id == run_id && run.status == THREAD_STATUS_INTERRUPTED)
    })
    .await;
    let run = projection
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .expect("interrupted run");
    assert_eq!(run.status, THREAD_STATUS_INTERRUPTED);
    let attempt_id = run.current_attempt.clone().expect("attempt id");
    let attempt = projection
        .attempts
        .iter()
        .find(|attempt| attempt.attempt_id == attempt_id)
        .expect("attempt");
    assert_eq!(attempt.status, ACTIVITY_ITEM_STATUS_INTERRUPTED);
    let queued = projection
        .runs
        .iter()
        .find(|run| run.run_id != run_id)
        .expect("queued run");
    assert_eq!(queued.status, "queued");
    assert!(queued.on_hold);
    assert_eq!(projection.thread.status, THREAD_STATUS_INTERRUPTED);
    assert!(
        projection
            .items
            .iter()
            .all(|item| item.item_type != ACTIVITY_ITEM_TYPE_ERROR)
    );
    assert_eq!(
        rig.workers.workers.snapshot().workers[0].status,
        raktar_server::provider_worker::WorkerStatus::Stopped
    );
    wait_process_ended(agent_pid).await;
    let after_end = rig.send(
        "cmd-emergency-after",
        EMERGENCY_STOP,
        json!({"thread_id": "thread-1"}),
    );
    assert_eq!(after_end.status, 200);
    assert_eq!(after_end.json()["payload"]["outcome"], "released");
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a13_b45_b52_emergency_stop_returns_releasing_when_worker_stays_silent() {
    let mut config = fast_config();
    config.close_session_timeout = Duration::from_secs(1);
    config.emergency_stop_wait = Duration::from_millis(200);
    let rig = start_route_rig("emergency-releasing", config).await;
    let never = rig.workers.home.path.join("never-written");
    let never_text = never.to_string_lossy().into_owned();
    let log = save_scripted_agent(
        &rig.workers,
        "cmd-agent-releasing",
        &[
            "--turn-script",
            "wait-cancel",
            "--ignore-cancel",
            "--close-session",
            "--close-wait-for",
            &never_text,
        ],
    )
    .await;
    turn_support::seed_ready(&rig.workers, "project-1", "thread-1").await;
    let sent = rig.send(
        "cmd-send-1",
        SEND_MESSAGE,
        send_payload("thread-1", "message-1", "automatic"),
    );
    assert_eq!(sent.status, 200);
    wait_projection(&rig.workers, "thread-1", |projection| {
        projection.runs.iter().any(|run| run.status == "running")
    })
    .await;
    let started = Instant::now();
    let response = rig.send(
        "cmd-emergency",
        EMERGENCY_STOP,
        json!({"thread_id": "thread-1"}),
    );
    let elapsed = started.elapsed();
    assert_eq!(response.status, 200);
    let payload = response.json()["payload"].clone();
    assert_eq!(payload["outcome"], "releasing");
    assert_eq!(payload["shared_thread_ids"], json!([]));
    assert!(elapsed >= Duration::from_millis(180), "elapsed {elapsed:?}");
    assert!(elapsed < Duration::from_millis(900), "elapsed {elapsed:?}");
    let projection = wait_projection(&rig.workers, "thread-1", |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.status == THREAD_STATUS_INTERRUPTED)
    })
    .await;
    assert!(projection.pending_requests.is_empty());
    wait_log_line(Path::new(log.as_str()), "session/close").await;
    let deadline = Instant::now() + PROCESS_EXIT_WAIT;
    loop {
        let stopped =
            rig.workers.workers.snapshot().workers.iter().all(|worker| {
                worker.status == raktar_server::provider_worker::WorkerStatus::Stopped
            });
        if stopped {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the provider worker did not end after the releasing reply"
        );
        tokio::time::sleep(PROCESS_POLL).await;
    }
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a6_b27_e8_e10_superseded_run_and_failed_emergency_stop_change_nothing() {
    let rig = start_route_rig("emergency-superseded", fast_config()).await;
    let _log = save_scripted_agent(
        &rig.workers,
        "cmd-agent-superseded",
        &["--turn-script", "wait-cancel", "--ignore-cancel"],
    )
    .await;
    turn_support::seed_ready(&rig.workers, "project-1", "thread-1").await;
    let sent = rig.send(
        "cmd-send-1",
        SEND_MESSAGE,
        send_payload("thread-1", "message-1", "automatic"),
    );
    assert_eq!(sent.status, 200);
    let before = wait_projection(&rig.workers, "thread-1", |projection| {
        projection.runs.iter().any(|run| run.status == "running")
    })
    .await;
    let wrong = rig.send(
        "cmd-superseded",
        EMERGENCY_STOP,
        json!({"thread_id": "thread-1", "run_id": "not-the-current-run"}),
    );
    let envelope = assert_error(&wrong, 409, "conflict");
    assert_eq!(envelope["payload"]["details"]["reason"], "superseded");
    let after = thread_projection(&rig.workers, "thread-1").await;
    assert_eq!(after.runs, before.runs);
    assert_eq!(after.thread.status, "running");

    let too_long = "a".repeat(257);
    let long_id = rig.send(
        "cmd-long",
        EMERGENCY_STOP,
        json!({"thread_id": "thread-1", "run_id": too_long}),
    );
    assert_error(&long_id, 400, "invalid-request");

    let failure = rig.send(
        "cmd-project",
        EMERGENCY_STOP,
        json!({"thread_id": "thread-1"}),
    );
    assert_error(&failure, 409, "conflict");
    let unchanged = thread_projection(&rig.workers, "thread-1").await;
    assert_eq!(unchanged.runs, before.runs);
    let cleanup = rig
        .send(
            "cmd-cleanup",
            EMERGENCY_STOP,
            json!({"thread_id": "thread-1"}),
        )
        .json();
    assert_eq!(cleanup["kind"], "reply");
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b197_a73_owner_request_while_worker_closes_is_cancelled_with_no_card() {
    let mut config = fast_config();
    config.close_session_timeout = Duration::from_secs(3);
    config.emergency_stop_wait = Duration::from_secs(3);
    let rig = start_route_rig("emergency-close-request", config).await;
    let outcome_file = rig.workers.home.path.join("permission-outcome.txt");
    let outcome_text = outcome_file.to_string_lossy().into_owned();
    let log = save_scripted_agent(
        &rig.workers,
        "cmd-agent-close-request",
        &[
            "--turn-script",
            "full",
            "--prompt-delay-ms",
            "800",
            "--close-session",
            "--close-session-delay-ms",
            "1500",
            "--permission-outcome-file",
            &outcome_text,
        ],
    )
    .await;
    turn_support::seed_ready_with_mode(&rig.workers, "project-1", "thread-1", "ask_first").await;
    let sent = rig.send(
        "cmd-send",
        SEND_MESSAGE,
        send_payload("thread-1", "message-1", "automatic"),
    );
    assert_eq!(sent.status, 200);
    wait_log_line(Path::new(log.as_str()), "session/prompt").await;
    let response = rig.send(
        "cmd-emergency",
        EMERGENCY_STOP,
        json!({"thread_id": "thread-1"}),
    );
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["payload"]["outcome"], "released");
    wait_log_line(Path::new(log.as_str()), "session/close").await;
    let deadline = Instant::now() + PROCESS_EXIT_WAIT;
    loop {
        if std::fs::read_to_string(&outcome_file).is_ok_and(|text| text == "cancelled") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the agent request did not get the cancelled outcome"
        );
        tokio::time::sleep(PROCESS_POLL).await;
    }
    let projection = thread_projection(&rig.workers, "thread-1").await;
    assert!(projection.pending_requests.is_empty());
    assert!(
        projection
            .items
            .iter()
            .all(|item| item.item_type != raktar_core::ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST)
    );
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b23_b24_b25_b56_scopes_cover_emergency_stop_and_permission_mode() {
    let rig = start_route_rig("emergency-scopes", fast_config()).await;
    turn_support::seed_ready(&rig.workers, "project-1", "thread-1").await;
    rig.state
        .install_test_session("read-only", &["state-read"], BASE_SECONDS + 1_000)
        .await;
    let before = thread_projection(&rig.workers, "thread-1").await;
    let cases = [
        (
            "cmd-emergency-denied",
            EMERGENCY_STOP,
            json!({"thread_id": "thread-1"}),
        ),
        (
            "cmd-mode-denied",
            SET_THREAD_PERMISSION_MODE,
            json!({"thread_id": "thread-1", "permission_mode": "ask_first"}),
        ),
    ];
    for (command_id, name, payload) in cases {
        let response = send_command(rig.port, "read-only", command_id, name, payload);
        let envelope = assert_error(&response, 403, "scope-denied");
        assert_eq!(
            envelope["payload"]["details"]["required_scope"],
            STATE_OPERATE_SCOPE
        );
    }
    let after = thread_projection(&rig.workers, "thread-1").await;
    assert_eq!(after, before);
    rig.shutdown().await;
}
