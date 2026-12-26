//! Integration tests for Spec 04 open steps.
//! Covers rows P3-1, P3-2, P3-5, and A24E-1.

mod common;
mod engine_support;
mod provider_worker_support;
mod turn_support;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::catalog::BASE_SECONDS;
use common::http::{Response, send_command, start_session};
use common::rig::{HOST, RIG_SECRET, TestClock, token_for_seconds};
use engine_support::{
    HTTP_CONFLICT, HTTP_NOT_FOUND, HTTP_OK, NOT_FOUND_TAG, UNKNOWN_THREAD_REASON, assert_error,
    command_payload, command_response, project_payload, rig_session, seed_provider, send_payload,
    spawn_rig, thread_payload, workspace_folder,
};
use provider_worker_support::{
    WorkerRig, agent_settings, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
    wait_log_line,
};
use raktar_core::{
    DeliveryChoice, PERMISSION_MODE_ASK_FIRST, PERMISSION_MODE_UNRESTRICTED, RunReply,
    STOP_ACTION_KIND, THREAD_STATUS_COMPLETED, THREAD_STATUS_INTERRUPTED, THREAD_STATUS_QUEUED,
    THREAD_STATUS_RUNNING,
};
use raktar_server::command_task::{CommandHandle, RunCommandOutcome};
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::runtime::RuntimeState;
use raktar_store::{ActionRecord, EventFilter};
use raktar_wire::{
    CREATE_THREAD, DELIVERY_AUTOMATIC, DELIVERY_QUEUE, DELIVERY_STEER, EMERGENCY_STOP,
    PROJECT_CREATE, SEND_MESSAGE, SET_THREAD_PERMISSION_MODE, STOP_THREAD,
};
use serde_json::{Value, json};

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const DUPLICATE_THREAD_ID: &str = "thread-dup-msg";
const UNKNOWN_THREAD_ID: &str = "missing-thread";
const CMD_PROJECT: &str = "cmd-project";
const CMD_THREAD: &str = "cmd-thread";
const CMD_SEND_FIRST: &str = "cmd-send-1";
const CMD_SEND_SECOND: &str = "cmd-send-2";
const CMD_CREATE_DUP: &str = "cmd-create-dup";
const CMD_STEER_FIRST: &str = "cmd-steer-1";
const CMD_STEER_DUP: &str = "cmd-steer-dup";
const CMD_STOP_FIRST: &str = "cmd-stop-1";
const CMD_MODE_SWITCH: &str = "cmd-mode-unrestricted";
const CMD_EMERGENCY_UNKNOWN: &str = "cmd-emergency-unknown";
const CMD_AGENT: &str = "cmd-agent";
const MSG_FIRST: &str = "msg-1";
const MSG_STEER: &str = "msg-steer-1";
const FIRST_TEXT: &str = "Original message text";
const CHANGED_TEXT: &str = "Changed message text";
const STEER_TEXT: &str = "Original steer text";
const CONFLICT_TAG: &str = "conflict";
const SESSION_PROMPT: &str = "session/prompt";
const PROMPT_GATE_FILE: &str = "prompt.go";
const PROMPT_GATE_BYTES: &[u8] = b"go";
const MANY_COUNT: usize = 40;
const SINGLE_STOP_ACTION: usize = 1;

struct RouteRig {
    workers: WorkerRig,
    server: HttpServer,
    port: u16,
    session: String,
    _clock: Arc<TestClock>,
}

struct SnapshotCounts {
    all_events: usize,
    command_events: usize,
    all_actions: usize,
    stop_actions: usize,
    run_count: usize,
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

async fn start_route_rig_with_gate(
    name: &str,
    gate_name: Option<&str>,
    base_args: &[&str],
) -> (RouteRig, PathBuf, Option<PathBuf>) {
    let workers = start_rig(name, fast_config()).await;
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
    let server = HttpServer::spawn(listener, state);
    let response = start_session(port, &token_for_seconds(BASE_SECONDS));
    assert_eq!(response.status, HTTP_OK);
    let session = response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    let request_log = workers.home.path.join("requests.txt");
    let mut arguments: Vec<String> = base_args.iter().map(|item| (*item).to_string()).collect();
    let gate_path = gate_name.map(|file| workers.home.path.join(file));
    if let Some(gate) = &gate_path {
        arguments.push("--prompt-wait-for".to_string());
        arguments.push(gate.to_string_lossy().into_owned());
    }
    arguments.push("--request-log".to_string());
    arguments.push(request_log.to_string_lossy().into_owned());
    let binary = fake_agent_path();
    save_agent(&workers, CMD_AGENT, agent_settings(&binary, &arguments)).await;
    let rig = RouteRig {
        workers,
        server,
        port,
        session,
        _clock: clock,
    };
    (rig, request_log, gate_path)
}

async fn start_route_rig(name: &str, script_args: &[&str]) -> (RouteRig, PathBuf) {
    let (rig, request_log, _) = start_route_rig_with_gate(name, None, script_args).await;
    (rig, request_log)
}

async fn snapshot_counts(
    handle: &CommandHandle,
    home: &common::TempHome,
    command_id: &str,
) -> SnapshotCounts {
    let all_events = handle
        .read_events(EventFilter::default())
        .await
        .expect("all events")
        .len();
    let filter = EventFilter {
        command_id: Some(command_id.to_string()),
        ..EventFilter::default()
    };
    let command_events = handle
        .read_events(filter)
        .await
        .expect("command events")
        .len();
    let actions: Vec<ActionRecord> = turn_support::stored_actions(home);
    let stop_actions = actions
        .iter()
        .filter(|action| action.kind == STOP_ACTION_KIND)
        .count();
    let run_count = handle.decision_state().await.expect("state").runs().count();
    SnapshotCounts {
        all_events,
        command_events,
        all_actions: actions.len(),
        stop_actions,
        run_count,
    }
}

fn assert_counts_equal(before: &SnapshotCounts, after: &SnapshotCounts) {
    assert_eq!(after.all_events, before.all_events);
    assert_eq!(after.command_events, before.command_events);
    assert_eq!(after.all_actions, before.all_actions);
    assert_eq!(after.stop_actions, before.stop_actions);
    assert_eq!(after.run_count, before.run_count);
}

async fn setup_rig_with_thread(name: &str) -> (common::rig::Rig, String) {
    let rig = spawn_rig(name).await;
    seed_provider(rig.system.handle()).await;
    let root = workspace_folder(&rig.home);
    let session = rig_session(rig.port);
    command_payload(
        rig.port,
        &session,
        CMD_PROJECT,
        PROJECT_CREATE,
        project_payload(PROJECT_ID, "Project", &root),
    );
    command_payload(
        rig.port,
        &session,
        CMD_THREAD,
        CREATE_THREAD,
        thread_payload(PROJECT_ID, THREAD_ID, "Thread"),
    );
    (rig, session)
}

async fn wait_message_item_text(rig: &WorkerRig, item_id: &str) -> String {
    let projection = turn_support::wait_projection(rig, THREAD_ID, |projection| {
        projection.items.iter().any(|item| item.item_id == item_id)
    })
    .await;
    let item = projection
        .items
        .iter()
        .find(|item| item.item_id == item_id)
        .expect("message item");
    turn_support::body_text(item, "text")
        .expect("message text")
        .to_string()
}

fn send_http_ok(rig: &RouteRig, command_id: &str, message_id: &str, text: &str, delivery: &str) {
    let response = rig.send(
        command_id,
        SEND_MESSAGE,
        send_payload(THREAD_ID, message_id, text, delivery),
    );
    assert_eq!(response.status, HTTP_OK);
}

fn expect_message_sent(outcome: &RunCommandOutcome) -> (i64, String) {
    match outcome {
        RunCommandOutcome::Accepted {
            reply:
                RunReply::MessageSent {
                    thread_id,
                    message_id,
                    run_id,
                },
            cursor,
        } => {
            assert_eq!(thread_id, THREAD_ID);
            assert_eq!(message_id, MSG_FIRST);
            (*cursor, run_id.clone())
        }
        other => panic!("unexpected send outcome: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec04_a10_a36_send_message_repeat_returns_stored_reply_without_duplicates() {
    let (rig, session) = setup_rig_with_thread("spec04-send-repeat").await;
    let handle = rig.system.handle();
    let first = handle
        .send_message(
            CMD_SEND_FIRST,
            THREAD_ID,
            MSG_FIRST,
            FIRST_TEXT,
            DeliveryChoice::Automatic,
        )
        .await
        .expect("first send");
    assert!(!first.repeat);
    let (first_cursor, first_run_id) = expect_message_sent(&first.outcome);
    let before = snapshot_counts(&handle, &rig.home, CMD_SEND_FIRST).await;

    let repeat = handle
        .send_message(
            CMD_SEND_FIRST,
            THREAD_ID,
            MSG_FIRST,
            CHANGED_TEXT,
            DeliveryChoice::Queue,
        )
        .await
        .expect("repeat send");
    assert!(repeat.repeat);
    let (repeat_cursor, repeat_run_id) = expect_message_sent(&repeat.outcome);
    assert_eq!(repeat_cursor, first_cursor);
    assert_eq!(repeat_run_id, first_run_id);

    let http_repeat = command_payload(
        rig.port,
        &session,
        CMD_SEND_FIRST,
        SEND_MESSAGE,
        send_payload(THREAD_ID, MSG_FIRST, CHANGED_TEXT, DELIVERY_QUEUE),
    );
    assert_eq!(http_repeat["cursor"], first_cursor);
    let after = snapshot_counts(&handle, &rig.home, CMD_SEND_FIRST).await;
    assert_counts_equal(&before, &after);
    rig.shutdown().await;
}

async fn start_wait_cancel_run(rig: &RouteRig, log: &Path) -> String {
    turn_support::seed_ready(&rig.workers, PROJECT_ID, THREAD_ID).await;
    send_http_ok(
        rig,
        CMD_SEND_FIRST,
        MSG_FIRST,
        FIRST_TEXT,
        DELIVERY_AUTOMATIC,
    );
    wait_log_line(log, SESSION_PROMPT).await;
    let projection = turn_support::wait_projection(&rig.workers, THREAD_ID, |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.status == THREAD_STATUS_RUNNING)
    })
    .await;
    projection
        .runs
        .iter()
        .find(|run| run.status == THREAD_STATUS_RUNNING)
        .expect("running run")
        .run_id
        .clone()
}

fn expect_thread_stopped(outcome: &RunCommandOutcome, expected_run: &str) -> i64 {
    match outcome {
        RunCommandOutcome::Accepted {
            reply: RunReply::ThreadStopped { run_id },
            cursor,
        } => {
            assert_eq!(run_id.as_deref(), Some(expected_run));
            *cursor
        }
        other => panic!("unexpected stop outcome: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec04_a10_a36_stop_thread_repeat_returns_stored_reply_without_duplicates() {
    let (rig, log) = start_route_rig("spec04-stop-repeat", &["--turn-script", "wait-cancel"]).await;
    let handle = rig.workers.system.handle();
    let run_id = start_wait_cancel_run(&rig, &log).await;

    let first = handle
        .stop_thread(CMD_STOP_FIRST, THREAD_ID)
        .await
        .expect("first stop");
    assert!(!first.repeat);
    let stop_cursor = expect_thread_stopped(&first.outcome, &run_id);
    turn_support::wait_run_status(&rig.workers, THREAD_ID, &run_id, THREAD_STATUS_INTERRUPTED)
        .await;
    let before = snapshot_counts(&handle, &rig.workers.home, CMD_STOP_FIRST).await;
    assert!(before.command_events > 0);
    assert_eq!(before.stop_actions, SINGLE_STOP_ACTION);

    let repeat = handle
        .stop_thread(CMD_STOP_FIRST, THREAD_ID)
        .await
        .expect("repeat stop");
    assert!(repeat.repeat);
    assert_eq!(repeat.outcome, first.outcome);
    let http_repeat = rig.send(CMD_STOP_FIRST, STOP_THREAD, json!({"thread_id": THREAD_ID}));
    assert_eq!(http_repeat.status, HTTP_OK);
    assert_eq!(http_repeat.json()["payload"]["cursor"], stop_cursor);
    let after = snapshot_counts(&handle, &rig.workers.home, CMD_STOP_FIRST).await;
    assert_counts_equal(&before, &after);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec04_a36_reused_message_id_after_completion_and_create_thread_conflicts() {
    let (rig, _log) = start_route_rig("spec04-msg-conflict", &["--turn-script", "end-turn"]).await;
    turn_support::seed_ready(&rig.workers, PROJECT_ID, THREAD_ID).await;
    send_http_ok(
        &rig,
        CMD_SEND_FIRST,
        MSG_FIRST,
        FIRST_TEXT,
        DELIVERY_AUTOMATIC,
    );
    turn_support::wait_projection(&rig.workers, THREAD_ID, |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.status == THREAD_STATUS_COMPLETED)
    })
    .await;

    let duplicate_send = rig.send(
        CMD_SEND_SECOND,
        SEND_MESSAGE,
        send_payload(THREAD_ID, MSG_FIRST, CHANGED_TEXT, DELIVERY_AUTOMATIC),
    );
    assert_error(&duplicate_send, HTTP_CONFLICT, CONFLICT_TAG);
    assert_eq!(
        wait_message_item_text(&rig.workers, MSG_FIRST).await,
        FIRST_TEXT
    );

    let mut create_payload = thread_payload(PROJECT_ID, DUPLICATE_THREAD_ID, "Duplicate message");
    create_payload["first_message"] = json!({
        "message_id": MSG_FIRST,
        "text": CHANGED_TEXT,
    });
    let duplicate_create = rig.send(CMD_CREATE_DUP, CREATE_THREAD, create_payload);
    assert_error(&duplicate_create, HTTP_CONFLICT, CONFLICT_TAG);
    let state = rig
        .workers
        .system
        .handle()
        .decision_state()
        .await
        .expect("state");
    assert!(state.thread(DUPLICATE_THREAD_ID).is_none());
    rig.shutdown().await;
}

async fn start_pending_approval_then_steer(rig: &RouteRig, log: &Path, gate: &Path) {
    turn_support::seed_ready_with_mode(
        &rig.workers,
        PROJECT_ID,
        THREAD_ID,
        PERMISSION_MODE_ASK_FIRST,
    )
    .await;
    send_http_ok(
        rig,
        CMD_SEND_FIRST,
        MSG_FIRST,
        FIRST_TEXT,
        DELIVERY_AUTOMATIC,
    );
    wait_log_line(log, SESSION_PROMPT).await;
    turn_support::wait_projection(&rig.workers, THREAD_ID, |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.status == THREAD_STATUS_RUNNING)
    })
    .await;
    let mode = rig.send(
        CMD_MODE_SWITCH,
        SET_THREAD_PERMISSION_MODE,
        json!({"thread_id": THREAD_ID, "permission_mode": PERMISSION_MODE_UNRESTRICTED}),
    );
    assert_eq!(mode.status, HTTP_OK);
    std::fs::write(gate, PROMPT_GATE_BYTES).expect("release prompt gate");
    turn_support::wait_projection(&rig.workers, THREAD_ID, |projection| {
        !projection.pending_requests.is_empty()
    })
    .await;
    send_http_ok(rig, CMD_STEER_FIRST, MSG_STEER, STEER_TEXT, DELIVERY_STEER);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec04_a36_reused_steer_message_id_conflicts() {
    let (rig, log, gate_path) = start_route_rig_with_gate(
        "spec04-steer-conflict",
        Some(PROMPT_GATE_FILE),
        &["--turn-script", "full"],
    )
    .await;
    let gate = gate_path.expect("prompt gate path");
    start_pending_approval_then_steer(&rig, &log, &gate).await;
    assert_eq!(
        wait_message_item_text(&rig.workers, MSG_STEER).await,
        STEER_TEXT
    );
    let duplicate = rig.send(
        CMD_STEER_DUP,
        SEND_MESSAGE,
        send_payload(THREAD_ID, MSG_STEER, CHANGED_TEXT, DELIVERY_AUTOMATIC),
    );
    assert_error(&duplicate, HTTP_CONFLICT, CONFLICT_TAG);
    turn_support::wait_projection(&rig.workers, THREAD_ID, |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.status == THREAD_STATUS_COMPLETED)
    })
    .await;
    assert_eq!(
        wait_message_item_text(&rig.workers, MSG_STEER).await,
        STEER_TEXT
    );
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec04_a28_thread_accepts_many_queued_messages() {
    let (rig, session) = setup_rig_with_thread("spec04-many-queued").await;
    command_payload(
        rig.port,
        &session,
        CMD_SEND_FIRST,
        SEND_MESSAGE,
        send_payload(THREAD_ID, MSG_FIRST, "In-flight", DELIVERY_AUTOMATIC),
    );
    for index in 0..MANY_COUNT {
        let cmd_id = format!("cmd-queue-{index}");
        let msg_id = format!("msg-queue-{index}");
        let text = format!("Queued message {index}");
        let response = command_response(
            rig.port,
            &session,
            &cmd_id,
            SEND_MESSAGE,
            send_payload(THREAD_ID, &msg_id, &text, DELIVERY_QUEUE),
        );
        assert_eq!(response.status, HTTP_OK);
    }
    let state = rig.system.handle().decision_state().await.expect("state");
    let runs = state.thread_runs(THREAD_ID);
    assert_eq!(runs.len(), MANY_COUNT + 1);
    let queued_count = runs
        .iter()
        .filter(|run| run.status == THREAD_STATUS_QUEUED)
        .count();
    assert_eq!(queued_count, MANY_COUNT);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec04_a28_project_accepts_many_threads() {
    let rig = spawn_rig("spec04-many-threads").await;
    let handle = rig.system.handle();
    seed_provider(handle.clone()).await;
    let root = workspace_folder(&rig.home);
    let session = rig_session(rig.port);
    command_payload(
        rig.port,
        &session,
        CMD_PROJECT,
        PROJECT_CREATE,
        project_payload(PROJECT_ID, "Project", &root),
    );
    for index in 0..MANY_COUNT {
        let cmd_id = format!("cmd-thread-{index}");
        let thread_id = format!("thread-{index}");
        let title = format!("Thread {index}");
        let response = command_response(
            rig.port,
            &session,
            &cmd_id,
            CREATE_THREAD,
            thread_payload(PROJECT_ID, &thread_id, &title),
        );
        assert_eq!(response.status, HTTP_OK);
    }
    let state = handle.decision_state().await.expect("state");
    let thread_count = state
        .threads()
        .filter(|thread| thread.project_id == PROJECT_ID)
        .count();
    assert_eq!(thread_count, MANY_COUNT);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec04_a34_emergency_stop_unknown_thread_returns_not_found_and_changes_nothing() {
    let (rig, session) = setup_rig_with_thread("spec04-estop-unknown").await;
    let handle = rig.system.handle();
    let before_state = handle.decision_state().await.expect("before state");
    let before_events = handle
        .read_events(EventFilter::default())
        .await
        .expect("before events");

    let response = command_response(
        rig.port,
        &session,
        CMD_EMERGENCY_UNKNOWN,
        EMERGENCY_STOP,
        json!({"thread_id": UNKNOWN_THREAD_ID}),
    );
    let envelope = assert_error(&response, HTTP_NOT_FOUND, NOT_FOUND_TAG);
    assert_eq!(
        envelope["payload"]["details"]["reason"],
        UNKNOWN_THREAD_REASON
    );

    let after_state = handle.decision_state().await.expect("after state");
    let after_events = handle
        .read_events(EventFilter::default())
        .await
        .expect("after events");
    assert_eq!(after_state, before_state);
    assert_eq!(after_events, before_events);
    rig.shutdown().await;
}
