//! Resolve catalog rows for live events from the projection.

use raktar_core::{
    PENDING_REQUEST_MARK_RECORD_KIND, PROJECT_RECORD_KIND, THREAD_CATALOG_RECORD_KIND,
    THREAD_RECORD_KIND, read_pending_request_mark, read_thread_catalog_summary,
};
use raktar_messages::{
    FromValue, PendingRequestSummary, ProjectRecord, ThreadCatalogSummary, ThreadRecord, from_text,
};
use raktar_store::ReadModelRow;
use raktar_wire::CatalogChange;

use super::catalog::{CatalogEventKind, catalog_event_kind};
use super::catalog_row::{
    THREAD_ROW_PARTS, fallback_thread_record, project_changed_change, thread_changed_change,
    thread_removed_change, thread_row,
};
use super::replay::ReplayError;
use crate::command_task::{CatalogRowRef, CommandHandle};

pub(super) async fn resolve_live_changes(
    commands: &CommandHandle,
    refs: &[CatalogRowRef],
) -> Result<Vec<CatalogChange>, ReplayError> {
    resolve_changes(commands, refs, None).await
}

pub(super) async fn resolve_legacy_live_changes(
    commands: &CommandHandle,
    refs: &[CatalogRowRef],
    event: &raktar_messages::Event,
) -> Result<Vec<CatalogChange>, ReplayError> {
    resolve_changes(commands, refs, Some(event)).await
}

async fn resolve_changes(
    commands: &CommandHandle,
    refs: &[CatalogRowRef],
    event: Option<&raktar_messages::Event>,
) -> Result<Vec<CatalogChange>, ReplayError> {
    let mut changes = Vec::with_capacity(refs.len());
    for row_ref in refs {
        match row_ref {
            CatalogRowRef::Project(project_id) => {
                if let Some(change) = resolve_project_change(commands, project_id, event).await? {
                    changes.push(change);
                }
            }
            CatalogRowRef::Thread(thread_id) => {
                if let Some(change) = resolve_thread_change(commands, thread_id, event).await? {
                    changes.push(change);
                }
            }
        }
    }
    Ok(changes)
}

async fn resolve_project_change(
    commands: &CommandHandle,
    project_id: &str,
    event: Option<&raktar_messages::Event>,
) -> Result<Option<CatalogChange>, ReplayError> {
    let snapshot = commands
        .store_handle()
        .read_model_row_snapshot(PROJECT_RECORD_KIND, project_id)
        .await
        .map_err(|_| ReplayError::Internal)?;
    if let Some(row) = snapshot.row {
        let record: ProjectRecord = from_text(&row.record_text).map_err(|_| ReplayError::Parse)?;
        return Ok(Some(project_changed_change(&record)));
    }
    let Some(event) = event else {
        return Ok(None);
    };
    if !matches!(
        catalog_event_kind(&event.event_type),
        Some(CatalogEventKind::ProjectChanged)
    ) {
        return Ok(None);
    }
    let record: ProjectRecord =
        FromValue::from_value(event.payload.clone()).map_err(|_| ReplayError::Parse)?;
    if record.project_id.as_str() != project_id {
        return Ok(None);
    }
    Ok(Some(project_changed_change(&record)))
}

async fn resolve_thread_change(
    commands: &CommandHandle,
    thread_id: &str,
    event: Option<&raktar_messages::Event>,
) -> Result<Option<CatalogChange>, ReplayError> {
    let snapshot = commands
        .store_handle()
        .read_model_thread_snapshot(THREAD_RECORD_KIND, thread_id, thread_id, &THREAD_ROW_PARTS)
        .await
        .map_err(|_| ReplayError::Internal)?;
    let fallback = match (&snapshot.row, event) {
        (Some(_), _) | (None, None) => None,
        (None, Some(event)) => fallback_thread_record(event)?,
    };
    change_from_thread_parts(snapshot.row.as_ref(), &snapshot.parts, fallback.as_ref())
}

fn change_from_thread_parts(
    row: Option<&ReadModelRow>,
    parts: &[ReadModelRow],
    fallback: Option<&ThreadRecord>,
) -> Result<Option<CatalogChange>, ReplayError> {
    let record: ThreadRecord = match (row, fallback) {
        (Some(row), _) => from_text(&row.record_text).map_err(|_| ReplayError::Parse)?,
        (None, Some(record)) => record.clone(),
        (None, None) => return Ok(None),
    };
    if record.deleted_at.is_some() {
        return Ok(Some(thread_removed_change(&record)));
    }
    let (summary, pending) = thread_row_parts(parts)?;
    Ok(Some(thread_changed_change(thread_row(
        &record,
        &summary,
        pending.as_ref(),
    ))))
}

fn thread_row_parts(
    parts: &[ReadModelRow],
) -> Result<(ThreadCatalogSummary, Option<PendingRequestSummary>), ReplayError> {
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
    Ok((summary, pending))
}
