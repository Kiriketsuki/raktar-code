mod common;
mod engine_support;

use std::time::Instant;

use common::http::{Response, request};
use common::rig::Rig;
use engine_support::{
    BASE_SECONDS, FRAME_TIMEOUT, assert_error, command_payload, command_response, expect_frame,
    fake_agent_path, open_socket, process_session, project_payload, rig_session, seed_provider,
    send_payload, spawn_process, spawn_rig, subscribe, thread_payload, wait_for_update, wait_until,
    workspace_folder,
};
use raktar_core::{
    THREAD_RETIRED_EVENT, THREAD_STATUS_CANCELLED, THREAD_STATUS_QUEUED, THREAD_TITLE_MAX_CHARS,
};
use raktar_store::EventFilter;
use raktar_wire::{
    CATALOG_CHANGE_THREAD_REMOVED, CREATE_THREAD, DELETE_THREAD, Envelope, EnvelopeKind,
    LOCAL_AGENT_SETTINGS_UPDATE, PROJECT_CREATE, RENAME_THREAD, RETIRE_THREAD, SEND_MESSAGE,
    STOP_THREAD,
};
use serde_json::{Value, json};

const STATE_READ_SCOPE: &str = "state-read";
const STATE_OPERATE_SCOPE: &str = "state-operate";
const SESSION_EXPIRY: i64 = BASE_SECONDS + 1_000;
const OVER_ID_LIMIT: usize = 257;
const THREAD_STREAM: &str = "thread";
const CATALOG_STREAM: &str = "catalog";

fn assert_scope_denied(response: &Response, expected_scope: &str, name: &str) {
    let envelope = assert_error(response, 403, "scope-denied");
    assert_eq!(envelope["name"], name);
    assert_eq!(
        envelope["payload"]["details"]["required_scope"],
        expected_scope
    );
}

fn assert_cursor_only(payload: &Value) -> i64 {
    assert_eq!(payload.as_object().map(serde_json::Map::len), Some(1));
    payload["cursor"].as_i64().expect("cursor integer")
}

async fn setup_rig_with_thread(name: &str) -> (Rig, String) {
    let rig = spawn_rig(name).await;
    seed_provider(rig.system.handle()).await;
    let root = workspace_folder(&rig.home);
    let session = rig_session(rig.port);
    command_payload(
        rig.port,
        &session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload("project-1", "Project", &root),
    );
    command_payload(
        rig.port,
        &session,
        "cmd-thread",
        CREATE_THREAD,
        thread_payload("project-1", "thread-1", "Initial title"),
    );
    (rig, session)
}

fn history_response(port: u16, session: &str, thread_id: &str) -> Response {
    let auth = format!("Bearer {session}");
    request(
        port,
        "GET",
        &format!("/v1/threads/{thread_id}/history?cursor=0"),
        &[("Authorization", &auth)],
        None,
    )
}

fn wait_snapshot(client: &mut common::ws::WebSocketClient, sub_id: &str) -> Envelope {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "snapshot timeout for {sub_id}");
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Snapshot && frame.id.as_deref() == Some(sub_id) {
            return frame;
        }
    }
}

fn wait_provider_ready(client: &mut common::ws::WebSocketClient) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "provider ready timeout");
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Update
            && frame.name == "environment"
            && frame.payload["part"] == "provider_records"
            && frame.payload["value"][0]["status"] == "ready"
        {
            return;
        }
    }
}

fn wait_run_status(client: &mut common::ws::WebSocketClient, expected: &str) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "run status timeout {expected}");
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Update
            && frame.name == THREAD_STREAM
            && frame.payload["event"]["type"] == "run.updated"
            && frame.payload["event"]["payload"]["status"] == expected
        {
            return;
        }
    }
}

fn assert_bad_ids_rejected(port: u16, session: &str) {
    let over_id = "x".repeat(OVER_ID_LIMIT);
    let cases = [
        (
            RENAME_THREAD,
            json!({"thread_id": "thread-1", "title": "Ok"}),
        ),
        (RETIRE_THREAD, json!({"thread_id": "thread-1"})),
        (DELETE_THREAD, json!({"thread_id": "thread-1"})),
    ];
    for (name, payload) in cases {
        let long_cmd = command_response(port, session, &over_id, name, payload);
        assert_error(&long_cmd, 400, "invalid-request");
    }
    let bad_thread_cases = [
        (
            "cmd-rn-long",
            RENAME_THREAD,
            json!({"thread_id": over_id, "title": "Ok"}),
        ),
        (
            "cmd-rn-blank",
            RENAME_THREAD,
            json!({"thread_id": "   ", "title": "Ok"}),
        ),
        ("cmd-rt-long", RETIRE_THREAD, json!({"thread_id": over_id})),
        ("cmd-rt-blank", RETIRE_THREAD, json!({"thread_id": "   "})),
        ("cmd-dl-long", DELETE_THREAD, json!({"thread_id": over_id})),
        ("cmd-dl-blank", DELETE_THREAD, json!({"thread_id": "   "})),
    ];
    for (command_id, name, payload) in bad_thread_cases {
        let response = command_response(port, session, command_id, name, payload);
        assert_error(&response, 400, "invalid-request");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b24_b25_a1_a3_e4_e7_thread_routes_check_scope_and_bad_ids() {
    let (rig, session) = setup_rig_with_thread("engine-lifecycle-scope").await;
    let root = workspace_folder(&rig.home);
    assert_bad_ids_rejected(rig.port, &session);

    rig.state
        .install_test_session("read-only", &[STATE_READ_SCOPE], SESSION_EXPIRY)
        .await;
    let before = rig.system.handle().decision_state().await.expect("before");
    let cases = [
        (
            "cmd-p-denied",
            PROJECT_CREATE,
            project_payload("project-2", "P2", &root),
        ),
        (
            "cmd-c-denied",
            CREATE_THREAD,
            thread_payload("project-1", "thread-2", "T2"),
        ),
        (
            "cmd-s-denied",
            SEND_MESSAGE,
            send_payload("thread-1", "m-1", "Hi", "automatic"),
        ),
        (
            "cmd-rn-denied",
            RENAME_THREAD,
            json!({"thread_id": "thread-1", "title": "New"}),
        ),
        (
            "cmd-rt-denied",
            RETIRE_THREAD,
            json!({"thread_id": "thread-1"}),
        ),
        (
            "cmd-dl-denied",
            DELETE_THREAD,
            json!({"thread_id": "thread-1"}),
        ),
    ];
    for (command_id, name, payload) in cases {
        let response = command_response(rig.port, "read-only", command_id, name, payload);
        assert_scope_denied(&response, STATE_OPERATE_SCOPE, name);
    }
    let after = rig.system.handle().decision_state().await.expect("after");
    assert_eq!(after, before);
    rig.shutdown().await;
}

fn assert_rename_limits_and_repeat(port: u16, session: &str) {
    let renamed = command_payload(
        port,
        session,
        "cmd-rename-trim",
        RENAME_THREAD,
        json!({"thread_id": "thread-1", "title": "  Trimmed title  "}),
    );
    let cursor = assert_cursor_only(&renamed);
    assert!(cursor > 0);

    let repeated = command_payload(
        port,
        session,
        "cmd-rename-trim",
        RENAME_THREAD,
        json!({"thread_id": "thread-1", "title": "Other title"}),
    );
    assert_eq!(repeated, renamed);

    let blank = command_response(
        port,
        session,
        "cmd-rename-blank",
        RENAME_THREAD,
        json!({"thread_id": "thread-1", "title": "   "}),
    );
    assert_error(&blank, 400, "invalid-request");

    let over_limit = "a".repeat(THREAD_TITLE_MAX_CHARS + 1);
    let too_long = command_response(
        port,
        session,
        "cmd-rename-long",
        RENAME_THREAD,
        json!({"thread_id": "thread-1", "title": over_limit}),
    );
    assert_error(&too_long, 400, "invalid-request");

    let at_limit = "b".repeat(THREAD_TITLE_MAX_CHARS);
    let accepted = command_payload(
        port,
        session,
        "cmd-rename-limit",
        RENAME_THREAD,
        json!({"thread_id": "thread-1", "title": at_limit}),
    );
    assert!(assert_cursor_only(&accepted) > cursor);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a15_b21_b22_e3_e5_rename_thread_limits_repeat_retired_and_deleted() {
    let (rig, session) = setup_rig_with_thread("engine-rename-rules").await;
    assert_rename_limits_and_repeat(rig.port, &session);

    let unknown = command_response(
        rig.port,
        &session,
        "cmd-rename-missing",
        RENAME_THREAD,
        json!({"thread_id": "missing", "title": "Valid"}),
    );
    let unknown_env = assert_error(&unknown, 404, "not-found");
    assert_eq!(
        unknown_env["payload"]["details"]["reason"],
        "unknown-thread"
    );

    command_payload(
        rig.port,
        &session,
        "cmd-retire",
        RETIRE_THREAD,
        json!({"thread_id": "thread-1"}),
    );
    let retired_rename = command_payload(
        rig.port,
        &session,
        "cmd-rename-retired",
        RENAME_THREAD,
        json!({"thread_id": "thread-1", "title": "After retire"}),
    );
    assert!(assert_cursor_only(&retired_rename) > 0);
    let state = rig.system.handle().decision_state().await.expect("state");
    let thread = state.thread("thread-1").expect("thread");
    assert_eq!(thread.title, "After retire");
    assert!(thread.retired);

    command_payload(
        rig.port,
        &session,
        "cmd-delete",
        DELETE_THREAD,
        json!({"thread_id": "thread-1"}),
    );
    let deleted = command_response(
        rig.port,
        &session,
        "cmd-rename-deleted",
        RENAME_THREAD,
        json!({"thread_id": "thread-1", "title": "After delete"}),
    );
    let deleted_env = assert_error(&deleted, 404, "not-found");
    assert_eq!(
        deleted_env["payload"]["details"]["reason"],
        "unknown-thread"
    );
    rig.shutdown().await;
}

async fn assert_retire_blocked_by_in_flight(rig: &Rig, session: &str) {
    command_payload(
        rig.port,
        session,
        "cmd-send-1",
        SEND_MESSAGE,
        send_payload("thread-1", "msg-1", "First", "automatic"),
    );
    let blocked_run = command_response(
        rig.port,
        session,
        "cmd-retire-in-flight",
        RETIRE_THREAD,
        json!({"thread_id": "thread-1"}),
    );
    let blocked_env = assert_error(&blocked_run, 409, "conflict");
    assert_eq!(
        blocked_env["payload"]["details"]["reason"],
        "retire-blocked"
    );
    let repeat_blocked = command_response(
        rig.port,
        session,
        "cmd-retire-in-flight",
        RETIRE_THREAD,
        json!({"thread_id": "thread-1"}),
    );
    assert_eq!(repeat_blocked.status, 409);
    assert_eq!(repeat_blocked.json(), blocked_env);
}

async fn assert_retire_blocked_by_queued(rig: &Rig, session: &str) {
    command_payload(
        rig.port,
        session,
        "cmd-send-2",
        SEND_MESSAGE,
        send_payload("thread-1", "msg-2", "Queued", "queue"),
    );
    command_payload(
        rig.port,
        session,
        "cmd-stop-1",
        STOP_THREAD,
        json!({"thread_id": "thread-1"}),
    );
    let blocked_queue = command_response(
        rig.port,
        session,
        "cmd-retire-queued",
        RETIRE_THREAD,
        json!({"thread_id": "thread-1"}),
    );
    let queue_env = assert_error(&blocked_queue, 409, "conflict");
    assert_eq!(queue_env["payload"]["details"]["reason"], "retire-blocked");
    let state = rig.system.handle().decision_state().await.expect("state");
    assert!(!state.thread("thread-1").expect("thread").retired);
    assert!(
        state
            .runs()
            .any(|run| run.thread_id == "thread-1" && run.status == THREAD_STATUS_QUEUED)
    );
}

async fn assert_retire_blocked_by_pending_approval(rig: &Rig, session: &str) {
    command_payload(
        rig.port,
        session,
        "cmd-thread-approval",
        CREATE_THREAD,
        thread_payload("project-1", "thread-approval", "Approval thread"),
    );
    rig.system
        .handle()
        .seed_test_unavailable_request("thread-approval", "req-pending-1")
        .await
        .expect("seed pending approval");
    let blocked = command_response(
        rig.port,
        session,
        "cmd-retire-approval",
        RETIRE_THREAD,
        json!({"thread_id": "thread-approval"}),
    );
    let env = assert_error(&blocked, 409, "conflict");
    assert_eq!(env["payload"]["details"]["reason"], "retire-blocked");
    let state = rig.system.handle().decision_state().await.expect("state");
    assert!(!state.thread("thread-approval").expect("thread").retired);
    assert!(state.pending_request_mark("thread-approval").is_some());
}

async fn retire_idle_and_verify_repeat(
    rig: &Rig,
    session: &str,
    catalog: &mut common::ws::WebSocketClient,
) -> (Value, Option<String>) {
    command_payload(
        rig.port,
        session,
        "cmd-thread-idle",
        CREATE_THREAD,
        thread_payload("project-1", "thread-idle", "Idle thread"),
    );
    let retired = command_payload(
        rig.port,
        session,
        "cmd-retire-idle",
        RETIRE_THREAD,
        json!({"thread_id": "thread-idle"}),
    );
    assert!(assert_cursor_only(&retired) > 0);
    let repeated = command_payload(
        rig.port,
        session,
        "cmd-retire-idle",
        RETIRE_THREAD,
        json!({"thread_id": "thread-idle"}),
    );
    assert_eq!(repeated, retired);

    wait_for_update(catalog, CATALOG_STREAM, |payload| {
        payload["change"]["record"]["id"] == "thread-idle"
            && payload["change"]["location"] == "retired"
    });
    let state = rig.system.handle().decision_state().await.expect("state");
    let retired_at = state
        .thread("thread-idle")
        .expect("thread")
        .retired_at
        .clone();
    assert!(retired_at.is_some());
    (retired, retired_at)
}

async fn assert_second_retire_and_reactivate(
    rig: &Rig,
    session: &str,
    first_reply: &Value,
    retired_at: Option<String>,
    catalog: &mut common::ws::WebSocketClient,
) {
    let second = command_payload(
        rig.port,
        session,
        "cmd-retire-idle-2",
        RETIRE_THREAD,
        json!({"thread_id": "thread-idle"}),
    );
    assert!(assert_cursor_only(&second) >= assert_cursor_only(first_reply));
    let events = rig
        .system
        .handle()
        .read_events(EventFilter::default())
        .await
        .expect("events");
    let retire_events = events
        .iter()
        .filter(|event| event.event_type == THREAD_RETIRED_EVENT)
        .count();
    assert_eq!(retire_events, 1);
    let state = rig.system.handle().decision_state().await.expect("state");
    assert_eq!(
        state.thread("thread-idle").expect("thread").retired_at,
        retired_at
    );

    assert_eq!(
        history_response(rig.port, session, "thread-idle").status,
        200
    );
    command_payload(
        rig.port,
        session,
        "cmd-reactivate",
        SEND_MESSAGE,
        send_payload("thread-idle", "msg-wake", "Wake up", "automatic"),
    );
    let active = wait_for_update(catalog, CATALOG_STREAM, |payload| {
        payload["change"]["record"]["id"] == "thread-idle"
            && payload["change"]["location"] == "active"
    });
    assert_eq!(active.payload["change"]["record"]["retired"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a8_b28_b29_b31_b32_e11_e12_e13_e14_e15_retire_blockers_repeat_and_reactivate() {
    let (rig, session) = setup_rig_with_thread("engine-retire-rules").await;
    assert_retire_blocked_by_in_flight(&rig, &session).await;
    assert_retire_blocked_by_queued(&rig, &session).await;
    assert_retire_blocked_by_pending_approval(&rig, &session).await;
    let mut catalog = open_socket(rig.port, &session);
    subscribe(&mut catalog, "cat-sub", CATALOG_STREAM, json!({}));
    wait_snapshot(&mut catalog, "cat-sub");
    let (first_reply, retired_at) =
        retire_idle_and_verify_repeat(&rig, &session, &mut catalog).await;
    assert_second_retire_and_reactivate(&rig, &session, &first_reply, retired_at, &mut catalog)
        .await;
    rig.shutdown().await;
}

fn assert_deleted_thread_hidden_and_repeat_safe(
    port: u16,
    session: &str,
    first_reply: &Value,
    catalog: &mut common::ws::WebSocketClient,
) {
    wait_for_update(catalog, CATALOG_STREAM, |payload| {
        payload["change"]["type"] == CATALOG_CHANGE_THREAD_REMOVED
            && payload["change"]["id"] == "thread-live"
    });
    let repeated = command_payload(
        port,
        session,
        "cmd-delete-live",
        DELETE_THREAD,
        json!({"thread_id": "thread-live"}),
    );
    assert_eq!(&repeated, first_reply);

    let second = command_payload(
        port,
        session,
        "cmd-delete-live-2",
        DELETE_THREAD,
        json!({"thread_id": "thread-live"}),
    );
    assert!(assert_cursor_only(&second) > assert_cursor_only(first_reply));

    let history = history_response(port, session, "thread-live");
    let history_env = assert_error(&history, 404, "not-found");
    assert_eq!(
        history_env["payload"]["details"]["reason"],
        "unknown-thread"
    );

    let mut sub_ws = open_socket(port, session);
    subscribe(
        &mut sub_ws,
        "sub-deleted",
        THREAD_STREAM,
        json!({"thread_id": "thread-live", "stream_text": false}),
    );
    let err = expect_frame(&mut sub_ws);
    assert_eq!(err.kind, EnvelopeKind::Error);
    assert_eq!(err.payload["tag"], "not-found");
    assert_eq!(err.payload["details"]["reason"], "unknown-thread");
}

fn configure_wait_cancel_agent(port: u16, session: &str, request_log_text: &str) {
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let mut env_ws = open_socket(port, session);
    subscribe(&mut env_ws, "env-sub", "environment", json!({}));
    wait_snapshot(&mut env_ws, "env-sub");
    let configured = command_response(
        port,
        session,
        "cmd-agent",
        LOCAL_AGENT_SETTINGS_UPDATE,
        json!({
            "enabled": true,
            "executable": binary,
            "arguments": [
                "--turn-script",
                "wait-cancel",
                "--models",
                "default=Default",
                "--request-log",
                request_log_text,
            ],
            "environment_variables": [],
        }),
    );
    assert_eq!(configured.status, 200);
    wait_provider_ready(&mut env_ws);
}

fn start_live_run_and_queued_message(
    port: u16,
    session: &str,
    workspace: &str,
    request_log: &std::path::Path,
) -> (common::ws::WebSocketClient, common::ws::WebSocketClient) {
    command_payload(
        port,
        session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload("project-1", "Live", workspace),
    );
    command_payload(
        port,
        session,
        "cmd-thread",
        CREATE_THREAD,
        thread_payload("project-1", "thread-live", "Live thread"),
    );
    let mut catalog = open_socket(port, session);
    subscribe(&mut catalog, "cat-sub", CATALOG_STREAM, json!({}));
    wait_snapshot(&mut catalog, "cat-sub");
    let mut thread_ws = open_socket(port, session);
    subscribe(
        &mut thread_ws,
        "thr-sub",
        THREAD_STREAM,
        json!({"thread_id": "thread-live", "stream_text": false}),
    );
    wait_snapshot(&mut thread_ws, "thr-sub");
    command_payload(
        port,
        session,
        "cmd-send-1",
        SEND_MESSAGE,
        send_payload("thread-live", "msg-1", "Run now", "automatic"),
    );
    wait_until(
        || {
            std::fs::read_to_string(request_log)
                .map(|t| t.lines().any(|l| l == "session/prompt"))
                .unwrap_or(false)
        },
        "turn did not start on agent",
    );
    wait_run_status(&mut thread_ws, "running");
    command_payload(
        port,
        session,
        "cmd-send-2",
        SEND_MESSAGE,
        send_payload("thread-live", "msg-2", "Queued", "queue"),
    );
    (catalog, thread_ws)
}

#[test]
fn a19_b26_b123_delete_thread_with_run_in_flight_cancels_work_hides_thread_and_repeats() {
    let home = common::TempHome::new("engine-delete-in-flight");
    let workspace = workspace_folder(&home);
    let request_log = home.path.join("delete-requests.txt");
    let request_log_text = request_log.to_string_lossy().into_owned();
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);

    configure_wait_cancel_agent(port, &session, &request_log_text);
    let (mut catalog, mut thread_ws) =
        start_live_run_and_queued_message(port, &session, &workspace, &request_log);

    let deleted = command_payload(
        port,
        &session,
        "cmd-delete-live",
        DELETE_THREAD,
        json!({"thread_id": "thread-live"}),
    );
    assert!(assert_cursor_only(&deleted) > 0);
    wait_run_status(&mut thread_ws, THREAD_STATUS_CANCELLED);
    assert_deleted_thread_hidden_and_repeat_safe(port, &session, &deleted, &mut catalog);
    let _ = process.finish();
}
