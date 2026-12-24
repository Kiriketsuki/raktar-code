//! Real local server tests for edit and remove queued messages. Spec 13.

mod common;
mod provider_worker_support;
mod turn_support;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use common::catalog::BASE_SECONDS;
use common::http::{Response, send_command, start_session};
use common::rig::{HOST, RIG_SECRET, TestClock, token_for_seconds};
use common::{TempHome, WAIT_TIMEOUT};
use provider_worker_support::{
    WorkerRig, agent_settings, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
    wait_log_line,
};
use raktar_core::{
    ACTIVITY_ITEM_STATUS_FAILED, ACTIVITY_ITEM_TYPE_ERROR, ATTEMPT_STATUS_CANCELLED,
    DeliveryChoice, LOCAL_PROVIDER_ID, MESSAGE_TEXT_MAX_UTF16, PERMISSION_MODE_UNRESTRICTED,
    ProviderCheckResult, RecordProviderCheck, THREAD_STATUS_CANCELLED, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_FAILED, THREAD_STATUS_INTERRUPTED, THREAD_STATUS_QUEUED, THREAD_STATUS_RUNNING,
    WORK_STYLE_NORMAL,
};
use raktar_server::command_task::{CommandSystem, CreateThreadInput};
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::ProviderWorkerConfig;
use raktar_server::runtime::RuntimeState;
use raktar_server::state_home;
use raktar_server::thread_parts::ThreadProjection;
use raktar_store::Store;
use raktar_wire::{
    ANSWER_APPROVAL_REQUEST, EDIT_QUEUED_MESSAGE, REMOVE_QUEUED_MESSAGE, SEND_MESSAGE,
    SET_THREAD_PERMISSION_MODE, STOP_THREAD,
};
use serde_json::{Value, json};

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const MODEL: &str = "default";
const FIXED_TIME: &str = "2027-01-01T00:00:00Z";
const READ_ONLY_SESSION: &str = "read-only-session";
const STATE_OPERATE_SCOPE: &str = "state-operate";
const ID_LIMIT: usize = 256;
const FAR_OVER_LIMIT_CHARS: usize = 200_000;
const EXPECTED_PROMPTS_FOR_B44: usize = 2;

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

    fn send_with(&self, session: &str, command_id: &str, name: &str, payload: Value) -> Response {
        send_command(self.port, session, command_id, name, payload)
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

async fn save_scripted_agent(rig: &WorkerRig, command_id: &str, script_args: &[&str]) -> PathBuf {
    let binary = fake_agent_path();
    let request_log = rig.home.path.join(format!("{command_id}-requests.txt"));
    let log_text = request_log.to_string_lossy().into_owned();
    let mut arguments: Vec<String> = script_args.iter().map(|item| (*item).to_string()).collect();
    arguments.push("--request-log".to_string());
    arguments.push(log_text);
    save_agent(rig, command_id, agent_settings(&binary, &arguments)).await;
    request_log
}

async fn projection_from_store(
    store: &raktar_server::store_task::StoreHandle,
    thread_id: &str,
) -> ThreadProjection {
    tokio::time::timeout(
        WAIT_TIMEOUT,
        raktar_server::thread_parts::thread_projection(store, thread_id),
    )
    .await
    .expect("projection timeout")
    .expect("projection result")
    .expect("projection present")
}

async fn thread_projection(rig: &WorkerRig, thread_id: &str) -> ThreadProjection {
    let store = rig.system.store_handle();
    projection_from_store(&store, thread_id).await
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

fn send_message_payload(message_id: &str, text: &str, delivery: &str) -> Value {
    json!({
        "thread_id": THREAD_ID,
        "message_id": message_id,
        "text": text,
        "delivery": delivery,
    })
}

fn edit_payload(thread_id: &str, run_id: &str, text: &str) -> Value {
    json!({
        "thread_id": thread_id,
        "run_id": run_id,
        "text": text,
    })
}

fn remove_payload(thread_id: &str, run_id: &str) -> Value {
    json!({
        "thread_id": thread_id,
        "run_id": run_id,
    })
}

fn assert_reply_cursor(response: &Response) -> i64 {
    assert_eq!(
        response.status,
        200,
        "unexpected body: {}",
        String::from_utf8_lossy(&response.body)
    );
    let envelope = response.json();
    assert_eq!(envelope["kind"], "reply");
    let payload = &envelope["payload"];
    assert_eq!(payload.as_object().map(|object| object.len()), Some(1));
    payload["cursor"].as_i64().expect("reply cursor")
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

fn queued_run_ids(projection: &ThreadProjection) -> Vec<String> {
    projection
        .runs
        .iter()
        .filter(|run| run.status == THREAD_STATUS_QUEUED)
        .map(|run| run.run_id.clone())
        .collect()
}

async fn queue_three_messages(rig: &RouteRig) -> Vec<String> {
    for (index, label) in [(2, "Second"), (3, "Third"), (4, "Fourth")] {
        let queued = rig.send(
            &format!("cmd-send-{index}"),
            SEND_MESSAGE,
            send_message_payload(&format!("message-{index}"), label, "queue"),
        );
        assert_reply_cursor(&queued);
    }
    let projection = wait_projection(&rig.workers, THREAD_ID, |projection| {
        queued_run_ids(projection).len() == 3
    })
    .await;
    queued_run_ids(&projection)
}

async fn seed_running_with_three_queued(rig: &RouteRig, agent_cmd: &str) -> Vec<String> {
    let log = save_scripted_agent(&rig.workers, agent_cmd, &["--turn-script", "wait-cancel"]).await;
    turn_support::seed_ready(&rig.workers, PROJECT_ID, THREAD_ID).await;
    let first = rig.send(
        "cmd-send-1",
        SEND_MESSAGE,
        send_message_payload("message-1", "First message", "automatic"),
    );
    assert_reply_cursor(&first);
    wait_log_line(&log, "session/prompt").await;
    wait_projection(&rig.workers, THREAD_ID, |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.status == THREAD_STATUS_RUNNING)
    })
    .await;
    queue_three_messages(rig).await
}

fn assert_edited_middle_run(
    projection: &ThreadProjection,
    queued: &[String],
    middle_id: &str,
    expected_text: &str,
    expected_hold: bool,
) {
    assert_eq!(queued_run_ids(projection), queued);
    let middle = projection
        .runs
        .iter()
        .find(|run| run.run_id == middle_id)
        .expect("middle run");
    assert_eq!(middle.ordinal, 3);
    assert_eq!(middle.on_hold, expected_hold);
    assert_eq!(middle.model, MODEL);
    let message = middle.queued_message.as_ref().expect("queued message");
    assert_eq!(message.text, expected_text);
    assert_eq!(message.message_id, "message-3");
    assert!(
        projection
            .items
            .iter()
            .all(|item| item.run_id.as_deref() != Some(middle_id))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a7_a9_b28_b29_b33_e15_e16_edit_keeps_place_hold_model_and_repeats() {
    let rig = start_route_rig("queued-edit", fast_config()).await;
    let queued = seed_running_with_three_queued(&rig, "cmd-agent-edit").await;
    let middle_id = &queued[1];
    let edited_text = "  Updated middle message  ";
    let cursor = assert_reply_cursor(&rig.send(
        "cmd-edit-middle",
        EDIT_QUEUED_MESSAGE,
        edit_payload(THREAD_ID, middle_id, edited_text),
    ));
    let repeated = rig.send(
        "cmd-edit-middle",
        EDIT_QUEUED_MESSAGE,
        edit_payload(THREAD_ID, middle_id, "Ignored repeat text"),
    );
    assert_eq!(assert_reply_cursor(&repeated), cursor);
    let conflict = rig.send(
        "cmd-edit-middle",
        EDIT_QUEUED_MESSAGE,
        edit_payload("other-thread", middle_id, "Conflict text"),
    );
    assert_error(&conflict, 409, "conflict");
    let projection = thread_projection(&rig.workers, THREAD_ID).await;
    assert_edited_middle_run(&projection, &queued, middle_id, edited_text, false);

    assert_reply_cursor(&rig.send("cmd-stop", STOP_THREAD, json!({"thread_id": THREAD_ID})));
    wait_projection(&rig.workers, THREAD_ID, |projection| {
        projection
            .runs
            .iter()
            .filter(|run| run.status == THREAD_STATUS_QUEUED)
            .all(|run| run.on_hold)
    })
    .await;
    assert_reply_cursor(&rig.send(
        "cmd-edit-held",
        EDIT_QUEUED_MESSAGE,
        edit_payload(THREAD_ID, middle_id, "Held update"),
    ));
    let after_hold = thread_projection(&rig.workers, THREAD_ID).await;
    assert_edited_middle_run(&after_hold, &queued, middle_id, "Held update", true);
    for run_id in &queued {
        let run = after_hold
            .runs
            .iter()
            .find(|run| run.run_id == *run_id)
            .expect("held run");
        assert!(run.on_hold);
    }
    rig.shutdown().await;
}

fn assert_cancelled_queued_run(projection: &ThreadProjection, run_id: &str) {
    let cancelled = projection
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .expect("cancelled run");
    assert_eq!(cancelled.status, THREAD_STATUS_CANCELLED);
    assert!(cancelled.completed_at.is_some());
    assert!(cancelled.queued_message.is_none());
    let attempt = projection
        .attempts
        .iter()
        .find(|attempt| attempt.run_id == run_id)
        .expect("cancelled attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_CANCELLED);
    assert!(attempt.completed_at.is_some());
    assert!(
        projection
            .items
            .iter()
            .all(|item| item.run_id.as_deref() != Some(run_id))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a7_a9_b31_b32_b33_e4_e15_e16_remove_cancels_run_and_keeps_others() {
    let rig = start_route_rig("queued-remove", fast_config()).await;
    let queued = seed_running_with_three_queued(&rig, "cmd-agent-remove").await;
    let (first_id, middle_id, last_id) = (&queued[0], &queued[1], &queued[2]);
    let cursor = assert_reply_cursor(&rig.send(
        "cmd-remove-middle",
        REMOVE_QUEUED_MESSAGE,
        remove_payload(THREAD_ID, middle_id),
    ));
    let repeated = rig.send(
        "cmd-remove-middle",
        REMOVE_QUEUED_MESSAGE,
        remove_payload(THREAD_ID, middle_id),
    );
    assert_eq!(assert_reply_cursor(&repeated), cursor);
    let projection = thread_projection(&rig.workers, THREAD_ID).await;
    assert_cancelled_queued_run(&projection, middle_id);
    assert_eq!(
        queued_run_ids(&projection),
        vec![first_id.clone(), last_id.clone()]
    );
    assert_eq!(projection.thread.status, THREAD_STATUS_QUEUED);

    assert_reply_cursor(&rig.send("cmd-stop", STOP_THREAD, json!({"thread_id": THREAD_ID})));
    wait_projection(&rig.workers, THREAD_ID, |projection| {
        projection.thread.status == THREAD_STATUS_INTERRUPTED
    })
    .await;
    assert_reply_cursor(&rig.send(
        "cmd-remove-held",
        REMOVE_QUEUED_MESSAGE,
        remove_payload(THREAD_ID, first_id),
    ));
    let after = thread_projection(&rig.workers, THREAD_ID).await;
    assert_eq!(queued_run_ids(&after), vec![last_id.clone()]);
    let remaining = after
        .runs
        .iter()
        .find(|run| run.run_id == *last_id)
        .expect("remaining held run");
    assert!(remaining.on_hold);
    assert_eq!(after.thread.status, THREAD_STATUS_INTERRUPTED);
    rig.shutdown().await;
}

async fn seed_single_starting_run(home: &std::path::Path) -> String {
    let workspace = home.join("workspace");
    std::fs::create_dir_all(&workspace).expect("create workspace");
    let identity = load_or_create_environment_identity(home).expect("identity");
    let store = Store::open(state_home::database_path(home)).expect("open store");
    let mut system = CommandSystem::start(store, identity).expect("start system");
    let handle = system.handle();
    handle
        .record_provider_check(RecordProviderCheck {
            command_id: "cmd-provider".to_string(),
            event_id: "evt-provider".to_string(),
            stream: String::new(),
            occurred_at: FIXED_TIME.to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            checked_at: FIXED_TIME.to_string(),
            result: ProviderCheckResult::CheckSuccess {
                agent_version: None,
                models: None,
            },
        })
        .await
        .expect("provider check");
    let root = workspace.to_string_lossy().into_owned();
    handle
        .create_project("cmd-project", PROJECT_ID, "Project", &root, false)
        .await
        .expect("create project");
    handle
        .create_thread(CreateThreadInput {
            command_id: "cmd-thread",
            thread_id: Some(THREAD_ID),
            project_id: PROJECT_ID,
            title: "Thread",
            provider: LOCAL_PROVIDER_ID,
            model: MODEL,
            permission_mode: PERMISSION_MODE_UNRESTRICTED,
            work_style: WORK_STYLE_NORMAL,
        })
        .await
        .expect("create thread");
    let run_id = turn_support::send_run_id(
        &handle,
        "cmd-send-1",
        THREAD_ID,
        "message-1",
        "Only queued run",
        DeliveryChoice::Automatic,
    )
    .await;
    system.shutdown().await;
    run_id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a7_b32_e5_remove_only_queued_run_sets_thread_status_cancelled() {
    let home = TempHome::new("queued-e5");
    let run_id = seed_single_starting_run(&home.path).await;
    let clock = TestClock::new(BASE_SECONDS);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("reopen store");
    let mut system = CommandSystem::start(store, identity.clone()).expect("restart system");
    let state = HttpState::new(
        home.path.clone(),
        identity,
        RuntimeState::new(RIG_SECRET.to_string()),
        clock.clone(),
    );
    state.mark_ready(system.handle());
    let listener = tokio::net::TcpListener::bind((HOST, 0))
        .await
        .expect("bind listener");
    let port = listener.local_addr().expect("local addr").port();
    let mut server = HttpServer::spawn(listener, state);
    let session =
        start_session(port, &token_for_seconds(BASE_SECONDS)).json()["payload"]["session_token"]
            .as_str()
            .expect("session token")
            .to_string();

    let removed = send_command(
        port,
        &session,
        "cmd-remove-only",
        REMOVE_QUEUED_MESSAGE,
        remove_payload(THREAD_ID, &run_id),
    );
    assert_reply_cursor(&removed);
    let projection = projection_from_store(&system.store_handle(), THREAD_ID).await;
    assert_cancelled_queued_run(&projection, &run_id);
    assert_eq!(projection.thread.status, THREAD_STATUS_CANCELLED);
    assert!(projection.items.is_empty());

    server.shutdown().await;
    system.shutdown().await;
}

fn check_scope_denied(rig: &RouteRig, run_id: &str) {
    let edit_denied = rig.send_with(
        READ_ONLY_SESSION,
        "cmd-edit-denied",
        EDIT_QUEUED_MESSAGE,
        edit_payload(THREAD_ID, run_id, "No scope"),
    );
    let envelope = assert_error(&edit_denied, 403, "scope-denied");
    assert_eq!(
        envelope["payload"]["details"]["required_scope"],
        STATE_OPERATE_SCOPE
    );
    let remove_denied = rig.send_with(
        READ_ONLY_SESSION,
        "cmd-remove-denied",
        REMOVE_QUEUED_MESSAGE,
        remove_payload(THREAD_ID, run_id),
    );
    let envelope = assert_error(&remove_denied, 403, "scope-denied");
    assert_eq!(
        envelope["payload"]["details"]["required_scope"],
        STATE_OPERATE_SCOPE
    );
}

fn check_bad_input_refusals(rig: &RouteRig, target_run: &str, running_run: &str) {
    let blank = rig.send(
        "cmd-edit-blank",
        EDIT_QUEUED_MESSAGE,
        edit_payload(THREAD_ID, target_run, "   \t\n "),
    );
    let envelope = assert_error(&blank, 400, "invalid-request");
    assert_eq!(envelope["payload"]["details"]["reason"], "invalid-request");

    let over_id = "a".repeat(ID_LIMIT + 1);
    assert_error(
        &rig.send(
            "cmd-edit-long-id",
            EDIT_QUEUED_MESSAGE,
            edit_payload(THREAD_ID, &over_id, "Valid"),
        ),
        400,
        "invalid-request",
    );
    assert_error(
        &rig.send(
            "cmd-remove-long-id",
            REMOVE_QUEUED_MESSAGE,
            remove_payload(&over_id, target_run),
        ),
        400,
        "invalid-request",
    );
    let missing_thread = rig.send(
        "cmd-edit-missing-thread",
        EDIT_QUEUED_MESSAGE,
        edit_payload("missing-thread", target_run, "Valid"),
    );
    assert_eq!(
        assert_error(&missing_thread, 404, "not-found")["payload"]["details"]["reason"],
        "unknown-thread"
    );
    assert_error(
        &rig.send(
            "cmd-remove-missing-run",
            REMOVE_QUEUED_MESSAGE,
            remove_payload(THREAD_ID, "missing-run"),
        ),
        404,
        "not-found",
    );
    for (cmd_id, name, payload) in [
        (
            "cmd-edit-running",
            EDIT_QUEUED_MESSAGE,
            edit_payload(THREAD_ID, running_run, "Too late"),
        ),
        (
            "cmd-remove-running",
            REMOVE_QUEUED_MESSAGE,
            remove_payload(THREAD_ID, running_run),
        ),
    ] {
        let envelope = assert_error(&rig.send(cmd_id, name, payload), 409, "conflict");
        assert_eq!(envelope["payload"]["details"]["reason"], "run-not-queued");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a7_b30_b34_b41_b42_e1_e2_e3_scope_and_validation_refusals() {
    let rig = start_route_rig("queued-refusals", fast_config()).await;
    let queued = seed_running_with_three_queued(&rig, "cmd-agent-refusals").await;
    let running_run = thread_projection(&rig.workers, THREAD_ID)
        .await
        .runs
        .into_iter()
        .find(|run| run.status == THREAD_STATUS_RUNNING)
        .expect("running run")
        .run_id;
    check_bad_input_refusals(&rig, &queued[0], &running_run);
    rig.state
        .install_test_session(READ_ONLY_SESSION, &["state-read"], BASE_SECONDS + 1_000)
        .await;
    check_scope_denied(&rig, &queued[0]);
    rig.shutdown().await;
}

async fn assert_stored_lengths(rig: &RouteRig, pairs: &[(&str, usize)]) {
    let stored = thread_projection(&rig.workers, THREAD_ID).await;
    for (run_id, expected_len) in pairs {
        let run = stored
            .runs
            .iter()
            .find(|run| run.run_id == *run_id)
            .expect("edited queued run");
        assert_eq!(run.status, THREAD_STATUS_QUEUED);
        let stored_text = &run.queued_message.as_ref().expect("queued message").text;
        assert_eq!(stored_text.len(), *expected_len);
    }
}

fn assert_failed_with_error_item(projection: &ThreadProjection, run_id: &str) {
    let run = projection
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .expect("failed overlong run");
    assert!(run.completed_at.is_some());
    assert!(run.queued_message.is_none());
    assert!(projection.items.iter().any(|item| {
        item.run_id.as_deref() == Some(run_id)
            && item.item_type == ACTIVITY_ITEM_TYPE_ERROR
            && item.status == ACTIVITY_ITEM_STATUS_FAILED
    }));
}

async fn start_pending_first_turn(rig: &RouteRig, prompt_counter: &str) -> String {
    let log = save_scripted_agent(
        &rig.workers,
        "cmd-agent-b44",
        &["--turn-script", "full", "--prompt-counter", prompt_counter],
    )
    .await;
    turn_support::seed_ready_with_mode(&rig.workers, PROJECT_ID, THREAD_ID, "ask_first").await;
    assert_reply_cursor(&rig.send(
        "cmd-send-1",
        SEND_MESSAGE,
        send_message_payload("message-1", "First turn", "automatic"),
    ));
    wait_log_line(&log, "session/prompt").await;
    wait_projection(&rig.workers, THREAD_ID, |projection| {
        !projection.pending_requests.is_empty()
    })
    .await
    .pending_requests[0]
        .request_id
        .clone()
}

fn release_first_turn(rig: &RouteRig, request_id: &str) {
    assert_reply_cursor(&rig.send(
        "cmd-mode-unrestricted",
        SET_THREAD_PERMISSION_MODE,
        json!({"thread_id": THREAD_ID, "permission_mode": "unrestricted"}),
    ));
    assert_reply_cursor(&rig.send(
        "cmd-answer-1",
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": THREAD_ID,
            "request_id": request_id,
            "approval_decision": "approve",
        }),
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a11_a12_b43_b44_largest_edit_is_stored_and_limit_applies_at_run_start() {
    let rig = start_route_rig("queued-b44-limit", fast_config()).await;
    let prompt_counter = turn_support::log_path(&rig.workers.home, "prompt-counter.txt");
    let request_id = start_pending_first_turn(&rig, &prompt_counter).await;
    let queued = queue_three_messages(&rig).await;
    let (at_limit_id, over_by_one_id, far_over_id) = (&queued[0], &queued[1], &queued[2]);
    let cases = [
        (
            "cmd-edit-at-limit",
            at_limit_id.as_str(),
            "a",
            MESSAGE_TEXT_MAX_UTF16,
        ),
        (
            "cmd-edit-over-one",
            over_by_one_id.as_str(),
            "b",
            MESSAGE_TEXT_MAX_UTF16 + 1,
        ),
        (
            "cmd-edit-far-over",
            far_over_id.as_str(),
            "c",
            FAR_OVER_LIMIT_CHARS,
        ),
    ];
    for (cmd_id, run_id, ch, len) in cases {
        let text = ch.repeat(len);
        assert_reply_cursor(&rig.send(
            cmd_id,
            EDIT_QUEUED_MESSAGE,
            edit_payload(THREAD_ID, run_id, &text),
        ));
    }
    assert_stored_lengths(
        &rig,
        &[
            (at_limit_id, MESSAGE_TEXT_MAX_UTF16),
            (over_by_one_id, MESSAGE_TEXT_MAX_UTF16 + 1),
            (far_over_id, FAR_OVER_LIMIT_CHARS),
        ],
    )
    .await;
    release_first_turn(&rig, &request_id);
    let finished = wait_projection(&rig.workers, THREAD_ID, |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.run_id == *at_limit_id && run.status == THREAD_STATUS_COMPLETED)
            && projection
                .runs
                .iter()
                .any(|run| run.run_id == *over_by_one_id && run.status == THREAD_STATUS_FAILED)
            && projection
                .runs
                .iter()
                .any(|run| run.run_id == *far_over_id && run.status == THREAD_STATUS_FAILED)
    })
    .await;
    assert_eq!(finished.thread.status, THREAD_STATUS_FAILED);
    assert_failed_with_error_item(&finished, over_by_one_id);
    assert_failed_with_error_item(&finished, far_over_id);
    assert_eq!(
        turn_support::counter_lines(&prompt_counter),
        EXPECTED_PROMPTS_FOR_B44
    );
    rig.shutdown().await;
}
