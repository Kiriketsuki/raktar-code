//! Integration tests for Spec 04 ID, provider, title, and model limits.
//! Covers rows P3-3 and P3-4.

mod common;
mod engine_support;

use engine_support::{
    FIXED_TIME, HTTP_BAD_REQUEST, HTTP_NOT_FOUND, NOT_FOUND_TAG, assert_error, command_payload,
    command_response, project_payload, rig_session, seed_provider, send_payload, spawn_rig,
    thread_payload, workspace_folder,
};
use raktar_core::{
    ID_MAX_LENGTH, LOCAL_PROVIDER_ID, PROVIDER_ID_MAX_CHARS, ProviderCheckResult,
    RecordProviderCheck, THREAD_MODEL_MAX_CHARS, THREAD_STATUS_CANCELLED,
    THREAD_STATUS_INTERRUPTED, THREAD_STATUS_QUEUED, THREAD_TITLE_MAX_CHARS,
};
use raktar_server::command_task::CommandHandle;
use raktar_wire::{
    CREATE_THREAD, DELETE_THREAD, DELIVERY_AUTOMATIC, DELIVERY_QUEUE, EDIT_QUEUED_MESSAGE,
    PROJECT_CREATE, REMOVE_QUEUED_MESSAGE, RENAME_THREAD, RETIRE_THREAD, SEND_MESSAGE, STOP_THREAD,
};
use serde_json::{Value, json};

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const CMD_PROJECT: &str = "cmd-project";
const CMD_THREAD: &str = "cmd-thread";
const CMD_PROVIDER_64: &str = "cmd-provider-64";
const OVER_ID_LIMIT: usize = ID_MAX_LENGTH + 1;
const OVER_TITLE_LIMIT: usize = THREAD_TITLE_MAX_CHARS + 1;
const OVER_MODEL_LIMIT: usize = THREAD_MODEL_MAX_CHARS + 1;
const INVALID_REQUEST_TAG: &str = "invalid-request";
const UNKNOWN_PROVIDER_REASON: &str = "unknown-provider";
const VALID_PROVIDER_64: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-";
const INITIAL_TITLE: &str = "Initial title";
const RENAMED_TITLE: &str = "Renamed title";
const ORIGINAL_QUEUE_TEXT: &str = "Original queued text";
const EDITED_QUEUE_TEXT: &str = "Edited queued text";

fn id_with_prefix(prefix: &str, length: usize) -> String {
    assert!(prefix.len() < length);
    format!("{prefix}{}", "a".repeat(length - prefix.len()))
}

fn assert_invalid_request(response: &common::http::Response) {
    assert_error(response, HTTP_BAD_REQUEST, INVALID_REQUEST_TAG);
}

fn create_thread_with_fields(
    thread_id: &str,
    title: &str,
    provider_id: &str,
    model: &str,
) -> Value {
    json!({
        "thread_id": thread_id,
        "project_id": PROJECT_ID,
        "title": title,
        "provider_id": provider_id,
        "model": model,
        "permission_mode": "unrestricted",
        "work_style": "normal_work",
    })
}

async fn setup_rig_with_project(name: &str) -> (common::rig::Rig, String) {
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
    (rig, session)
}

fn assert_send_limits(port: u16, session: &str, thread_256: &str) {
    let over_id = id_with_prefix("over-", OVER_ID_LIMIT);
    let bad_cases = [
        (
            over_id.as_str(),
            send_payload(THREAD_ID, "msg-bad-cmd", "Hi", DELIVERY_AUTOMATIC),
        ),
        (
            "cmd-send-bad-msg",
            send_payload(THREAD_ID, &over_id, "Hi", DELIVERY_AUTOMATIC),
        ),
        (
            "cmd-send-bad-thr",
            send_payload(&over_id, "msg-bad-thr", "Hi", DELIVERY_AUTOMATIC),
        ),
    ];
    for (cmd_id, payload) in bad_cases {
        let response = command_response(port, session, cmd_id, SEND_MESSAGE, payload);
        assert_invalid_request(&response);
    }
    command_payload(
        port,
        session,
        &id_with_prefix("cs1-", ID_MAX_LENGTH),
        SEND_MESSAGE,
        send_payload(thread_256, "msg-first", "First", DELIVERY_AUTOMATIC),
    );
    command_payload(
        port,
        session,
        &id_with_prefix("cs2-", ID_MAX_LENGTH),
        SEND_MESSAGE,
        send_payload(
            thread_256,
            &id_with_prefix("msg-", ID_MAX_LENGTH),
            "Second",
            DELIVERY_QUEUE,
        ),
    );
}

async fn assert_stop_limits(rig: &common::rig::Rig, session: &str, thread_256: &str) {
    let over_id = id_with_prefix("stop-over-", OVER_ID_LIMIT);
    let bad_cmd = command_response(
        rig.port,
        session,
        &over_id,
        STOP_THREAD,
        json!({"thread_id": thread_256}),
    );
    assert_invalid_request(&bad_cmd);
    let bad_thr = command_response(
        rig.port,
        session,
        "cmd-stop-bad-thr",
        STOP_THREAD,
        json!({"thread_id": over_id}),
    );
    assert_invalid_request(&bad_thr);
    let unchanged = rig.system.handle().decision_state().await.expect("state");
    assert!(
        unchanged
            .thread_runs(thread_256)
            .iter()
            .any(|run| run.status == THREAD_STATUS_QUEUED && !run.on_hold)
    );
    command_payload(
        rig.port,
        session,
        &id_with_prefix("st-", ID_MAX_LENGTH),
        STOP_THREAD,
        json!({"thread_id": thread_256}),
    );
    let after = rig.system.handle().decision_state().await.expect("after");
    assert!(
        after
            .thread_runs(thread_256)
            .iter()
            .any(|run| run.status == THREAD_STATUS_INTERRUPTED)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec04_a27_send_and_stop_id_limits_256_and_257() {
    let (rig, session) = setup_rig_with_project("spec04-send-stop-limits").await;
    let thread_256 = id_with_prefix("thr-", ID_MAX_LENGTH);
    command_payload(
        rig.port,
        &session,
        CMD_THREAD,
        CREATE_THREAD,
        thread_payload(PROJECT_ID, THREAD_ID, INITIAL_TITLE),
    );
    command_payload(
        rig.port,
        &session,
        "cmd-thread-256",
        CREATE_THREAD,
        thread_payload(PROJECT_ID, &thread_256, INITIAL_TITLE),
    );

    assert_send_limits(rig.port, &session, &thread_256);
    let state = rig.system.handle().decision_state().await.expect("state");
    assert_eq!(state.thread_runs(THREAD_ID).len(), 0);
    assert_eq!(state.thread_runs(&thread_256).len(), 2);

    assert_stop_limits(&rig, &session, &thread_256).await;
    rig.shutdown().await;
}

fn assert_lifecycle_bad_ids(port: u16, session: &str, thread_256: &str, over_id: &str) {
    let cases = [
        (
            over_id,
            RENAME_THREAD,
            json!({"thread_id": thread_256, "title": RENAMED_TITLE}),
        ),
        (
            "cmd-rn-bad-thr",
            RENAME_THREAD,
            json!({"thread_id": over_id, "title": RENAMED_TITLE}),
        ),
        (over_id, RETIRE_THREAD, json!({"thread_id": thread_256})),
        (
            "cmd-rt-bad-thr",
            RETIRE_THREAD,
            json!({"thread_id": over_id}),
        ),
        (over_id, DELETE_THREAD, json!({"thread_id": thread_256})),
        (
            "cmd-dl-bad-thr",
            DELETE_THREAD,
            json!({"thread_id": over_id}),
        ),
    ];
    for (cmd_id, name, payload) in cases {
        let response = command_response(port, session, cmd_id, name, payload);
        assert_invalid_request(&response);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec04_a27_rename_retire_delete_id_limits_256_and_257() {
    let (rig, session) = setup_rig_with_project("spec04-lifecycle-limits").await;
    let handle = rig.system.handle();
    let thread_256 = id_with_prefix("thr-", ID_MAX_LENGTH);
    let over_id = id_with_prefix("over-", OVER_ID_LIMIT);
    command_payload(
        rig.port,
        &session,
        CMD_THREAD,
        CREATE_THREAD,
        thread_payload(PROJECT_ID, &thread_256, INITIAL_TITLE),
    );

    assert_lifecycle_bad_ids(rig.port, &session, &thread_256, &over_id);
    let before = handle.decision_state().await.expect("before");
    let unchanged = before.thread(&thread_256).expect("thread");
    assert_eq!(unchanged.title, INITIAL_TITLE);
    assert!(!unchanged.retired);
    assert!(unchanged.deleted_at.is_none());

    command_payload(
        rig.port,
        &session,
        &id_with_prefix("rn-", ID_MAX_LENGTH),
        RENAME_THREAD,
        json!({"thread_id": thread_256, "title": RENAMED_TITLE}),
    );
    command_payload(
        rig.port,
        &session,
        &id_with_prefix("rt-", ID_MAX_LENGTH),
        RETIRE_THREAD,
        json!({"thread_id": thread_256}),
    );
    command_payload(
        rig.port,
        &session,
        &id_with_prefix("dl-", ID_MAX_LENGTH),
        DELETE_THREAD,
        json!({"thread_id": thread_256}),
    );

    let after = handle.decision_state().await.expect("after");
    let updated = after.thread(&thread_256).expect("thread");
    assert_eq!(updated.title, RENAMED_TITLE);
    assert!(updated.retired);
    assert!(updated.deleted_at.is_some());
    rig.shutdown().await;
}

fn assert_queued_command_bad_ids(
    port: u16,
    session: &str,
    name: &str,
    thread_256: &str,
    run_id: &str,
    extra: Option<&str>,
) {
    let over_id = id_with_prefix("q-over-", OVER_ID_LIMIT);
    let body = |thr: &str, run: &str| match extra {
        Some(text) => json!({"thread_id": thr, "run_id": run, "text": text}),
        None => json!({"thread_id": thr, "run_id": run}),
    };
    let cases = [
        (over_id.as_str(), body(thread_256, run_id)),
        ("cmd-q-bad-thr", body(&over_id, run_id)),
        ("cmd-q-bad-run", body(thread_256, &over_id)),
    ];
    for (cmd_id, payload) in cases {
        let response = command_response(port, session, cmd_id, name, payload);
        assert_invalid_request(&response);
    }
    let run_256 = id_with_prefix("r256-", ID_MAX_LENGTH);
    let missing = command_response(
        port,
        session,
        "cmd-q-256-run",
        name,
        body(thread_256, &run_256),
    );
    assert_error(&missing, HTTP_NOT_FOUND, NOT_FOUND_TAG);
}

async fn seed_two_queued_runs(
    rig: &common::rig::Rig,
    session: &str,
    thread_256: &str,
) -> (String, String) {
    let port = rig.port;
    let thr = thread_payload(PROJECT_ID, thread_256, INITIAL_TITLE);
    command_payload(port, session, CMD_THREAD, CREATE_THREAD, thr);
    let sends = [
        ("cmd-seed-1", "msg-seed-1", "First", DELIVERY_AUTOMATIC),
        (
            "cmd-seed-2",
            "msg-seed-2",
            ORIGINAL_QUEUE_TEXT,
            DELIVERY_QUEUE,
        ),
        (
            "cmd-seed-3",
            "msg-seed-3",
            ORIGINAL_QUEUE_TEXT,
            DELIVERY_QUEUE,
        ),
    ];
    for (cmd_id, msg_id, text, delivery) in sends {
        let body = send_payload(thread_256, msg_id, text, delivery);
        command_payload(port, session, cmd_id, SEND_MESSAGE, body);
    }
    let state = rig.system.handle().decision_state().await.expect("state");
    let queued: Vec<String> = state
        .thread_runs(thread_256)
        .into_iter()
        .filter(|run| run.status == THREAD_STATUS_QUEUED)
        .map(|run| run.run_id.clone())
        .collect();
    assert_eq!(queued.len(), 2);
    (queued[0].clone(), queued[1].clone())
}

async fn assert_queued_text(handle: &CommandHandle, run_id: &str, expected: &str) {
    let state = handle.decision_state().await.expect("state");
    let text = state
        .run(run_id)
        .expect("run")
        .queued_message
        .as_ref()
        .expect("queued message")
        .text
        .as_str();
    assert_eq!(text, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec04_a27_queued_message_id_limits_256_and_257() {
    let (rig, session) = setup_rig_with_project("spec04-queued-limits").await;
    let handle = rig.system.handle();
    let thread_256 = id_with_prefix("thr-", ID_MAX_LENGTH);
    let (run_edit, run_remove) = seed_two_queued_runs(&rig, &session, &thread_256).await;
    let (edit, rem) = (EDIT_QUEUED_MESSAGE, REMOVE_QUEUED_MESSAGE);
    let text = Some(EDITED_QUEUE_TEXT);
    assert_queued_command_bad_ids(rig.port, &session, edit, &thread_256, &run_edit, text);
    assert_queued_command_bad_ids(rig.port, &session, rem, &thread_256, &run_remove, None);
    assert_queued_text(&handle, &run_edit, ORIGINAL_QUEUE_TEXT).await;
    let before = handle.decision_state().await.expect("before");
    assert_eq!(
        before.run(&run_remove).expect("run").status,
        THREAD_STATUS_QUEUED
    );
    let eq_body = json!({"thread_id": thread_256, "run_id": run_edit, "text": EDITED_QUEUE_TEXT});
    let eq_id = id_with_prefix("eq-", ID_MAX_LENGTH);
    command_payload(rig.port, &session, &eq_id, edit, eq_body);
    let rq_body = json!({"thread_id": thread_256, "run_id": run_remove});
    let rq_id = id_with_prefix("rq-", ID_MAX_LENGTH);
    command_payload(rig.port, &session, &rq_id, rem, rq_body);
    assert_queued_text(&handle, &run_edit, EDITED_QUEUE_TEXT).await;
    let after = handle.decision_state().await.expect("after");
    assert_eq!(
        after.run(&run_remove).expect("run").status,
        THREAD_STATUS_CANCELLED
    );
    rig.shutdown().await;
}

async fn register_provider(handle: &CommandHandle, provider_id: &str) {
    handle
        .record_provider_check(RecordProviderCheck {
            command_id: CMD_PROVIDER_64.to_string(),
            event_id: format!("evt-{CMD_PROVIDER_64}"),
            stream: String::new(),
            occurred_at: FIXED_TIME.to_string(),
            provider_id: provider_id.to_string(),
            checked_at: FIXED_TIME.to_string(),
            result: ProviderCheckResult::CheckSuccess {
                agent_version: None,
                models: None,
            },
        })
        .await
        .expect("record provider");
}

fn send_create_thread(
    port: u16,
    session: &str,
    cmd_id: &str,
    thread_id: &str,
    title: &str,
    provider_id: &str,
    model: &str,
) -> common::http::Response {
    let body = create_thread_with_fields(thread_id, title, provider_id, model);
    command_response(port, session, cmd_id, CREATE_THREAD, body)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec04_a27_provider_id_64_allowed_signs_passes_and_65_fails() {
    assert_eq!(VALID_PROVIDER_64.len(), PROVIDER_ID_MAX_CHARS);
    let (rig, session) = setup_rig_with_project("spec04-provider-id-limits").await;
    let handle = rig.system.handle();
    let (p, s) = (rig.port, session.as_str());
    let unreg = send_create_thread(
        p,
        s,
        "cmd-prov-unreg",
        "thr-prov-unreg",
        INITIAL_TITLE,
        VALID_PROVIDER_64,
        "default",
    );
    let env = assert_error(&unreg, HTTP_NOT_FOUND, NOT_FOUND_TAG);
    assert_eq!(env["payload"]["details"]["reason"], UNKNOWN_PROVIDER_REASON);

    register_provider(&handle, VALID_PROVIDER_64).await;
    let body =
        create_thread_with_fields("thr-prov-64", INITIAL_TITLE, VALID_PROVIDER_64, "default");
    command_payload(p, s, "cmd-prov-64", CREATE_THREAD, body);
    let over = format!("{VALID_PROVIDER_64}a");
    let bad = send_create_thread(
        p,
        s,
        "cmd-prov-65",
        "thr-prov-65",
        INITIAL_TITLE,
        &over,
        "default",
    );
    assert_invalid_request(&bad);

    let state = handle.decision_state().await.expect("state");
    assert!(state.thread("thr-prov-unreg").is_none());
    let stored = state.thread("thr-prov-64").expect("thread");
    assert_eq!(stored.provider, VALID_PROVIDER_64);
    assert!(state.thread("thr-prov-65").is_none());
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec04_a27_a29_create_thread_title_and_model_bounds() {
    let (rig, session) = setup_rig_with_project("spec04-title-model-limits").await;
    let (p, s) = (rig.port, session.as_str());
    let title_ok = "t".repeat(THREAD_TITLE_MAX_CHARS);
    let title_over = "t".repeat(OVER_TITLE_LIMIT);
    let model_ok = "m".repeat(THREAD_MODEL_MAX_CHARS);
    let model_over = "m".repeat(OVER_MODEL_LIMIT);

    let ok_t = create_thread_with_fields("thr-title-ok", &title_ok, LOCAL_PROVIDER_ID, "default");
    command_payload(p, s, "cmd-title-ok", CREATE_THREAD, ok_t);
    let bad_t = send_create_thread(
        p,
        s,
        "cmd-title-over",
        "thr-title-over",
        &title_over,
        LOCAL_PROVIDER_ID,
        "default",
    );
    assert_invalid_request(&bad_t);

    let ok_m =
        create_thread_with_fields("thr-model-ok", INITIAL_TITLE, LOCAL_PROVIDER_ID, &model_ok);
    command_payload(p, s, "cmd-model-ok", CREATE_THREAD, ok_m);
    let bad_m = send_create_thread(
        p,
        s,
        "cmd-model-over",
        "thr-model-over",
        INITIAL_TITLE,
        LOCAL_PROVIDER_ID,
        &model_over,
    );
    assert_invalid_request(&bad_m);

    let state = rig.system.handle().decision_state().await.expect("state");
    assert_eq!(
        state.thread("thr-title-ok").expect("thread").title,
        title_ok
    );
    assert!(state.thread("thr-title-over").is_none());
    assert_eq!(
        state.thread("thr-model-ok").expect("thread").model,
        model_ok
    );
    assert!(state.thread("thr-model-over").is_none());
    rig.shutdown().await;
}
