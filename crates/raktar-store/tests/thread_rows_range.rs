//! Range query tests for thread read model rows using the place index.

use raktar_store::{CommandStatus, CommitRequest, NewEvent, ReadModelChange, Store, TargetKind};

const THREAD_ID: &str = "thread-1";
const OTHER_THREAD_ID: &str = "thread-2";
const KIND_APPROVAL: &str = "approval_request";
const KIND_OTHER: &str = "activity_item";
const RANGE_LOWER: i64 = 200;
const RANGE_UPPER: i64 = 300;
const LIMIT_TWO: u32 = 2;
const LIMIT_TEN: u32 = 10;
const EMPTY_RANGE_LOWER: i64 = 100;
const EMPTY_RANGE_UPPER: i64 = 200;

fn temp_db(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let folder = std::env::temp_dir().join(format!("raktar-store-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("create temp folder");
    let path = folder.join("state.db");
    (folder, path)
}

fn put_row(kind: &str, key: &str, thread_id: &str, place: i64) -> ReadModelChange {
    ReadModelChange::Put {
        kind: kind.to_string(),
        key: key.to_string(),
        record_text: format!("rec-{key}"),
        thread_id: Some(thread_id.to_string()),
        place: Some(place),
    }
}

fn commit_changes(store: &mut Store, command_id: &str, changes: Vec<ReadModelChange>) -> i64 {
    store
        .commit(CommitRequest {
            command_id: command_id.to_string(),
            target_kind: TargetKind::Thread,
            target: THREAD_ID.to_string(),
            target_stream: format!("thread:{THREAD_ID}"),
            command_name: "seed".to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events: vec![NewEvent {
                event_id: format!("evt-{command_id}"),
                stream: format!("thread:{THREAD_ID}"),
                stream_position: 1,
                event_type: "seed".to_string(),
                occurred_at: 1,
                run_id: None,
                turn_step_id: None,
                payload: "rkm1 1 \"x\"".to_string(),
                schema_version: 1,
            }],
            read_model_changes: changes,
            queued_actions: Vec::new(),
        })
        .expect("commit changes")
        .outcome_sequence
}

fn row_keys(rows: &[raktar_store::ReadModelRow]) -> Vec<&str> {
    rows.iter().map(|row| row.key.as_str()).collect()
}

#[test]
fn range_snapshot_returns_half_open_descending_rows_within_limit() {
    let (folder, path) = temp_db("thread-rows-range");
    let mut store = Store::open(&path).expect("open store");
    let changes = vec![
        put_row(KIND_APPROVAL, "below", THREAD_ID, 199),
        put_row(KIND_APPROVAL, "at-lower", THREAD_ID, 200),
        put_row(KIND_APPROVAL, "mid", THREAD_ID, 250),
        put_row(KIND_APPROVAL, "below-upper", THREAD_ID, 299),
        put_row(KIND_APPROVAL, "at-upper", THREAD_ID, 300),
        put_row(KIND_APPROVAL, "other-thread", OTHER_THREAD_ID, 250),
        put_row(KIND_OTHER, "other-kind", THREAD_ID, 250),
    ];
    let position = commit_changes(&mut store, "cmd-range", changes);
    let read = |lo, hi, limit| {
        store
            .read_model_thread_rows_in_range_snapshot(KIND_APPROVAL, THREAD_ID, lo, hi, limit)
            .expect("range snapshot")
    };

    let full = read(RANGE_LOWER, RANGE_UPPER, LIMIT_TEN);
    assert_eq!(full.position, position);
    assert_eq!(row_keys(&full.rows), vec!["below-upper", "mid", "at-lower"]);

    let capped = read(RANGE_LOWER, RANGE_UPPER, LIMIT_TWO);
    assert_eq!(capped.position, position);
    assert_eq!(row_keys(&capped.rows), vec!["below-upper", "mid"]);

    let reversed = read(RANGE_UPPER, RANGE_LOWER, LIMIT_TEN);
    assert!(reversed.rows.is_empty());

    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn range_snapshot_returns_empty_when_only_older_rows_exist() {
    let (folder, path) = temp_db("thread-rows-range-empty");
    let mut store = Store::open(&path).expect("open store");
    let changes = vec![
        put_row(KIND_APPROVAL, "old-1", THREAD_ID, 10),
        put_row(KIND_APPROVAL, "old-2", THREAD_ID, 99),
    ];
    let position = commit_changes(&mut store, "cmd-range-empty", changes);

    let snapshot = store
        .read_model_thread_rows_in_range_snapshot(
            KIND_APPROVAL,
            THREAD_ID,
            EMPTY_RANGE_LOWER,
            EMPTY_RANGE_UPPER,
            LIMIT_TEN,
        )
        .expect("empty range snapshot");
    assert_eq!(snapshot.position, position);
    assert!(snapshot.rows.is_empty());

    let _ = std::fs::remove_dir_all(&folder);
}
