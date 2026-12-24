mod common;

use common::catalog::{
    BASE_SECONDS, PROJECT_ID, create_thread_with_cursor, expect_frame, expect_quiet, open_socket,
    seed_ready_project, test_clock,
};
use common::http::{Response, issue_pass, request};
use common::rig::Rig;
use common::ws::WebSocketClient;
use common::{TempHome, WAIT_TIMEOUT};
use raktar_core::thread_stream;
use raktar_messages::{ActivityItemRecord, Value, to_text};
use raktar_server::command_task::CommandOutcome;
use raktar_store::{CommandStatus, CommitRequest, ReadModelChange, TargetKind};
use raktar_wire::{Envelope, EnvelopeKind, HISTORY_PAGE, MAX_HTTP_BODY_BYTES};
use serde_json::{Value as JsonValue, json};

const THREAD_ID: &str = "thread-1";
const UNKNOWN_THREAD: &str = "missing-thread";
const FIXED_TIME: &str = "2027-01-01T00:00:00Z";
const RUN_GAP: u64 = 1_u64 << 32;
const SESSION_EXPIRY: i64 = BASE_SECONDS + 1_000;

async fn setup_thread(name: &str) -> Rig {
    let rig = Rig::spawn_in(TempHome::new(name), test_clock())
        .await
        .ready()
        .await;
    seed_ready_project(&rig, PROJECT_ID, "Work").await;
    let _ = create_thread_with_cursor(
        &rig.system.handle(),
        "cmd-thread",
        THREAD_ID,
        PROJECT_ID,
        "First",
    )
    .await;
    rig
}

fn activity_item(item_id: &str, ordinal: u64, text_bytes: usize) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: item_id.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: None,
        attempt_id: None,
        ordinal,
        item_type: "message".to_string(),
        status: "completed".to_string(),
        body: Value::Record(vec![
            ("role".to_string(), Value::Text("assistant".to_string())),
            ("maker".to_string(), Value::Text("agent".to_string())),
            ("text".to_string(), Value::Text("x".repeat(text_bytes))),
            (
                "created_at".to_string(),
                Value::Text(FIXED_TIME.to_string()),
            ),
        ]),
        updated_at: FIXED_TIME.to_string(),
    }
}

async fn seed_items(rig: &Rig, items: Vec<ActivityItemRecord>) {
    let mut changes = Vec::with_capacity(items.len());
    for item in items {
        let place = i64::try_from(item.ordinal).expect("place fits");
        changes.push(ReadModelChange::Put {
            kind: "activity_item".to_string(),
            key: item.item_id.clone(),
            record_text: to_text(&item).expect("item text"),
            thread_id: Some(item.thread_id.clone()),
            place: Some(place),
        });
    }
    let request = CommitRequest {
        command_id: "seed-items".to_string(),
        target_kind: TargetKind::Thread,
        target: THREAD_ID.to_string(),
        target_stream: thread_stream(THREAD_ID),
        command_name: "seed-items".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: Vec::new(),
        read_model_changes: changes,
        queued_actions: Vec::new(),
    };
    tokio::time::timeout(WAIT_TIMEOUT, rig.system.store_handle().commit(request))
        .await
        .expect("seed timeout")
        .expect("seed commit");
}

fn pass_for(port: u16, session: &str) -> String {
    let response = issue_pass(port, session);
    assert_eq!(response.status, 200);
    response.json()["payload"]["pass"]
        .as_str()
        .expect("pass")
        .to_string()
}

fn open_with_session(rig: &Rig, session: &str) -> WebSocketClient {
    let pass = pass_for(rig.port, session);
    open_socket(rig.port, &pass)
}

fn subscribe(client: &mut WebSocketClient, id: &str, name: &str, payload: JsonValue) {
    client.send_envelope(EnvelopeKind::Subscribe, Some(id), name, payload);
}

fn history_get(port: u16, session: &str, thread_id: &str, cursor: Option<&str>) -> Response {
    let path = match cursor {
        Some(cursor) => format!("/v1/threads/{thread_id}/history?cursor={cursor}"),
        None => format!("/v1/threads/{thread_id}/history"),
    };
    let authorization = format!("Bearer {session}");
    request(
        port,
        "GET",
        &path,
        &[("Authorization", authorization.as_str())],
        None,
    )
}

fn assert_scope_frame(frame: &Envelope, id: &str, name: &str) {
    assert_eq!(frame.kind, EnvelopeKind::Error);
    assert_eq!(frame.id.as_deref(), Some(id));
    assert_eq!(frame.name, name);
    assert_eq!(frame.payload["tag"], "scope-denied");
    assert_eq!(frame.payload["details"]["required_scope"], "state-read");
}

fn assert_scope_denied_history(response: &Response) {
    assert_eq!(response.status, 403);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["name"], HISTORY_PAGE);
    assert_eq!(envelope["payload"]["tag"], "scope-denied");
    assert_eq!(
        envelope["payload"]["details"]["required_scope"],
        "state-read"
    );
    assert!(envelope["payload"].get("items").is_none());
}

fn assert_history_error(response: &Response, status: u16, tag: &str, reason: &str) {
    assert_eq!(response.status, status);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["name"], HISTORY_PAGE);
    assert_eq!(envelope["payload"]["tag"], tag);
    assert_eq!(envelope["payload"]["details"]["reason"], reason);
    assert!(envelope["payload"].get("items").is_none());
}

fn seed_plain_items(count: u64) -> Vec<ActivityItemRecord> {
    (0..count)
        .map(|index| activity_item(&format!("item-{index}"), index, 0))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a43_b194_b195_b196_files_read_session_gets_scope_denied_on_streams_and_history() {
    let rig = setup_thread("history-a43-files").await;
    seed_items(&rig, seed_plain_items(100)).await;
    rig.state
        .install_test_session("files-only", &["files-read"], SESSION_EXPIRY)
        .await;
    let mut client = open_with_session(&rig, "files-only");
    subscribe(&mut client, "sub-catalog", "catalog", json!({}));
    assert_scope_frame(&expect_frame(&mut client), "sub-catalog", "catalog");
    expect_quiet(&mut client);
    subscribe(
        &mut client,
        "sub-thread",
        "thread",
        json!({"thread_id": THREAD_ID}),
    );
    assert_scope_frame(&expect_frame(&mut client), "sub-thread", "thread");
    subscribe(
        &mut client,
        "sub-missing",
        "thread",
        json!({"thread_id": UNKNOWN_THREAD}),
    );
    assert_scope_frame(&expect_frame(&mut client), "sub-missing", "thread");
    expect_quiet(&mut client);
    for thread_id in [THREAD_ID, UNKNOWN_THREAD] {
        let response = history_get(rig.port, "files-only", thread_id, Some("0"));
        assert_scope_denied_history(&response);
    }
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a43_b194_b195_b196_state_read_session_reads_snapshots_and_history_page() {
    let rig = setup_thread("history-a43-read").await;
    seed_items(&rig, seed_plain_items(100)).await;
    rig.state
        .install_test_session("read-only", &["state-read"], SESSION_EXPIRY)
        .await;
    let mut client = open_with_session(&rig, "read-only");
    subscribe(&mut client, "sub-catalog", "catalog", json!({}));
    let catalog = expect_frame(&mut client);
    assert_eq!(catalog.kind, EnvelopeKind::Snapshot);
    assert_eq!(catalog.id.as_deref(), Some("sub-catalog"));
    subscribe(
        &mut client,
        "sub-thread",
        "thread",
        json!({"thread_id": THREAD_ID}),
    );
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(snapshot.id.as_deref(), Some("sub-thread"));
    let token = snapshot.payload["older_page_token"]
        .as_str()
        .expect("older token")
        .to_string();
    let response = history_get(rig.port, "read-only", THREAD_ID, Some(&token));
    assert_eq!(response.status, 200);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "reply");
    assert_eq!(envelope["name"], HISTORY_PAGE);
    let items = envelope["payload"]["items"].as_array().expect("items");
    assert!(!items.is_empty());
    assert_eq!(envelope["payload"]["has_older_items"], false);
    assert_eq!(envelope["payload"]["next_cursor"], JsonValue::Null);
    subscribe(
        &mut client,
        "sub-missing",
        "thread",
        json!({"thread_id": UNKNOWN_THREAD}),
    );
    let error = expect_frame(&mut client);
    assert_eq!(error.kind, EnvelopeKind::Error);
    assert_eq!(error.id.as_deref(), Some("sub-missing"));
    assert_eq!(error.payload["tag"], "not-found");
    assert_eq!(error.payload["details"]["reason"], "unknown-thread");
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b36_e13_history_page_known_empty_thread_and_unknown_or_deleted_thread() {
    let rig = setup_thread("history-e13").await;
    rig.state
        .install_test_session("reader", &["state-read"], SESSION_EXPIRY)
        .await;
    let empty = history_get(rig.port, "reader", THREAD_ID, Some("0"));
    assert_eq!(empty.status, 200);
    let envelope = empty.json();
    assert_eq!(envelope["kind"], "reply");
    assert_eq!(envelope["name"], HISTORY_PAGE);
    assert_eq!(envelope["payload"]["items"], json!([]));
    assert_eq!(envelope["payload"]["next_cursor"], JsonValue::Null);
    assert_eq!(envelope["payload"]["has_older_items"], false);
    let unknown = history_get(rig.port, "reader", UNKNOWN_THREAD, Some("0"));
    assert_history_error(&unknown, 404, "not-found", "unknown-thread");
    let deleted = rig
        .system
        .handle()
        .delete_thread("cmd-delete", THREAD_ID)
        .await
        .expect("delete thread");
    assert!(matches!(deleted.outcome, CommandOutcome::Accepted { .. }));
    let gone = history_get(rig.port, "reader", THREAD_ID, Some("0"));
    assert_history_error(&gone, 404, "not-found", "unknown-thread");
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e14_history_page_rejects_a_bad_cursor() {
    let rig = setup_thread("history-e14").await;
    rig.state
        .install_test_session("reader", &["state-read"], SESSION_EXPIRY)
        .await;
    for cursor in [
        None,
        Some("not-a-number"),
        Some(""),
        Some("18446744073709551616"),
        Some("18446744073709551615"),
    ] {
        let response = history_get(rig.port, "reader", THREAD_ID, cursor);
        assert_history_error(&response, 400, "invalid-request", "invalid-cursor");
    }
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a44_b197_b203_b198_older_page_uses_ordered_rows_gapped_ordinals_and_a_second_session() {
    let rig = setup_thread("history-a44-store").await;
    let items: Vec<ActivityItemRecord> = (0..200_u64)
        .map(|index| {
            let ordinal = index * RUN_GAP + 7;
            activity_item(&format!("item-{index}"), ordinal, 0)
        })
        .collect();
    seed_items(&rig, items).await;
    rig.state
        .install_test_session("reader-one", &["state-read"], SESSION_EXPIRY)
        .await;
    let mut client = open_with_session(&rig, "reader-one");
    subscribe(
        &mut client,
        "sub-thread",
        "thread",
        json!({"thread_id": THREAD_ID}),
    );
    let snapshot = expect_frame(&mut client);
    let token = snapshot.payload["older_page_token"]
        .as_str()
        .expect("token")
        .to_string();
    let first = history_get(rig.port, "reader-one", THREAD_ID, Some(&token));
    assert_eq!(first.status, 200);
    let first_json = first.json();
    let page_items = first_json["payload"]["items"]
        .as_array()
        .expect("items")
        .clone();
    assert_eq!(page_items.len(), 125);
    assert!(first_json["payload"].get("older_page_token").is_none());
    assert_eq!(first_json["payload"]["next_cursor"], JsonValue::Null);
    assert_eq!(first_json["payload"]["has_older_items"], false);
    assert_eq!(page_items.first().expect("first")["ordinal"], 7);
    assert_eq!(
        page_items.last().expect("last")["ordinal"],
        124 * RUN_GAP + 7
    );
    drop(client);
    rig.state
        .install_test_session("reader-two", &["state-read"], SESSION_EXPIRY)
        .await;
    let second = history_get(rig.port, "reader-two", THREAD_ID, Some(&token));
    assert_eq!(second.status, 200);
    assert_eq!(second.json()["payload"], first_json["payload"]);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b5_b200_history_route_sends_a_reply_above_one_mebibyte() {
    let rig = setup_thread("history-big-reply").await;
    let text_bytes = MAX_HTTP_BODY_BYTES + 1_000;
    seed_items(&rig, vec![activity_item("big", 1, text_bytes)]).await;
    rig.state
        .install_test_session("reader", &["state-read"], SESSION_EXPIRY)
        .await;
    let response = history_get(rig.port, "reader", THREAD_ID, Some("2"));
    assert_eq!(response.status, 200);
    assert!(response.body.len() > MAX_HTTP_BODY_BYTES);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "reply");
    let text = envelope["payload"]["items"][0]["body"]["text"]
        .as_str()
        .expect("text");
    assert_eq!(text.len(), text_bytes);
    rig.shutdown().await;
}
