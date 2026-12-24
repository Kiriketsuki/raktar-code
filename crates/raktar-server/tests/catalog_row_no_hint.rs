mod common;

use common::catalog::{
    BASE_SECONDS, PROJECT_ID, attach_catalog_socket, expect_frame, seed_ready_project,
};
use common::rig::{Rig, TestClock};
use common::thread_support::{accepted_cursor, retire_thread};
use common::ws::WebSocketClient;
use common::{TempHome, WAIT_TIMEOUT};
use raktar_core::{
    DeliveryChoice, THREAD_RECORD_KIND, THREAD_RENAMED_EVENT, read_thread_record, thread_stream,
};
use raktar_messages::{Event, ThreadRecord, ToValue};
use raktar_server::command_task::{CommandHandle, LiveEvent, RunCommandOutcome};
use raktar_wire::{Envelope, EnvelopeKind};
use serde_json::{Value as JsonValue, json};

const THREAD_ID: &str = "thread-2";
const FIXED_TIME: &str = "2027-01-01T00:00:00Z";

fn subscribe_snapshot(client: &mut WebSocketClient) -> JsonValue {
    common::catalog::subscribe_catalog(client, "sub", json!({}));
    let frame = expect_frame(client);
    assert_eq!(frame.kind, EnvelopeKind::Snapshot);
    assert_eq!(frame.name, "catalog");
    frame.payload
}

async fn send_cursor(handle: &CommandHandle, command_id: &str, message_id: &str) -> i64 {
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.send_message(
            command_id,
            THREAD_ID,
            message_id,
            "Back",
            DeliveryChoice::Automatic,
        ),
    )
    .await
    .expect("send timeout")
    .expect("send result");
    match reply.outcome {
        RunCommandOutcome::Accepted { cursor, .. } => cursor,
        other => panic!("send rejected: {other:?}"),
    }
}

async fn thread_record_from_store(rig: &Rig, thread_id: &str) -> ThreadRecord {
    let rows = rig
        .system
        .store_handle()
        .read_model_rows(THREAD_RECORD_KIND)
        .await
        .expect("thread rows");
    let row = rows
        .into_iter()
        .find(|row| row.key == thread_id)
        .expect("thread row");
    read_thread_record(&row.record_text).expect("thread record")
}

async fn prepare_reactivated_thread(name: &str) -> (Rig, WebSocketClient, u64, JsonValue) {
    let rig = Rig::spawn_in(TempHome::new(name), TestClock::new(BASE_SECONDS))
        .await
        .ready()
        .await;
    seed_ready_project(&rig, PROJECT_ID, "Work").await;
    let handle = rig.system.handle();
    common::catalog::create_thread_with_cursor(
        &handle,
        "cmd-thread",
        THREAD_ID,
        PROJECT_ID,
        "First",
    )
    .await;
    let retired = retire_thread(&handle, "cmd-retire", THREAD_ID).await;
    assert!(accepted_cursor(&retired) > 0);
    send_cursor(&handle, "cmd-reactivate", "message-reactivate").await;
    let mut client = attach_catalog_socket(&rig);
    let snapshot = subscribe_snapshot(&mut client);
    let expected = snapshot["threads"]
        .as_array()
        .expect("threads")
        .iter()
        .find(|row| row["id"] == THREAD_ID)
        .cloned()
        .expect("thread row");
    assert!(expected["last_person_message_at"].is_string());
    assert!(expected["revived_at"].is_string());
    let cursor = snapshot["cursor"].as_u64().expect("cursor");
    (rig, client, cursor, expected)
}

fn legacy_rename_event(sequence: i64, record: &ThreadRecord) -> Event {
    Event {
        event_sequence: u64::try_from(sequence).expect("sequence"),
        event_id: "evt-no-hint".to_string(),
        command_id: None,
        stream: thread_stream(THREAD_ID),
        stream_position: 1,
        event_type: THREAD_RENAMED_EVENT.to_string(),
        occurred_at: FIXED_TIME.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: record.to_value(),
    }
}

fn assert_full_row(frame: &Envelope, sequence: i64, expected: &JsonValue) {
    assert_eq!(frame.kind, EnvelopeKind::Update);
    assert_eq!(frame.payload["cursor"], sequence);
    let row = &frame.payload["change"]["record"];
    assert_eq!(row["id"], THREAD_ID);
    assert_eq!(
        row["last_person_message_at"],
        expected["last_person_message_at"]
    );
    assert_eq!(row["presented_run"], expected["presented_run"]);
    assert_eq!(row["pending_request"], expected["pending_request"]);
    assert_eq!(row["revived_at"], expected["revived_at"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b30_b210_thread_event_without_row_hint_sends_full_row() {
    let (rig, mut client, cursor, expected) = prepare_reactivated_thread("catalog-no-hint").await;
    let record = thread_record_from_store(&rig, THREAD_ID).await;
    let sequence = i64::try_from(cursor).expect("cursor") + 1;
    let event = legacy_rename_event(sequence, &record);
    assert!(
        rig.system
            .handle()
            .broadcast_live_for_test(LiveEvent { sequence, event })
    );
    let frame = expect_frame(&mut client);
    assert_full_row(&frame, sequence, &expected);
    rig.shutdown().await;
}
