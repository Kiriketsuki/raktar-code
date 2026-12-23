//! Catalog subscription replay, snapshots and update frames.

use raktar_core::{
    PROJECT_CREATED_EVENT, PROJECT_RECORD_KIND, THREAD_CREATED_EVENT, THREAD_DELETED_EVENT,
    THREAD_RECORD_KIND, THREAD_RENAMED_EVENT, THREAD_RETIRED_EVENT,
};
use raktar_messages::{Event, FromValue, ProjectRecord, ThreadRecord, from_text};
use raktar_store::{EventFilter, ReadModelRow, StoredEvent};
use raktar_wire::{
    CATALOG_CHANGE_PROJECT_CHANGED, CATALOG_CHANGE_THREAD_CHANGED, CATALOG_CHANGE_THREAD_REMOVED,
    CATALOG_REPLAY_MAX_BYTES, CATALOG_REPLAY_MAX_EVENTS, CATALOG_ROW_ID_FIELD, CatalogChange,
    CatalogLocation, CatalogSnapshot, CatalogUpdate, Envelope, EnvelopeKind, encode_socket,
};
use serde_json::{Map, Value as JsonValue};

use super::super::frames::{self, CATALOG_STREAM};
use super::live::internal_error;
use super::{
    CatalogSubscription, ERROR_EVENT_DECODE, ERROR_STORE_READ, ERROR_UPDATE_ENCODE,
    REPLAY_COUNT_EXTRA, StreamState, queue_error,
};
use crate::command_task::{CommandHandle, ENVIRONMENT_STREAM_PREFIX};
use crate::logging::COMPONENT;

const CATALOG_SNAPSHOT_KINDS: [&str; 2] = [PROJECT_RECORD_KIND, THREAD_RECORD_KIND];
const RETIRED_THREAD_LIMIT: usize = 25;
const RETIRED_THREAD_CUTOFF: usize = RETIRED_THREAD_LIMIT - 1;

#[derive(Debug)]
pub(super) enum ReplayError {
    SnapshotFallback,
    Internal,
    Parse,
}

pub(super) struct CatalogReplay {
    pub(super) frames: Vec<Envelope>,
    pub(super) cursor: u64,
}

pub(super) async fn subscribe_catalog(
    commands: &CommandHandle,
    state: StreamState,
    id: String,
    cursor: Option<u64>,
    wait_for_marker: bool,
) -> (StreamState, bool) {
    let Some(cursor) = cursor else {
        return open_catalog_with_snapshot(commands, state, id, wait_for_marker).await;
    };
    let latest = match latest_sequence(commands).await {
        Ok(latest) => latest,
        Err(()) => return fail_subscribe(state, &id, ERROR_STORE_READ),
    };
    if cursor > latest {
        return open_catalog_with_snapshot(commands, state, id, wait_for_marker).await;
    }
    match replay_catalog(commands, &id, cursor, latest).await {
        Ok(replay) => send_replay_and_register(state, id, replay, wait_for_marker),
        Err(ReplayError::SnapshotFallback) => {
            open_catalog_with_snapshot(commands, state, id, wait_for_marker).await
        }
        Err(ReplayError::Parse) => fail_subscribe(state, &id, ERROR_EVENT_DECODE),
        Err(ReplayError::Internal) => fail_subscribe(state, &id, ERROR_STORE_READ),
    }
}

pub(super) async fn latest_sequence(commands: &CommandHandle) -> Result<u64, ()> {
    let latest = commands.latest_sequence().await.map_err(|_| ())?;
    u64::try_from(latest).map_err(|_| ())
}

async fn open_catalog_with_snapshot(
    commands: &CommandHandle,
    state: StreamState,
    id: String,
    wait_for_marker: bool,
) -> (StreamState, bool) {
    let snapshot = match read_catalog_snapshot(commands, &id).await {
        Ok(snapshot) => snapshot,
        Err(ReplayError::Parse) => return fail_subscribe(state, &id, ERROR_EVENT_DECODE),
        Err(_) => return fail_subscribe(state, &id, ERROR_STORE_READ),
    };
    register_snapshot_subscription(state, &id, snapshot, wait_for_marker)
}

async fn read_catalog_snapshot(
    commands: &CommandHandle,
    id: &str,
) -> Result<CatalogSnapshot, ReplayError> {
    #[cfg(feature = "test-support")]
    crate::test_gates::pause_catalog_snapshot(crate::test_gates::CatalogPausePoint::BeforeRead, id)
        .await;
    let stored = commands
        .store_handle()
        .read_model_rows_snapshot(&CATALOG_SNAPSHOT_KINDS)
        .await
        .map_err(|_| ReplayError::Internal)?;
    #[cfg(feature = "test-support")]
    crate::test_gates::pause_catalog_snapshot(crate::test_gates::CatalogPausePoint::AfterRead, id)
        .await;
    build_catalog_snapshot(stored.rows, stored.latest_sequence)
}

struct RetiredThreadRow {
    retired_at: Option<String>,
    record: JsonValue,
}

pub(super) fn build_catalog_snapshot(
    rows: Vec<ReadModelRow>,
    latest_sequence: i64,
) -> Result<CatalogSnapshot, ReplayError> {
    let cursor = u64::try_from(latest_sequence).map_err(|_| ReplayError::Internal)?;
    let mut projects = Vec::new();
    let mut threads = Vec::new();
    let mut retired = Vec::new();
    for row in rows {
        match row.kind.as_str() {
            PROJECT_RECORD_KIND => push_project_row(&row.record_text, &mut projects)?,
            THREAD_RECORD_KIND => {
                push_thread_row(&row.record_text, &mut threads, &mut retired)?;
            }
            _ => return Err(ReplayError::Parse),
        }
    }
    let retired_threads = newest_retired_threads(retired);
    Ok(CatalogSnapshot {
        cursor,
        projects,
        threads,
        retired_threads,
    })
}

fn push_project_row(record_text: &str, projects: &mut Vec<JsonValue>) -> Result<(), ReplayError> {
    let record: ProjectRecord = from_text(record_text).map_err(|_| ReplayError::Parse)?;
    if record.deleted_at.is_none() {
        projects.push(project_row(&record).record);
    }
    Ok(())
}

fn push_thread_row(
    record_text: &str,
    threads: &mut Vec<JsonValue>,
    retired: &mut Vec<RetiredThreadRow>,
) -> Result<(), ReplayError> {
    let record: ThreadRecord = from_text(record_text).map_err(|_| ReplayError::Parse)?;
    if record.deleted_at.is_some() {
        return Ok(());
    }
    if record.retired {
        retired.push(RetiredThreadRow {
            retired_at: record.retired_at.clone(),
            record: thread_row(&record).record,
        });
    } else {
        threads.push(thread_row(&record).record);
    }
    Ok(())
}

fn newest_retired_threads(mut retired: Vec<RetiredThreadRow>) -> Vec<JsonValue> {
    retired.sort_by(|left, right| right.retired_at.cmp(&left.retired_at));
    keep_retired_at_cutoff(&mut retired);
    retired.into_iter().map(|row| row.record).collect()
}

fn keep_retired_at_cutoff(retired: &mut Vec<RetiredThreadRow>) {
    let Some(last) = retired.get(RETIRED_THREAD_CUTOFF) else {
        return;
    };
    let cutoff = last.retired_at.clone();
    retired.retain(|row| row.retired_at.as_deref() >= cutoff.as_deref());
}

fn register_snapshot_subscription(
    mut state: StreamState,
    id: &str,
    snapshot: CatalogSnapshot,
    wait_for_marker: bool,
) -> (StreamState, bool) {
    let cursor = snapshot.cursor;
    let Some(frame) = catalog_snapshot_envelope(id, &snapshot) else {
        return fail_subscribe(state, id, ERROR_UPDATE_ENCODE);
    };
    let marker = if wait_for_marker {
        let marker_cursor = frames::marker_cursor(CATALOG_STREAM, false, cursor);
        match catalog_marker_frame(id, marker_cursor) {
            Some(frame) => Some(frame),
            None => return fail_subscribe(state, id, ERROR_UPDATE_ENCODE),
        }
    } else {
        None
    };
    let mut subscription = CatalogSubscription::new(id.to_string(), cursor);
    if subscription.first.push_snapshot(frame).is_err() {
        return fail_subscribe(state, id, ERROR_UPDATE_ENCODE);
    }
    if let Some(marker) = marker {
        subscription.first.push(marker);
    }
    state.subscriptions.push(subscription);
    (state, true)
}

pub(super) fn catalog_snapshot_envelope(id: &str, snapshot: &CatalogSnapshot) -> Option<Envelope> {
    let frame = frames::record_frame(
        EnvelopeKind::Snapshot,
        Some(id.to_string()),
        CATALOG_STREAM,
        snapshot,
    );
    if frame.is_none() {
        tracing::error!(
            component = COMPONENT,
            event = "catalog_snapshot_encode_failed",
            error_tag = "internal-error",
            message = ERROR_UPDATE_ENCODE
        );
    }
    frame
}

fn send_replay_and_register(
    mut state: StreamState,
    id: String,
    replay: CatalogReplay,
    wait_for_marker: bool,
) -> (StreamState, bool) {
    let end_cursor = replay.cursor;
    let marker_cursor =
        frames::marker_cursor(CATALOG_STREAM, !replay.frames.is_empty(), end_cursor);
    let mut subscription = CatalogSubscription::new(id.clone(), end_cursor);
    for frame in replay.frames {
        subscription.first.push(frame);
    }
    if wait_for_marker {
        let Some(frame) = catalog_marker_frame(&id, marker_cursor) else {
            return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE);
        };
        subscription.first.push(frame);
    }
    state.subscriptions.push(subscription);
    (state, true)
}

pub(super) fn catalog_marker_frame(id: &str, cursor: Option<u64>) -> Option<Envelope> {
    let frame = frames::marker_frame(id, CATALOG_STREAM, cursor);
    if frame.is_none() {
        tracing::error!(
            component = COMPONENT,
            event = "catalog_marker_encode_failed",
            error_tag = "internal-error",
            message = ERROR_UPDATE_ENCODE
        );
    }
    frame
}

async fn replay_catalog(
    commands: &CommandHandle,
    id: &str,
    cursor: u64,
    latest: u64,
) -> Result<CatalogReplay, ReplayError> {
    let start = i64::try_from(cursor).map_err(|_| ReplayError::Internal)?;
    let end = i64::try_from(latest).map_err(|_| ReplayError::Internal)?;
    let limit = u32::try_from(CATALOG_REPLAY_MAX_EVENTS.saturating_add(REPLAY_COUNT_EXTRA))
        .map_err(|_| ReplayError::Internal)?;
    let filter = EventFilter {
        start,
        end: Some(end),
        stream: None,
        event_type: None,
        command_id: None,
        limit: Some(limit),
    };
    let events = commands
        .read_events(filter)
        .await
        .map_err(|_| ReplayError::Internal)?;
    if events.len() > CATALOG_REPLAY_MAX_EVENTS {
        return Err(ReplayError::SnapshotFallback);
    }
    build_catalog_replay(id, cursor, &events)
}

pub(super) fn build_catalog_replay(
    id: &str,
    cursor: u64,
    events: &[StoredEvent],
) -> Result<CatalogReplay, ReplayError> {
    let mut frames = Vec::with_capacity(events.len());
    let mut total_bytes = 0_usize;
    let mut last_cursor = cursor;
    for stored in events {
        let event_cursor = u64::try_from(stored.seq).map_err(|_| ReplayError::Internal)?;
        let frame = stored_update_envelope(id, stored, event_cursor)?;
        let bytes = encode_socket(&frame)
            .map_err(|_| ReplayError::Internal)?
            .len();
        total_bytes = total_bytes
            .checked_add(bytes)
            .ok_or(ReplayError::SnapshotFallback)?;
        if total_bytes > CATALOG_REPLAY_MAX_BYTES {
            return Err(ReplayError::SnapshotFallback);
        }
        frames.push(frame);
        last_cursor = event_cursor;
    }
    Ok(CatalogReplay {
        frames,
        cursor: last_cursor,
    })
}

pub(super) fn stored_update_envelope(
    id: &str,
    stored: &StoredEvent,
    cursor: u64,
) -> Result<Envelope, ReplayError> {
    if !is_catalog_event(&stored.stream) || catalog_event_kind(&stored.event_type).is_none() {
        return cursor_only_update_envelope(id, cursor);
    }
    let event: Event = from_text(&stored.payload).map_err(|_| ReplayError::Parse)?;
    live_update_envelope(id, cursor, &event)
}

pub(super) fn is_catalog_event(stream: &str) -> bool {
    !stream.starts_with(ENVIRONMENT_STREAM_PREFIX)
}

pub(super) fn cursor_only_update_envelope(id: &str, cursor: u64) -> Result<Envelope, ReplayError> {
    catalog_update_envelope(id, cursor, None)
}

pub(super) fn catalog_change_envelope(
    id: &str,
    cursor: u64,
    event: &Event,
) -> Result<Envelope, ReplayError> {
    catalog_update_envelope(id, cursor, catalog_change(event)?)
}

pub(super) fn live_update_envelope(
    id: &str,
    cursor: u64,
    event: &Event,
) -> Result<Envelope, ReplayError> {
    catalog_change_envelope(id, cursor, event)
}

fn catalog_update_envelope(
    id: &str,
    cursor: u64,
    change: Option<CatalogChange>,
) -> Result<Envelope, ReplayError> {
    let update = CatalogUpdate { cursor, change };
    frames::record_frame(
        EnvelopeKind::Update,
        Some(id.to_string()),
        CATALOG_STREAM,
        &update,
    )
    .ok_or(ReplayError::Internal)
}

enum CatalogEventKind {
    ProjectChanged,
    ThreadChanged,
    ThreadRemoved,
}

fn catalog_event_kind(event_type: &str) -> Option<CatalogEventKind> {
    match event_type {
        PROJECT_CREATED_EVENT => Some(CatalogEventKind::ProjectChanged),
        THREAD_CREATED_EVENT | THREAD_RENAMED_EVENT | THREAD_RETIRED_EVENT => {
            Some(CatalogEventKind::ThreadChanged)
        }
        THREAD_DELETED_EVENT => Some(CatalogEventKind::ThreadRemoved),
        _ => None,
    }
}

fn catalog_change(event: &Event) -> Result<Option<CatalogChange>, ReplayError> {
    if !is_catalog_event(&event.stream) {
        return Ok(None);
    }
    match catalog_event_kind(&event.event_type) {
        Some(CatalogEventKind::ProjectChanged) => project_change(&event.payload).map(Some),
        Some(CatalogEventKind::ThreadChanged) => thread_change(&event.payload).map(Some),
        Some(CatalogEventKind::ThreadRemoved) => thread_removed(&event.payload).map(Some),
        None => Ok(None),
    }
}

struct CatalogRow {
    record: JsonValue,
    location: CatalogLocation,
}

fn project_change(payload: &raktar_messages::Value) -> Result<CatalogChange, ReplayError> {
    let record = ProjectRecord::from_value(payload.clone()).map_err(|_| ReplayError::Parse)?;
    let row = project_row(&record);
    Ok(CatalogChange {
        change_type: CATALOG_CHANGE_PROJECT_CHANGED.to_string(),
        location: Some(row.location),
        record: Some(row.record),
        id: None,
    })
}

fn thread_change(payload: &raktar_messages::Value) -> Result<CatalogChange, ReplayError> {
    let record = ThreadRecord::from_value(payload.clone()).map_err(|_| ReplayError::Parse)?;
    let row = thread_row(&record);
    Ok(CatalogChange {
        change_type: CATALOG_CHANGE_THREAD_CHANGED.to_string(),
        location: Some(row.location),
        record: Some(row.record),
        id: None,
    })
}

fn thread_removed(payload: &raktar_messages::Value) -> Result<CatalogChange, ReplayError> {
    let record = ThreadRecord::from_value(payload.clone()).map_err(|_| ReplayError::Parse)?;
    Ok(CatalogChange {
        change_type: CATALOG_CHANGE_THREAD_REMOVED.to_string(),
        location: Some(thread_location(&record)),
        record: None,
        id: Some(record.thread_id),
    })
}

fn project_row(record: &ProjectRecord) -> CatalogRow {
    let mut map = Map::new();
    insert_text(&mut map, CATALOG_ROW_ID_FIELD, &record.project_id);
    insert_text(&mut map, "title", &record.title);
    insert_text(&mut map, "workspace_root", &record.workspace_root);
    insert_text(&mut map, "created_at", &record.created_at);
    insert_text(&mut map, "updated_at", &record.updated_at);
    insert_optional_text(&mut map, "deleted_at", &record.deleted_at);
    CatalogRow {
        record: JsonValue::Object(map),
        location: CatalogLocation::Active,
    }
}

fn thread_row(record: &ThreadRecord) -> CatalogRow {
    let mut map = Map::new();
    insert_text(&mut map, CATALOG_ROW_ID_FIELD, &record.thread_id);
    insert_text(&mut map, "project_id", &record.project_id);
    insert_text(&mut map, "title", &record.title);
    insert_text(&mut map, "status", &record.status);
    insert_text(&mut map, "provider", &record.provider);
    insert_text(&mut map, "model", &record.model);
    insert_text(&mut map, "permission_mode", &record.permission_mode);
    insert_text(&mut map, "work_style", &record.work_style);
    map.insert("retired".to_string(), JsonValue::Bool(record.retired));
    insert_optional_text(&mut map, "retired_at", &record.retired_at);
    insert_text(&mut map, "created_at", &record.created_at);
    insert_text(&mut map, "updated_at", &record.updated_at);
    insert_optional_text(&mut map, "deleted_at", &record.deleted_at);
    CatalogRow {
        record: JsonValue::Object(map),
        location: thread_location(record),
    }
}

fn thread_location(record: &ThreadRecord) -> CatalogLocation {
    if record.retired {
        CatalogLocation::Retired
    } else {
        CatalogLocation::Active
    }
}

fn insert_text(map: &mut Map<String, JsonValue>, key: &str, value: &str) {
    map.insert(key.to_string(), JsonValue::String(value.to_string()));
}

fn insert_optional_text(map: &mut Map<String, JsonValue>, key: &str, value: &Option<String>) {
    if let Some(text) = value {
        insert_text(map, key, text);
    }
}

fn fail_subscribe(mut state: StreamState, id: &str, message: &'static str) -> (StreamState, bool) {
    let payload = internal_error(message);
    let alive = queue_error(&mut state, Some(id.to_string()), CATALOG_STREAM, payload);
    (state, alive)
}

#[cfg(test)]
mod tests {
    use super::{
        CatalogReplay, build_catalog_snapshot, cursor_only_update_envelope,
        send_replay_and_register,
    };
    use crate::http::socket::stream::StreamState;
    use raktar_messages::{ThreadRecord, to_text};
    use raktar_store::ReadModelRow;
    use raktar_wire::{CATALOG_REPLAY_MAX_EVENTS, EnvelopeKind};

    fn retired_row(thread_id: &str, retired_at: &str) -> ReadModelRow {
        let record = ThreadRecord {
            thread_id: thread_id.to_string(),
            project_id: "project-1".to_string(),
            title: "Retired".to_string(),
            status: raktar_core::THREAD_STATUS_IDLE.to_string(),
            provider: raktar_core::LOCAL_PROVIDER_ID.to_string(),
            model: "default".to_string(),
            permission_mode: raktar_core::PERMISSION_MODE_UNRESTRICTED.to_string(),
            work_style: raktar_core::WORK_STYLE_NORMAL.to_string(),
            retired: true,
            retired_at: Some(retired_at.to_string()),
            created_at: "2027-01-01T00:00:00Z".to_string(),
            updated_at: "2027-01-01T00:00:00Z".to_string(),
            deleted_at: None,
        };
        ReadModelRow {
            kind: "thread".to_string(),
            key: thread_id.to_string(),
            record_text: to_text(&record).expect("thread text"),
        }
    }

    #[test]
    fn b209_retired_thread_tie_at_the_cutoff_stays_in_the_snapshot() {
        let mut rows = Vec::new();
        for index in 0..24 {
            let retired_at = format!("2027-01-01T00:00:{:02}Z", 30 + index);
            rows.push(retired_row(
                &format!("thread-newer-{index:02}"),
                &retired_at,
            ));
        }
        for index in 0..3 {
            rows.push(retired_row(
                &format!("thread-tie-{index}"),
                "2027-01-01T00:00:10Z",
            ));
        }
        rows.push(retired_row("thread-older", "2027-01-01T00:00:05Z"));
        let snapshot = build_catalog_snapshot(rows, 1).expect("snapshot");
        assert!(snapshot.threads.is_empty());
        assert_eq!(snapshot.retired_threads.len(), 27);
        let ids: Vec<&str> = snapshot
            .retired_threads
            .iter()
            .filter_map(|row| row["id"].as_str())
            .collect();
        let ties = ids
            .iter()
            .filter(|id| id.starts_with("thread-tie-"))
            .count();
        assert_eq!(ties, 3);
        assert!(!ids.contains(&"thread-older"));
    }

    #[test]
    fn a36_b183_b184_catalog_replay_at_bound_with_marker_fits() {
        let limit = u64::try_from(CATALOG_REPLAY_MAX_EVENTS).expect("limit");
        let mut frames = Vec::new();
        for cursor in 1..=limit {
            frames.push(cursor_only_update_envelope("sub", cursor).expect("frame"));
        }
        let replay = CatalogReplay {
            frames,
            cursor: limit,
        };
        let (mut state, alive) =
            send_replay_and_register(StreamState::new(), "sub".to_string(), replay, true);
        assert!(alive);
        let drained: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
        let updates = CATALOG_REPLAY_MAX_EVENTS;
        assert_eq!(drained.len(), updates + 1);
        assert!(
            drained[..updates]
                .iter()
                .all(|frame| frame.kind == EnvelopeKind::Update)
        );
        assert_eq!(drained[updates - 1].payload["cursor"], limit);
        let marker = &drained[updates];
        assert_eq!(marker.kind, EnvelopeKind::Marker);
        assert_eq!(marker.id.as_deref(), Some("sub"));
        assert_eq!(marker.payload["cursor"], limit);
    }
}
