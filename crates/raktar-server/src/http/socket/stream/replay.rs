//! Shared replay read and update envelope dispatch for catalog and thread streams.

use std::collections::HashSet;

use raktar_messages::{Event, from_text};
use raktar_store::{EventFilter, StoredEvent};
use raktar_wire::{
    CATALOG_REPLAY_MAX_BYTES, CATALOG_REPLAY_MAX_EVENTS, Envelope, THREAD_REPLAY_MAX_BYTES,
    THREAD_REPLAY_MAX_EVENTS, encode_socket,
};

use super::catalog;
use super::thread;
use super::{REPLAY_COUNT_EXTRA, SubscriptionKind};
use crate::command_task::CommandHandle;

#[derive(Debug)]
pub(super) enum ReplayError {
    SnapshotFallback,
    Internal,
    Parse,
}

pub(super) struct Replay {
    pub(super) frames: Vec<Envelope>,
    pub(super) cursor: u64,
}

pub(super) async fn read_replay(
    commands: &CommandHandle,
    kind: SubscriptionKind,
    id: &str,
    cursor: u64,
    latest: u64,
    stream: Option<String>,
    stream_text: bool,
) -> Result<Replay, ReplayError> {
    if kind == SubscriptionKind::Catalog && stream.is_none() {
        return super::catalog_row::read_catalog_replay(commands, id, cursor, latest).await;
    }
    let events = read_events_for_replay(commands, kind, cursor, latest, stream).await?;
    let (max_events, _) = replay_limits(kind)?;
    if events.len() > max_events {
        return Err(ReplayError::SnapshotFallback);
    }
    let hidden_runs = if kind == SubscriptionKind::Thread {
        thread::collect_hidden_item_runs(commands, &events).await?
    } else {
        HashSet::new()
    };
    build_replay_with_hidden(kind, id, cursor, &events, stream_text, &hidden_runs)
}

pub(super) async fn read_events_for_replay(
    commands: &CommandHandle,
    kind: SubscriptionKind,
    cursor: u64,
    latest: u64,
    stream: Option<String>,
) -> Result<Vec<StoredEvent>, ReplayError> {
    let (max_events, _) = replay_limits(kind)?;
    let start = i64::try_from(cursor).map_err(|_| ReplayError::Internal)?;
    let end = i64::try_from(latest).map_err(|_| ReplayError::Internal)?;
    let limit = u32::try_from(max_events.saturating_add(REPLAY_COUNT_EXTRA))
        .map_err(|_| ReplayError::Internal)?;
    let filter = EventFilter {
        start,
        end: Some(end),
        stream,
        event_type: None,
        command_id: None,
        limit: Some(limit),
    };
    commands
        .read_events(filter)
        .await
        .map_err(|_| ReplayError::Internal)
}

#[cfg(test)]
pub(super) fn build_replay(
    kind: SubscriptionKind,
    id: &str,
    cursor: u64,
    events: &[StoredEvent],
    stream_text: bool,
) -> Result<Replay, ReplayError> {
    build_replay_with_hidden(kind, id, cursor, events, stream_text, &HashSet::new())
}

fn build_replay_with_hidden(
    kind: SubscriptionKind,
    id: &str,
    cursor: u64,
    events: &[StoredEvent],
    stream_text: bool,
    hidden_runs: &HashSet<String>,
) -> Result<Replay, ReplayError> {
    let (max_events, max_bytes) = replay_limits(kind)?;
    if events.len() > max_events {
        return Err(ReplayError::SnapshotFallback);
    }
    let mut frames = Vec::with_capacity(events.len());
    let mut total_bytes = 0_usize;
    let mut last_cursor = cursor;
    for stored in events {
        let event_cursor = u64::try_from(stored.seq).map_err(|_| ReplayError::Internal)?;
        if kind == SubscriptionKind::Thread
            && thread::stored_event_is_hidden_item(stored, hidden_runs)?
        {
            last_cursor = event_cursor;
            continue;
        }
        let frame = stored_envelope(kind, id, stored, event_cursor, stream_text)?;
        let bytes = encode_socket(&frame)
            .map_err(|_| ReplayError::Internal)?
            .len();
        total_bytes = total_bytes
            .checked_add(bytes)
            .ok_or(ReplayError::SnapshotFallback)?;
        if total_bytes > max_bytes {
            return Err(ReplayError::SnapshotFallback);
        }
        frames.push(frame);
        last_cursor = event_cursor;
    }
    Ok(Replay {
        frames,
        cursor: last_cursor,
    })
}

pub(super) fn stored_envelope(
    kind: SubscriptionKind,
    id: &str,
    stored: &StoredEvent,
    cursor: u64,
    stream_text: bool,
) -> Result<Envelope, ReplayError> {
    match kind {
        SubscriptionKind::Catalog => catalog::stored_update_envelope(id, stored, cursor),
        SubscriptionKind::Thread => {
            let event: Event = from_text(&stored.payload).map_err(|_| ReplayError::Parse)?;
            update_envelope(kind, id, cursor, &event, stream_text)
        }
        SubscriptionKind::Environment => Err(ReplayError::Internal),
    }
}

pub(super) fn live_envelope(
    kind: SubscriptionKind,
    id: &str,
    cursor: u64,
    event: &Event,
    stream_text: bool,
) -> Result<Envelope, ReplayError> {
    update_envelope(kind, id, cursor, event, stream_text)
}

fn update_envelope(
    kind: SubscriptionKind,
    id: &str,
    cursor: u64,
    event: &Event,
    stream_text: bool,
) -> Result<Envelope, ReplayError> {
    match kind {
        SubscriptionKind::Catalog => catalog::live_update_envelope(id, cursor, event),
        SubscriptionKind::Thread => thread::thread_update_envelope(id, cursor, event, stream_text),
        SubscriptionKind::Environment => Err(ReplayError::Internal),
    }
}

pub(super) fn replay_limits(kind: SubscriptionKind) -> Result<(usize, usize), ReplayError> {
    match kind {
        SubscriptionKind::Catalog => Ok((CATALOG_REPLAY_MAX_EVENTS, CATALOG_REPLAY_MAX_BYTES)),
        SubscriptionKind::Thread => Ok((THREAD_REPLAY_MAX_EVENTS, THREAD_REPLAY_MAX_BYTES)),
        SubscriptionKind::Environment => Err(ReplayError::Internal),
    }
}
