mod common;
mod provider_worker_support;
mod turn_support;

use std::sync::Arc;

use common::WAIT_TIMEOUT;
use common::catalog::BASE_SECONDS;
use common::http::{Response, send_command, start_session};
use common::rig::{HOST, RIG_SECRET, TestClock, token_for_seconds};
use provider_worker_support::{
    WorkerRig, activity_text, agent_settings, args, fake_agent_path, fast_config, next_event,
    save_agent, start_rig, stop_rig, turn_request,
};
use raktar_core::{
    ACTIVITY_ITEM_STATUS_CANCELLED, ACTIVITY_ITEM_STATUS_INTERRUPTED,
    ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, APPROVAL_REQUEST_ENDED_EVENT,
    APPROVAL_REQUEST_PENDING_EVENT, APPROVAL_REQUEST_RECORD_KIND, DeliveryChoice,
    RUN_UPDATED_EVENT, THREAD_STATUS_FAILED, read_activity_item_record,
    read_approval_request_record,
};
use raktar_messages::{ApprovalRequestEnd, ApprovalRequestRecord, FromValue, RunRecord};
use raktar_messages::{PermissionMode, TurnStartReply, WorkStyle};
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::{ProviderEvent, ProviderTurnStatus, WorkerStatus};
use raktar_server::runtime::RuntimeState;
use raktar_server::state_home;
use raktar_store::{EventFilter, Store};
use raktar_wire::{ANSWER_APPROVAL_REQUEST, SEND_MESSAGE, STOP_THREAD};
use serde_json::{Value, json};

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

fn assert_error(response: &Response, status: u16, tag: &str) -> Value {
    assert_eq!(response.status, status);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["payload"]["tag"], tag);
    envelope
}

async fn save_ask_first_agent(rig: &WorkerRig, script: &str, extra: &[&str]) {
    let binary = fake_agent_path();
    let mut full_args = args(&["--turn-script", script]);
    full_args.extend(extra.iter().map(|item| (*item).to_string()));
    save_agent(rig, "cmd-agent", agent_settings(&binary, &full_args)).await;
}

fn send_payload(thread_id: &str) -> Value {
    json!({
        "thread_id": thread_id,
        "message_id": "message-1",
        "text": "Run one turn",
        "delivery": "automatic",
    })
}

fn answer_payload(thread_id: &str, request_id: &str, decision: &str) -> Value {
    json!({
        "thread_id": thread_id,
        "request_id": request_id,
        "approval_decision": decision,
    })
}

async fn read_request_record(
    rig: &WorkerRig,
    request_id: &str,
) -> raktar_messages::ApprovalRequestRecord {
    let text = rig
        .system
        .store_handle()
        .read_model_row(APPROVAL_REQUEST_RECORD_KIND, request_id)
        .await
        .expect("request row read")
        .expect("request row present");
    read_approval_request_record(&text).expect("request record decode")
}

async fn read_request_row(
    rig: &WorkerRig,
    request_id: &str,
) -> raktar_messages::ActivityItemRecord {
    let row_id = raktar_core::approval_request_row_id(request_id);
    let text = rig
        .system
        .store_handle()
        .read_model_row(raktar_core::ACTIVITY_ITEM_RECORD_KIND, &row_id)
        .await
        .expect("request item read")
        .expect("request item present");
    read_activity_item_record(&text).expect("request item decode")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn route_answer_errors_missing_scope_stop_and_answered_turn() {
    let rig = start_route_rig("approval-route").await;
    save_ask_first_agent(&rig.workers, "full", &[]).await;
    turn_support::seed_ready_with_mode(&rig.workers, "project-1", "thread-1", "ask_first").await;
    let sent = rig.send("cmd-send-1", SEND_MESSAGE, send_payload("thread-1"));
    assert_eq!(sent.status, 200);
    let projection = turn_support::wait_projection(&rig.workers, "thread-1", |projection| {
        !projection.pending_requests.is_empty()
            && projection
                .items
                .iter()
                .any(|item| item.item_type == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST)
    })
    .await;
    let request = projection.pending_requests[0].clone();
    assert_eq!(request.kind, "command");
    assert_eq!(request.state, "pending");
    assert_eq!(request.answer_state, "live");
    let request_id = request.request_id.clone();
    let bad_decision = rig.send(
        "cmd-bad-decision",
        ANSWER_APPROVAL_REQUEST,
        json!({"thread_id": "thread-1", "request_id": request_id, "approval_decision": "maybe"}),
    );
    assert_error(&bad_decision, 400, "invalid-request");
    let no_decision = rig.send(
        "cmd-no-decision",
        ANSWER_APPROVAL_REQUEST,
        json!({"thread_id": "thread-1", "request_id": request_id}),
    );
    assert_error(&no_decision, 400, "invalid-request");
    let other_name = rig.send(
        "cmd-other-name",
        ANSWER_APPROVAL_REQUEST,
        json!({"thread_id": "thread-1", "request_id": request_id, "decision": "approve"}),
    );
    assert_error(&other_name, 400, "invalid-request");
    rig.state
        .install_test_session("read-only", &["state-read"], BASE_SECONDS + 1_000)
        .await;
    let denied = send_command(
        rig.port,
        "read-only",
        "cmd-denied",
        ANSWER_APPROVAL_REQUEST,
        answer_payload("thread-1", &request_id, "approve"),
    );
    assert_error(&denied, 403, "scope-denied");
    assert_eq!(
        turn_support::projection_of(&rig.workers, "thread-1")
            .await
            .expect("projection")
            .pending_requests
            .len(),
        1
    );
    let session_response = start_session(rig.port, &token_for_seconds(BASE_SECONDS));
    assert_eq!(session_response.status, 200);
    let session = session_response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    let stopped = send_command(
        rig.port,
        &session,
        "cmd-stop",
        STOP_THREAD,
        json!({"thread_id": "thread-1"}),
    );
    assert_eq!(stopped.status, 200);
    let projection = turn_support::wait_projection(&rig.workers, "thread-1", |projection| {
        projection.pending_requests.is_empty()
            && projection
                .runs
                .iter()
                .any(|run| run.stop_requested_at.is_some())
    })
    .await;
    assert_eq!(projection.pending_requests.len(), 0);
    let record = read_request_record(&rig.workers, &request_id).await;
    assert_eq!(record.state, "cancelled");
    assert_eq!(record.answer_state, "unavailable");
    let row = read_request_row(&rig.workers, &request_id).await;
    assert_eq!(row.status, ACTIVITY_ITEM_STATUS_INTERRUPTED);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scripted_agent_asks_then_ends_turn_cancels_request_before_turn_end() {
    let rig = start_route_rig("approval-ask-then-end").await;
    save_ask_first_agent(&rig.workers, "ask-then-end", &[]).await;
    turn_support::seed_ready_with_mode(&rig.workers, "project-1", "thread-1", "ask_first").await;
    let sent = rig.send("cmd-send-1", SEND_MESSAGE, send_payload("thread-1"));
    assert_eq!(sent.status, 200);
    let projection = turn_support::wait_projection(&rig.workers, "thread-1", |projection| {
        projection.runs.iter().any(|run| run.status == "completed")
    })
    .await;
    assert!(projection.pending_requests.is_empty());
    let stored = tokio::time::timeout(
        WAIT_TIMEOUT,
        rig.workers
            .system
            .handle()
            .read_events(EventFilter::default()),
    )
    .await
    .expect("events timeout")
    .expect("stored events");
    let events: Vec<raktar_messages::Event> = stored
        .iter()
        .map(|event| raktar_messages::from_text(&event.payload).expect("decode event"))
        .collect();
    let pending_event = events
        .iter()
        .find(|event| event.event_type == APPROVAL_REQUEST_PENDING_EVENT)
        .expect("pending request event");
    let request = ApprovalRequestRecord::from_value(pending_event.payload.clone())
        .expect("decode request record");
    let ended_event = events
        .iter()
        .find(|event| event.event_type == APPROVAL_REQUEST_ENDED_EVENT)
        .expect("ended request event");
    assert!(
        ended_event.stream_position < completed_run_position(&events),
        "request ends before the turn end"
    );
    let ended =
        ApprovalRequestEnd::from_value(ended_event.payload.clone()).expect("decode end event");
    assert_eq!(
        ended.outcome,
        raktar_messages::ApprovalRequestOutcome::Cancelled
    );
    let record = read_request_record(&rig.workers, &request.request_id).await;
    assert_eq!(record.state, "cancelled");
    assert_eq!(record.answer_state, "unavailable");
    let row = read_request_row(&rig.workers, &request.request_id).await;
    assert_eq!(row.status, ACTIVITY_ITEM_STATUS_CANCELLED);
    rig.shutdown().await;
}

fn completed_run_position(events: &[raktar_messages::Event]) -> u64 {
    events
        .iter()
        .filter(|event| event.event_type == RUN_UPDATED_EVENT)
        .find(|event| {
            RunRecord::from_value(event.payload.clone()).is_ok_and(|run| run.status == "completed")
        })
        .map(|event| event.stream_position)
        .expect("completed run event")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refused_approval_request_answers_cancelled_without_a_card() {
    let rig = start_rig("approval-refused-request", fast_config()).await;
    let binary = fake_agent_path();
    save_agent(
        &rig,
        "cmd-agent",
        agent_settings(
            &binary,
            &args(&["--turn-script", "full", "--prompt-delay-ms", "500"]),
        ),
    )
    .await;
    let request = turn_request(
        "thread-refused",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let mut events = rig.workers.subscribe();
    rig.system
        .handle()
        .seed_test_turn(&request.thread_id, &request.run_id, &request.attempt_id)
        .await
        .expect("seed test turn");
    let turn_id = match rig.workers.start_turn(request.clone()).await {
        TurnStartReply::Accepted { turn_id, .. } => turn_id,
        TurnStartReply::Failed { error } => panic!("turn start failed: {error:?}"),
    };
    rig.system
        .handle()
        .finish_test_turn(&request.run_id, &request.attempt_id)
        .await
        .expect("finish test turn");
    let mut saw_cancelled_choice = false;
    let mut saw_request = false;
    loop {
        let event = next_event(&mut events, |event| {
            matches!(
                event,
                ProviderEvent::Activity { .. }
                    | ProviderEvent::ApprovalRequested(_)
                    | ProviderEvent::TurnEnded { .. }
            )
        })
        .await;
        if activity_text(&event).is_some_and(|text| text.contains("Permission choice: cancelled")) {
            saw_cancelled_choice = true;
        }
        match event {
            ProviderEvent::ApprovalRequested(_) => saw_request = true,
            ProviderEvent::TurnEnded {
                turn_id: ended,
                status,
                ..
            } if ended == turn_id => {
                assert_eq!(status, ProviderTurnStatus::Completed);
                break;
            }
            _ => {}
        }
    }
    assert!(saw_cancelled_choice, "agent must receive cancelled");
    assert!(!saw_request, "no approval request card may show");
    let projection = turn_support::projection_of(&rig, "thread-refused")
        .await
        .expect("projection");
    assert!(projection.pending_requests.is_empty());
    let stored = tokio::time::timeout(
        WAIT_TIMEOUT,
        rig.system.handle().read_events(EventFilter::default()),
    )
    .await
    .expect("events timeout")
    .expect("stored events");
    assert!(
        stored
            .iter()
            .all(|event| event.event_type != APPROVAL_REQUEST_PENDING_EVENT),
        "a refused request must not be recorded"
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agent_exit_cancels_request_and_worker_stays_ready() {
    let rig = start_rig("approval-exit", fast_config()).await;
    save_ask_first_agent(&rig, "exit-permission", &["--exit-on-prompt", "1"]).await;
    turn_support::seed_ready_with_mode(&rig, "project-1", "thread-1", "ask_first").await;
    let run_id = turn_support::send_run_id(
        &rig.system.handle(),
        "cmd-send-1",
        "thread-1",
        "message-1",
        "Run one turn",
        DeliveryChoice::Automatic,
    )
    .await;
    let projection = turn_support::wait_projection(&rig, "thread-1", |projection| {
        !projection.pending_requests.is_empty()
    })
    .await;
    let request_id = projection.pending_requests[0].request_id.clone();
    let projection =
        turn_support::wait_run_status(&rig, "thread-1", &run_id, THREAD_STATUS_FAILED).await;
    assert!(projection.pending_requests.is_empty());
    assert_eq!(projection.thread.status, THREAD_STATUS_FAILED);
    let record = read_request_record(&rig, &request_id).await;
    assert_eq!(record.state, "cancelled");
    assert_eq!(record.answer_state, "unavailable");
    let row = read_request_row(&rig, &request_id).await;
    assert_eq!(row.status, ACTIVITY_ITEM_STATUS_CANCELLED);
    assert_eq!(
        rig.workers.snapshot().workers[0].status,
        WorkerStatus::Ready
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn orderly_shutdown_cancels_pending_request() {
    let rig = start_rig("approval-close", fast_config()).await;
    save_ask_first_agent(&rig, "full", &[]).await;
    turn_support::seed_ready_with_mode(&rig, "project-1", "thread-1", "ask_first").await;
    turn_support::send_run_id(
        &rig.system.handle(),
        "cmd-send-1",
        "thread-1",
        "message-1",
        "Run one turn",
        DeliveryChoice::Automatic,
    )
    .await;
    let projection = turn_support::wait_projection(&rig, "thread-1", |projection| {
        !projection.pending_requests.is_empty()
    })
    .await;
    let request_id = projection.pending_requests[0].request_id.clone();
    let home_path = rig.home.path.clone();
    let mut system = rig.system;
    tokio::time::timeout(WAIT_TIMEOUT, system.shutdown())
        .await
        .expect("shutdown timeout");
    let store = Store::open(state_home::database_path(&home_path)).expect("open store");
    let record_text = store
        .read_model_row(APPROVAL_REQUEST_RECORD_KIND, &request_id)
        .expect("read record")
        .expect("record row");
    let record = read_approval_request_record(&record_text).expect("decode record");
    assert_eq!(record.state, "cancelled");
    assert_eq!(record.answer_state, "unavailable");
    let row_id = raktar_core::approval_request_row_id(&request_id);
    let row_text = store
        .read_model_row(raktar_core::ACTIVITY_ITEM_RECORD_KIND, &row_id)
        .expect("read row")
        .expect("item row");
    let row = read_activity_item_record(&row_text).expect("decode row");
    assert_eq!(row.status, ACTIVITY_ITEM_STATUS_CANCELLED);
}
