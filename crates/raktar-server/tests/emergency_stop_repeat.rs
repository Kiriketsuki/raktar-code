mod common;
mod provider_worker_support;
mod turn_support;

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::catalog::BASE_SECONDS;
use common::http::{Response, send_command, start_session};
use common::rig::{HOST, RIG_SECRET, token_for_seconds};
use common::thread_support::MutableClock;
use common::{TempHome, WAIT_TIMEOUT};
use provider_worker_support::{
    WorkerRig, agent_settings, fake_agent_path, fast_config, log_lines, save_agent, stop_rig,
};
use raktar_core::{MAX_ACTION_ATTEMPTS, THREAD_STATUS_INTERRUPTED, THREAD_STATUS_RUNNING};
use raktar_server::command_task::CommandSystem;
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::{ProviderWorkerConfig, WorkerStatus};
use raktar_server::runtime::RuntimeState;
use raktar_server::state_home;
use raktar_store::{ActionRecord, ActionStatus, Store};
use raktar_wire::{EMERGENCY_STOP, SEND_MESSAGE, STOP_THREAD};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const HTTP_OK: u16 = 200;
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const MILLIS_PER_SECOND: i64 = 1_000;
const CEIL_MILLIS_OFFSET: i64 = MILLIS_PER_SECOND - 1;
const FIRST_STOP_SECONDS: i64 = BASE_SECONDS;
const SECOND_STOP_OFFSET_SECONDS: i64 = 10;
const SECOND_STOP_SECONDS: i64 = FIRST_STOP_SECONDS + SECOND_STOP_OFFSET_SECONDS;
const FIRST_STOP_TIME: &str = "2027-01-01T00:00:00Z";
const SECOND_STOP_TIME: &str = "2027-01-01T00:00:10Z";
const STOP_TIMEOUT: Duration = Duration::from_millis(150);
const STOP_TIMEOUT_MIN: Duration = Duration::from_millis(130);
const CLOSE_SESSION_WAIT: Duration = Duration::from_secs(5);
const RELEASING_EMERGENCY_WAIT: Duration = Duration::from_millis(250);
const RELEASED_EMERGENCY_WAIT: Duration = Duration::from_secs(5);
const FIRST_ATTEMPT: i64 = 1;
const SINGLE_CANCEL_COUNT: usize = 1;
const SINGLE_CLOSE_COUNT: usize = 1;
const STOP_TIMEOUT_TAG: &str = "stop-timeout";
const SESSION_CANCEL_METHOD: &str = "session/cancel";
const SESSION_CLOSE_METHOD: &str = "session/close";
const CMD_STOP_FIRST: &str = "cmd-stop-1";
const CMD_STOP_SECOND: &str = "cmd-stop-2";
const CMD_EMERGENCY_FIRST: &str = "cmd-emergency-1";
const CMD_EMERGENCY_SECOND: &str = "cmd-emergency-2";
const CMD_CLEANUP: &str = "cmd-cleanup";
const OUTCOME_RELEASED: &str = "released";
const OUTCOME_RELEASING: &str = "releasing";
const RELEASE_GATE_BYTES: &[u8] = b"go";

struct RouteRig {
    workers: WorkerRig,
    server: HttpServer,
    port: u16,
    session: String,
}

impl RouteRig {
    fn send(&self, command_id: &str, name: &str, payload: Value) -> Response {
        send_command(self.port, &self.session, command_id, name, payload)
    }

    fn spawn_send(
        &self,
        command_id: &str,
        name: &'static str,
        payload: Value,
    ) -> JoinHandle<Response> {
        let port = self.port;
        let session = self.session.clone();
        let command_id = command_id.to_string();
        tokio::task::spawn_blocking(move || {
            send_command(port, &session, &command_id, name, payload)
        })
    }

    async fn shutdown(self) {
        let mut server = self.server;
        server.shutdown().await;
        stop_rig(self.workers).await;
    }
}

async fn start_route_rig(
    name: &str,
    mut config: ProviderWorkerConfig,
    clock: Arc<MutableClock>,
) -> RouteRig {
    let home = TempHome::new(name);
    let workspace = home.path.join("workspace");
    fs::create_dir_all(&workspace).expect("create workspace");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let follow_up = FollowUpConfig {
        clock: clock.clone(),
        ..FollowUpConfig::default()
    };
    let mut system =
        CommandSystem::start_with_follow_up(store, identity.clone(), follow_up).expect("system");
    config.clock = clock.clone();
    let workers = system.start_provider_workers(config);
    let rig = WorkerRig {
        home,
        system,
        workers,
        workspace,
    };
    let state = HttpState::new(
        rig.home.path.clone(),
        identity,
        RuntimeState::new(RIG_SECRET.to_string()),
        clock,
    );
    state.mark_ready(rig.system.handle());
    let listener = tokio::net::TcpListener::bind((HOST, 0))
        .await
        .expect("bind listener");
    let port = listener.local_addr().expect("local addr").port();
    let server = HttpServer::spawn(listener, state);
    let response = start_session(port, &token_for_seconds(FIRST_STOP_SECONDS));
    assert_eq!(response.status, HTTP_OK);
    let session = response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    RouteRig {
        workers: rig,
        server,
        port,
        session,
    }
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

async fn start_running_turn(rig: &RouteRig) -> (String, String) {
    turn_support::seed_ready(&rig.workers, PROJECT_ID, THREAD_ID).await;
    let sent = rig.send(
        "cmd-send-1",
        SEND_MESSAGE,
        json!({
            "thread_id": THREAD_ID,
            "message_id": "message-1",
            "text": "Run one turn",
            "delivery": "automatic",
        }),
    );
    assert_eq!(sent.status, HTTP_OK);
    let projection = turn_support::wait_projection(&rig.workers, THREAD_ID, |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.status == THREAD_STATUS_RUNNING)
    })
    .await;
    let run = projection
        .runs
        .iter()
        .find(|run| run.status == THREAD_STATUS_RUNNING)
        .expect("running run");
    let attempt_id = run.current_attempt.clone().expect("attempt id");
    (run.run_id.clone(), attempt_id)
}

fn has_stop_timeout_error(action: &ActionRecord) -> bool {
    action
        .last_error
        .as_deref()
        .is_some_and(|text| text.contains(STOP_TIMEOUT_TAG))
}

fn count_log_line(path: &str, expected: &str) -> usize {
    log_lines(Path::new(path))
        .iter()
        .filter(|line| line.as_str() == expected)
        .count()
}

async fn wait_log_count(path: &str, expected: &str, count: usize) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        if count_log_line(path, expected) >= count {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {count} {expected} lines"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

async fn wait_path_exists(path: &Path) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        if path.exists() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for marker file"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

async fn wait_command_record(home: &TempHome, command_id: &str) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let store = Store::open(state_home::database_path(&home.path)).expect("open store");
        let present = store
            .command_record(command_id)
            .expect("read command record")
            .is_some();
        if present {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for command record {command_id}"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

async fn wait_workers_stopped(rig: &WorkerRig) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let stopped = rig
            .workers
            .snapshot()
            .workers
            .iter()
            .all(|worker| worker.status == WorkerStatus::Stopped);
        if stopped {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for workers to stop"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

async fn assert_run_stop_time(rig: &WorkerRig, run_id: &str, expected_time: &str) {
    let projection = turn_support::projection_of(rig, THREAD_ID)
        .await
        .expect("thread projection");
    let run = projection
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .expect("run record");
    assert_eq!(run.status, THREAD_STATUS_RUNNING);
    assert_eq!(run.stop_requested_at.as_deref(), Some(expected_time));
}

fn assert_emergency_outcome(response: &Response, expected_outcome: &str) {
    assert_eq!(
        response.status,
        HTTP_OK,
        "unexpected body: {}",
        String::from_utf8_lossy(&response.body)
    );
    let payload = response.json()["payload"].clone();
    assert_eq!(payload["outcome"], expected_outcome);
    assert_eq!(payload["shared_thread_ids"], json!([]));
    assert!(payload["cursor"].as_i64().is_some());
}

async fn start_blocking_close_rig(
    name: &str,
    emergency_wait: Duration,
) -> (RouteRig, String, std::path::PathBuf, std::path::PathBuf) {
    let clock = MutableClock::new(FIRST_STOP_TIME, FIRST_STOP_SECONDS);
    let mut config = fast_config();
    config.close_session_timeout = CLOSE_SESSION_WAIT;
    config.emergency_stop_wait = emergency_wait;
    let rig = start_route_rig(name, config, clock).await;
    let arrived = rig.workers.home.path.join("close-arrived.txt");
    let gate = rig.workers.home.path.join("close-release.txt");
    let arrived_text = arrived.to_string_lossy().into_owned();
    let gate_text = gate.to_string_lossy().into_owned();
    let log = save_scripted_agent(
        &rig.workers,
        "cmd-agent-close",
        &[
            "--turn-script",
            "wait-cancel",
            "--ignore-cancel",
            "--close-session",
            "--close-arrived-file",
            &arrived_text,
            "--close-wait-for",
            &gate_text,
        ],
    )
    .await;
    let _ = start_running_turn(&rig).await;
    (rig, log, arrived, gate)
}

async fn send_stop_and_wait_timeout(
    rig: &RouteRig,
    command_id: &str,
    attempt_id: &str,
) -> (ActionRecord, Duration) {
    let action_id = format!("turn-stop:{attempt_id}:{command_id}");
    let started = Instant::now();
    let reply = rig.send(command_id, STOP_THREAD, json!({"thread_id": THREAD_ID}));
    assert_eq!(reply.status, HTTP_OK);
    let action = turn_support::wait_action(&rig.workers.home, |action| {
        action.action_id == action_id
            && action.status == ActionStatus::Pending
            && action.attempt_count == FIRST_ATTEMPT
            && has_stop_timeout_error(action)
    })
    .await;
    (action, started.elapsed())
}

async fn drive_stop_action_to_failed(
    rig: &RouteRig,
    clock: &MutableClock,
    mut action: ActionRecord,
) -> ActionRecord {
    let max_attempts = i64::try_from(MAX_ACTION_ATTEMPTS).expect("max action attempts");
    while action.status != ActionStatus::Failed {
        let next_attempt = action.attempt_count + FIRST_ATTEMPT;
        assert!(next_attempt <= max_attempts, "unexpected stop retries");
        let next_seconds = (action.available_at + CEIL_MILLIS_OFFSET) / MILLIS_PER_SECOND;
        assert!(next_seconds < SECOND_STOP_SECONDS);
        let next_time = format!("2027-01-01T00:00:{:02}Z", next_seconds - FIRST_STOP_SECONDS);
        clock.set(&next_time, next_seconds);
        rig.workers
            .system
            .follow_up_handle()
            .wake()
            .expect("wake follow-up");
        let action_id = action.action_id.clone();
        action = turn_support::wait_action(&rig.workers.home, |row| {
            row.action_id == action_id
                && row.attempt_count == next_attempt
                && row.status != ActionStatus::Running
                && has_stop_timeout_error(row)
        })
        .await;
    }
    assert_eq!(action.attempt_count, max_attempts);
    action
}

async fn assert_worker_ready_and_cleanup(rig: RouteRig) {
    let worker = rig
        .workers
        .workers
        .snapshot()
        .workers
        .into_iter()
        .next()
        .expect("worker record");
    assert_eq!(worker.status, WorkerStatus::Ready);
    let cleanup = rig.send(CMD_CLEANUP, EMERGENCY_STOP, json!({"thread_id": THREAD_ID}));
    assert_emergency_outcome(&cleanup, OUTCOME_RELEASED);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b20_owner_note_second_stop_after_timeout_sends_again_and_restarts_wait() {
    let clock = MutableClock::new(FIRST_STOP_TIME, FIRST_STOP_SECONDS);
    let mut config = fast_config();
    config.stop_confirmation_timeout = STOP_TIMEOUT;
    config.emergency_stop_wait = RELEASED_EMERGENCY_WAIT;
    let rig = start_route_rig("second-stop-timeout", config, clock.clone()).await;
    let log = save_scripted_agent(
        &rig.workers,
        "cmd-agent-second-stop",
        &["--turn-script", "wait-cancel", "--ignore-cancel"],
    )
    .await;
    let (run_id, attempt_id) = start_running_turn(&rig).await;
    let (first_action, first_elapsed) =
        send_stop_and_wait_timeout(&rig, CMD_STOP_FIRST, &attempt_id).await;
    assert!(first_elapsed >= STOP_TIMEOUT_MIN);
    wait_log_count(&log, SESSION_CANCEL_METHOD, SINGLE_CANCEL_COUNT).await;
    assert_eq!(
        count_log_line(&log, SESSION_CANCEL_METHOD),
        SINGLE_CANCEL_COUNT
    );
    assert_run_stop_time(&rig.workers, &run_id, FIRST_STOP_TIME).await;

    let first_failed = drive_stop_action_to_failed(&rig, &clock, first_action).await;
    assert_eq!(first_failed.status, ActionStatus::Failed);
    let failed_cancels = usize::try_from(MAX_ACTION_ATTEMPTS).expect("max stop cancels");
    wait_log_count(&log, SESSION_CANCEL_METHOD, failed_cancels).await;
    assert_eq!(count_log_line(&log, SESSION_CANCEL_METHOD), failed_cancels);

    clock.set(SECOND_STOP_TIME, SECOND_STOP_SECONDS);
    let (second_action, second_elapsed) =
        send_stop_and_wait_timeout(&rig, CMD_STOP_SECOND, &attempt_id).await;
    assert!(second_elapsed >= STOP_TIMEOUT_MIN);
    assert_eq!(
        second_action.created_at,
        SECOND_STOP_SECONDS * MILLIS_PER_SECOND
    );
    assert!(second_action.available_at > second_action.created_at);
    let expected_cancels = failed_cancels + SINGLE_CANCEL_COUNT;
    wait_log_count(&log, SESSION_CANCEL_METHOD, expected_cancels).await;
    assert_eq!(
        count_log_line(&log, SESSION_CANCEL_METHOD),
        expected_cancels
    );
    assert_run_stop_time(&rig.workers, &run_id, SECOND_STOP_TIME).await;
    assert_worker_ready_and_cleanup(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b25_b45_b52_second_emergency_stop_during_close_sends_no_second_close_and_returns_releasing()
 {
    let (rig, log, arrived, gate) =
        start_blocking_close_rig("second-emergency-releasing", RELEASING_EMERGENCY_WAIT).await;
    let first_task = rig.spawn_send(
        CMD_EMERGENCY_FIRST,
        EMERGENCY_STOP,
        json!({"thread_id": THREAD_ID}),
    );
    wait_path_exists(&arrived).await;
    let second_task = rig.spawn_send(
        CMD_EMERGENCY_SECOND,
        EMERGENCY_STOP,
        json!({"thread_id": THREAD_ID}),
    );
    let first_reply = first_task.await.expect("first emergency join");
    let second_reply = second_task.await.expect("second emergency join");
    assert_emergency_outcome(&first_reply, OUTCOME_RELEASING);
    assert_emergency_outcome(&second_reply, OUTCOME_RELEASING);
    assert_eq!(
        count_log_line(&log, SESSION_CLOSE_METHOD),
        SINGLE_CLOSE_COUNT
    );
    fs::write(&gate, RELEASE_GATE_BYTES).expect("release close gate");
    wait_workers_stopped(&rig.workers).await;
    assert_eq!(
        count_log_line(&log, SESSION_CLOSE_METHOD),
        SINGLE_CLOSE_COUNT
    );
    let projection = turn_support::wait_projection(&rig.workers, THREAD_ID, |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.status == THREAD_STATUS_INTERRUPTED)
    })
    .await;
    assert_eq!(projection.thread.status, THREAD_STATUS_INTERRUPTED);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b25_b45_b52_second_emergency_stop_during_close_sends_no_second_close_and_returns_released()
{
    let (rig, log, arrived, gate) =
        start_blocking_close_rig("second-emergency-released", RELEASED_EMERGENCY_WAIT).await;
    let first_task = rig.spawn_send(
        CMD_EMERGENCY_FIRST,
        EMERGENCY_STOP,
        json!({"thread_id": THREAD_ID}),
    );
    wait_path_exists(&arrived).await;
    let second_task = rig.spawn_send(
        CMD_EMERGENCY_SECOND,
        EMERGENCY_STOP,
        json!({"thread_id": THREAD_ID}),
    );
    wait_command_record(&rig.workers.home, CMD_EMERGENCY_SECOND).await;
    fs::write(&gate, RELEASE_GATE_BYTES).expect("release close gate");
    let first_reply = first_task.await.expect("first emergency join");
    let second_reply = second_task.await.expect("second emergency join");
    assert_emergency_outcome(&first_reply, OUTCOME_RELEASED);
    assert_emergency_outcome(&second_reply, OUTCOME_RELEASED);
    wait_workers_stopped(&rig.workers).await;
    assert_eq!(
        count_log_line(&log, SESSION_CLOSE_METHOD),
        SINGLE_CLOSE_COUNT
    );
    let projection = turn_support::wait_projection(&rig.workers, THREAD_ID, |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.status == THREAD_STATUS_INTERRUPTED)
    })
    .await;
    assert_eq!(projection.thread.status, THREAD_STATUS_INTERRUPTED);
    rig.shutdown().await;
}
