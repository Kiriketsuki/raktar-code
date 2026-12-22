//! Catalog subscription replay, snapshots and update frames.

use raktar_store::{EventFilter, StoredEvent};
use raktar_wire::{
    CATALOG_REPLAY_MAX_BYTES, CATALOG_REPLAY_MAX_EVENTS, CatalogChange, CatalogSnapshot,
    CatalogUpdate, Envelope, EnvelopeKind, encode_socket,
};

use super::super::frames::{self, CATALOG_STREAM};
use super::super::window::{OutputWindow, WindowPush};
use super::live::internal_error;
use super::{
    CatalogSubscription, ERROR_OUTPUT_WINDOW_FULL, ERROR_STORE_READ, ERROR_UPDATE_ENCODE,
    REPLAY_COUNT_EXTRA, StreamState, queue_error,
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
    state: StreamState,
    id: String,
    cursor: Option<u64>,
    wait_for_marker: bool,
) -> (StreamState, bool) {
    let latest = match latest_sequence(commands).await {
        Ok(latest) => latest,
        Err(()) => return fail_subscribe(state, &id, ERROR_STORE_READ),
    };
    let Some(cursor) = cursor else {
        return open_catalog_with_snapshot(state, id, latest, wait_for_marker);
    };
    if cursor > latest {
        return open_catalog_with_snapshot(state, id, latest, wait_for_marker);
    }
    match replay_catalog(commands, &id, cursor, latest).await {
        Ok(replay) => send_replay_and_register(state, id, replay, wait_for_marker),
        Err(ReplayError::SnapshotFallback) => {
            open_catalog_with_snapshot(state, id, latest, wait_for_marker)
        }
        Err(ReplayError::Internal) => fail_subscribe(state, &id, ERROR_STORE_READ),
    }
}

pub(super) async fn latest_sequence(commands: &CommandHandle) -> Result<u64, ()> {
    let latest = commands.latest_sequence().await.map_err(|_| ())?;
    u64::try_from(latest).map_err(|_| ())
}

fn open_catalog_with_snapshot(
    mut state: StreamState,
    id: String,
    cursor: u64,
    wait_for_marker: bool,
) -> (StreamState, bool) {
    let Some(frame) = catalog_snapshot_frame(&id, cursor) else {
        return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE);
    };
    let marker = if wait_for_marker {
        let marker_cursor = frames::marker_cursor(CATALOG_STREAM, false, cursor);
        match catalog_marker_frame(&id, marker_cursor) {
            Some(frame) => Some(frame),
            None => return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE),
        }
    } else {
        None
    };
    let mut subscription = CatalogSubscription::new(id.clone(), cursor, wait_for_marker);
    for frame in std::iter::once(frame).chain(marker) {
        if push_frame(&mut subscription.window, frame).is_err() {
            return fail_subscribe(state, &id, ERROR_OUTPUT_WINDOW_FULL);
        }
    }
    state.subscriptions.push(subscription);
    (state, true)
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
    let mut subscription = CatalogSubscription::new(id.clone(), end_cursor, wait_for_marker);
    for frame in replay.frames {
        if push_frame(&mut subscription.window, frame).is_err() {
            return fail_subscribe(state, &id, ERROR_OUTPUT_WINDOW_FULL);
        }
    }
    if wait_for_marker {
        let Some(frame) = catalog_marker_frame(&id, marker_cursor) else {
            return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE);
        };
        if push_frame(&mut subscription.window, frame).is_err() {
            return fail_subscribe(state, &id, ERROR_OUTPUT_WINDOW_FULL);
        }
    }
    state.subscriptions.push(subscription);
    (state, true)
}

fn push_frame(window: &mut OutputWindow, frame: Envelope) -> Result<(), ()> {
    match window.push(frame) {
        WindowPush::Queued | WindowPush::StaleRow => Ok(()),
        WindowPush::Overflow => Err(()),
    }
}

pub(super) fn catalog_snapshot_frame(id: &str, cursor: u64) -> Option<Envelope> {
    let snapshot = CatalogSnapshot {
        cursor,
        projects: Vec::new(),
        threads: Vec::new(),
        retired_threads: Vec::new(),
    };
    let frame = frames::record_frame(
        EnvelopeKind::Snapshot,
        Some(id.to_string()),
        CATALOG_STREAM,
        &snapshot,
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

fn fail_subscribe(mut state: StreamState, id: &str, message: &'static str) -> (StreamState, bool) {
    let payload = internal_error(message);
    let alive = queue_error(&mut state, Some(id.to_string()), CATALOG_STREAM, payload);
    (state, alive)
}

#[cfg(test)]
mod tests {
    use super::{CatalogReplay, cursor_only_update_envelope, send_replay_and_register};
    use crate::http::socket::stream::StreamState;
    use raktar_wire::{CATALOG_REPLAY_MAX_EVENTS, EnvelopeKind};

    #[test]
    fn a23_b7_catalog_replay_marker_overflow_fails_the_subscription() {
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
        let frame = state.next_frame().expect("error frame");
        assert_eq!(frame.kind, EnvelopeKind::Error);
        assert_eq!(frame.id.as_deref(), Some("sub"));
        assert_eq!(frame.name, "catalog");
        assert_eq!(frame.payload["tag"], "internal-error");
        assert_eq!(frame.payload["retryable"], true);
    }
}
