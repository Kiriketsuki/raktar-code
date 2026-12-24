mod common;
mod engine_support;

use common::rig::Rig;
use engine_support::{
    assert_error, command_payload, command_response, expect_frame, expect_quiet, open_socket,
    project_payload, rig_session, seed_provider, spawn_rig, subscribe, thread_payload,
    wait_for_update, workspace_folder,
};
use raktar_wire::{CREATE_THREAD, EnvelopeKind, MARK_THREAD_UNREAD, PROJECT_CREATE, VISIT_THREAD};
use serde_json::{Value, json};

const THREAD_ID: &str = "thread-1";
const PROJECT_ID: &str = "project-1";
const VISIT_TIME: &str = "2027-01-01T00:00:10Z";
const EARLIER_VISIT_TIME: &str = "2027-01-01T00:00:05Z";
const ID_LIMIT: usize = 256;

async fn setup(name: &str) -> (Rig, String) {
    let rig = spawn_rig(name).await;
    seed_provider(rig.system.handle()).await;
    let root = workspace_folder(&rig.home);
    let session = rig_session(rig.port);
    command_payload(
        rig.port,
        &session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload(PROJECT_ID, "Project", &root),
    );
    command_payload(
        rig.port,
        &session,
        "cmd-thread",
        CREATE_THREAD,
        thread_payload(PROJECT_ID, THREAD_ID, "Thread"),
    );
    (rig, session)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b36_a8_first_message_sets_last_visited_at_one_millisecond_before() {
    let (rig, session) = setup("visit-first-message").await;
    let mut payload = thread_payload(PROJECT_ID, "thread-first", "First message");
    payload["first_message"] = json!({"message_id": "message-first", "text": "Hello"});
    let reply = command_payload(
        rig.port,
        &session,
        "cmd-thread-first",
        CREATE_THREAD,
        payload,
    );
    let thread = &reply["projection"]["thread"];
    assert_eq!(thread["thread_id"], "thread-first");
    let updated_at = thread["updated_at"].as_str().expect("updated at");
    let last_visited_at = thread["last_visited_at"].as_str().expect("last visited at");
    assert!(last_visited_at.ends_with(".999Z"));
    assert!(last_visited_at < updated_at);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b35_b25_b40_a19_visit_updates_catalog_row_in_two_windows_without_activity() {
    let (rig, session) = setup("visit-catalog").await;
    let mut first = open_socket(rig.port, &session);
    let mut second = open_socket(rig.port, &session);
    subscribe(&mut first, "sub-1", "catalog", json!({}));
    subscribe(&mut second, "sub-2", "catalog", json!({}));
    let first_snapshot = expect_frame(&mut first);
    let second_snapshot = expect_frame(&mut second);
    let initial_updated_at = first_snapshot.payload["threads"][0]["updated_at"]
        .as_str()
        .expect("initial updated at")
        .to_string();
    assert!(VISIT_TIME > initial_updated_at.as_str());
    assert!(EARLIER_VISIT_TIME > initial_updated_at.as_str());
    for snapshot in [&first_snapshot, &second_snapshot] {
        assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
        let row = &snapshot.payload["threads"][0];
        assert_eq!(row["id"], THREAD_ID);
        assert_eq!(row["last_visited_at"], Value::Null);
        assert_eq!(row["status"], "idle");
        assert_eq!(row["updated_at"], initial_updated_at.as_str());
    }
    let payload = command_payload(
        rig.port,
        &session,
        "cmd-visit",
        VISIT_THREAD,
        json!({"thread_id": THREAD_ID, "visit_time": VISIT_TIME}),
    );
    assert!(payload["cursor"].as_i64().is_some());
    assert_eq!(payload.as_object().map(|object| object.len()), Some(1));
    for client in [&mut first, &mut second] {
        let update = wait_for_update(client, "catalog", |payload| {
            payload["change"]["record"]["last_visited_at"] == VISIT_TIME
        });
        assert_eq!(update.payload["change"]["location"], "active");
        let record = &update.payload["change"]["record"];
        assert_eq!(record["id"], THREAD_ID);
        assert_eq!(record["last_visited_at"], VISIT_TIME);
        assert_eq!(record["updated_at"], initial_updated_at.as_str());
        assert_eq!(record["status"], "idle");
        assert_eq!(record["retired"], false);
        assert!(record.get("last_person_message_at").is_none());
        assert_eq!(record["presented_run"], Value::Null);
        assert_eq!(record["pending_request"], Value::Null);
    }
    let reply = command_payload(
        rig.port,
        &session,
        "cmd-visit-earlier",
        VISIT_THREAD,
        json!({"thread_id": THREAD_ID, "visit_time": EARLIER_VISIT_TIME}),
    );
    assert!(reply["cursor"].as_i64().is_some());
    expect_quiet(&mut first);
    expect_quiet(&mut second);
    let state = rig.system.handle().decision_state().await.expect("state");
    assert_eq!(
        state
            .thread(THREAD_ID)
            .expect("thread")
            .last_visited_at
            .as_deref(),
        Some(VISIT_TIME)
    );
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e11_e12_e14_a8_visit_and_mark_unread_refuse_bad_input() {
    let (rig, session) = setup("visit-refusals").await;
    command_payload(
        rig.port,
        &session,
        "cmd-visit",
        VISIT_THREAD,
        json!({"thread_id": THREAD_ID, "visit_time": VISIT_TIME}),
    );
    let bad_time = command_response(
        rig.port,
        &session,
        "cmd-bad-time",
        VISIT_THREAD,
        json!({"thread_id": THREAD_ID, "visit_time": "not-a-time"}),
    );
    let envelope = assert_error(&bad_time, 400, "invalid-request");
    assert_eq!(envelope["payload"]["details"]["reason"], "invalid-request");
    let state = rig.system.handle().decision_state().await.expect("state");
    assert_eq!(
        state
            .thread(THREAD_ID)
            .expect("thread")
            .last_visited_at
            .as_deref(),
        Some(VISIT_TIME)
    );

    let unread = command_response(
        rig.port,
        &session,
        "cmd-unread-idle",
        MARK_THREAD_UNREAD,
        json!({"thread_id": THREAD_ID}),
    );
    let envelope = assert_error(&unread, 400, "invalid-request");
    assert_eq!(envelope["payload"]["details"]["reason"], "invalid-request");
    let state = rig.system.handle().decision_state().await.expect("state");
    assert_eq!(
        state
            .thread(THREAD_ID)
            .expect("thread")
            .last_visited_at
            .as_deref(),
        Some(VISIT_TIME)
    );

    for (name, payload) in [
        (
            VISIT_THREAD,
            json!({"thread_id": "missing", "visit_time": VISIT_TIME}),
        ),
        (MARK_THREAD_UNREAD, json!({"thread_id": "missing"})),
    ] {
        let response = command_response(rig.port, &session, "cmd-missing", name, payload);
        let envelope = assert_error(&response, 404, "not-found");
        assert_eq!(envelope["payload"]["details"]["reason"], "unknown-thread");
    }
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b41_b42_b43_a8_visit_commands_check_id_limits_and_visit_time_has_no_max_length() {
    let (rig, session) = setup("visit-limits").await;
    let over_limit = "a".repeat(ID_LIMIT + 1);
    let bad_visit = command_response(
        rig.port,
        &session,
        "cmd-visit-over",
        VISIT_THREAD,
        json!({"thread_id": over_limit, "visit_time": VISIT_TIME}),
    );
    assert_error(&bad_visit, 400, "invalid-request");
    let bad_unread = command_response(
        rig.port,
        &session,
        "cmd-unread-over",
        MARK_THREAD_UNREAD,
        json!({"thread_id": over_limit}),
    );
    assert_error(&bad_unread, 400, "invalid-request");

    let at_limit = format!("  {}  ", "a".repeat(ID_LIMIT));
    let limit_visit = command_response(
        rig.port,
        &session,
        "cmd-visit-limit",
        VISIT_THREAD,
        json!({"thread_id": at_limit, "visit_time": VISIT_TIME}),
    );
    let envelope = assert_error(&limit_visit, 404, "not-found");
    assert_eq!(envelope["payload"]["details"]["reason"], "unknown-thread");
    let limit_unread = command_response(
        rig.port,
        &session,
        "cmd-unread-limit",
        MARK_THREAD_UNREAD,
        json!({"thread_id": at_limit}),
    );
    let envelope = assert_error(&limit_unread, 404, "not-found");
    assert_eq!(envelope["payload"]["details"]["reason"], "unknown-thread");

    let long_time = format!("2027-01-01T00:00:00.{}1Z", "0".repeat(4_096));
    let reply = command_payload(
        rig.port,
        &session,
        "cmd-visit-long-time",
        VISIT_THREAD,
        json!({"thread_id": THREAD_ID, "visit_time": long_time}),
    );
    assert!(reply["cursor"].as_i64().is_some());
    let state = rig.system.handle().decision_state().await.expect("state");
    assert_eq!(
        state
            .thread(THREAD_ID)
            .expect("thread")
            .last_visited_at
            .as_deref(),
        Some(long_time.as_str())
    );
    rig.shutdown().await;
}
