use super::SubscriptionKind;
use super::catalog_row::{CatalogRowData, build_catalog_replay};
use super::replay::{ReplayError, build_replay};
use raktar_core::{
    LOCAL_PROVIDER_ID, PENDING_REQUEST_MARK_RECORD_KIND, PERMISSION_MODE_UNRESTRICTED,
    THREAD_CATALOG_RECORD_KIND, THREAD_CREATED_EVENT, THREAD_DELETED_EVENT, THREAD_RENAMED_EVENT,
    THREAD_STATUS_IDLE, WORK_STYLE_NORMAL,
};
use raktar_messages::{
    Event, PendingRequestSummary, PresentedRunSummary, ThreadCatalogSummary, ThreadRecord, ToValue,
    to_text,
};
use raktar_store::{ReadModelRow, StoredEvent};
use raktar_wire::{
    CATALOG_CHANGE_THREAD_CHANGED, CATALOG_CHANGE_THREAD_REMOVED, CATALOG_REPLAY_MAX_BYTES,
    Envelope, EnvelopeKind,
};
use serde_json::json;

const NON_CATALOG_STREAM: &str = "environment:test";
const NON_CATALOG_TYPE: &str = "setting.display_name_set";
const BIG_TITLE_BYTES: usize = 4_500_000;
const FIXED_TIME: &str = "2027-01-15T08:00:00Z";

fn stored(seq: i64, stream: &str, event_type: String) -> StoredEvent {
    StoredEvent {
        seq,
        event_id: format!("event-{seq}"),
        command_id: None,
        stream: stream.to_string(),
        stream_position: 1,
        event_type,
        occurred_at: 0,
        run_id: None,
        turn_step_id: None,
        payload: String::new(),
        schema_version: 1,
    }
}

fn thread_record(thread_id: &str, title: &str, retired: bool) -> ThreadRecord {
    ThreadRecord {
        thread_id: thread_id.to_string(),
        project_id: "project-1".to_string(),
        title: title.to_string(),
        status: THREAD_STATUS_IDLE.to_string(),
        provider: LOCAL_PROVIDER_ID.to_string(),
        model: "default".to_string(),
        permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: WORK_STYLE_NORMAL.to_string(),
        retired,
        retired_at: retired.then(|| FIXED_TIME.to_string()),
        created_at: FIXED_TIME.to_string(),
        updated_at: FIXED_TIME.to_string(),
        last_visited_at: None,
        deleted_at: None,
    }
}

fn stored_thread(seq: i64, event_type: &str, record: &ThreadRecord) -> StoredEvent {
    let event = Event {
        event_sequence: 0,
        event_id: format!("event-{seq}"),
        command_id: None,
        stream: format!("thread:{}", record.thread_id),
        stream_position: 1,
        event_type: event_type.to_string(),
        occurred_at: FIXED_TIME.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: record.to_value(),
    };
    StoredEvent {
        seq,
        event_id: event.event_id.clone(),
        command_id: None,
        stream: event.stream.clone(),
        stream_position: 1,
        event_type: event.event_type.clone(),
        occurred_at: 0,
        run_id: None,
        turn_step_id: None,
        payload: to_text(&event).expect("event text"),
        schema_version: 1,
    }
}

fn thread_model_row(record: &ThreadRecord) -> ReadModelRow {
    ReadModelRow {
        kind: "thread".to_string(),
        key: record.thread_id.clone(),
        record_text: to_text(record).expect("thread text"),
        thread_id: None,
        place: None,
    }
}

fn thread_summary_row(thread_id: &str, summary: &ThreadCatalogSummary) -> ReadModelRow {
    ReadModelRow {
        kind: THREAD_CATALOG_RECORD_KIND.to_string(),
        key: thread_id.to_string(),
        record_text: to_text(summary).expect("summary text"),
        thread_id: Some(thread_id.to_string()),
        place: Some(0),
    }
}

fn pending_request_row(thread_id: &str, summary: &PendingRequestSummary) -> ReadModelRow {
    ReadModelRow {
        kind: PENDING_REQUEST_MARK_RECORD_KIND.to_string(),
        key: thread_id.to_string(),
        record_text: to_text(summary).expect("mark text"),
        thread_id: Some(thread_id.to_string()),
        place: Some(0),
    }
}

fn replay_catalog_rows(rows: Vec<ReadModelRow>) -> CatalogRowData {
    CatalogRowData::from_rows(rows).expect("row data")
}

fn replay_with_row(cursor: u64, event: StoredEvent, rows: CatalogRowData) -> Envelope {
    build_catalog_replay("sub", cursor, &[event], &rows)
        .expect("replay")
        .frames
        .into_iter()
        .next()
        .expect("frame")
}

fn active_thread_summary() -> ThreadCatalogSummary {
    ThreadCatalogSummary {
        last_person_message_at: Some(FIXED_TIME.to_string()),
        presented_run: Some(PresentedRunSummary {
            run_id: "run-1".to_string(),
            status: "running".to_string(),
            requested_at: FIXED_TIME.to_string(),
            started_at: Some(FIXED_TIME.to_string()),
            completed_at: None,
        }),
        revived_at: Some(FIXED_TIME.to_string()),
    }
}

fn active_thread_mark() -> PendingRequestSummary {
    PendingRequestSummary {
        request_id: "request-1".to_string(),
        kind: "command".to_string(),
        created_at: FIXED_TIME.to_string(),
    }
}

#[test]
fn non_catalog_event_replays_as_a_cursor_only_update() {
    let events = [stored(4, NON_CATALOG_STREAM, NON_CATALOG_TYPE.to_string())];
    let replay = build_replay(SubscriptionKind::Catalog, "sub", 3, &events, false).expect("replay");
    assert_eq!(replay.cursor, 4);
    assert_eq!(replay.frames.len(), 1);
    let frame = &replay.frames[0];
    assert_eq!(frame.kind, EnvelopeKind::Update);
    assert_eq!(frame.payload, json!({"cursor": 4}));
}

#[test]
fn catalog_replay_over_the_byte_bound_falls_back_to_a_snapshot() {
    let big_title = "a".repeat(BIG_TITLE_BYTES);
    let record = thread_record("thread-big", &big_title, false);
    let events = [
        stored_thread(1, THREAD_CREATED_EVENT, &record),
        stored_thread(2, THREAD_CREATED_EVENT, &record),
    ];
    let rows = CatalogRowData::from_rows(vec![thread_model_row(&record)]).expect("row data");
    assert!(BIG_TITLE_BYTES * events.len() > CATALOG_REPLAY_MAX_BYTES);
    assert!(matches!(
        build_catalog_replay("sub", 0, &events, &rows),
        Err(ReplayError::SnapshotFallback)
    ));
}

#[test]
fn b30_catalog_replay_carries_stored_thread_record_and_id() {
    let active_record = thread_record("thread-1", "First", false);
    let active_event = stored_thread(5, THREAD_RENAMED_EVENT, &active_record);
    let rows = replay_catalog_rows(vec![
        thread_model_row(&active_record),
        thread_summary_row("thread-1", &active_thread_summary()),
        pending_request_row("thread-1", &active_thread_mark()),
    ]);
    let changed_frame = replay_with_row(4, active_event, rows);
    assert_eq!(changed_frame.payload["cursor"], 5);
    let changed = &changed_frame.payload["change"];
    assert_eq!(changed["type"], CATALOG_CHANGE_THREAD_CHANGED);
    assert_eq!(changed["location"], "active");
    assert_eq!(changed["record"]["id"], "thread-1");
    assert_eq!(changed["record"]["title"], "First");
    assert_eq!(changed["record"]["last_person_message_at"], FIXED_TIME);
    assert_eq!(changed["record"]["presented_run"]["run_id"], "run-1");
    assert_eq!(
        changed["record"]["pending_request"]["request_id"],
        "request-1"
    );
    assert_eq!(changed["record"]["revived_at"], FIXED_TIME);
    assert!(changed.get("id").is_none());
    assert_removed_replay("retired", true, 6, "thread-1");
    assert_removed_replay("active", false, 7, "thread-2");
}

fn assert_removed_replay(location: &str, retired: bool, seq: i64, thread_id: &str) {
    let mut record = thread_record(thread_id, "Gone", retired);
    record.deleted_at = Some(FIXED_TIME.to_string());
    let rows = replay_catalog_rows(vec![thread_model_row(&record)]);
    let cursor = u64::try_from(seq - 1).expect("cursor");
    let frame = replay_with_row(
        cursor,
        stored_thread(seq, THREAD_DELETED_EVENT, &record),
        rows,
    );
    assert_eq!(frame.payload["cursor"], seq);
    let change = &frame.payload["change"];
    assert_eq!(change["type"], CATALOG_CHANGE_THREAD_REMOVED);
    assert_eq!(change["location"], location);
    assert_eq!(change["id"], thread_id);
    assert!(change.get("record").is_none());
}
