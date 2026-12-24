mod common;
mod provider_worker_support;
mod turn_support;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use common::WAIT_TIMEOUT;
use common::catalog::BASE_SECONDS;
use common::http::{Response, send_command, start_session};
use common::rig::{HOST, RIG_SECRET, TestClock, token_for_seconds};
use provider_worker_support::{
    WorkerRig, agent_settings, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
    wait_log_line,
};
use raktar_core::ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST;
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::runtime::RuntimeState;
use raktar_server::thread_parts::ThreadProjection;
use raktar_wire::{ANSWER_APPROVAL_REQUEST, SEND_MESSAGE, SET_THREAD_PERMISSION_MODE};
use serde_json::{Value, json};

struct RouteRig {
    workers: WorkerRig,
    server: HttpServer,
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

async fn start_route_rig(name: &str) -> RouteRig {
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
    assert_eq!(response.status, 200);
    let session = response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    RouteRig {
        workers,
        server,
        port,
        session,
        _clock: clock,
    }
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

async fn save_full_agent(rig: &WorkerRig, command_id: &str, extra: &[&str]) -> PathBuf {
    let request_log = rig.home.path.join(format!("{command_id}-requests.txt"));
    let log_text = request_log.to_string_lossy().into_owned();
    let mut arguments = vec![
        "--turn-script".to_string(),
        "full".to_string(),
        "--request-log".to_string(),
        log_text,
    ];
    arguments.extend(extra.iter().map(|item| (*item).to_string()));
    save_agent(
        rig,
        command_id,
        agent_settings(&fake_agent_path(), &arguments),
    )
    .await;
    request_log
}

fn send_payload(thread_id: &str, message_id: &str) -> Value {
    json!({
        "thread_id": thread_id,
        "message_id": message_id,
        "text": "Run one turn",
        "delivery": "automatic",
    })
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b125_set_permission_mode_route_updates_record_and_refuses_bad_inputs() {
    let rig = start_route_rig("permission-mode-route").await;
    turn_support::seed_ready_with_mode(&rig.workers, "project-1", "thread-1", "ask_first").await;
    let changed = rig.send(
        "cmd-mode",
        SET_THREAD_PERMISSION_MODE,
        json!({"thread_id": "thread-1", "permission_mode": "unrestricted"}),
    );
    assert_eq!(changed.status, 200);
    let payload = changed.json()["payload"].clone();
    assert!(payload["cursor"].as_i64().is_some());
    assert_eq!(payload.as_object().map(|object| object.len()), Some(1));
    let projection = wait_projection(&rig.workers, "thread-1", |projection| {
        projection.thread.permission_mode == "unrestricted"
    })
    .await;
    assert_eq!(projection.thread.permission_mode, "unrestricted");

    let invalid = rig.send(
        "cmd-mode-invalid",
        SET_THREAD_PERMISSION_MODE,
        json!({"thread_id": "thread-1", "permission_mode": "sometimes"}),
    );
    assert_error(&invalid, 400, "invalid-request");
    let unchanged = thread_projection(&rig.workers, "thread-1").await;
    assert_eq!(unchanged.thread.permission_mode, "unrestricted");

    let missing = rig.send(
        "cmd-mode-missing",
        SET_THREAD_PERMISSION_MODE,
        json!({"thread_id": "missing-thread", "permission_mode": "ask_first"}),
    );
    let envelope = assert_error(&missing, 404, "not-found");
    assert_eq!(envelope["payload"]["details"]["reason"], "unknown-thread");
    let blank = rig.send(
        "cmd-mode-blank",
        SET_THREAD_PERMISSION_MODE,
        json!({"thread_id": "thread-1", "permission_mode": "   "}),
    );
    assert_error(&blank, 400, "invalid-request");
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b125_running_turn_keeps_mode_when_thread_mode_changes() {
    let rig = start_route_rig("permission-mode-running").await;
    let log = save_full_agent(
        &rig.workers,
        "cmd-agent-running",
        &["--prompt-delay-ms", "1000"],
    )
    .await;
    turn_support::seed_ready_with_mode(&rig.workers, "project-1", "thread-1", "ask_first").await;
    let sent = rig.send(
        "cmd-send",
        SEND_MESSAGE,
        send_payload("thread-1", "message-1"),
    );
    assert_eq!(sent.status, 200);
    wait_log_line(&log, "session/prompt").await;
    wait_projection(&rig.workers, "thread-1", |projection| {
        projection.runs.iter().any(|run| run.status == "running")
    })
    .await;
    let changed = rig.send(
        "cmd-mode-during-turn",
        SET_THREAD_PERMISSION_MODE,
        json!({"thread_id": "thread-1", "permission_mode": "unrestricted"}),
    );
    assert_eq!(changed.status, 200);
    let projection = wait_projection(&rig.workers, "thread-1", |projection| {
        !projection.pending_requests.is_empty()
    })
    .await;
    let request_id = projection.pending_requests[0].request_id.clone();
    assert_eq!(projection.thread.permission_mode, "unrestricted");
    let answered = rig.send(
        "cmd-decline",
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": "thread-1",
            "request_id": request_id,
            "approval_decision": "decline",
        }),
    );
    assert_eq!(answered.status, 200);
    wait_projection(&rig.workers, "thread-1", |projection| {
        projection.pending_requests.is_empty()
            && projection.runs.iter().any(|run| run.status == "completed")
    })
    .await;
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b125_queued_run_takes_new_mode_when_its_turn_starts() {
    let rig = start_route_rig("permission-mode-queued").await;
    let log = save_full_agent(&rig.workers, "cmd-agent-queued", &[]).await;
    turn_support::seed_ready_with_mode(&rig.workers, "project-1", "thread-1", "ask_first").await;
    let sent = rig.send(
        "cmd-send",
        SEND_MESSAGE,
        send_payload("thread-1", "message-1"),
    );
    assert_eq!(sent.status, 200);
    wait_log_line(&log, "session/prompt").await;
    wait_projection(&rig.workers, "thread-1", |projection| {
        projection.runs.iter().any(|run| run.status == "running")
    })
    .await;
    let queued = rig.send(
        "cmd-queue",
        SEND_MESSAGE,
        json!({
            "thread_id": "thread-1",
            "message_id": "message-2",
            "text": "Second message",
            "delivery": "queue",
        }),
    );
    assert_eq!(queued.status, 200);
    let queued_run_id = wait_projection(&rig.workers, "thread-1", |projection| {
        projection.runs.iter().any(|run| run.status == "queued")
    })
    .await
    .runs
    .iter()
    .find(|run| run.status == "queued")
    .expect("queued run")
    .run_id
    .clone();
    let changed = rig.send(
        "cmd-mode-before-queued-turn",
        SET_THREAD_PERMISSION_MODE,
        json!({"thread_id": "thread-1", "permission_mode": "unrestricted"}),
    );
    assert_eq!(changed.status, 200);
    let pending = wait_projection(&rig.workers, "thread-1", |projection| {
        !projection.pending_requests.is_empty()
    })
    .await;
    let request_id = pending.pending_requests[0].request_id.clone();
    let answered = rig.send(
        "cmd-decline-first",
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": "thread-1",
            "request_id": request_id,
            "approval_decision": "decline",
        }),
    );
    assert_eq!(answered.status, 200);
    let projection = wait_projection(&rig.workers, "thread-1", |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.run_id == queued_run_id && run.status == "completed")
    })
    .await;
    assert!(projection.pending_requests.is_empty());
    assert!(
        projection
            .items
            .iter()
            .filter(|item| item.run_id.as_deref() == Some(queued_run_id.as_str()))
            .all(|item| item.item_type != ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST)
    );
    assert_eq!(projection.thread.permission_mode, "unrestricted");
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b52_b195_b196_owner_routine_actions_kept_and_runs_as_ask_first() {
    let rig = start_route_rig("permission-mode-routine").await;
    let _log = save_full_agent(&rig.workers, "cmd-agent-routine", &[]).await;
    turn_support::seed_ready_with_mode(&rig.workers, "project-1", "thread-1", "routine_actions")
        .await;
    let records =
        raktar_server::environment_parts::provider_records(&rig.workers.system.store_handle())
            .await
            .expect("provider records");
    let local = records
        .iter()
        .find(|record| record.provider_id == "local-acp")
        .expect("local provider record");
    assert_eq!(
        local.permission_modes,
        vec![
            "ask_first".to_string(),
            "accept_edits".to_string(),
            "unrestricted".to_string()
        ]
    );
    let sent = rig.send(
        "cmd-send",
        SEND_MESSAGE,
        send_payload("thread-1", "message-1"),
    );
    assert_eq!(sent.status, 200);
    let projection = wait_projection(&rig.workers, "thread-1", |projection| {
        !projection.pending_requests.is_empty()
    })
    .await;
    assert!(projection.thread.permission_mode == "routine_actions");
    let request_id = projection.pending_requests[0].request_id.clone();
    let answered = rig.send(
        "cmd-decline",
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": "thread-1",
            "request_id": request_id,
            "approval_decision": "decline",
        }),
    );
    assert_eq!(answered.status, 200);
    wait_projection(&rig.workers, "thread-1", |projection| {
        projection.runs.iter().any(|run| run.status == "completed")
    })
    .await;
    rig.shutdown().await;
}
