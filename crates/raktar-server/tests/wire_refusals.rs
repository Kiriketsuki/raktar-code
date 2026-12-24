//! Real server refusal values through raktar-client types. Issue #493.

mod common;

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use common::catalog::{BASE_SECONDS, test_clock};
use common::rig::{HOST, Rig, token_for_seconds};
use raktar_client::{
    AnswerApprovalRequestInput, ApprovalDecision, ConnectionClient, ConnectionConfig,
    ConnectionState, ConnectionUpdate, CreateProjectInput, CreateThreadInput, HttpClient,
    KeepAliveTiming, PermissionMode, WorkStyle,
};
use raktar_core::{LOCAL_PROVIDER_ID, ProviderCheckResult, RecordProviderCheck};
use raktar_wire::{ErrorReason, ErrorTag, SEND_MESSAGE, Scope, SessionToken, StartupToken};
use serde_json::json;

const WAIT: Duration = Duration::from_secs(10);
const SESSION_TOKEN: &str = "read-only";
const PROVIDER_TIME: &str = "2027-01-01T00:00:00Z";
const REQUEST_UNAVAILABLE_MESSAGE: &str = "the approval request has no live answer path";
const SCOPE_DENIED_MESSAGE: &str = "the session lacks the required scope";

fn base_url(port: u16) -> String {
    format!("http://{HOST}:{port}")
}

fn start_client(rig: &Rig) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    let base = base_url(rig.port);
    let token = token_for_seconds(BASE_SECONDS);
    let config = ConnectionConfig {
        base_url: base.clone(),
        startup_token_source: Box::new(move || Ok(StartupToken::new(token.clone()))),
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: None,
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    client.set_server_ready_at(&base).expect("set server ready");
    (client, updates)
}

fn wait_connected(updates: &Receiver<ConnectionUpdate>) {
    let deadline = Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "connection did not become ready");
        let update = updates.recv_timeout(remaining).expect("connection update");
        if update.state == ConnectionState::Connected {
            return;
        }
    }
}

fn workspace_root(rig: &Rig) -> String {
    let folder = rig.home.path.join("workspace");
    std::fs::create_dir_all(&folder).expect("create workspace");
    folder.to_string_lossy().into_owned()
}

fn thread_input(thread_id: &str) -> CreateThreadInput {
    CreateThreadInput {
        thread_id: Some(thread_id.to_string()),
        project_id: "project-1".to_string(),
        title: "Thread".to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        model: "default".to_string(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::NormalWork,
        first_message: None,
    }
}

async fn seed_provider(rig: &Rig) {
    let input = RecordProviderCheck {
        command_id: "cmd-provider".to_string(),
        event_id: "evt-provider".to_string(),
        stream: String::new(),
        occurred_at: PROVIDER_TIME.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: PROVIDER_TIME.to_string(),
        result: ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    };
    rig.system
        .handle()
        .record_provider_check(input)
        .await
        .expect("provider check");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scope_denied_reaches_the_typed_client_refusal() {
    let rig = Rig::spawn("wire-scope", test_clock()).await.ready().await;
    rig.state
        .install_test_session(SESSION_TOKEN, &["state-read"], BASE_SECONDS + 1_000)
        .await;
    let http = HttpClient::new(&base_url(rig.port)).expect("http client");
    let error = http
        .send_command(
            &SessionToken::new(SESSION_TOKEN),
            "cmd-denied",
            SEND_MESSAGE,
            json!({
                "thread_id": "thread-1",
                "message_id": "message-1",
                "text": "Hello",
                "delivery": "automatic",
            }),
        )
        .await
        .expect_err("missing scope must be refused");
    assert_eq!(error.tag(), "scope-denied");
    assert_eq!(error.message(), SCOPE_DENIED_MESSAGE);
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::ScopeDenied);
    assert_eq!(refusal.reason, None);
    assert_eq!(refusal.required_scope, Some(Scope::StateOperate));
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn answer_unavailable_request_reaches_the_typed_client_refusal() {
    let rig = Rig::spawn("wire-unavailable", test_clock())
        .await
        .ready()
        .await;
    let root = workspace_root(&rig);
    let (client, updates) = start_client(&rig);
    wait_connected(&updates);
    client
        .create_project(
            "cmd-project",
            CreateProjectInput {
                project_id: "project-1".to_string(),
                title: "Project".to_string(),
                workspace_root: root,
                create_folder: false,
            },
        )
        .await
        .expect("create project");
    seed_provider(&rig).await;
    client
        .create_thread("cmd-thread", thread_input("thread-1"))
        .await
        .expect("create thread");
    rig.system
        .handle()
        .seed_test_unavailable_request("thread-1", "request-1")
        .await
        .expect("seed unavailable request");
    let error = client
        .answer_approval_request(
            "cmd-answer",
            AnswerApprovalRequestInput {
                thread_id: "thread-1".to_string(),
                request_id: "request-1".to_string(),
                decision: ApprovalDecision::Approve,
            },
        )
        .await
        .expect_err("unavailable request must be refused");
    assert_eq!(error.message(), REQUEST_UNAVAILABLE_MESSAGE);
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::Conflict);
    assert_eq!(refusal.reason, Some(ErrorReason::RequestUnavailable));
    assert_eq!(refusal.required_scope, None);
    client.shutdown().expect("shutdown");
    rig.shutdown().await;
}
