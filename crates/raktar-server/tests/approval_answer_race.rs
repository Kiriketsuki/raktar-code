mod common;
mod provider_worker_support;
mod turn_support;

use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, Instant};

use common::WAIT_TIMEOUT;
use common::catalog::BASE_SECONDS;
use common::http::{Response, issue_pass, send_command, start_session};
use common::rig::{HOST, RIG_SECRET, TestClock, token_for_seconds};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
};
use raktar_core::{
    ANSWER_REQUEST_ACTION_KIND, APPROVAL_REQUEST_PENDING_EVENT, THREAD_STATUS_COMPLETED,
};
use raktar_messages::{ApprovalDecision, RequestAnswer, RequestAnswerReply};
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::runtime::RuntimeState;
use raktar_server::test_gates::arm_approval_pause;
use raktar_store::ActionStatus;
use raktar_wire::{ANSWER_APPROVAL_REQUEST, Envelope, EnvelopeKind, SEND_MESSAGE};
use serde_json::{Value, json};

const PROJECT_ID: &str = "project-1";
const WORKER_THREAD_ID: &str = "thread-approval-race-worker";
const HTTP_THREAD_ID: &str = "thread-approval-race-http";
const ASK_FIRST_MODE: &str = "ask_first";
const FULL_TURN_SCRIPT: &str = "full";
const ALLOW_ONCE_TEXT: &str = "Permission choice: allow-once";
const GAP_HOLD_WAIT: Duration = Duration::from_millis(50);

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

    fn open_thread_socket(&self, subscription_id: &str, thread_id: &str) -> WebSocketClient {
        let pass_response = issue_pass(self.port, &self.session);
        assert_eq!(pass_response.status, 200);
        let pass = pass_response.json()["payload"]["pass"]
            .as_str()
            .expect("socket pass")
            .to_string();
        let mut client = match connect(self.port, &format!("/v1/socket?pass={pass}")) {
            Handshake::Open(client) => client,
            Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
        };
        client.send_envelope(
            EnvelopeKind::Subscribe,
            Some(subscription_id),
            "thread",
            json!({"thread_id": thread_id, "stream_text": false}),
        );
        let snapshot = expect_frame(&mut client);
        assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
        client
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

async fn save_ask_first_agent(rig: &WorkerRig) {
    let binary = fake_agent_path();
    let full_args = args(&["--turn-script", FULL_TURN_SCRIPT]);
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

fn expect_frame(client: &mut WebSocketClient) -> Envelope {
    match client.recv(WAIT_TIMEOUT) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed while waiting for a frame"),
        WsRead::Timeout => panic!("timed out waiting for a frame"),
    }
}

fn thread_event(frame: &Envelope) -> Option<&Value> {
    if frame.kind == EnvelopeKind::Update && frame.name == "thread" {
        frame.payload.get("event")
    } else {
        None
    }
}

fn wait_pending_event(client: &mut WebSocketClient) -> String {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "approval pending event timeout");
        let frame = expect_frame(client);
        let Some(event) = thread_event(&frame) else {
            continue;
        };
        if event["type"] == APPROVAL_REQUEST_PENDING_EVENT {
            return event["payload"]["request_id"]
                .as_str()
                .expect("request id")
                .to_string();
        }
    }
}

fn wait_answer_completed(client: &mut WebSocketClient, expected_choice: &str) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    let mut saw_choice = false;
    let mut run_completed = false;
    while !(saw_choice && run_completed) {
        assert!(Instant::now() < deadline, "answer completion timeout");
        let frame = expect_frame(client);
        let Some(event) = thread_event(&frame) else {
            continue;
        };
        if event["type"] == "activity_item.changed" {
            let item = &event["payload"]["item"];
            if item["body"]["maker"] == "agent"
                && item["body"]["text"]
                    .as_str()
                    .is_some_and(|text| text.contains(expected_choice))
            {
                saw_choice = true;
            }
        }
        if event["type"] == "run.updated" && event["payload"]["status"] == "completed" {
            run_completed = true;
        }
    }
}

async fn wait_answer_action_held(home: &common::TempHome) -> String {
    let claimed = turn_support::wait_action(home, |action| {
        action.kind == ANSWER_REQUEST_ACTION_KIND && action.status != ActionStatus::Pending
    })
    .await;
    assert_eq!(
        claimed.status,
        ActionStatus::Running,
        "answer action must wait on the paused worker instead of dropping the answer"
    );
    tokio::time::sleep(GAP_HOLD_WAIT).await;
    let held =
        turn_support::wait_action(home, |action| action.action_id == claimed.action_id).await;
    assert_eq!(
        held.status,
        ActionStatus::Running,
        "answer action must stay running while the approval pause holds"
    );
    claimed.action_id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 12 B9, B10, B11 and 05 B38, B39: worker answer during the approval gap waits and resolves.
async fn b9_b10_b11_worker_answer_during_approval_gap_reaches_request() {
    let rig = start_route_rig("approval-race-worker").await;
    save_ask_first_agent(&rig.workers).await;
    turn_support::seed_ready_with_mode(&rig.workers, PROJECT_ID, WORKER_THREAD_ID, ASK_FIRST_MODE)
        .await;
    let mut client = rig.open_thread_socket("worker-gap-sub", WORKER_THREAD_ID);
    let mut pause = arm_approval_pause(WORKER_THREAD_ID).await;
    let sent = rig.send("cmd-send-1", SEND_MESSAGE, send_payload(WORKER_THREAD_ID));
    assert_eq!(sent.status, 200);
    let request_id = wait_pending_event(&mut client);
    let entered = tokio::time::timeout(WAIT_TIMEOUT, pause.wait_entered())
        .await
        .expect("approval pause timeout");
    assert!(entered);
    let mut answer = Box::pin(rig.workers.workers.answer_request(RequestAnswer {
        request_id,
        decision: ApprovalDecision::Approve,
    }));
    let first_poll = futures::poll!(answer.as_mut());
    assert!(
        matches!(first_poll, Poll::Pending),
        "answer in the approval gap must stay pending, got {first_poll:?}"
    );
    pause.release();
    let reply = tokio::time::timeout(WAIT_TIMEOUT, answer)
        .await
        .expect("answer reply timeout");
    assert_eq!(reply, RequestAnswerReply::Answered);
    wait_answer_completed(&mut client, ALLOW_ONCE_TEXT);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 12 B9, B10, B11 and 05 B38, B39: HTTP answer during the approval gap completes the run.
async fn b9_b10_b11_http_answer_during_approval_gap_completes_the_run() {
    let rig = start_route_rig("approval-race-http").await;
    save_ask_first_agent(&rig.workers).await;
    turn_support::seed_ready_with_mode(&rig.workers, PROJECT_ID, HTTP_THREAD_ID, ASK_FIRST_MODE)
        .await;
    let mut client = rig.open_thread_socket("http-gap-sub", HTTP_THREAD_ID);
    let mut pause = arm_approval_pause(HTTP_THREAD_ID).await;
    let sent = rig.send("cmd-send-1", SEND_MESSAGE, send_payload(HTTP_THREAD_ID));
    assert_eq!(sent.status, 200);
    let request_id = wait_pending_event(&mut client);
    let entered = tokio::time::timeout(WAIT_TIMEOUT, pause.wait_entered())
        .await
        .expect("approval pause timeout");
    assert!(entered);
    let answered = rig.send(
        "cmd-answer-1",
        ANSWER_APPROVAL_REQUEST,
        answer_payload(HTTP_THREAD_ID, &request_id, "approve"),
    );
    assert_eq!(answered.status, 200);
    assert_eq!(answered.json()["kind"], "reply");
    let action_id = wait_answer_action_held(&rig.workers.home).await;
    pause.release();
    wait_answer_completed(&mut client, ALLOW_ONCE_TEXT);
    let done = turn_support::wait_action(&rig.workers.home, |action| {
        action.action_id == action_id && action.status == ActionStatus::Succeeded
    })
    .await;
    assert_eq!(done.status, ActionStatus::Succeeded);
    let projection = turn_support::projection_of(&rig.workers, HTTP_THREAD_ID)
        .await
        .expect("thread projection");
    assert!(projection.pending_requests.is_empty());
    assert_eq!(projection.thread.status, THREAD_STATUS_COMPLETED);
    rig.shutdown().await;
}
