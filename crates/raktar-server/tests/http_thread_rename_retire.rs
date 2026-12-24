mod common;
mod engine_support;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use common::http::{Response, request};
use common::rig::Rig;
use common::ws::{WebSocketClient, WsRead};
use common::{TempHome, WAIT_TIMEOUT};
use engine_support::{
    BASE_SECONDS, assert_error, command_payload as cmd_ok, command_response as cmd_raw,
    fake_agent_path, open_socket, process_session, project_payload, rig_session, seed_provider,
    send_payload, spawn_process, spawn_rig, subscribe, thread_payload, workspace_folder,
};
use raktar_core::{
    RUN_UPDATED_EVENT, THREAD_RETIRED_EVENT, THREAD_STATUS_INTERRUPTED, THREAD_STATUS_QUEUED,
    THREAD_STATUS_RUNNING, THREAD_TITLE_MAX_CHARS,
};
use raktar_store::EventFilter;
use raktar_wire::{
    CATALOG_CHANGE_THREAD_CHANGED, CREATE_THREAD, DELETE_THREAD, Envelope, EnvelopeKind,
    LOCAL_AGENT_SETTINGS_UPDATE, PROJECT_CREATE, RENAME_THREAD, RETIRE_BLOCKED, RETIRE_THREAD,
    SEND_MESSAGE, STOP_THREAD,
};
use serde_json::{Value, json};

const HTTP_OK: u16 = 200;
const HTTP_BAD_REQUEST: u16 = 400;
const HTTP_FORBIDDEN: u16 = 403;
const HTTP_NOT_FOUND: u16 = 404;
const HTTP_CONFLICT: u16 = 409;
const INVALID_REQUEST_TAG: &str = "invalid-request";
const SCOPE_DENIED_TAG: &str = "scope-denied";
const NOT_FOUND_TAG: &str = "not-found";
const CONFLICT_TAG: &str = "conflict";
const INTERNAL_ERROR_TAG: &str = "internal-error";
const UNKNOWN_THREAD_REASON: &str = "unknown-thread";
const STATE_READ_SCOPE: &str = "state-read";
const STATE_OPERATE_SCOPE: &str = "state-operate";
const SESSION_EXPIRY: i64 = BASE_SECONDS + 1_000;
const OVER_ID_LIMIT: usize = 257;
const SINGLE_FIELD_LEN: usize = 1;
const THREAD_STREAM: &str = "thread";
const CATALOG_STREAM: &str = "catalog";
const ENV_STREAM: &str = "environment";
const LOC_ACTIVE: &str = "active";
const LOC_RETIRED: &str = "retired";
const PROVIDER_READY: &str = "ready";
const SESSION_PROMPT: &str = "session/prompt";
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const EXPECTED_RETIRE_EVENTS: usize = 1;
const PROJECT_ID: &str = "project-1";
const PRIMARY_ID: &str = "thread-1";
const LIVE_ID: &str = "thread-live";
const IDLE_ID: &str = "thread-idle";
const APPROVAL_ID: &str = "thread-approval";
const LIVE_RENAMED_TITLE: &str = "Renamed while running";
const CAT_SUB: &str = "cat-sub";
const THR_SUB: &str = "thr-sub";
const ENV_SUB: &str = "env-sub";

fn tid(id: &str) -> Value {
    json!({"thread_id": id})
}

fn rename_body(id: &str, title: &str) -> Value {
    json!({"thread_id": id, "title": title})
}

fn assert_scope_denied(response: &Response, expected_scope: &str, name: &str) {
    let env = assert_error(response, HTTP_FORBIDDEN, SCOPE_DENIED_TAG);
    assert_eq!(env["name"], name);
    assert_eq!(env["payload"]["details"]["required_scope"], expected_scope);
}

fn assert_cursor_only(payload: &Value) -> i64 {
    assert_eq!(
        payload.as_object().map(serde_json::Map::len),
        Some(SINGLE_FIELD_LEN)
    );
    payload["cursor"].as_i64().expect("cursor integer")
}

fn assert_unknown_thread(response: &Response) {
    let env = assert_error(response, HTTP_NOT_FOUND, NOT_FOUND_TAG);
    assert_eq!(env["payload"]["details"]["reason"], UNKNOWN_THREAD_REASON);
}

fn assert_retire_blocked(response: &Response) -> Value {
    let env = assert_error(response, HTTP_CONFLICT, CONFLICT_TAG);
    assert_eq!(env["payload"]["details"]["reason"], RETIRE_BLOCKED);
    env
}

fn assert_no_internal_error(output: &common::ProcessOutput) {
    for line in output.stderr.iter().chain(output.stdout.iter()) {
        assert!(
            !line.contains(INTERNAL_ERROR_TAG),
            "server logged an internal error: {line}"
        );
    }
}

fn history_response(port: u16, session: &str, thread_id: &str) -> Response {
    let auth = format!("Bearer {session}");
    let path = format!("/v1/threads/{thread_id}/history?cursor=0");
    request(port, "GET", &path, &[("Authorization", &auth)], None)
}

fn wait_for_frame<F>(client: &mut WebSocketClient, label: &str, mut pred: F) -> Envelope
where
    F: FnMut(&Envelope) -> bool,
{
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            panic!("timed out waiting for {label}");
        }
        match client.recv(remaining) {
            WsRead::Frame(frame) if pred(&frame) => return frame,
            WsRead::Frame(_) => {}
            WsRead::Closed => panic!("socket closed while waiting for {label}"),
            WsRead::Timeout => panic!("timed out waiting for {label}"),
        }
    }
}

fn wait_snapshot(client: &mut WebSocketClient, sub_id: &str) -> Envelope {
    wait_for_frame(client, &format!("snapshot {sub_id}"), |f| {
        f.kind == EnvelopeKind::Snapshot && f.id.as_deref() == Some(sub_id)
    })
}

fn wait_provider_ready(client: &mut WebSocketClient) {
    wait_for_frame(client, "provider ready", |f| {
        f.kind == EnvelopeKind::Update
            && f.name == ENV_STREAM
            && f.payload["part"] == "provider_records"
            && f.payload["value"][0]["status"] == PROVIDER_READY
    });
}

fn wait_run_status(client: &mut WebSocketClient, expected: &str) {
    wait_for_frame(client, &format!("run status {expected}"), |f| {
        f.kind == EnvelopeKind::Update
            && f.name == THREAD_STREAM
            && f.payload["event"]["type"] == RUN_UPDATED_EVENT
            && f.payload["event"]["payload"]["status"] == expected
    });
}

fn wait_catalog_update<F>(client: &mut WebSocketClient, mut pred: F) -> Envelope
where
    F: FnMut(&Value) -> bool,
{
    wait_for_frame(client, "catalog update", |f| {
        f.kind == EnvelopeKind::Update && f.name == CATALOG_STREAM && pred(&f.payload)
    })
}

fn wait_log_line(path: &Path, needle: &str) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let found = fs::read_to_string(path)
            .map(|text| text.lines().any(|line| line == needle))
            .unwrap_or(false);
        if found {
            return;
        }
        assert!(Instant::now() < deadline, "timeout waiting for {needle}");
        std::thread::sleep(POLL_INTERVAL);
    }
}

async fn setup_rig_with_thread(name: &str) -> (Rig, String) {
    let rig = spawn_rig(name).await;
    seed_provider(rig.system.handle()).await;
    let root = workspace_folder(&rig.home);
    let session = rig_session(rig.port);
    let proj = project_payload(PROJECT_ID, "Project", &root);
    cmd_ok(rig.port, &session, "cmd-project", PROJECT_CREATE, proj);
    let thr = thread_payload(PROJECT_ID, PRIMARY_ID, "Initial title");
    cmd_ok(rig.port, &session, "cmd-thread", CREATE_THREAD, thr);
    (rig, session)
}

fn assert_bad_ids(port: u16, session: &str) {
    let over = "x".repeat(OVER_ID_LIMIT);
    let long_cmds = [
        (RENAME_THREAD, rename_body(PRIMARY_ID, "Ok")),
        (RETIRE_THREAD, tid(PRIMARY_ID)),
        (DELETE_THREAD, tid(PRIMARY_ID)),
    ];
    for (name, body) in long_cmds {
        let resp = cmd_raw(port, session, &over, name, body);
        assert_error(&resp, HTTP_BAD_REQUEST, INVALID_REQUEST_TAG);
    }
    let bad_threads = [
        ("cmd-rn-long", RENAME_THREAD, rename_body(&over, "Ok")),
        ("cmd-rn-blank", RENAME_THREAD, rename_body("   ", "Ok")),
        ("cmd-rt-long", RETIRE_THREAD, tid(&over)),
        ("cmd-rt-blank", RETIRE_THREAD, tid("   ")),
        ("cmd-dl-long", DELETE_THREAD, tid(&over)),
        ("cmd-dl-blank", DELETE_THREAD, tid("   ")),
    ];
    for (cmd_id, name, body) in bad_threads {
        let resp = cmd_raw(port, session, cmd_id, name, body);
        assert_error(&resp, HTTP_BAD_REQUEST, INVALID_REQUEST_TAG);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b24_b25_a1_a3_e4_e7_thread_routes_check_scope_and_bad_ids() {
    let (rig, session) = setup_rig_with_thread("engine-lifecycle-scope").await;
    let root = workspace_folder(&rig.home);
    assert_bad_ids(rig.port, &session);
    rig.state
        .install_test_session("read-only", &[STATE_READ_SCOPE], SESSION_EXPIRY)
        .await;
    let before = rig.system.handle().decision_state().await.expect("before");
    let cases = [
        ("cmd-p", PROJECT_CREATE, project_payload("p-2", "P2", &root)),
        (
            "cmd-c",
            CREATE_THREAD,
            thread_payload(PROJECT_ID, "t2", "T2"),
        ),
        (
            "cmd-s",
            SEND_MESSAGE,
            send_payload(PRIMARY_ID, "m1", "Hi", "automatic"),
        ),
        ("cmd-rn", RENAME_THREAD, rename_body(PRIMARY_ID, "New")),
        ("cmd-rt", RETIRE_THREAD, tid(PRIMARY_ID)),
        ("cmd-dl", DELETE_THREAD, tid(PRIMARY_ID)),
    ];
    for (cmd_id, name, body) in cases {
        let resp = cmd_raw(rig.port, "read-only", cmd_id, name, body);
        assert_scope_denied(&resp, STATE_OPERATE_SCOPE, name);
    }
    let after = rig.system.handle().decision_state().await.expect("after");
    assert_eq!(after, before);
    rig.shutdown().await;
}

fn assert_rename_limits(port: u16, session: &str) {
    let trim = rename_body(PRIMARY_ID, "  Trimmed title  ");
    let renamed = cmd_ok(port, session, "cmd-rename-trim", RENAME_THREAD, trim);
    let cursor = assert_cursor_only(&renamed);
    assert!(cursor > 0);
    let other = rename_body(PRIMARY_ID, "Other title");
    let repeated = cmd_ok(port, session, "cmd-rename-trim", RENAME_THREAD, other);
    assert_eq!(repeated, renamed);

    let blank = cmd_raw(
        port,
        session,
        "cmd-rn-blank",
        RENAME_THREAD,
        rename_body(PRIMARY_ID, "   "),
    );
    assert_error(&blank, HTTP_BAD_REQUEST, INVALID_REQUEST_TAG);
    let over = "a".repeat(THREAD_TITLE_MAX_CHARS + 1);
    let too_long = cmd_raw(
        port,
        session,
        "cmd-rn-long",
        RENAME_THREAD,
        rename_body(PRIMARY_ID, &over),
    );
    assert_error(&too_long, HTTP_BAD_REQUEST, INVALID_REQUEST_TAG);
    let at = "b".repeat(THREAD_TITLE_MAX_CHARS);
    let ok = cmd_ok(
        port,
        session,
        "cmd-rn-limit",
        RENAME_THREAD,
        rename_body(PRIMARY_ID, &at),
    );
    assert!(assert_cursor_only(&ok) > cursor);
}

async fn assert_rename_retired_and_deleted(rig: &Rig, session: &str) {
    cmd_ok(
        rig.port,
        session,
        "cmd-retire",
        RETIRE_THREAD,
        tid(PRIMARY_ID),
    );
    let body = rename_body(PRIMARY_ID, "After retire");
    let retired_rn = cmd_ok(rig.port, session, "cmd-rn-ret", RENAME_THREAD, body);
    assert!(assert_cursor_only(&retired_rn) > 0);
    let state = rig.system.handle().decision_state().await.expect("state");
    let thread = state.thread(PRIMARY_ID).expect("thread");
    assert_eq!(thread.title, "After retire");
    assert!(thread.retired);
    cmd_ok(
        rig.port,
        session,
        "cmd-delete",
        DELETE_THREAD,
        tid(PRIMARY_ID),
    );
    let del_body = rename_body(PRIMARY_ID, "After delete");
    let deleted = cmd_raw(rig.port, session, "cmd-rn-del", RENAME_THREAD, del_body);
    assert_unknown_thread(&deleted);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a15_b21_b22_e3_e5_rename_thread_limits_repeat_retired_and_deleted() {
    let (rig, session) = setup_rig_with_thread("engine-rename-rules").await;
    assert_rename_limits(rig.port, &session);
    let missing_body = rename_body("missing", "Valid");
    let missing = cmd_raw(
        rig.port,
        &session,
        "cmd-rn-missing",
        RENAME_THREAD,
        missing_body,
    );
    assert_unknown_thread(&missing);
    assert_rename_retired_and_deleted(&rig, &session).await;
    rig.shutdown().await;
}

fn configure_wait_cancel_agent(port: u16, session: &str, request_log_text: &str) {
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let mut env_ws = open_socket(port, session);
    subscribe(&mut env_ws, ENV_SUB, ENV_STREAM, json!({}));
    wait_snapshot(&mut env_ws, ENV_SUB);
    let body = json!({
        "enabled": true,
        "executable": binary,
        "arguments": ["--turn-script", "wait-cancel", "--models", "default=Default", "--request-log", request_log_text],
        "environment_variables": [],
    });
    let configured = cmd_raw(
        port,
        session,
        "cmd-agent",
        LOCAL_AGENT_SETTINGS_UPDATE,
        body,
    );
    assert_eq!(configured.status, HTTP_OK);
    wait_provider_ready(&mut env_ws);
}

fn start_live_run(
    port: u16,
    session: &str,
    workspace: &str,
    request_log: &Path,
) -> (WebSocketClient, WebSocketClient) {
    let proj = project_payload(PROJECT_ID, "Live", workspace);
    cmd_ok(port, session, "cmd-project", PROJECT_CREATE, proj);
    let thr = thread_payload(PROJECT_ID, LIVE_ID, "Live thread");
    cmd_ok(port, session, "cmd-thread", CREATE_THREAD, thr);
    let mut catalog = open_socket(port, session);
    subscribe(&mut catalog, CAT_SUB, CATALOG_STREAM, json!({}));
    wait_snapshot(&mut catalog, CAT_SUB);
    let mut thread_ws = open_socket(port, session);
    let sub = json!({"thread_id": LIVE_ID, "stream_text": false});
    subscribe(&mut thread_ws, THR_SUB, THREAD_STREAM, sub);
    wait_snapshot(&mut thread_ws, THR_SUB);
    let msg = send_payload(LIVE_ID, "msg-live", "Run now", "automatic");
    cmd_ok(port, session, "cmd-send-live", SEND_MESSAGE, msg);
    wait_log_line(request_log, SESSION_PROMPT);
    wait_run_status(&mut thread_ws, THREAD_STATUS_RUNNING);
    (catalog, thread_ws)
}

#[test]
fn b22_rename_thread_during_active_run_updates_title_and_catalog() {
    let home = TempHome::new("engine-rename-active-run");
    let workspace = workspace_folder(&home);
    let request_log = home.path.join("rename-requests.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);

    configure_wait_cancel_agent(port, &session, &log_text);
    let (mut catalog, mut thread_ws) = start_live_run(port, &session, &workspace, &request_log);
    let body = rename_body(LIVE_ID, LIVE_RENAMED_TITLE);
    let renamed = cmd_ok(port, &session, "cmd-rename-live", RENAME_THREAD, body);
    assert!(assert_cursor_only(&renamed) > 0);
    let update = wait_catalog_update(&mut catalog, |p| {
        let change = &p["change"];
        change["type"] == CATALOG_CHANGE_THREAD_CHANGED
            && change["record"]["id"] == LIVE_ID
            && change["record"]["title"] == LIVE_RENAMED_TITLE
    });
    assert_eq!(update.payload["change"]["location"], LOC_ACTIVE);
    assert_eq!(update.payload["change"]["record"]["retired"], false);
    let status = &update.payload["change"]["record"]["presented_run"]["status"];
    assert_eq!(status, THREAD_STATUS_RUNNING);
    cmd_ok(port, &session, "cmd-stop-live", STOP_THREAD, tid(LIVE_ID));
    wait_run_status(&mut thread_ws, THREAD_STATUS_INTERRUPTED);
    let output = process.finish();
    assert_no_internal_error(&output);
}

async fn assert_retire_blocked_by_in_flight(rig: &Rig, session: &str) {
    let msg = send_payload(PRIMARY_ID, "msg-1", "First", "automatic");
    cmd_ok(rig.port, session, "cmd-send-1", SEND_MESSAGE, msg);
    let blocked = cmd_raw(
        rig.port,
        session,
        "cmd-retire-flight",
        RETIRE_THREAD,
        tid(PRIMARY_ID),
    );
    let env = assert_retire_blocked(&blocked);
    let repeat = cmd_raw(
        rig.port,
        session,
        "cmd-retire-flight",
        RETIRE_THREAD,
        tid(PRIMARY_ID),
    );
    assert_eq!(repeat.status, HTTP_CONFLICT);
    assert_eq!(repeat.json(), env);
}

async fn assert_retire_blocked_by_queued(rig: &Rig, session: &str) {
    let msg = send_payload(PRIMARY_ID, "msg-2", "Queued", "queue");
    cmd_ok(rig.port, session, "cmd-send-2", SEND_MESSAGE, msg);
    cmd_ok(
        rig.port,
        session,
        "cmd-stop-1",
        STOP_THREAD,
        tid(PRIMARY_ID),
    );
    let blocked = cmd_raw(
        rig.port,
        session,
        "cmd-retire-queue",
        RETIRE_THREAD,
        tid(PRIMARY_ID),
    );
    assert_retire_blocked(&blocked);
    let state = rig.system.handle().decision_state().await.expect("state");
    assert!(!state.thread(PRIMARY_ID).expect("thread").retired);
    let has_queued = state
        .runs()
        .any(|run| run.thread_id == PRIMARY_ID && run.status == THREAD_STATUS_QUEUED);
    assert!(has_queued);
}

async fn assert_retire_blocked_by_pending_approval(rig: &Rig, session: &str) {
    let thr = thread_payload(PROJECT_ID, APPROVAL_ID, "Approval thread");
    cmd_ok(rig.port, session, "cmd-thread-approval", CREATE_THREAD, thr);
    rig.system
        .handle()
        .seed_test_unavailable_request(APPROVAL_ID, "req-pending-1")
        .await
        .expect("seed pending approval");
    let blocked = cmd_raw(
        rig.port,
        session,
        "cmd-retire-appr",
        RETIRE_THREAD,
        tid(APPROVAL_ID),
    );
    assert_retire_blocked(&blocked);
    let state = rig.system.handle().decision_state().await.expect("state");
    assert!(!state.thread(APPROVAL_ID).expect("thread").retired);
    assert!(state.pending_request_mark(APPROVAL_ID).is_some());
}

async fn retire_idle_and_verify_repeat(
    rig: &Rig,
    session: &str,
    catalog: &mut WebSocketClient,
) -> (Value, Option<String>) {
    let thr = thread_payload(PROJECT_ID, IDLE_ID, "Idle thread");
    cmd_ok(rig.port, session, "cmd-thread-idle", CREATE_THREAD, thr);
    let retired = cmd_ok(
        rig.port,
        session,
        "cmd-retire-idle",
        RETIRE_THREAD,
        tid(IDLE_ID),
    );
    assert!(assert_cursor_only(&retired) > 0);
    let repeated = cmd_ok(
        rig.port,
        session,
        "cmd-retire-idle",
        RETIRE_THREAD,
        tid(IDLE_ID),
    );
    assert_eq!(repeated, retired);
    wait_catalog_update(catalog, |p| {
        p["change"]["record"]["id"] == IDLE_ID && p["change"]["location"] == LOC_RETIRED
    });
    let state = rig.system.handle().decision_state().await.expect("state");
    let retired_at = state.thread(IDLE_ID).expect("thread").retired_at.clone();
    assert!(retired_at.is_some());
    (retired, retired_at)
}

async fn assert_second_retire_and_reactivate(
    rig: &Rig,
    session: &str,
    first_reply: &Value,
    retired_at: Option<String>,
    catalog: &mut WebSocketClient,
) {
    let second = cmd_ok(
        rig.port,
        session,
        "cmd-retire-idle-2",
        RETIRE_THREAD,
        tid(IDLE_ID),
    );
    assert!(assert_cursor_only(&second) >= assert_cursor_only(first_reply));
    let events = rig
        .system
        .handle()
        .read_events(EventFilter::default())
        .await
        .expect("events");
    let count = events
        .iter()
        .filter(|e| e.event_type == THREAD_RETIRED_EVENT)
        .count();
    assert_eq!(count, EXPECTED_RETIRE_EVENTS);
    let state = rig.system.handle().decision_state().await.expect("state");
    let stored = state.thread(IDLE_ID).expect("thread").retired_at.clone();
    assert_eq!(stored, retired_at);
    assert_eq!(history_response(rig.port, session, IDLE_ID).status, HTTP_OK);
    let wake = send_payload(IDLE_ID, "msg-wake", "Wake up", "automatic");
    cmd_ok(rig.port, session, "cmd-reactivate", SEND_MESSAGE, wake);
    let active = wait_catalog_update(catalog, |p| {
        p["change"]["record"]["id"] == IDLE_ID && p["change"]["location"] == LOC_ACTIVE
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
    subscribe(&mut catalog, CAT_SUB, CATALOG_STREAM, json!({}));
    wait_snapshot(&mut catalog, CAT_SUB);
    let (first_reply, retired_at) =
        retire_idle_and_verify_repeat(&rig, &session, &mut catalog).await;
    assert_second_retire_and_reactivate(&rig, &session, &first_reply, retired_at, &mut catalog)
        .await;
    rig.shutdown().await;
}
