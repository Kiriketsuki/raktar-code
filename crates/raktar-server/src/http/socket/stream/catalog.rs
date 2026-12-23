//! Catalog subscription replay, snapshots and update frames.

use raktar_core::{
    APPROVAL_REQUEST_ENDED_EVENT, APPROVAL_REQUEST_PENDING_EVENT, PENDING_REQUEST_MARK_RECORD_KIND,
    PROJECT_CREATED_EVENT, PROJECT_RECORD_KIND, RUN_CREATED_EVENT, RUN_UPDATED_EVENT,
    THREAD_CATALOG_RECORD_KIND, THREAD_CREATED_EVENT, THREAD_DELETED_EVENT,
    THREAD_REACTIVATED_EVENT, THREAD_RECORD_KIND, THREAD_RENAMED_EVENT, THREAD_RETIRED_EVENT,
};
use raktar_messages::{Event, FromValue, ProjectRecord, ThreadRecord, from_text};
use raktar_store::{ReadModelRow, StoredEvent};
use raktar_wire::{
    CATALOG_CHANGE_THREAD_CHANGED, CatalogChange, CatalogSnapshot, CatalogUpdate, Envelope,
    EnvelopeKind,
};
use serde_json::Value as JsonValue;

use super::super::frames::{self, CATALOG_STREAM};
use super::catalog_row::{
    CatalogRowData, project_changed_change, project_row, thread_removed_change, thread_row,
};
use super::live::internal_error;
use super::replay::{Replay, ReplayError, read_replay};
use super::{
    CatalogSubscription, ERROR_EVENT_DECODE, ERROR_STORE_READ, ERROR_UPDATE_ENCODE, StreamState,
    SubscriptionKind, queue_error,
};
use crate::command_task::{CommandHandle, ENVIRONMENT_STREAM_PREFIX};
use crate::logging::COMPONENT;

const CATALOG_SNAPSHOT_KINDS: [&str; 4] = [
    PROJECT_RECORD_KIND,
    THREAD_RECORD_KIND,
    THREAD_CATALOG_RECORD_KIND,
    PENDING_REQUEST_MARK_RECORD_KIND,
];
const RETIRED_THREAD_LIMIT: usize = 25;
const RETIRED_THREAD_CUTOFF: usize = RETIRED_THREAD_LIMIT - 1;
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
    match read_replay(
        commands,
        SubscriptionKind::Catalog,
        &id,
        cursor,
        latest,
        None,
        false,
    )
    .await
    {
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
    #[cfg(feature = "test-support")]
    let snapshot_read = read_catalog_snapshot(commands, &id).await;
    #[cfg(not(feature = "test-support"))]
    let snapshot_read = read_catalog_snapshot(commands).await;
    let snapshot = match snapshot_read {
        Ok(snapshot) => snapshot,
        Err(ReplayError::Parse) => return fail_subscribe(state, &id, ERROR_EVENT_DECODE),
        Err(_) => return fail_subscribe(state, &id, ERROR_STORE_READ),
    };
    register_snapshot_subscription(state, &id, snapshot, wait_for_marker)
}

async fn read_catalog_snapshot(
    commands: &CommandHandle,
    #[cfg(feature = "test-support")] id: &str,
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
    let data = CatalogRowData::from_rows(rows)?;
    let mut projects = Vec::new();
    let mut threads = Vec::new();
    let mut retired = Vec::new();
    for record in data.project_records.values() {
        if record.deleted_at.is_none() {
            projects.push(project_row(record).record);
        }
    }
    for record in data.thread_records.values() {
        if record.deleted_at.is_some() {
            continue;
        }
        let summary = data.summary_for(&record.thread_id);
        let pending = data.pending_for(&record.thread_id);
        let row = thread_row(record, &summary, pending);
        if record.retired {
            retired.push(RetiredThreadRow {
                retired_at: record.retired_at.clone(),
                record: row.record,
            });
        } else {
            threads.push(row.record);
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
    replay: Replay,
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

pub(super) fn catalog_update_envelope(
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CatalogEventKind {
    ProjectChanged,
    ThreadChanged,
    ThreadRemoved,
    ThreadRowChanged,
}

pub(super) fn catalog_event_kind(event_type: &str) -> Option<CatalogEventKind> {
    match event_type {
        PROJECT_CREATED_EVENT => Some(CatalogEventKind::ProjectChanged),
        THREAD_CREATED_EVENT
        | THREAD_RENAMED_EVENT
        | THREAD_RETIRED_EVENT
        | THREAD_REACTIVATED_EVENT => Some(CatalogEventKind::ThreadChanged),
        THREAD_DELETED_EVENT => Some(CatalogEventKind::ThreadRemoved),
        RUN_CREATED_EVENT
        | RUN_UPDATED_EVENT
        | APPROVAL_REQUEST_PENDING_EVENT
        | APPROVAL_REQUEST_ENDED_EVENT => Some(CatalogEventKind::ThreadRowChanged),
        _ => None,
    }
}

pub(super) fn catalog_change(event: &Event) -> Result<Option<CatalogChange>, ReplayError> {
    if !is_catalog_event(&event.stream) {
        return Ok(None);
    }
    match catalog_event_kind(&event.event_type) {
        Some(CatalogEventKind::ProjectChanged) => project_change(&event.payload).map(Some),
        Some(CatalogEventKind::ThreadChanged) => thread_change(&event.payload).map(Some),
        Some(CatalogEventKind::ThreadRemoved) => thread_removed(&event.payload).map(Some),
        Some(CatalogEventKind::ThreadRowChanged) | None => Ok(None),
    }
}

fn project_change(payload: &raktar_messages::Value) -> Result<CatalogChange, ReplayError> {
    let record = ProjectRecord::from_value(payload.clone()).map_err(|_| ReplayError::Parse)?;
    Ok(project_changed_change(&record))
}

fn thread_change(payload: &raktar_messages::Value) -> Result<CatalogChange, ReplayError> {
    let record = ThreadRecord::from_value(payload.clone()).map_err(|_| ReplayError::Parse)?;
    let row = thread_row(
        &record,
        &raktar_messages::ThreadCatalogSummary::default(),
        None,
    );
    Ok(CatalogChange {
        change_type: CATALOG_CHANGE_THREAD_CHANGED.to_string(),
        location: Some(row.location),
        record: Some(row.record),
        id: None,
    })
}

fn thread_removed(payload: &raktar_messages::Value) -> Result<CatalogChange, ReplayError> {
    let record = ThreadRecord::from_value(payload.clone()).map_err(|_| ReplayError::Parse)?;
    Ok(thread_removed_change(&record))
}

fn fail_subscribe(mut state: StreamState, id: &str, message: &'static str) -> (StreamState, bool) {
    let payload = internal_error(message);
    let alive = queue_error(&mut state, Some(id.to_string()), CATALOG_STREAM, payload);
    (state, alive)
}

#[cfg(test)]
mod tests {
    use super::{build_catalog_snapshot, cursor_only_update_envelope, send_replay_and_register};
    use crate::http::socket::stream::StreamState;
    use crate::http::socket::stream::replay::Replay;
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
            thread_id: None,
            place: None,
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
        let replay = Replay {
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
