mod common;

use common::WAIT_TIMEOUT;
use common::thread_support::{accepted_create, create_thread, setup_ready};
use raktar_core::{ACTIVITY_ITEM_RECORD_KIND, RUN_RECORD_KIND, THREAD_RECORD_KIND, thread_stream};
use raktar_messages::{ActivityItemRecord, RunRecord, Value, to_text};
use raktar_server::store_task::StoreHandle;
use raktar_server::thread_parts::{FIRST_PAGE_ROW_READ_LIMIT, PageToken, thread_projection};
use raktar_store::{CommandStatus, CommitRequest, NewEvent, ReadModelChange, TargetKind};

const THREAD_ID: &str = "thread-1";
const FIXED_TIME: &str = "2027-01-15T08:00:00Z";
const RUN_COUNT: usize = 10;
const ITEMS_PER_RUN: usize = 60;

fn put(kind: &str, key: &str, record_text: String, place: i64) -> ReadModelChange {
    ReadModelChange::Put {
        kind: kind.to_string(),
        key: key.to_string(),
        record_text,
        thread_id: Some(THREAD_ID.to_string()),
        place: Some(place),
    }
}

fn item(ordinal: u64, run_id: &str, item_id: String, maker: &str) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id,
        thread_id: THREAD_ID.to_string(),
        run_id: Some(run_id.to_string()),
        attempt_id: None,
        ordinal,
        item_type: "message".to_string(),
        status: "completed".to_string(),
        body: Value::Record(vec![
            ("role".to_string(), Value::Text("user".to_string())),
            ("maker".to_string(), Value::Text(maker.to_string())),
            ("text".to_string(), Value::Text("x".to_string())),
            (
                "created_at".to_string(),
                Value::Text(FIXED_TIME.to_string()),
            ),
        ]),
        updated_at: FIXED_TIME.to_string(),
    }
}

fn run_record(index: usize, start_id: String) -> RunRecord {
    let ordinal = u64::try_from(index + 1).expect("ordinal fits");
    RunRecord {
        run_id: format!("run-{index}"),
        thread_id: THREAD_ID.to_string(),
        ordinal,
        user_message_id: start_id,
        status: "completed".to_string(),
        current_attempt: None,
        provider: "local-acp".to_string(),
        model: "default".to_string(),
        requested_at: FIXED_TIME.to_string(),
        started_at: None,
        completed_at: None,
        on_hold: false,
        steer_when_running: false,
        stop_requested_at: None,
        queued_message: None,
    }
}

fn seed_changes() -> Vec<ReadModelChange> {
    let mut changes = Vec::new();
    let mut ordinal = 0_u64;
    for run_index in 0..RUN_COUNT {
        let run_id = format!("run-{run_index}");
        let start_id = format!("start-{run_index}");
        for item_index in 0..ITEMS_PER_RUN {
            let item_id = if item_index == 0 {
                start_id.clone()
            } else {
                format!("item-{run_index}-{item_index}")
            };
            let maker = if item_index == 0 { "user" } else { "agent" };
            let record = item(ordinal, &run_id, item_id.clone(), maker);
            let place = i64::try_from(ordinal).expect("place fits");
            changes.push(put(
                ACTIVITY_ITEM_RECORD_KIND,
                &item_id,
                to_text(&record).expect("item text"),
                place,
            ));
            ordinal += 1;
        }
        let run = run_record(run_index, start_id);
        let place = i64::try_from(run.ordinal).expect("place fits");
        changes.push(put(
            RUN_RECORD_KIND,
            &run.run_id,
            to_text(&run).expect("run text"),
            place,
        ));
    }
    changes
}

async fn seed_rows(store: &StoreHandle) {
    let request = CommitRequest {
        command_id: "cmd-seed-page".to_string(),
        target_kind: TargetKind::Thread,
        target: THREAD_ID.to_string(),
        target_stream: thread_stream(THREAD_ID),
        command_name: "seed".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: vec![NewEvent {
            event_id: "evt-seed-page".to_string(),
            stream: thread_stream(THREAD_ID),
            stream_position: 2,
            event_type: "thread.renamed".to_string(),
            occurred_at: 1,
            run_id: None,
            turn_step_id: None,
            payload: "rkm1 1 \"x\"".to_string(),
            schema_version: 1,
        }],
        read_model_changes: seed_changes(),
        queued_actions: Vec::new(),
    };
    tokio::time::timeout(WAIT_TIMEOUT, store.commit(request))
        .await
        .expect("seed timeout")
        .expect("seed commit");
}

#[tokio::test]
async fn thread_first_page_and_store_read_use_501_item_rows() {
    let (_home, mut system, handle, _) = setup_ready("thread-page-limit").await;
    let created = create_thread(&handle, "cmd-create", Some(THREAD_ID), "project-1", "First").await;
    let (thread_id, _, _) = accepted_create(&created);
    assert_eq!(thread_id, THREAD_ID);
    let store = system.store_handle();
    seed_rows(&store).await;
    let projection = tokio::time::timeout(WAIT_TIMEOUT, thread_projection(&store, THREAD_ID))
        .await
        .expect("projection timeout")
        .expect("projection result")
        .expect("thread projection");
    assert_eq!(projection.items.len(), 500);
    assert_eq!(projection.items.first().expect("first").ordinal, 100);
    assert_eq!(projection.items.last().expect("last").ordinal, 599);
    assert!(projection.has_older_items);
    let token = projection.older_page_token.as_ref().map(PageToken::as_str);
    assert_eq!(token, Some("100"));
    assert_eq!(projection.runs.len(), RUN_COUNT);
    let query = [(ACTIVITY_ITEM_RECORD_KIND, Some(FIRST_PAGE_ROW_READ_LIMIT))];
    let snapshot = tokio::time::timeout(
        WAIT_TIMEOUT,
        store.read_model_thread_snapshot(THREAD_RECORD_KIND, THREAD_ID, THREAD_ID, &query),
    )
    .await
    .expect("store read timeout")
    .expect("store read");
    assert_eq!(snapshot.parts.len(), 501);
    assert!(
        snapshot
            .parts
            .iter()
            .all(|row| row.kind == ACTIVITY_ITEM_RECORD_KIND)
    );
    assert_eq!(snapshot.parts.first().expect("newest").place, Some(599));
    assert_eq!(snapshot.parts.last().expect("oldest read").place, Some(99));
    drop(handle);
    system.shutdown().await;
}
