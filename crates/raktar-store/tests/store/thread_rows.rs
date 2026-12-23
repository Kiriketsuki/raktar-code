use raktar_store::{
    CommandStatus, CommitRequest, EventFilter, NewEvent, ReadModelChange, Store, StreamPosition,
    TargetKind, ThreadPlace,
};

use crate::common::TempFolder;

const KIND: &str = "activity_item";
const THREAD_ONE: &str = "thread-1";
const THREAD_TWO: &str = "thread-2";
const RUN_ORDINAL_STRIDE: i64 = 1 << 32;
const FIRST_RUN: i64 = RUN_ORDINAL_STRIDE;
const SECOND_RUN: i64 = 2 * RUN_ORDINAL_STRIDE;

fn put(
    kind: &str,
    key: &str,
    record_text: &str,
    thread_id: Option<&str>,
    place: Option<i64>,
) -> ReadModelChange {
    ReadModelChange::Put {
        kind: kind.to_string(),
        key: key.to_string(),
        record_text: record_text.to_string(),
        thread_id: thread_id.map(str::to_string),
        place,
    }
}

fn seed_commit(store: &mut Store, command_id: &str, changes: Vec<ReadModelChange>) {
    store
        .commit(CommitRequest {
            command_id: command_id.to_string(),
            target_kind: TargetKind::Thread,
            target: THREAD_ONE.to_string(),
            target_stream: format!("thread:{THREAD_ONE}"),
            command_name: "seed".to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events: vec![NewEvent {
                event_id: format!("evt-{command_id}"),
                stream: format!("thread:{THREAD_ONE}"),
                stream_position: 1,
                event_type: "activity_item.changed".to_string(),
                occurred_at: 1,
                run_id: None,
                turn_step_id: None,
                payload: "rkm1 1 \"x\"".to_string(),
                schema_version: 1,
            }],
            read_model_changes: changes,
            queued_actions: Vec::new(),
        })
        .expect("seed commit");
}

fn keys(rows: &[raktar_store::ReadModelRow]) -> Vec<&str> {
    rows.iter().map(|row| row.key.as_str()).collect()
}

#[test]
fn ordered_thread_read_returns_only_one_thread_newest_first_below_place_and_with_limit() {
    let folder = TempFolder::new("thread-rows-read");
    let mut store = Store::open(folder.db_path()).expect("open");
    seed_commit(
        &mut store,
        "cmd-1",
        vec![
            put(KIND, "item-1", "r1", Some(THREAD_ONE), Some(1)),
            put(KIND, "item-2", "r2", Some(THREAD_ONE), Some(2)),
            put(KIND, "item-3", "r3", Some(THREAD_ONE), Some(3)),
            put(KIND, "item-4", "r4", Some(THREAD_ONE), Some(4)),
            put(KIND, "other-1", "x1", Some(THREAD_TWO), Some(1)),
            put(KIND, "other-2", "x2", Some(THREAD_TWO), Some(2)),
            put("message", "message-1", "m1", Some(THREAD_ONE), Some(3)),
            put(KIND, "legacy", "old", None, None),
        ],
    );
    let position = store.projection_position().expect("position");
    let page = store
        .read_model_thread_rows_snapshot(KIND, THREAD_ONE, None, 3)
        .expect("page");
    assert_eq!(page.position, position);
    assert_eq!(keys(&page.rows), vec!["item-4", "item-3", "item-2"]);
    assert!(
        page.rows
            .iter()
            .all(|row| row.thread_id.as_deref() == Some(THREAD_ONE))
    );
    assert_eq!(page.rows[0].place, Some(4));
    let below = store
        .read_model_thread_rows_snapshot(KIND, THREAD_ONE, Some(3), 2)
        .expect("below");
    assert_eq!(keys(&below.rows), vec!["item-2", "item-1"]);
    let other = store
        .read_model_thread_rows_snapshot(KIND, THREAD_TWO, None, 10)
        .expect("other thread");
    assert_eq!(keys(&other.rows), vec!["other-2", "other-1"]);
    let all = store.read_model_rows(KIND).expect("all rows");
    let legacy = all
        .iter()
        .find(|row| row.key == "legacy")
        .expect("legacy row");
    assert_eq!(legacy.thread_id, None);
    assert_eq!(legacy.place, None);
}

#[test]
fn ordered_thread_read_query_uses_the_thread_place_index() {
    let folder = TempFolder::new("thread-rows-plan");
    let path = folder.db_path();
    let store = Store::open(&path).expect("open");
    drop(store);
    let connection = rusqlite::Connection::open(&path).expect("raw open");
    let mut statement = connection
        .prepare(
            "EXPLAIN QUERY PLAN SELECT kind, \"key\", record_text, thread_id, place FROM read_models WHERE kind = ?1 AND thread_id = ?2 AND place < ?3 ORDER BY place DESC LIMIT ?4",
        )
        .expect("prepare plan");
    let details: Vec<String> = statement
        .query_map(rusqlite::params![KIND, THREAD_ONE, 10_i64, 5_i64], |row| {
            row.get(3)
        })
        .expect("plan rows")
        .collect::<Result<Vec<_>, _>>()
        .expect("plan details");
    assert!(
        details
            .iter()
            .any(|detail| detail.contains("read_models_thread_place")),
        "plan must use the index: {details:?}"
    );
    assert!(
        details.iter().all(|detail| !detail.contains("TEMP B-TREE")),
        "plan must not sort in a temp b-tree: {details:?}"
    );
}

#[test]
fn max_places_groups_by_thread_and_run_ordinal() {
    let folder = TempFolder::new("thread-run-places");
    let mut store = Store::open(folder.db_path()).expect("open");
    seed_commit(
        &mut store,
        "cmd-places",
        vec![
            put(KIND, "one-1", "r1", Some(THREAD_ONE), Some(FIRST_RUN + 1)),
            put(KIND, "one-2", "r2", Some(THREAD_ONE), Some(FIRST_RUN + 4)),
            put(KIND, "one-3", "r3", Some(THREAD_ONE), Some(FIRST_RUN + 2)),
            put(KIND, "two-1", "r4", Some(THREAD_ONE), Some(SECOND_RUN + 7)),
            put(KIND, "two-2", "r5", Some(THREAD_ONE), Some(SECOND_RUN + 3)),
            put(KIND, "other-1", "r6", Some(THREAD_TWO), Some(FIRST_RUN + 5)),
            put(
                "message",
                "message-1",
                "m1",
                Some(THREAD_ONE),
                Some(SECOND_RUN + 9),
            ),
            put(KIND, "legacy", "old", None, None),
        ],
    );
    let places = store
        .read_max_places_by_thread(KIND, RUN_ORDINAL_STRIDE)
        .expect("max places");
    assert_eq!(
        places,
        vec![
            ThreadPlace {
                thread_id: THREAD_ONE.to_string(),
                place: u64::try_from(FIRST_RUN + 4).expect("first place"),
            },
            ThreadPlace {
                thread_id: THREAD_ONE.to_string(),
                place: u64::try_from(SECOND_RUN + 7).expect("second place"),
            },
            ThreadPlace {
                thread_id: THREAD_TWO.to_string(),
                place: u64::try_from(FIRST_RUN + 5).expect("other place"),
            },
        ]
    );
}

#[test]
fn read_events_excluding_type_leaves_out_activity_item_events() {
    let folder = TempFolder::new("exclude-item-events");
    let mut store = Store::open(folder.db_path()).expect("open");
    let events = vec![
        NewEvent {
            event_id: "e-item-1".to_string(),
            stream: format!("thread:{THREAD_ONE}"),
            stream_position: 1,
            event_type: "activity_item.changed".to_string(),
            occurred_at: 1,
            run_id: None,
            turn_step_id: None,
            payload: "item-1".to_string(),
            schema_version: 1,
        },
        NewEvent {
            event_id: "e-thread".to_string(),
            stream: format!("thread:{THREAD_ONE}"),
            stream_position: 2,
            event_type: "thread.created".to_string(),
            occurred_at: 1,
            run_id: None,
            turn_step_id: None,
            payload: "thread".to_string(),
            schema_version: 1,
        },
        NewEvent {
            event_id: "e-item-2".to_string(),
            stream: format!("thread:{THREAD_ONE}"),
            stream_position: 3,
            event_type: "activity_item.changed".to_string(),
            occurred_at: 1,
            run_id: None,
            turn_step_id: None,
            payload: "item-2".to_string(),
            schema_version: 1,
        },
    ];
    store
        .commit(CommitRequest {
            command_id: "cmd-events".to_string(),
            target_kind: TargetKind::Thread,
            target: THREAD_ONE.to_string(),
            target_stream: format!("thread:{THREAD_ONE}"),
            command_name: "seed".to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events,
            read_model_changes: Vec::new(),
            queued_actions: Vec::new(),
        })
        .expect("commit events");
    let all = store
        .read_events(&EventFilter::default())
        .expect("all events");
    assert_eq!(all.len(), 3);
    let filtered = store
        .read_events_excluding_type(&EventFilter::default(), "activity_item.changed")
        .expect("filtered events");
    let ids: Vec<&str> = filtered
        .iter()
        .map(|event| event.event_id.as_str())
        .collect();
    assert_eq!(ids, vec!["e-thread"]);
    let excluded_positions = store
        .read_max_stream_positions("activity_item.changed")
        .expect("excluded positions");
    assert_eq!(
        excluded_positions,
        vec![StreamPosition {
            stream: format!("thread:{THREAD_ONE}"),
            stream_position: 3,
        }]
    );
}
