//! Tests that first-page snapshots keep older history reachable when hidden rows fill the read cap.

mod common;

use common::WAIT_TIMEOUT;
use common::thread_support::{accepted_create, create_thread, setup_ready};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_MESSAGE, RUN_RECORD_KIND,
    THREAD_STATUS_COMPLETED, THREAD_STATUS_QUEUED, thread_stream,
};
use raktar_messages::{ActivityItemRecord, RunRecord, Value, to_text};
use raktar_server::command_task::CommandHandle;
use raktar_server::store_task::StoreHandle;
use raktar_server::thread_parts::{
    FIRST_PAGE_ROW_READ_LIMIT, HistoryPage, PageToken, ThreadProjection, thread_history_page,
    thread_projection,
};
use raktar_store::{CommandStatus, CommitRequest, NewEvent, ReadModelChange, TargetKind};

const PROJECT_ID: &str = "project-1";
const RUN_GAP: u64 = 1_u64 << 32;
const STAMP: &str = "2027-01-01T00:00:00Z";
const ITEM_TYPE_ACTIVITY: &str = "activity";
const VISIBLE_OLDER_COUNT: u64 = 50;
const PARTIAL_VISIBLE_COUNT: u64 = 491;
const PARTIAL_HIDDEN_COUNT: u64 = 10;
const ALL_HIDDEN_OLDER_VISIBLE: u64 = 20;

fn ordinal(run: u64, index: u64) -> u64 {
    run * RUN_GAP + index
}

fn make_item(
    tid: &str,
    id: String,
    ord: u64,
    run_id: &str,
    kind: &str,
    maker: &str,
) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: id,
        thread_id: tid.to_string(),
        run_id: Some(run_id.to_string()),
        attempt_id: None,
        ordinal: ord,
        item_type: kind.to_string(),
        status: "completed".to_string(),
        body: Value::Record(vec![
            ("role".to_string(), Value::Text("assistant".to_string())),
            ("maker".to_string(), Value::Text(maker.to_string())),
            ("text".to_string(), Value::Text("x".to_string())),
            ("created_at".to_string(), Value::Text(STAMP.to_string())),
        ]),
        updated_at: STAMP.to_string(),
    }
}

fn make_run(tid: &str, run_id: String, ord: u64, start_id: String, status: &str) -> RunRecord {
    RunRecord {
        run_id,
        thread_id: tid.to_string(),
        ordinal: ord,
        user_message_id: start_id,
        status: status.to_string(),
        current_attempt: None,
        provider: "local-acp".to_string(),
        model: "default".to_string(),
        requested_at: STAMP.to_string(),
        started_at: None,
        completed_at: None,
        on_hold: false,
        steer_when_running: false,
        stop_requested_at: None,
        queued_message: None,
    }
}

fn push_run_items(
    tid: &str,
    run_ord: u64,
    count: u64,
    status: &str,
    items: &mut Vec<ActivityItemRecord>,
    runs: &mut Vec<RunRecord>,
) {
    let run_id = format!("{tid}-run-{run_ord}");
    let start_id = format!("{tid}-start-{run_ord}");
    for i in 1..=count {
        let (id, kind, maker) = if i == 1 {
            (start_id.clone(), ACTIVITY_ITEM_TYPE_MESSAGE, "user")
        } else {
            (format!("{tid}-r{run_ord}-{i}"), ITEM_TYPE_ACTIVITY, "agent")
        };
        items.push(make_item(
            tid,
            id,
            ordinal(run_ord, i),
            &run_id,
            kind,
            maker,
        ));
    }
    runs.push(make_run(tid, run_id, run_ord, start_id, status));
}

async fn seed(store: &StoreHandle, tid: &str, items: &[ActivityItemRecord], runs: &[RunRecord]) {
    let mut changes = Vec::with_capacity(items.len() + runs.len());
    for entry in items {
        let place = Some(i64::try_from(entry.ordinal).expect("place fits"));
        changes.push(ReadModelChange::Put {
            kind: ACTIVITY_ITEM_RECORD_KIND.to_string(),
            key: entry.item_id.clone(),
            record_text: to_text(entry).expect("item text"),
            thread_id: Some(tid.to_string()),
            place,
        });
    }
    for run in runs {
        let place = Some(i64::try_from(run.ordinal).expect("place fits"));
        changes.push(ReadModelChange::Put {
            kind: RUN_RECORD_KIND.to_string(),
            key: run.run_id.clone(),
            record_text: to_text(run).expect("run text"),
            thread_id: Some(tid.to_string()),
            place,
        });
    }
    let event = NewEvent {
        event_id: format!("evt-seed-{tid}"),
        stream: thread_stream(tid),
        stream_position: 2,
        event_type: "thread.renamed".to_string(),
        occurred_at: 1,
        run_id: None,
        turn_step_id: None,
        payload: "rkm1 1 \"x\"".to_string(),
        schema_version: 1,
    };
    let request = CommitRequest {
        command_id: format!("cmd-seed-{tid}"),
        target_kind: TargetKind::Thread,
        target: tid.to_string(),
        target_stream: thread_stream(tid),
        command_name: "seed".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: vec![event],
        read_model_changes: changes,
        queued_actions: Vec::new(),
    };
    tokio::time::timeout(WAIT_TIMEOUT, store.commit(request))
        .await
        .expect("seed timeout")
        .expect("seed commit");
}

async fn new_thread(handle: &CommandHandle, tid: &str) {
    let created = create_thread(handle, &format!("cmd-{tid}"), Some(tid), PROJECT_ID, tid).await;
    accepted_create(&created);
}

async fn read_projection(store: &StoreHandle, tid: &str) -> ThreadProjection {
    tokio::time::timeout(WAIT_TIMEOUT, thread_projection(store, tid))
        .await
        .expect("projection timeout")
        .expect("projection result")
        .expect("thread projection")
}

async fn read_history(store: &StoreHandle, tid: &str, cursor: &PageToken) -> HistoryPage {
    tokio::time::timeout(WAIT_TIMEOUT, thread_history_page(store, tid, Some(cursor)))
        .await
        .expect("history timeout")
        .expect("history page")
}

#[tokio::test]
async fn first_page_with_hidden_rows_keeps_older_history_reachable_without_extra_scan() {
    let (_home, mut system, handle, _) = setup_ready("hidden-older-partial").await;
    let tid = "hidden-partial-older";
    new_thread(&handle, tid).await;
    let (mut items, mut runs) = (Vec::new(), Vec::new());
    push_run_items(
        tid,
        1,
        VISIBLE_OLDER_COUNT,
        THREAD_STATUS_COMPLETED,
        &mut items,
        &mut runs,
    );
    push_run_items(
        tid,
        2,
        PARTIAL_VISIBLE_COUNT,
        THREAD_STATUS_COMPLETED,
        &mut items,
        &mut runs,
    );
    push_run_items(
        tid,
        3,
        PARTIAL_HIDDEN_COUNT,
        THREAD_STATUS_QUEUED,
        &mut items,
        &mut runs,
    );
    let store = system.store_handle();
    seed(&store, tid, &items, &runs).await;
    store.reset_thread_row_read_count();
    let projection = read_projection(&store, tid).await;
    assert_eq!(store.thread_row_read_count(), 0);
    assert_eq!(
        projection.items.len(),
        usize::try_from(PARTIAL_VISIBLE_COUNT).expect("len")
    );
    assert!(projection.has_older_items);
    let token = projection.older_page_token.expect("older token");
    assert_eq!(token, PageToken::from_ordinal(ordinal(2, 1)));
    let older = read_history(&store, tid, &token).await;
    assert_eq!(
        older.items.len(),
        usize::try_from(VISIBLE_OLDER_COUNT).expect("older len")
    );
    assert!(!older.has_older_items);
    assert_eq!(older.next_cursor, None);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn first_page_at_501_raw_rows_with_no_older_visible_ends_cleanly_on_next_page() {
    let (_home, mut system, handle, _) = setup_ready("hidden-older-empty").await;
    let tid = "hidden-partial-empty";
    new_thread(&handle, tid).await;
    let (mut items, mut runs) = (Vec::new(), Vec::new());
    push_run_items(
        tid,
        1,
        PARTIAL_VISIBLE_COUNT,
        THREAD_STATUS_COMPLETED,
        &mut items,
        &mut runs,
    );
    push_run_items(
        tid,
        2,
        PARTIAL_HIDDEN_COUNT,
        THREAD_STATUS_QUEUED,
        &mut items,
        &mut runs,
    );
    let store = system.store_handle();
    seed(&store, tid, &items, &runs).await;
    let projection = read_projection(&store, tid).await;
    assert_eq!(
        projection.items.len(),
        usize::try_from(PARTIAL_VISIBLE_COUNT).expect("len")
    );
    assert!(projection.has_older_items);
    let token = projection.older_page_token.expect("older token");
    let older = read_history(&store, tid, &token).await;
    assert!(older.items.is_empty());
    assert!(!older.has_older_items);
    assert_eq!(older.next_cursor, None);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn first_page_with_all_501_raw_rows_hidden_exposes_older_visible_rows() {
    let (_home, mut system, handle, _) = setup_ready("hidden-older-all").await;
    let tid = "hidden-all-501";
    new_thread(&handle, tid).await;
    let (mut items, mut runs) = (Vec::new(), Vec::new());
    push_run_items(
        tid,
        1,
        ALL_HIDDEN_OLDER_VISIBLE,
        THREAD_STATUS_COMPLETED,
        &mut items,
        &mut runs,
    );
    let hidden_count = u64::from(FIRST_PAGE_ROW_READ_LIMIT);
    push_run_items(
        tid,
        2,
        hidden_count,
        THREAD_STATUS_QUEUED,
        &mut items,
        &mut runs,
    );
    let store = system.store_handle();
    seed(&store, tid, &items, &runs).await;
    let projection = read_projection(&store, tid).await;
    assert!(projection.items.is_empty());
    assert!(projection.has_older_items);
    let token = projection.older_page_token.expect("fallback token");
    assert_eq!(token, PageToken::from_ordinal(ordinal(2, 1)));
    let older = read_history(&store, tid, &token).await;
    assert_eq!(
        older.items.len(),
        usize::try_from(ALL_HIDDEN_OLDER_VISIBLE).expect("len")
    );
    assert!(!older.has_older_items);
    assert_eq!(older.next_cursor, None);
    drop(handle);
    system.shutdown().await;
}
