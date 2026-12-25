mod common;
mod provider_worker_support;
mod ready_check_support;
mod turn_support;

use std::sync::Arc;

use common::catalog::BASE_SECONDS;
use common::http::{Response, send_command, start_session};
use common::rig::{HOST, RIG_SECRET, TestClock, token_for_seconds};
use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, APPROVAL_REQUEST_RECORD_KIND, MODEL_NAME_MAX_CHARS,
    read_approval_request_record, utf16_length,
};
use raktar_messages::{
    APPROVAL_ANSWER_STATE_LIVE, APPROVAL_REQUEST_STATE_PENDING, ApprovalRequestRecord,
    ProviderStatus,
};
use raktar_server::http::session::{
    SCOPE_FILES_READ, SCOPE_PROVIDERS_CONFIGURE, SCOPE_SETTINGS_UPDATE, SCOPE_STATE_OPERATE,
    SCOPE_STATE_READ,
};
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::runtime::RuntimeState;
use raktar_wire::{ANSWER_APPROVAL_REQUEST, SEND_MESSAGE};
use serde_json::{Value, json};

const APPROVAL_RIG_NAME: &str = "proof-approval-scope";
const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const PERMISSION_MODE_ASK_FIRST: &str = "ask_first";
const AGENT_SAVE_CMD: &str = "cmd-agent";
const SEND_CMD: &str = "cmd-send-1";
const DENIED_CMD: &str = "cmd-denied-operate";
const MESSAGE_ID: &str = "message-1";
const TURN_SCRIPT_FLAG: &str = "--turn-script";
const TURN_SCRIPT_FULL: &str = "full";
const APPROVAL_DECISION_APPROVE: &str = "approve";
const NO_OPERATE_SESSION: &str = "no-operate-session";
const SESSION_EXPIRY_OFFSET_SECONDS: i64 = 1_000;
const HTTP_OK: u16 = 200;
const HTTP_FORBIDDEN: u16 = 403;
const ENVELOPE_KIND_ERROR: &str = "error";
const ERROR_TAG_SCOPE_DENIED: &str = "scope-denied";

const NO_OPERATE_SCOPES: &[&str] = &[
    SCOPE_STATE_READ,
    SCOPE_PROVIDERS_CONFIGURE,
    SCOPE_SETTINGS_UPDATE,
    SCOPE_FILES_READ,
];

const READY_RIG_NAME: &str = "p06";
const MARKER_FILE_NAME: &str = "m";
const SHELL_MODEL_ID: &str = "a";
const READY_SAVE_CMD: &str = "cmd-shell-arg";
const MODELS_FLAG: &str = "--models";
const SHELL_NAME_PREFIX: &str = "A&echo x>";
const SHELL_NAME_SUFFIX: &str = ";echo y|true";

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
    assert_eq!(response.status, HTTP_OK);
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

async fn start_pending_approval(rig: &RouteRig) -> String {
    let binary = fake_agent_path();
    let full_args = args(&[TURN_SCRIPT_FLAG, TURN_SCRIPT_FULL]);
    save_agent(
        &rig.workers,
        AGENT_SAVE_CMD,
        agent_settings(&binary, &full_args),
    )
    .await;
    turn_support::seed_ready_with_mode(
        &rig.workers,
        PROJECT_ID,
        THREAD_ID,
        PERMISSION_MODE_ASK_FIRST,
    )
    .await;
    let sent = rig.send(
        SEND_CMD,
        SEND_MESSAGE,
        json!({
            "thread_id": THREAD_ID,
            "message_id": MESSAGE_ID,
            "text": "Run one turn",
            "delivery": "automatic",
        }),
    );
    assert_eq!(sent.status, HTTP_OK);
    let projection = turn_support::wait_projection(&rig.workers, THREAD_ID, |projection| {
        !projection.pending_requests.is_empty()
            && projection
                .items
                .iter()
                .any(|item| item.item_type == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST)
    })
    .await;
    projection.pending_requests[0].request_id.clone()
}

async fn read_request_record(rig: &WorkerRig, request_id: &str) -> ApprovalRequestRecord {
    let text = rig
        .system
        .store_handle()
        .read_model_row(APPROVAL_REQUEST_RECORD_KIND, request_id)
        .await
        .expect("request row read")
        .expect("request row present");
    read_approval_request_record(&text).expect("request record decode")
}

fn assert_scope_denied(response: &Response, expected_scope: &str) {
    assert_eq!(response.status, HTTP_FORBIDDEN);
    let envelope = response.json();
    assert_eq!(envelope["kind"], ENVELOPE_KIND_ERROR);
    assert_eq!(envelope["payload"]["tag"], ERROR_TAG_SCOPE_DENIED);
    assert_eq!(
        envelope["payload"]["details"]["required_scope"],
        expected_scope
    );
}

// Spec 02 A8: answering an approval request requires state-operate alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec02_a8_08_answer_approval_requires_state_operate_scope() {
    let rig = start_route_rig(APPROVAL_RIG_NAME).await;
    let request_id = start_pending_approval(&rig).await;
    rig.state
        .install_test_session(
            NO_OPERATE_SESSION,
            NO_OPERATE_SCOPES,
            BASE_SECONDS + SESSION_EXPIRY_OFFSET_SECONDS,
        )
        .await;
    let denied = send_command(
        rig.port,
        NO_OPERATE_SESSION,
        DENIED_CMD,
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": THREAD_ID,
            "request_id": request_id,
            "approval_decision": APPROVAL_DECISION_APPROVE,
        }),
    );
    assert_scope_denied(&denied, SCOPE_STATE_OPERATE);
    let projection = turn_support::projection_of(&rig.workers, THREAD_ID)
        .await
        .expect("projection");
    assert_eq!(projection.pending_requests.len(), 1);
    assert_eq!(projection.pending_requests[0].request_id, request_id);
    assert_eq!(
        projection.pending_requests[0].state,
        APPROVAL_REQUEST_STATE_PENDING
    );
    assert_eq!(
        projection.pending_requests[0].answer_state,
        APPROVAL_ANSWER_STATE_LIVE
    );
    let record = read_request_record(&rig.workers, &request_id).await;
    assert_eq!(record.state, APPROVAL_REQUEST_STATE_PENDING);
    assert_eq!(record.answer_state, APPROVAL_ANSWER_STATE_LIVE);
    rig.shutdown().await;
}

// Spec 06 A4: ready check starts the agent directly with no command shell.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec06_a4_03_ready_check_passes_shell_operators_literally() {
    let rig = ready_check_support::start_default(READY_RIG_NAME).await;
    let marker = rig.home.path.join(MARKER_FILE_NAME);
    let marker_text = marker.to_string_lossy().into_owned();
    let model_name = format!("{SHELL_NAME_PREFIX}{marker_text}{SHELL_NAME_SUFFIX}");
    assert!(
        utf16_length(&model_name) <= MODEL_NAME_MAX_CHARS,
        "model name must fit within the provider record limit"
    );
    let models_arg = format!("{SHELL_MODEL_ID}={model_name}");
    let binary = ready_check_support::fake_agent_path();
    let settings = ready_check_support::agent_settings(&binary, &[MODELS_FLAG, &models_arg]);
    ready_check_support::save_agent(&rig, READY_SAVE_CMD, settings).await;
    let record = ready_check_support::wait_ready(&rig).await;
    assert_eq!(record.status, ProviderStatus::Ready);
    assert_eq!(record.models.len(), 1);
    let model = &record.models[0];
    assert_eq!(model.id, SHELL_MODEL_ID);
    assert_eq!(model.name, model_name);
    assert!(!marker.exists(), "shell operators must not create a file");
    ready_check_support::stop_rig(rig).await;
}
