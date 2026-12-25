use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::test_support::SQLITE_IOERR_CODE;
use crate::{
    ActionRecord, ActionStatus, CommandStatus, CommitRequest, ErrorKind, EventFilter, NewEvent,
    ReadModelChange, Store, TargetKind,
};

const BASE_EVENT_ID: &str = "e-base";
const BASE_COMMAND_ID: &str = "cmd-base";
const BASE_ACTION_ID: &str = "a-base";
const FULL_DISK_COMMAND_ID: &str = "cmd-full-disk";
const FULL_DISK_EVENT_ID: &str = "e-full-disk";
const FULL_DISK_ACTION_ID: &str = "a-full-disk";
const IO_COMMAND_ID: &str = "cmd-io-error";
const IO_EVENT_ID: &str = "e-io-error";
const IO_ACTION_ID: &str = "a-io-error";
const THREAD_TABLE: &str = "threads";
const BASE_THREAD_KEY: &str = "t-base";
const FAILED_THREAD_KEY: &str = "t-rollback";
const THREAD_TARGET: &str = "t1";
const ACTION_KIND: &str = "start_turn";
const FULL_DISK_BODY_BYTES: usize = 64 * 1024;
const SMALL_ACTION_BODY: &str = "rkm1 1 {}";
const BASE_SEQUENCE: i64 = 1;
const RETRY_SEQUENCE: i64 = 2;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempFolder {
    path: PathBuf,
}

impl TempFolder {
    fn new(name: &str) -> Self {
        let unique = format!(
            "raktar-store-commit-fail-{name}-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        fs::create_dir_all(&path).expect("create temp folder");
        Self { path }
    }

    fn db_path(&self) -> PathBuf {
        self.path.join("state.db")
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        // Test cleanup ignores missing or busy temp folders on exit.
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn new_event(event_id: &str, stream_position: i64, payload: &str) -> NewEvent {
    NewEvent {
        event_id: event_id.to_string(),
        stream: THREAD_TARGET.to_string(),
        stream_position,
        event_type: "updated".to_string(),
        occurred_at: 1_000 + stream_position,
        run_id: None,
        turn_step_id: None,
        payload: payload.to_string(),
        schema_version: 7,
    }
}

fn new_action(action_id: &str, command_id: &str, request_body: String) -> ActionRecord {
    ActionRecord {
        action_id: action_id.to_string(),
        command_id: command_id.to_string(),
        thread_id: THREAD_TARGET.to_string(),
        kind: ACTION_KIND.to_string(),
        request_body,
        status: ActionStatus::Pending,
        attempt_count: 0,
        available_at: 1_000,
        owner: None,
        created_at: 1_000,
        updated_at: 1_000,
        completed_at: None,
        last_error: None,
    }
}

fn build_commit(
    command_id: &str,
    event_id: &str,
    stream_position: i64,
    thread_key: &str,
    action_id: &str,
    action_body: String,
) -> CommitRequest {
    CommitRequest {
        command_id: command_id.to_string(),
        target_kind: TargetKind::Thread,
        target: THREAD_TARGET.to_string(),
        target_stream: THREAD_TARGET.to_string(),
        command_name: "test.command".to_string(),
        accepted_at: 42,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: Some(format!("reply-{command_id}")),
        events: vec![new_event(event_id, stream_position, "payload")],
        read_model_changes: vec![ReadModelChange::Put {
            kind: THREAD_TABLE.to_string(),
            key: thread_key.to_string(),
            record_text: "row".to_string(),
            thread_id: None,
            place: None,
        }],
        queued_actions: vec![new_action(action_id, command_id, action_body)],
    }
}

fn seed_base(store: &mut Store) {
    let base = build_commit(
        BASE_COMMAND_ID,
        BASE_EVENT_ID,
        1,
        BASE_THREAD_KEY,
        BASE_ACTION_ID,
        SMALL_ACTION_BODY.to_string(),
    );
    let result = store.commit(base).expect("seed base commit");
    assert_eq!(result.outcome_sequence, BASE_SEQUENCE);
}

fn assert_only_base_state(store: &Store, failed_command_id: &str) {
    assert_eq!(store.latest_sequence().expect("latest"), BASE_SEQUENCE);
    let events = store.read_events(&EventFilter::default()).expect("events");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_id, BASE_EVENT_ID);
    let rows = store.read_model_rows(THREAD_TABLE).expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].key, BASE_THREAD_KEY);
    assert_eq!(
        store.projection_position().expect("position"),
        BASE_SEQUENCE
    );
    assert_eq!(
        store.command_record(failed_command_id).expect("record"),
        None
    );
    let actions = store.actions().expect("actions");
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].action_id, BASE_ACTION_ID);
}

#[test]
fn a2_b5_e7_full_disk_commit_names_cause_and_rolls_back_all_records() {
    let folder = TempFolder::new("full-disk");
    let mut store = Store::open(folder.db_path()).expect("open store");
    seed_base(&mut store);
    let previous_limit = store.cap_pages_for_test().expect("cap database pages");
    let oversized_body = "x".repeat(FULL_DISK_BODY_BYTES);
    let failing = build_commit(
        FULL_DISK_COMMAND_ID,
        FULL_DISK_EVENT_ID,
        2,
        FAILED_THREAD_KEY,
        FULL_DISK_ACTION_ID,
        oversized_body,
    );
    let error = store.commit(failing).expect_err("full disk commit fails");
    assert_eq!(error.kind(), ErrorKind::DiskFull);
    assert_eq!(error.kind().as_str(), "disk-full");
    assert!(
        error.message().contains("disk is full"),
        "unexpected message: {}",
        error.message()
    );
    assert_only_base_state(&store, FULL_DISK_COMMAND_ID);
    store
        .set_max_page_count_for_test(previous_limit)
        .expect("restore max page count");
    let retry = build_commit(
        FULL_DISK_COMMAND_ID,
        FULL_DISK_EVENT_ID,
        2,
        FAILED_THREAD_KEY,
        FULL_DISK_ACTION_ID,
        SMALL_ACTION_BODY.to_string(),
    );
    let committed = store.commit(retry).expect("retry after space returns");
    assert_eq!(committed.outcome_sequence, RETRY_SEQUENCE);
}

#[test]
fn a2_b5_e7_io_error_commit_names_cause_and_rolls_back_all_records() {
    let folder = TempFolder::new("io-error");
    let mut store = Store::open(folder.db_path()).expect("open store");
    seed_base(&mut store);
    store.fail_next_commit_with_sqlite_code(SQLITE_IOERR_CODE);
    let failing = build_commit(
        IO_COMMAND_ID,
        IO_EVENT_ID,
        2,
        FAILED_THREAD_KEY,
        IO_ACTION_ID,
        SMALL_ACTION_BODY.to_string(),
    );
    let error = store.commit(failing).expect_err("io commit fails");
    assert_eq!(error.kind(), ErrorKind::Io);
    assert_eq!(error.kind().as_str(), "io");
    assert!(
        error.message().contains("i/o error"),
        "unexpected message: {}",
        error.message()
    );
    assert_only_base_state(&store, IO_COMMAND_ID);
    let retry = build_commit(
        IO_COMMAND_ID,
        IO_EVENT_ID,
        2,
        FAILED_THREAD_KEY,
        IO_ACTION_ID,
        SMALL_ACTION_BODY.to_string(),
    );
    let committed = store.commit(retry).expect("retry after io fault clears");
    assert_eq!(committed.outcome_sequence, RETRY_SEQUENCE);
}
