//! Catalog subscription replay, snapshots and update frames.

use raktar_store::{EventFilter, StoredEvent};
use raktar_wire::{
    CATALOG_REPLAY_MAX_BYTES, CATALOG_REPLAY_MAX_EVENTS, CatalogChange, CatalogSnapshot,
    CatalogUpdate, Envelope, EnvelopeKind, ErrorPayload, ErrorTag, encode_socket,
};
use tokio::sync::mpsc;

use super::super::frames::{self, CATALOG_STREAM};
use super::live::send_error_to;
use super::{
    CatalogSubscription, ERROR_STORE_READ, ERROR_UPDATE_ENCODE, REPLAY_COUNT_EXTRA,
    SUBSCRIPTION_VEC_EXTRA,
};
use crate::command_task::{CommandHandle, ENVIRONMENT_STREAM_PREFIX};
use crate::logging::COMPONENT;

#[derive(Debug)]
pub(super) enum ReplayError {
    SnapshotFallback,
    Internal,
}

pub(super) struct CatalogReplay {
    pub(super) frames: Vec<Envelope>,
    pub(super) cursor: u64,
}

pub(super) async fn subscribe_catalog(
    commands: &CommandHandle,
    outbound: &mpsc::Sender<Envelope>,
    subscriptions: Vec<CatalogSubscription>,
    id: String,
    cursor: Option<u64>,
) -> (Vec<CatalogSubscription>, bool) {
    let latest = match latest_sequence(commands).await {
        Ok(latest) => latest,
        Err(()) => {
            return fail_subscribe(
                outbound,
                subscriptions,
                &id,
                internal_error(ERROR_STORE_READ),
            )
            .await;
        }
    };
    let Some(cursor) = cursor else {
        return open_catalog_with_snapshot(outbound, subscriptions, id, latest).await;
    };
    if cursor > latest {
        return open_catalog_with_snapshot(outbound, subscriptions, id, latest).await;
    }
    match replay_catalog(commands, &id, cursor, latest).await {
        Ok(replay) => send_replay_and_register(outbound, subscriptions, id, replay).await,
        Err(ReplayError::SnapshotFallback) => {
            open_catalog_with_snapshot(outbound, subscriptions, id, latest).await
        }
        Err(ReplayError::Internal) => {
            fail_subscribe(
                outbound,
                subscriptions,
                &id,
                internal_error(ERROR_STORE_READ),
            )
            .await
        }
    }
}

pub(super) async fn latest_sequence(commands: &CommandHandle) -> Result<u64, ()> {
    let latest = commands.latest_sequence().await.map_err(|_| ())?;
    u64::try_from(latest).map_err(|_| ())
}

async fn open_catalog_with_snapshot(
    outbound: &mpsc::Sender<Envelope>,
    subscriptions: Vec<CatalogSubscription>,
    id: String,
    cursor: u64,
) -> (Vec<CatalogSubscription>, bool) {
    if !send_catalog_snapshot(outbound, &id, cursor).await {
        return (subscriptions, false);
    }
    let next = with_subscription(subscriptions, id, cursor);
    (next, true)
}

async fn send_replay_and_register(
    outbound: &mpsc::Sender<Envelope>,
    subscriptions: Vec<CatalogSubscription>,
    id: String,
    replay: CatalogReplay,
) -> (Vec<CatalogSubscription>, bool) {
    for frame in replay.frames {
        if outbound.send(frame).await.is_err() {
            return (subscriptions, false);
        }
    }
    let next = with_subscription(subscriptions, id, replay.cursor);
    (next, true)
}

fn with_subscription(
    subscriptions: Vec<CatalogSubscription>,
    id: String,
    cursor: u64,
) -> Vec<CatalogSubscription> {
    let mut next = Vec::with_capacity(subscriptions.len().saturating_add(SUBSCRIPTION_VEC_EXTRA));
    next.extend(subscriptions);
    next.push(CatalogSubscription { id, cursor });
    next
}

pub(super) async fn send_catalog_snapshot(
    outbound: &mpsc::Sender<Envelope>,
    id: &str,
    cursor: u64,
) -> bool {
    let snapshot = CatalogSnapshot {
        cursor,
        projects: Vec::new(),
        threads: Vec::new(),
        retired_threads: Vec::new(),
    };
    let Some(frame) = frames::record_frame(
        EnvelopeKind::Snapshot,
        Some(id.to_string()),
        CATALOG_STREAM,
        &snapshot,
    ) else {
        tracing::error!(
            component = COMPONENT,
            event = "catalog_snapshot_encode_failed",
            error_tag = "internal-error",
            message = ERROR_UPDATE_ENCODE
        );
        return false;
    };
    outbound.send(frame).await.is_ok()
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

fn stored_update_envelope(
    id: &str,
    stored: &StoredEvent,
    cursor: u64,
) -> Result<Envelope, ReplayError> {
    if is_catalog_event(&stored.stream) {
        catalog_change_envelope(id, cursor, stored.event_type.clone())
    } else {
        cursor_only_update_envelope(id, cursor)
    }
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
    change_type: String,
) -> Result<Envelope, ReplayError> {
    catalog_update_envelope(id, cursor, Some(catalog_change(change_type)))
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

fn catalog_change(change_type: String) -> CatalogChange {
    CatalogChange {
        change_type,
        location: None,
        record: None,
        id: None,
    }
}

async fn fail_subscribe(
    outbound: &mpsc::Sender<Envelope>,
    subscriptions: Vec<CatalogSubscription>,
    id: &str,
    payload: ErrorPayload,
) -> (Vec<CatalogSubscription>, bool) {
    let alive = send_error_to(outbound, Some(id.to_string()), CATALOG_STREAM, payload).await;
    (subscriptions, alive)
}

fn internal_error(message: &'static str) -> ErrorPayload {
    ErrorPayload::new(ErrorTag::InternalError, message)
}
