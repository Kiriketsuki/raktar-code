mod common;

use common::WAIT_TIMEOUT;
use common::thread_support::{accepted_create, create_thread, setup_ready};
use raktar_core::{ACTIVITY_ITEM_RECORD_KIND, thread_stream};
use raktar_messages::{ActivityItemRecord, Value, to_text};
use raktar_server::store_task::StoreHandle;
use raktar_server::thread_parts::{
    HistoryPage, PageToken, THREAD_ROW_READ_BATCH, fill_history_page, thread_history_page,
};
use raktar_store::{CommandStatus, CommitRequest, NewEvent, ReadModelChange, TargetKind};

const THREAD_ID: &str = "thread-1";
const RUN_GAP: u64 = 1_u64 << 32;
const STAMP: &str = "2027-01-01T00:00:00Z";
const SMALL_TEXT_BYTES: usize = 8;
const MANY_TEXT_BYTES: usize = 16;
const BIG_TEXT_BYTES: usize = 2_500_000;
const LONG_RUN_ITEMS: u64 = 1_200;
const MANY_RUNS: u64 = 100;
const ITEMS_PER_RUN: u64 = 50;
const BYTE_BOUND_RUN_TEXT_BYTES: usize = 50 * 1024;
const BYTE_BOUND_NO_RUN_TEXT_BYTES: usize = 16 * 1024;

fn ordinal(run: u64, index: u64) -> u64 {
    run * RUN_GAP + index
}

fn item(
    item_id: &str,
    ordinal: u64,
    run_id: Option<&str>,
    item_type: &str,
    maker: &str,
    text_bytes: usize,
) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: item_id.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: run_id.map(str::to_string),
        attempt_id: None,
        ordinal,
        item_type: item_type.to_string(),
        status: "completed".to_string(),
        body: Value::Record(vec![
            ("role".to_string(), Value::Text("assistant".to_string())),
            ("maker".to_string(), Value::Text(maker.to_string())),
            ("text".to_string(), Value::Text("x".repeat(text_bytes))),
            ("created_at".to_string(), Value::Text(STAMP.to_string())),
        ]),
        updated_at: STAMP.to_string(),
    }
}

fn push_run(
    items: &mut Vec<ActivityItemRecord>,
    run: u64,
    count: u64,
    start_maker: &str,
    text_bytes: usize,
) {
    let run_id = format!("run-{run}");
    for index in 0..count {
        let (item_type, maker, size) = if index == 0 {
            ("message", start_maker, 0)
        } else {
            ("activity", "agent", text_bytes)
        };
        let id = format!("run-{run}-item-{index}");
        items.push(item(
            &id,
            ordinal(run, index),
            Some(&run_id),
            item_type,
            maker,
            size,
        ));
    }
}

fn push_old_no_run_items(items: &mut Vec<ActivityItemRecord>) {
    for index in 1..=3_u64 {
        let id = format!("no-old-{index}");
        items.push(item(&id, index, None, "message", "agent", 0));
    }
}

fn push_agent_runs(items: &mut Vec<ActivityItemRecord>) {
    for run in 1..=180_u64 {
        let id = format!("a-{run}");
        let run_id = format!("run-{run}");
        items.push(item(
            &id,
            ordinal(run, 0),
            Some(&run_id),
            "message",
            "agent",
            0,
        ));
    }
    for run in [10_u64, 90, 180] {
        let id = format!("no-a-{run}");
        items.push(item(&id, ordinal(run, 1), None, "message", "agent", 0));
    }
}

fn push_run_item(
    items: &mut Vec<ActivityItemRecord>,
    run: u64,
    index: u64,
    id: &str,
    run_id: Option<&str>,
    maker: &str,
) {
    let item_type = if index == 0 { "message" } else { "activity" };
    let size = if index == 0 { 0 } else { SMALL_TEXT_BYTES };
    items.push(item(
        id,
        ordinal(run, index),
        run_id,
        item_type,
        maker,
        size,
    ));
}

fn push_person_runs(items: &mut Vec<ActivityItemRecord>) {
    let run = 181_u64;
    let run_id = format!("run-{run}");
    push_run_item(items, run, 0, "run-181-item-0", Some(&run_id), "user");
    push_run_item(items, run, 1, "run-181-item-1", Some(&run_id), "agent");
    push_run_item(items, run, 2, "no-b-mid", None, "agent");
    push_run_item(items, run, 3, "run-181-item-3", Some(&run_id), "agent");
    push_run_item(items, run, 4, "run-181-item-4", Some(&run_id), "agent");
    for run in 182..=227_u64 {
        push_run(items, run, 3, "user", SMALL_TEXT_BYTES);
    }
}

fn push_long_agent_run(items: &mut Vec<ActivityItemRecord>) {
    let run_id = "run-228".to_string();
    for index in 0..LONG_RUN_ITEMS {
        let item_type = if index == 0 { "message" } else { "activity" };
        let id = format!("c-item-{index}");
        items.push(item(
            &id,
            ordinal(228, index),
            Some(&run_id),
            item_type,
            "agent",
            0,
        ));
    }
}

fn push_typical_person_runs(items: &mut Vec<ActivityItemRecord>) {
    for run in 229..=278_u64 {
        push_run(items, run, 4, "user", SMALL_TEXT_BYTES);
    }
}

fn push_big_item_run(items: &mut Vec<ActivityItemRecord>) {
    let run_id = "run-279".to_string();
    items.push(item(
        "e-start",
        ordinal(279, 0),
        Some(&run_id),
        "message",
        "user",
        0,
    ));
    items.push(item(
        "e-big",
        ordinal(279, 1),
        Some(&run_id),
        "message",
        "agent",
        BIG_TEXT_BYTES,
    ));
}

fn equivalence_items() -> Vec<ActivityItemRecord> {
    let mut items = Vec::new();
    push_old_no_run_items(&mut items);
    push_agent_runs(&mut items);
    push_person_runs(&mut items);
    push_long_agent_run(&mut items);
    push_typical_person_runs(&mut items);
    push_big_item_run(&mut items);
    items
}

fn run_bound_items() -> Vec<ActivityItemRecord> {
    let mut items = Vec::new();
    push_run(&mut items, 0, 1, "user", 0);
    for run in 1..=304_u64 {
        push_run(&mut items, run, 1, "agent", 0);
    }
    items
}

fn b198_open_run_items() -> Vec<ActivityItemRecord> {
    let mut items = Vec::new();
    let s_run_id = "run-1".to_string();
    items.push(item(
        "s-start",
        ordinal(1, 0),
        Some(&s_run_id),
        "message",
        "agent",
        0,
    ));
    for index in 0..5_u64 {
        let id = format!("no-open-{index}");
        items.push(item(&id, ordinal(2, index), None, "message", "agent", 0));
    }
    let r_run_id = "run-3".to_string();
    items.push(item(
        "r-start",
        ordinal(3, 0),
        Some(&r_run_id),
        "message",
        "user",
        0,
    ));
    for (offset, run) in (4..=42_u64).enumerate() {
        let count = if offset == 0 { 45 } else { 25 };
        push_run(&mut items, run, count, "user", SMALL_TEXT_BYTES);
    }
    items
}

fn b200_open_run_items() -> Vec<ActivityItemRecord> {
    let mut items = Vec::new();
    let s_run_id = "run-1".to_string();
    items.push(item(
        "s-start",
        ordinal(1, 0),
        Some(&s_run_id),
        "message",
        "agent",
        0,
    ));
    for index in 0..12_u64 {
        let id = format!("no-byte-{index}");
        items.push(item(
            &id,
            ordinal(2, index),
            None,
            "message",
            "agent",
            BYTE_BOUND_NO_RUN_TEXT_BYTES,
        ));
    }
    let r_run_id = "run-3".to_string();
    items.push(item(
        "r-start",
        ordinal(3, 0),
        Some(&r_run_id),
        "message",
        "user",
        0,
    ));
    for run in 4..=42_u64 {
        let id = format!("run-{run}-item-0");
        let run_id = format!("run-{run}");
        items.push(item(
            &id,
            ordinal(run, 0),
            Some(&run_id),
            "message",
            "user",
            BYTE_BOUND_RUN_TEXT_BYTES,
        ));
    }
    items
}

fn many_run_items() -> Vec<ActivityItemRecord> {
    let mut items = Vec::new();
    for run in 0..MANY_RUNS {
        let run_id = format!("run-{run}");
        for index in 0..ITEMS_PER_RUN {
            let id = if index == 0 {
                format!("start-{run}")
            } else {
                format!("item-{run}-{index}")
            };
            let (item_type, maker) = if index == 0 {
                ("message", "user")
            } else {
                ("activity", "agent")
            };
            items.push(item(
                &id,
                ordinal(run, index),
                Some(&run_id),
                item_type,
                maker,
                MANY_TEXT_BYTES,
            ));
        }
    }
    items
}

fn item_changes(items: &[ActivityItemRecord]) -> Vec<ReadModelChange> {
    let mut changes = Vec::with_capacity(items.len());
    for item in items {
        let place = i64::try_from(item.ordinal).expect("place fits");
        changes.push(ReadModelChange::Put {
            kind: ACTIVITY_ITEM_RECORD_KIND.to_string(),
            key: item.item_id.clone(),
            record_text: to_text(item).expect("item text"),
            thread_id: Some(THREAD_ID.to_string()),
            place: Some(place),
        });
    }
    changes
}

fn seed_event() -> NewEvent {
    NewEvent {
        event_id: "evt-seed-history".to_string(),
        stream: thread_stream(THREAD_ID),
        stream_position: 2,
        event_type: "thread.renamed".to_string(),
        occurred_at: 1,
        run_id: None,
        turn_step_id: None,
        payload: "rkm1 1 \"x\"".to_string(),
        schema_version: 1,
    }
}

async fn seed_items(store: &StoreHandle, items: &[ActivityItemRecord]) {
    let request = CommitRequest {
        command_id: "cmd-seed-history".to_string(),
        target_kind: TargetKind::Thread,
        target: THREAD_ID.to_string(),
        target_stream: thread_stream(THREAD_ID),
        command_name: "seed".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: vec![seed_event()],
        read_model_changes: item_changes(items),
        queued_actions: Vec::new(),
    };
    tokio::time::timeout(WAIT_TIMEOUT, store.commit(request))
        .await
        .expect("seed timeout")
        .expect("seed commit");
}

async fn compare_cursor(
    store: &StoreHandle,
    items: &[ActivityItemRecord],
    cursor: &PageToken,
) -> HistoryPage {
    let oracle = fill_history_page(items.to_vec(), cursor).expect("oracle page");
    let actual = tokio::time::timeout(
        WAIT_TIMEOUT,
        thread_history_page(store, THREAD_ID, Some(cursor)),
    )
    .await
    .expect("history timeout")
    .expect("history page");
    assert_eq!(actual, oracle);
    actual
}

async fn page_at(store: &StoreHandle, items: &[ActivityItemRecord], cursor: u64) -> HistoryPage {
    let token = PageToken::from_ordinal(cursor);
    compare_cursor(store, items, &token).await
}

#[tokio::test]
async fn b117_new_read_matches_oracle_on_same_data() {
    let (_home, mut system, handle, _) = setup_ready("history-reader-oracle").await;
    let created = create_thread(
        &handle,
        "cmd-create",
        Some(THREAD_ID),
        "project-1",
        "History",
    )
    .await;
    accepted_create(&created);
    let store = system.store_handle();
    let items = equivalence_items();
    seed_items(&store, &items).await;
    let page = page_at(&store, &items, 1).await;
    assert!(page.items.is_empty());
    let page = page_at(&store, &items, 4).await;
    assert_eq!(page.items.len(), 3);
    assert!(!page.has_older_items);
    let page = page_at(&store, &items, ordinal(181, 0)).await;
    assert_eq!(page.items.len(), 150);
    assert!(page.has_older_items);
    let page = page_at(&store, &items, ordinal(182, 0)).await;
    assert!(!page.has_older_items);
    assert!(page.items.len() > 150);
    let page = page_at(&store, &items, ordinal(228, 2_000)).await;
    assert_eq!(page.items.len(), 1_000);
    assert!(page.has_older_items);
    let page = page_at(&store, &items, ordinal(279, 0)).await;
    assert_eq!(page.items.len(), 160);
    assert!(page.has_older_items);
    let page = page_at(&store, &items, ordinal(280, 0)).await;
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items.first().expect("first").item_id, "e-big");
    assert!(page.has_older_items);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn b198_row_read_count_stays_within_page_plus_one_batch() {
    let (_home, mut system, handle, _) = setup_ready("history-reader-count").await;
    let created = create_thread(&handle, "cmd-create", Some(THREAD_ID), "project-1", "Many").await;
    accepted_create(&created);
    let store = system.store_handle();
    let items = many_run_items();
    seed_items(&store, &items).await;
    store.reset_thread_row_read_count();
    let cursor = PageToken::from_ordinal(ordinal(MANY_RUNS, 0));
    let page = tokio::time::timeout(
        WAIT_TIMEOUT,
        thread_history_page(&store, THREAD_ID, Some(&cursor)),
    )
    .await
    .expect("history timeout")
    .expect("history page");
    let rows_read = store.thread_row_read_count();
    let batch = usize::try_from(THREAD_ROW_READ_BATCH).expect("batch fits");
    assert_eq!(page.items.len(), 1_000);
    assert!(page.has_older_items);
    assert!(rows_read <= page.items.len() + batch);
    assert!(rows_read < items.len());
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn b198_300_run_bound_matches_oracle() {
    let (_home, mut system, handle, _) = setup_ready("history-reader-runs").await;
    let created = create_thread(&handle, "cmd-create", Some(THREAD_ID), "project-1", "Runs").await;
    accepted_create(&created);
    let store = system.store_handle();
    let items = run_bound_items();
    seed_items(&store, &items).await;
    let page = page_at(&store, &items, ordinal(305, 0)).await;
    assert_eq!(page.items.len(), 300);
    assert!(page.has_older_items);
    assert!(
        page.items
            .iter()
            .all(|item| item.run_id.as_deref() != Some("run-0"))
    );
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn b198_b199_open_run_waits_for_run_start() {
    let (_home, mut system, handle, _) = setup_ready("history-reader-open-run").await;
    let created = create_thread(&handle, "cmd-create", Some(THREAD_ID), "project-1", "Open").await;
    accepted_create(&created);
    let store = system.store_handle();
    let items = b198_open_run_items();
    seed_items(&store, &items).await;
    let page = page_at(&store, &items, ordinal(43, 0)).await;
    assert_eq!(page.items.len(), 996);
    assert!(page.has_older_items);
    assert_eq!(page.items.first().expect("first").item_id, "r-start");
    assert_eq!(
        page.next_cursor,
        Some(PageToken::from_ordinal(ordinal(3, 0)))
    );
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn b198_b199_b200_byte_bound_open_run_waits_for_run_start() {
    let (_home, mut system, handle, _) = setup_ready("history-reader-open-byte").await;
    let created = create_thread(
        &handle,
        "cmd-create",
        Some(THREAD_ID),
        "project-1",
        "OpenByte",
    )
    .await;
    accepted_create(&created);
    let store = system.store_handle();
    let items = b200_open_run_items();
    seed_items(&store, &items).await;
    let page = page_at(&store, &items, ordinal(43, 0)).await;
    assert_eq!(page.items.len(), 40);
    assert!(page.has_older_items);
    assert_eq!(page.items.first().expect("first").item_id, "r-start");
    drop(handle);
    system.shutdown().await;
}
