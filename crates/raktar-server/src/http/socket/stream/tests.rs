use super::super::frames;
use super::super::window::{SUBSCRIPTION_WINDOW_MAX_ITEMS, WindowPush};
use super::catalog::{
    build_catalog_snapshot, catalog_snapshot_envelope, cursor_only_update_envelope,
};
use super::live::dispatch_live_event;
use super::replay::{ReplayError, build_replay};
use super::{CatalogSubscription, StreamState, SubscriptionKind};
use crate::command_task::LiveEvent;
use raktar_core::{
    LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED, THREAD_CREATED_EVENT, THREAD_DELETED_EVENT,
    THREAD_RENAMED_EVENT, THREAD_STATUS_IDLE, WORK_STYLE_NORMAL,
};
use raktar_messages::{Event, ProjectRecord, ThreadRecord, ToValue, Value, to_text};
use raktar_store::{ReadModelRow, StoredEvent};
use raktar_wire::{
    CATALOG_CHANGE_THREAD_CHANGED, CATALOG_CHANGE_THREAD_REMOVED, CATALOG_REPLAY_MAX_BYTES,
    CatalogSnapshot, Envelope, EnvelopeKind, MAX_SOCKET_FRAME_BYTES, SnapshotJoin, SnapshotJoiner,
    encode_socket, snapshot_part_from_payload,
};
use serde_json::{Value as JsonValue, json};

const NON_CATALOG_STREAM: &str = "environment:test";
const CATALOG_STREAM: &str = "thread:test";
const NON_CATALOG_TYPE: &str = "setting.display_name_set";
const BIG_TITLE_BYTES: usize = 4_500_000;
const A41_ROW_COUNT: usize = 50;
const A41_TITLE_BYTES: usize = 100 * 1024;
const A42_64_MIB_TITLE_BYTES: usize = 65 * 1024 * 1024;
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

fn catalog_live(sequence: i64) -> LiveEvent {
    LiveEvent {
        sequence,
        event: Event {
            event_sequence: 0,
            event_id: format!("event-{sequence}"),
            command_id: None,
            stream: CATALOG_STREAM.to_string(),
            stream_position: 1,
            event_type: "thread.changed".to_string(),
            occurred_at: "2027-01-01T00:00:00Z".to_string(),
            run_id: None,
            turn_step_id: None,
            payload: Value::Record(Vec::new()),
        },
    }
}

fn full_subscription(id: &str) -> CatalogSubscription {
    let mut subscription = CatalogSubscription::new(id.to_string(), 0);
    let limit = u64::try_from(SUBSCRIPTION_WINDOW_MAX_ITEMS).expect("limit");
    for cursor in 1..=limit {
        let frame = cursor_only_update_envelope(id, cursor).expect("frame");
        assert!(!matches!(
            subscription.window.push(frame),
            WindowPush::Overflow
        ));
    }
    subscription
}

fn held_subscription(id: &str) -> CatalogSubscription {
    let mut subscription = CatalogSubscription::new(id.to_string(), 0);
    let snapshot = CatalogSnapshot {
        cursor: 0,
        projects: Vec::new(),
        threads: Vec::new(),
        retired_threads: Vec::new(),
    };
    let frame = catalog_snapshot_envelope(id, &snapshot).expect("snapshot");
    subscription.first.push(frame);
    let marker = frames::marker_frame(id, frames::CATALOG_STREAM, None).expect("marker");
    subscription.first.push(marker);
    subscription
}

fn project_row(project_id: &str, title: &str, deleted_at: Option<&str>) -> ReadModelRow {
    let record = ProjectRecord {
        project_id: project_id.to_string(),
        title: title.to_string(),
        workspace_root: "/work".to_string(),
        created_at: FIXED_TIME.to_string(),
        updated_at: FIXED_TIME.to_string(),
        deleted_at: deleted_at.map(str::to_string),
    };
    ReadModelRow {
        kind: "project".to_string(),
        key: project_id.to_string(),
        record_text: to_text(&record).expect("project text"),
        thread_id: None,
        place: None,
    }
}

fn thread_row(
    thread_id: &str,
    title: &str,
    retired_at: Option<&str>,
    deleted_at: Option<&str>,
) -> ReadModelRow {
    let mut record = thread_record(thread_id, title, retired_at.is_some());
    record.retired_at = retired_at.map(str::to_string);
    record.deleted_at = deleted_at.map(str::to_string);
    ReadModelRow {
        kind: "thread".to_string(),
        key: thread_id.to_string(),
        record_text: to_text(&record).expect("thread text"),
        thread_id: None,
        place: None,
    }
}

#[test]
fn b30_b192_build_catalog_snapshot_filters_rows_and_caps_retired_threads() {
    let mut rows = vec![
        project_row("project-1", "One", None),
        project_row("project-2", "Deleted", Some(FIXED_TIME)),
        thread_row("thread-active", "Active", None, None),
        thread_row("thread-deleted", "Deleted", None, Some(FIXED_TIME)),
        thread_row(
            "thread-retired-deleted",
            "Gone",
            Some(FIXED_TIME),
            Some(FIXED_TIME),
        ),
    ];
    for index in 0..30 {
        let retired_at = format!("2027-01-01T00:00:{index:02}Z");
        rows.push(thread_row(
            &format!("thread-retired-{index:02}"),
            "Retired",
            Some(&retired_at),
            None,
        ));
    }
    let snapshot = build_catalog_snapshot(rows, 9).expect("snapshot");
    assert_eq!(snapshot.cursor, 9);
    assert_eq!(snapshot.projects.len(), 1);
    assert_eq!(snapshot.projects[0]["id"], "project-1");
    assert_eq!(snapshot.threads.len(), 1);
    assert_eq!(snapshot.threads[0]["id"], "thread-active");
    assert_eq!(snapshot.retired_threads.len(), 25);
    assert_eq!(snapshot.retired_threads[0]["id"], "thread-retired-29");
    assert_eq!(snapshot.retired_threads[24]["id"], "thread-retired-05");
}

fn a41_large_catalog_snapshot() -> CatalogSnapshot {
    let project_title = format!("project-title-{}", "p".repeat(A41_TITLE_BYTES));
    let thread_title = format!("thread-title-{}", "t".repeat(A41_TITLE_BYTES));
    let projects = (0..A41_ROW_COUNT)
        .map(|index| json!({"id": format!("project-{index}"), "title": project_title}))
        .collect();
    let threads = (0..A41_ROW_COUNT)
        .map(|index| json!({"id": format!("thread-{index}"), "title": thread_title}))
        .collect();
    CatalogSnapshot {
        cursor: 7,
        projects,
        threads,
        retired_threads: Vec::new(),
    }
}

fn join_snapshot(frames: &[Envelope]) -> JsonValue {
    let mut joiner = SnapshotJoiner::new();
    let mut joined = None;
    for frame in frames {
        let part = snapshot_part_from_payload(&frame.payload)
            .expect("part payload")
            .expect("split part");
        match joiner.accept(part).expect("accept part") {
            SnapshotJoin::Pending => {}
            SnapshotJoin::Complete(payload) => joined = Some(payload),
        }
    }
    joined.expect("joined snapshot")
}

fn split_subscription(id: &str, cursor: u64, envelope: Envelope) -> CatalogSubscription {
    let mut subscription = CatalogSubscription::new(id.to_string(), cursor);
    subscription
        .first
        .push_snapshot(envelope)
        .expect("queue snapshot");
    let marker = frames::marker_frame(id, frames::CATALOG_STREAM, None).expect("marker");
    subscription.first.push(marker);
    subscription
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
    assert!(BIG_TITLE_BYTES * events.len() > CATALOG_REPLAY_MAX_BYTES);
    assert!(matches!(
        build_replay(SubscriptionKind::Catalog, "sub", 0, &events, false),
        Err(ReplayError::SnapshotFallback)
    ));
}

#[test]
fn b30_catalog_replay_carries_stored_thread_record_and_id() {
    let active = stored_thread(
        5,
        THREAD_RENAMED_EVENT,
        &thread_record("thread-1", "First", false),
    );
    let deleted = stored_thread(
        6,
        THREAD_DELETED_EVENT,
        &thread_record("thread-1", "First", true),
    );
    let replay = build_replay(
        SubscriptionKind::Catalog,
        "sub",
        4,
        &[active, deleted],
        false,
    )
    .expect("replay");
    assert_eq!(replay.cursor, 6);
    let changed = &replay.frames[0].payload["change"];
    assert_eq!(changed["type"], CATALOG_CHANGE_THREAD_CHANGED);
    assert_eq!(changed["location"], "active");
    assert_eq!(changed["record"]["id"], "thread-1");
    assert_eq!(changed["record"]["title"], "First");
    assert!(changed.get("id").is_none());
    let removed = &replay.frames[1].payload["change"];
    assert_eq!(removed["type"], CATALOG_CHANGE_THREAD_REMOVED);
    assert_eq!(removed["location"], "retired");
    assert_eq!(removed["id"], "thread-1");
    assert!(removed.get("record").is_none());
    let active_deleted = stored_thread(
        7,
        THREAD_DELETED_EVENT,
        &thread_record("thread-2", "Gone", false),
    );
    let replay = build_replay(
        SubscriptionKind::Catalog,
        "sub",
        6,
        &[active_deleted],
        false,
    )
    .expect("replay");
    let change = &replay.frames[0].payload["change"];
    assert_eq!(change["type"], CATALOG_CHANGE_THREAD_REMOVED);
    assert_eq!(change["location"], "active");
}

#[test]
fn a37_b185_live_update_waits_after_first_frames_in_cursor_order() {
    let mut state = StreamState::new();
    state.subscriptions = vec![held_subscription("sub")];
    let (mut state, alive) = dispatch_live_event(state, catalog_live(1));
    assert!(alive);
    let frames: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0].kind, EnvelopeKind::Snapshot);
    assert_eq!(frames[1].kind, EnvelopeKind::Marker);
    assert_eq!(frames[2].kind, EnvelopeKind::Update);
    assert_eq!(frames[2].payload["cursor"], 1);
}

#[test]
fn a38_b187_first_frames_held_overflow_ends_only_that_subscription() {
    let mut state = StreamState::new();
    state.subscriptions = vec![
        held_subscription("held"),
        CatalogSubscription::new("healthy".to_string(), 1_000),
    ];
    for sequence in 1..=1_001 {
        let (next, alive) = dispatch_live_event(state, catalog_live(sequence));
        state = next;
        assert!(alive);
    }
    let frames: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
    let error = frames
        .iter()
        .find(|frame| frame.id.as_deref() == Some("held") && frame.kind == EnvelopeKind::Error)
        .expect("held error");
    assert_eq!(error.payload["tag"], "internal-error");
    assert_eq!(error.payload["retryable"], true);
    assert_eq!(error.payload["details"]["reason"], "window-full");
    assert!(
        !frames.iter().any(|frame| {
            frame.id.as_deref() == Some("held") && frame.kind != EnvelopeKind::Error
        })
    );
    assert!(frames.iter().any(|frame| {
        frame.id.as_deref() == Some("healthy")
            && frame.kind == EnvelopeKind::Update
            && frame.payload["cursor"] == 1_001
    }));

    let (mut state, alive) = dispatch_live_event(state, catalog_live(1_002));
    assert!(alive);
    let frames: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].id.as_deref(), Some("healthy"));
    assert_eq!(frames[0].payload["cursor"], 1_002);
}

#[test]
fn b7_e16_overflow_fails_only_the_full_subscription_and_keeps_the_other() {
    let mut state = StreamState::new();
    state.subscriptions = vec![
        full_subscription("full"),
        CatalogSubscription::new("healthy".to_string(), 0),
    ];
    let (mut state, alive) = dispatch_live_event(state, catalog_live(1_001));
    assert!(alive);
    let frames: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
    assert!(frames.iter().any(|frame| {
        frame.id.as_deref() == Some("healthy")
            && frame.kind == EnvelopeKind::Update
            && frame.payload["cursor"] == 1_001
    }));
    assert!(!frames.iter().any(|frame| {
        frame.id.as_deref() == Some("full")
            && frame.kind == EnvelopeKind::Update
            && frame.payload["cursor"] == 1_001
    }));
    let error = frames
        .iter()
        .find(|frame| frame.id.as_deref() == Some("full") && frame.kind == EnvelopeKind::Error)
        .expect("full subscription error");
    assert_eq!(error.name, "catalog");
    assert_eq!(error.payload["tag"], "internal-error");
    assert_eq!(error.payload["retryable"], true);
    assert_eq!(error.payload["details"]["reason"], "window-full");

    let (mut state, alive) = dispatch_live_event(state, catalog_live(1_002));
    assert!(alive);
    let frames: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].id.as_deref(), Some("healthy"));
    assert_eq!(frames[0].payload["cursor"], 1_002);
    assert_eq!(
        state.subscriptions.first().map(|sub| sub.id.as_str()),
        Some("healthy")
    );
}

#[test]
fn a23_b143_b144_b145_marker_cursor_depends_on_stream_and_replay() {
    assert_eq!(
        frames::marker_cursor(frames::CATALOG_STREAM, true, 7),
        Some(7)
    );
    assert_eq!(
        frames::marker_cursor(frames::CATALOG_STREAM, false, 7),
        None
    );
    assert_eq!(frames::marker_cursor(frames::THREAD_STREAM, true, 7), None);
    assert_eq!(frames::marker_cursor(frames::THREAD_STREAM, false, 7), None);
}

#[test]
fn a41_b192_catalog_snapshot_keeps_every_project_and_thread_after_split() {
    let snapshot = a41_large_catalog_snapshot();
    let envelope = catalog_snapshot_envelope("sub", &snapshot).expect("snapshot frame");
    let expected = serde_json::to_value(&snapshot).expect("snapshot value");
    let mut subscription = CatalogSubscription::new("sub".to_string(), snapshot.cursor);
    subscription
        .first
        .push_snapshot(envelope)
        .expect("queue snapshot");
    let mut state = StreamState::new();
    state.subscriptions.push(subscription);
    let frames: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
    assert!(frames.len() >= 2);
    for frame in &frames {
        assert_eq!(frame.kind, EnvelopeKind::Snapshot);
        assert!(encode_socket(frame).expect("part fits").len() <= MAX_SOCKET_FRAME_BYTES);
    }
    let joined = join_snapshot(&frames);
    assert_eq!(joined, expected);
    let rows = joined["projects"].as_array().expect("projects");
    assert_eq!(rows.len(), A41_ROW_COUNT);
    assert!(rows.iter().all(|row| {
        row["title"]
            .as_str()
            .is_some_and(|title| title.starts_with("project-title-"))
    }));
    let threads = joined["threads"].as_array().expect("threads");
    assert_eq!(threads.len(), A41_ROW_COUNT);
}

#[test]
fn a42_b184_b193_split_snapshot_marker_and_live_update_keep_their_order() {
    let snapshot = a41_large_catalog_snapshot();
    let envelope = catalog_snapshot_envelope("sub", &snapshot).expect("snapshot frame");
    let mut state = StreamState::new();
    state
        .subscriptions
        .push(split_subscription("sub", snapshot.cursor, envelope));
    let next_cursor = i64::try_from(snapshot.cursor + 1).expect("next cursor");
    let (mut state, alive) = dispatch_live_event(state, catalog_live(next_cursor));
    assert!(alive);
    let frames: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
    let count = snapshot_part_from_payload(&frames[0].payload)
        .expect("part payload")
        .expect("split part")
        .count;
    let count = usize::try_from(count).expect("count fits");
    assert_eq!(frames.len(), count + 2);
    assert!(
        frames[..count]
            .iter()
            .all(|frame| frame.kind == EnvelopeKind::Snapshot)
    );
    assert_eq!(
        join_snapshot(&frames[..count]),
        serde_json::to_value(&snapshot).expect("value")
    );
    assert_eq!(frames[count].kind, EnvelopeKind::Marker);
    assert_eq!(frames[count].payload, json!({}));
    assert_eq!(frames[count + 1].kind, EnvelopeKind::Update);
    assert_eq!(frames[count + 1].payload["cursor"], snapshot.cursor + 1);
}

#[test]
fn a42_b193_snapshot_above_64_mib_stays_open_and_sends_live_update() {
    let title = "x".repeat(A42_64_MIB_TITLE_BYTES);
    let payload = json!({
        "cursor": 0,
        "projects": [{"id": "project-1", "title": title}],
        "threads": [],
        "retired_threads": []
    });
    let envelope = Envelope::new(
        EnvelopeKind::Snapshot,
        Some("sub".to_string()),
        "catalog",
        payload,
    )
    .expect("snapshot envelope");
    let mut state = StreamState::new();
    state
        .subscriptions
        .push(split_subscription("sub", 0, envelope));
    let (mut state, alive) = dispatch_live_event(state, catalog_live(1));
    assert!(alive);
    let mut expected_index = 0_u32;
    let mut saw_update = false;
    while let Some(frame) = state.next_frame() {
        match frame.kind {
            EnvelopeKind::Snapshot => {
                let part = snapshot_part_from_payload(&frame.payload)
                    .expect("part payload")
                    .expect("split part");
                assert_eq!(part.index, expected_index);
                assert!(encode_socket(&frame).expect("part fits").len() <= MAX_SOCKET_FRAME_BYTES);
                expected_index += 1;
            }
            EnvelopeKind::Marker => {}
            EnvelopeKind::Update => {
                assert_eq!(frame.payload["cursor"], 1);
                saw_update = true;
            }
            other => panic!("unexpected frame kind: {other:?}"),
        }
    }
    assert!(expected_index > 64);
    assert!(saw_update);
    assert_eq!(state.subscriptions.len(), 1);
    assert_eq!(state.subscriptions[0].id, "sub");
}

#[test]
fn n1_snapshot_part_failure_ends_subscription_with_internal_error() {
    let snapshot = a41_large_catalog_snapshot();
    let envelope = catalog_snapshot_envelope("sub", &snapshot).expect("snapshot frame");
    let mut failing = split_subscription("sub", snapshot.cursor, envelope);
    failing.first.fail_next_split_part();
    let healthy = CatalogSubscription::new("healthy".to_string(), snapshot.cursor);
    let mut state = StreamState::new();
    state.subscriptions.push(failing);
    state.subscriptions.push(healthy);
    let next_cursor = i64::try_from(snapshot.cursor + 1).expect("next cursor");
    let (mut state, alive) = dispatch_live_event(state, catalog_live(next_cursor));
    assert!(alive);
    let error = state.next_frame().expect("error frame");
    assert_eq!(error.kind, EnvelopeKind::Error);
    assert_eq!(error.id.as_deref(), Some("sub"));
    assert_eq!(error.name, "catalog");
    assert_eq!(error.payload["tag"], "internal-error");
    assert_eq!(error.payload["retryable"], true);
    let update = state.next_frame().expect("healthy update");
    assert_eq!(update.kind, EnvelopeKind::Update);
    assert_eq!(update.id.as_deref(), Some("healthy"));
    assert_eq!(update.payload["cursor"], snapshot.cursor + 1);
    assert!(state.next_frame().is_none());
    assert_eq!(state.subscriptions.len(), 1);
    assert_eq!(state.subscriptions[0].id, "healthy");
}
