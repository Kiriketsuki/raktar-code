//! Catalog row records read from the projection and the shared thread row builder.

use std::collections::BTreeMap;

use raktar_core::{
    APPROVAL_REQUEST_ENDED_EVENT, APPROVAL_REQUEST_PENDING_EVENT, PENDING_REQUEST_MARK_RECORD_KIND,
    PROJECT_RECORD_KIND, RUN_CREATED_EVENT, RUN_UPDATED_EVENT, THREAD_CATALOG_RECORD_KIND,
    THREAD_RECORD_KIND, THREAD_STREAM_PREFIX, read_pending_request_mark,
    read_thread_catalog_summary,
};
use raktar_messages::{
    FromValue, PendingRequestSummary, PresentedRunSummary, ProjectRecord, RunRecord,
    ThreadCatalogSummary, ThreadRecord, from_text,
};
use raktar_store::{ReadModelRow, StoredEvent};
use raktar_wire::{
    CATALOG_CHANGE_PROJECT_CHANGED, CATALOG_CHANGE_THREAD_CHANGED, CATALOG_CHANGE_THREAD_REMOVED,
    CATALOG_ROW_ID_FIELD, CatalogChange, CatalogLocation, Envelope, encode_socket,
};
use serde_json::{Map, Value as JsonValue};

use super::catalog::{
    CatalogEventKind, catalog_change, catalog_event_kind, catalog_update_envelope,
    cursor_only_update_envelope,
};
use super::replay::{Replay, ReplayError, read_events_for_replay, replay_limits};
use crate::command_task::{CatalogRowRef, CommandHandle};

pub(super) const CATALOG_ROW_KINDS: [&str; 4] = [
    PROJECT_RECORD_KIND,
    THREAD_RECORD_KIND,
    THREAD_CATALOG_RECORD_KIND,
    PENDING_REQUEST_MARK_RECORD_KIND,
];
const THREAD_ROW_PARTS: [(&str, Option<u32>); 2] = [
    (THREAD_CATALOG_RECORD_KIND, Some(1)),
    (PENDING_REQUEST_MARK_RECORD_KIND, Some(1)),
];
const FIELD_TITLE: &str = "title";
const FIELD_WORKSPACE_ROOT: &str = "workspace_root";
const FIELD_CREATED_AT: &str = "created_at";
const FIELD_UPDATED_AT: &str = "updated_at";
const FIELD_DELETED_AT: &str = "deleted_at";
const FIELD_PROJECT_ID: &str = "project_id";
const FIELD_STATUS: &str = "status";
const FIELD_PROVIDER: &str = "provider";
const FIELD_MODEL: &str = "model";
const FIELD_PERMISSION_MODE: &str = "permission_mode";
const FIELD_WORK_STYLE: &str = "work_style";
const FIELD_RETIRED: &str = "retired";
const FIELD_RETIRED_AT: &str = "retired_at";
const FIELD_LAST_PERSON_MESSAGE_AT: &str = "last_person_message_at";
const FIELD_PRESENTED_RUN: &str = "presented_run";
const FIELD_PENDING_REQUEST: &str = "pending_request";
const FIELD_REVIVED_AT: &str = "revived_at";
const FIELD_RUN_ID: &str = "run_id";
const FIELD_REQUESTED_AT: &str = "requested_at";
const FIELD_STARTED_AT: &str = "started_at";
const FIELD_COMPLETED_AT: &str = "completed_at";
const FIELD_REQUEST_ID: &str = "request_id";
const FIELD_KIND: &str = "kind";

pub(super) struct CatalogRow {
    pub(super) record: JsonValue,
    pub(super) location: CatalogLocation,
}

pub(super) struct CatalogRowData {
    pub(super) project_records: BTreeMap<String, ProjectRecord>,
    pub(super) thread_records: BTreeMap<String, ThreadRecord>,
    summaries: BTreeMap<String, ThreadCatalogSummary>,
    pending_requests: BTreeMap<String, PendingRequestSummary>,
}

impl CatalogRowData {
    pub(super) fn from_rows(rows: Vec<ReadModelRow>) -> Result<Self, ReplayError> {
        let mut data = Self {
            project_records: BTreeMap::new(),
            thread_records: BTreeMap::new(),
            summaries: BTreeMap::new(),
            pending_requests: BTreeMap::new(),
        };
        for row in rows {
            match row.kind.as_str() {
                PROJECT_RECORD_KIND => {
                    let record: ProjectRecord =
                        from_text(&row.record_text).map_err(|_| ReplayError::Parse)?;
                    data.project_records.insert(row.key, record);
                }
                THREAD_RECORD_KIND => {
                    let record: ThreadRecord =
                        from_text(&row.record_text).map_err(|_| ReplayError::Parse)?;
                    data.thread_records.insert(row.key, record);
                }
                THREAD_CATALOG_RECORD_KIND => {
                    let summary = read_thread_catalog_summary(&row.record_text)
                        .map_err(|_| ReplayError::Parse)?;
                    data.summaries.insert(row.key, summary);
                }
                PENDING_REQUEST_MARK_RECORD_KIND => {
                    let summary = read_pending_request_mark(&row.record_text)
                        .map_err(|_| ReplayError::Parse)?;
                    data.pending_requests.insert(row.key, summary);
                }
                _ => return Err(ReplayError::Parse),
            }
        }
        Ok(data)
    }

    pub(super) fn summary_for(&self, thread_id: &str) -> ThreadCatalogSummary {
        self.summaries.get(thread_id).cloned().unwrap_or_default()
    }

    pub(super) fn pending_for(&self, thread_id: &str) -> Option<&PendingRequestSummary> {
        self.pending_requests.get(thread_id)
    }

    fn project_change(&self, project_id: &str) -> Option<CatalogChange> {
        let record = self.project_records.get(project_id)?;
        Some(project_changed_change(record))
    }

    fn thread_change(&self, thread_id: &str) -> Result<Option<CatalogChange>, ReplayError> {
        let Some(record) = self.thread_records.get(thread_id) else {
            return Ok(None);
        };
        if record.deleted_at.is_some() {
            return Ok(Some(thread_removed_change(record)));
        }
        let summary = self.summary_for(thread_id);
        let pending = self.pending_for(thread_id);
        let row = thread_row(record, &summary, pending);
        Ok(Some(CatalogChange {
            change_type: CATALOG_CHANGE_THREAD_CHANGED.to_string(),
            location: Some(row.location),
            record: Some(row.record),
            id: None,
        }))
    }
}

pub(super) async fn read_catalog_rows(
    commands: &CommandHandle,
) -> Result<CatalogRowData, ReplayError> {
    let snapshot = commands
        .store_handle()
        .read_model_rows_snapshot(&CATALOG_ROW_KINDS)
        .await
        .map_err(|_| ReplayError::Internal)?;
    CatalogRowData::from_rows(snapshot.rows)
}

pub(super) async fn resolve_live_changes(
    commands: &CommandHandle,
    refs: &[CatalogRowRef],
) -> Result<Vec<CatalogChange>, ReplayError> {
    let mut changes = Vec::with_capacity(refs.len());
    for row_ref in refs {
        match row_ref {
            CatalogRowRef::Project(project_id) => {
                let snapshot = commands
                    .store_handle()
                    .read_model_row_snapshot(PROJECT_RECORD_KIND, project_id)
                    .await
                    .map_err(|_| ReplayError::Internal)?;
                let Some(row) = snapshot.row else {
                    continue;
                };
                let record: ProjectRecord =
                    from_text(&row.record_text).map_err(|_| ReplayError::Parse)?;
                changes.push(project_changed_change(&record));
            }
            CatalogRowRef::Thread(thread_id) => {
                let snapshot = commands
                    .store_handle()
                    .read_model_thread_snapshot(
                        THREAD_RECORD_KIND,
                        thread_id,
                        thread_id,
                        &THREAD_ROW_PARTS,
                    )
                    .await
                    .map_err(|_| ReplayError::Internal)?;
                let Some(row) = snapshot.row else {
                    continue;
                };
                if let Some(change) = thread_change_from_parts(&row, &snapshot.parts)? {
                    changes.push(change);
                }
            }
        }
    }
    Ok(changes)
}

fn thread_change_from_parts(
    row: &ReadModelRow,
    parts: &[ReadModelRow],
) -> Result<Option<CatalogChange>, ReplayError> {
    let record: ThreadRecord = from_text(&row.record_text).map_err(|_| ReplayError::Parse)?;
    if record.deleted_at.is_some() {
        return Ok(Some(thread_removed_change(&record)));
    }
    let mut summary = ThreadCatalogSummary::default();
    let mut pending = None;
    for part in parts {
        match part.kind.as_str() {
            THREAD_CATALOG_RECORD_KIND => {
                summary = read_thread_catalog_summary(&part.record_text)
                    .map_err(|_| ReplayError::Parse)?;
            }
            PENDING_REQUEST_MARK_RECORD_KIND => {
                pending = Some(
                    read_pending_request_mark(&part.record_text).map_err(|_| ReplayError::Parse)?,
                );
            }
            _ => {}
        }
    }
    let row = thread_row(&record, &summary, pending.as_ref());
    Ok(Some(CatalogChange {
        change_type: CATALOG_CHANGE_THREAD_CHANGED.to_string(),
        location: Some(row.location),
        record: Some(row.record),
        id: None,
    }))
}

pub(super) fn project_row(record: &ProjectRecord) -> CatalogRow {
    let mut map = Map::new();
    insert_text(&mut map, CATALOG_ROW_ID_FIELD, &record.project_id);
    insert_text(&mut map, FIELD_TITLE, &record.title);
    insert_text(&mut map, FIELD_WORKSPACE_ROOT, &record.workspace_root);
    insert_text(&mut map, FIELD_CREATED_AT, &record.created_at);
    insert_text(&mut map, FIELD_UPDATED_AT, &record.updated_at);
    insert_optional_text(&mut map, FIELD_DELETED_AT, &record.deleted_at);
    CatalogRow {
        record: JsonValue::Object(map),
        location: CatalogLocation::Active,
    }
}

pub(super) fn thread_row(
    record: &ThreadRecord,
    summary: &ThreadCatalogSummary,
    pending: Option<&PendingRequestSummary>,
) -> CatalogRow {
    let mut map = Map::new();
    insert_text(&mut map, CATALOG_ROW_ID_FIELD, &record.thread_id);
    insert_text(&mut map, FIELD_PROJECT_ID, &record.project_id);
    insert_text(&mut map, FIELD_TITLE, &record.title);
    insert_text(&mut map, FIELD_STATUS, &record.status);
    insert_text(&mut map, FIELD_PROVIDER, &record.provider);
    insert_text(&mut map, FIELD_MODEL, &record.model);
    insert_text(&mut map, FIELD_PERMISSION_MODE, &record.permission_mode);
    insert_text(&mut map, FIELD_WORK_STYLE, &record.work_style);
    map.insert(FIELD_RETIRED.to_string(), JsonValue::Bool(record.retired));
    insert_optional_text(&mut map, FIELD_RETIRED_AT, &record.retired_at);
    insert_text(&mut map, FIELD_CREATED_AT, &record.created_at);
    insert_text(&mut map, FIELD_UPDATED_AT, &record.updated_at);
    insert_optional_text(&mut map, FIELD_DELETED_AT, &record.deleted_at);
    insert_optional_text(
        &mut map,
        FIELD_LAST_PERSON_MESSAGE_AT,
        &summary.last_person_message_at,
    );
    map.insert(
        FIELD_PRESENTED_RUN.to_string(),
        presented_run_json(summary.presented_run.as_ref()),
    );
    map.insert(
        FIELD_PENDING_REQUEST.to_string(),
        pending_request_json(pending),
    );
    insert_optional_text(&mut map, FIELD_REVIVED_AT, &summary.revived_at);
    CatalogRow {
        record: JsonValue::Object(map),
        location: thread_location(record),
    }
}

fn presented_run_json(run: Option<&PresentedRunSummary>) -> JsonValue {
    let Some(run) = run else {
        return JsonValue::Null;
    };
    let mut map = Map::new();
    insert_text(&mut map, FIELD_RUN_ID, &run.run_id);
    insert_text(&mut map, FIELD_STATUS, &run.status);
    insert_text(&mut map, FIELD_REQUESTED_AT, &run.requested_at);
    insert_nullable_text(&mut map, FIELD_STARTED_AT, &run.started_at);
    insert_nullable_text(&mut map, FIELD_COMPLETED_AT, &run.completed_at);
    JsonValue::Object(map)
}

fn pending_request_json(summary: Option<&PendingRequestSummary>) -> JsonValue {
    let Some(summary) = summary else {
        return JsonValue::Null;
    };
    let mut map = Map::new();
    insert_text(&mut map, FIELD_REQUEST_ID, &summary.request_id);
    insert_text(&mut map, FIELD_KIND, &summary.kind);
    insert_text(&mut map, FIELD_CREATED_AT, &summary.created_at);
    JsonValue::Object(map)
}

pub(super) fn project_changed_change(record: &ProjectRecord) -> CatalogChange {
    let row = project_row(record);
    CatalogChange {
        change_type: CATALOG_CHANGE_PROJECT_CHANGED.to_string(),
        location: Some(row.location),
        record: Some(row.record),
        id: None,
    }
}

pub(super) fn thread_removed_change(record: &ThreadRecord) -> CatalogChange {
    CatalogChange {
        change_type: CATALOG_CHANGE_THREAD_REMOVED.to_string(),
        location: Some(thread_location(record)),
        record: None,
        id: Some(record.thread_id.clone()),
    }
}

pub(super) fn thread_location(record: &ThreadRecord) -> CatalogLocation {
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

fn insert_nullable_text(map: &mut Map<String, JsonValue>, key: &str, value: &Option<String>) {
    map.insert(
        key.to_string(),
        value
            .as_ref()
            .map_or(JsonValue::Null, |text| JsonValue::String(text.clone())),
    );
}

pub(super) async fn read_catalog_replay(
    commands: &CommandHandle,
    id: &str,
    cursor: u64,
    latest: u64,
) -> Result<Replay, ReplayError> {
    let (max_events, max_bytes) = replay_limits(super::SubscriptionKind::Catalog)?;
    let events = read_events_for_replay(
        commands,
        super::SubscriptionKind::Catalog,
        cursor,
        latest,
        None,
    )
    .await?;
    if events.len() > max_events {
        return Err(ReplayError::SnapshotFallback);
    }
    let rows = read_catalog_rows(commands).await?;
    let frames = build_catalog_frames(id, &events, &rows)?;
    let mut total_bytes = 0_usize;
    for frame in &frames {
        let bytes = encode_socket(frame)
            .map_err(|_| ReplayError::Internal)?
            .len();
        total_bytes = total_bytes
            .checked_add(bytes)
            .ok_or(ReplayError::SnapshotFallback)?;
        if total_bytes > max_bytes {
            return Err(ReplayError::SnapshotFallback);
        }
    }
    let last_cursor = match events.last() {
        Some(last) => u64::try_from(last.seq).map_err(|_| ReplayError::Internal)?,
        None => cursor,
    };
    Ok(Replay {
        frames,
        cursor: last_cursor,
    })
}

pub(super) fn build_catalog_frames(
    id: &str,
    events: &[StoredEvent],
    rows: &CatalogRowData,
) -> Result<Vec<Envelope>, ReplayError> {
    let mut frames = Vec::with_capacity(events.len());
    let mut start = 0_usize;
    while start < events.len() {
        let end = commit_end(events, start);
        let group = events.get(start..=end).ok_or(ReplayError::Internal)?;
        let refs = row_refs_for_group(group)?;
        for (local_index, stored) in group.iter().enumerate() {
            let cursor = u64::try_from(stored.seq).map_err(|_| ReplayError::Internal)?;
            let change = change_for_event(rows, stored, &refs, local_index)?;
            frames.push(catalog_update_envelope(id, cursor, change)?);
        }
        start = end.saturating_add(1);
    }
    Ok(frames)
}

fn commit_end(events: &[StoredEvent], start: usize) -> usize {
    let Some(event) = events.get(start) else {
        return start;
    };
    let Some(command_id) = event.command_id.as_deref() else {
        return start;
    };
    let mut end = start;
    while let Some(next) = events.get(end.saturating_add(1)) {
        if next.command_id.as_deref() != Some(command_id) {
            break;
        }
        end = end.saturating_add(1);
    }
    end
}

fn row_refs_for_group(events: &[StoredEvent]) -> Result<Vec<Option<CatalogRowRef>>, ReplayError> {
    let mut refs = Vec::with_capacity(events.len());
    for stored in events {
        if catalog_event_kind(&stored.event_type).is_none() {
            refs.push(None);
            continue;
        }
        let event: raktar_messages::Event =
            from_text(&stored.payload).map_err(|_| ReplayError::Parse)?;
        refs.push(catalog_row_ref_for_event(&event)?);
    }
    Ok(refs)
}

fn change_for_event(
    rows: &CatalogRowData,
    stored: &StoredEvent,
    refs: &[Option<CatalogRowRef>],
    local_index: usize,
) -> Result<Option<CatalogChange>, ReplayError> {
    let Some(row_ref) = refs.get(local_index).and_then(Option::as_ref) else {
        return Ok(None);
    };
    let last_index = refs.iter().rposition(|item| item.as_ref() == Some(row_ref));
    if last_index != Some(local_index) {
        return Ok(None);
    }
    if let Some(change) = change_for_row_ref(rows, row_ref)? {
        return Ok(Some(change));
    }
    let event: raktar_messages::Event =
        from_text(&stored.payload).map_err(|_| ReplayError::Parse)?;
    catalog_change(&event)
}

pub(super) fn catalog_row_ref_for_event(
    event: &raktar_messages::Event,
) -> Result<Option<CatalogRowRef>, ReplayError> {
    match catalog_event_kind(&event.event_type) {
        Some(CatalogEventKind::ProjectChanged) => {
            let record: ProjectRecord =
                FromValue::from_value(event.payload.clone()).map_err(|_| ReplayError::Parse)?;
            Ok(Some(CatalogRowRef::Project(record.project_id)))
        }
        Some(CatalogEventKind::ThreadChanged | CatalogEventKind::ThreadRemoved) => {
            let record: ThreadRecord =
                FromValue::from_value(event.payload.clone()).map_err(|_| ReplayError::Parse)?;
            Ok(Some(CatalogRowRef::Thread(record.thread_id)))
        }
        Some(CatalogEventKind::ThreadRowChanged) => thread_row_ref(event),
        None => Ok(None),
    }
}

fn thread_row_ref(event: &raktar_messages::Event) -> Result<Option<CatalogRowRef>, ReplayError> {
    match event.event_type.as_str() {
        RUN_CREATED_EVENT | RUN_UPDATED_EVENT => {
            let record: RunRecord =
                FromValue::from_value(event.payload.clone()).map_err(|_| ReplayError::Parse)?;
            Ok(Some(CatalogRowRef::Thread(record.thread_id)))
        }
        APPROVAL_REQUEST_PENDING_EVENT | APPROVAL_REQUEST_ENDED_EVENT => {
            let Some(thread_id) = event.stream.strip_prefix(THREAD_STREAM_PREFIX) else {
                return Ok(None);
            };
            if thread_id.is_empty() {
                return Ok(None);
            }
            Ok(Some(CatalogRowRef::Thread(thread_id.to_string())))
        }
        _ => Ok(None),
    }
}

fn change_for_row_ref(
    rows: &CatalogRowData,
    row_ref: &CatalogRowRef,
) -> Result<Option<CatalogChange>, ReplayError> {
    match row_ref {
        CatalogRowRef::Project(project_id) => Ok(rows.project_change(project_id)),
        CatalogRowRef::Thread(thread_id) => rows.thread_change(thread_id),
    }
}
