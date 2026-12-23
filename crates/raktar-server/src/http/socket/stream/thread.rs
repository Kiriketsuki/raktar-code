//! Thread subscription snapshot, replay and live update frames.

use raktar_core::thread_stream;
use raktar_messages::{Event, Value as CoreValue, from_text};
use raktar_store::{EventFilter, StoredEvent};
use raktar_wire::{
    Envelope, EnvelopeKind, ErrorTag, THREAD_REPLAY_MAX_BYTES, THREAD_REPLAY_MAX_EVENTS,
    ThreadSnapshot, ThreadUpdate, encode_socket,
};
use serde::Serialize;
use serde_json::{Map, Number, Value as JsonValue};

use super::super::frames::{self, THREAD_STREAM};
use super::catalog::{ReplayError, latest_sequence};
use super::live::internal_error;
use super::{
    CatalogSubscription, ERROR_STORE_READ, ERROR_UPDATE_ENCODE, REPLAY_COUNT_EXTRA, StreamState,
    queue_error,
};
use crate::command_task::CommandHandle;
use crate::http::respond::{self, REASON_UNKNOWN_THREAD};
use crate::logging::COMPONENT;
use crate::thread_parts::{self, ThreadPartsError, ThreadProjection};

const UNKNOWN_THREAD_MESSAGE: &str = "the thread was not found";
const ERROR_THREAD_READ: &str = "the thread projection could not be read";

#[derive(Serialize)]
struct EventJson<'a> {
    event_sequence: u64,
    event_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    command_id: Option<&'a str>,
    stream: &'a str,
    stream_position: u64,
    #[serde(rename = "type")]
    event_type: &'a str,
    occurred_at: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    run_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    turn_step_id: Option<&'a str>,
    payload: JsonValue,
}

pub(super) struct ThreadReplay {
    pub(super) frames: Vec<Envelope>,
    pub(super) cursor: u64,
}

pub(super) async fn subscribe_thread(
    commands: &CommandHandle,
    mut state: StreamState,
    id: String,
    thread_id: String,
    cursor: Option<u64>,
    wait_for_marker: bool,
) -> (StreamState, bool) {
    let projection =
        match thread_parts::thread_projection(&commands.store_handle(), &thread_id).await {
            Ok(projection) => projection,
            Err(error) => {
                log_thread_part_error(&error);
                return fail_subscribe(state, &id, ERROR_THREAD_READ);
            }
        };
    let Some(projection) = projection else {
        let payload = respond::reason_payload(
            ErrorTag::NotFound,
            UNKNOWN_THREAD_MESSAGE,
            REASON_UNKNOWN_THREAD,
        );
        let alive = queue_error(&mut state, Some(id), THREAD_STREAM, payload);
        return (state, alive);
    };
    match cursor {
        Some(cursor) => {
            resume_thread(
                commands,
                state,
                id,
                thread_id,
                cursor,
                projection,
                wait_for_marker,
            )
            .await
        }
        None => open_with_snapshot(state, id, &thread_id, projection, wait_for_marker),
    }
}

async fn resume_thread(
    commands: &CommandHandle,
    state: StreamState,
    id: String,
    thread_id: String,
    cursor: u64,
    projection: ThreadProjection,
    wait_for_marker: bool,
) -> (StreamState, bool) {
    let latest = match latest_sequence(commands).await {
        Ok(latest) => latest,
        Err(()) => return fail_subscribe(state, &id, ERROR_STORE_READ),
    };
    if cursor > latest {
        return open_with_snapshot(state, id, &thread_id, projection, wait_for_marker);
    }
    match replay_thread(commands, &id, &thread_id, cursor, latest).await {
        Ok(replay) => register_replay(state, id, &thread_id, replay, wait_for_marker),
        Err(ReplayError::SnapshotFallback) => {
            open_with_snapshot(state, id, &thread_id, projection, wait_for_marker)
        }
        Err(ReplayError::Internal) => fail_subscribe(state, &id, ERROR_STORE_READ),
    }
}

fn open_with_snapshot(
    mut state: StreamState,
    id: String,
    thread_id: &str,
    projection: ThreadProjection,
    wait_for_marker: bool,
) -> (StreamState, bool) {
    let snapshot = match snapshot_for_projection(projection) {
        Ok(snapshot) => snapshot,
        Err(_) => return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE),
    };
    let Some(frame) = thread_snapshot_envelope(&id, &snapshot) else {
        return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE);
    };
    let marker = if wait_for_marker {
        match thread_marker_frame(&id) {
            Some(frame) => Some(frame),
            None => return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE),
        }
    } else {
        None
    };
    let mut subscription =
        CatalogSubscription::new_thread(id.clone(), snapshot.cursor, thread_stream(thread_id));
    if subscription.first.push_snapshot(frame).is_err() {
        return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE);
    }
    if let Some(marker) = marker {
        subscription.first.push(marker);
    }
    state.subscriptions.push(subscription);
    (state, true)
}

fn register_replay(
    mut state: StreamState,
    id: String,
    thread_id: &str,
    replay: ThreadReplay,
    wait_for_marker: bool,
) -> (StreamState, bool) {
    let cursor = replay.cursor;
    let mut subscription =
        CatalogSubscription::new_thread(id.clone(), cursor, thread_stream(thread_id));
    for frame in replay.frames {
        subscription.first.push(frame);
    }
    if wait_for_marker {
        let Some(marker) = thread_marker_frame(&id) else {
            return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE);
        };
        subscription.first.push(marker);
    }
    state.subscriptions.push(subscription);
    (state, true)
}

async fn replay_thread(
    commands: &CommandHandle,
    id: &str,
    thread_id: &str,
    cursor: u64,
    latest: u64,
) -> Result<ThreadReplay, ReplayError> {
    let start = i64::try_from(cursor).map_err(|_| ReplayError::Internal)?;
    let end = i64::try_from(latest).map_err(|_| ReplayError::Internal)?;
    let limit = u32::try_from(THREAD_REPLAY_MAX_EVENTS.saturating_add(REPLAY_COUNT_EXTRA))
        .map_err(|_| ReplayError::Internal)?;
    let filter = EventFilter {
        start,
        end: Some(end),
        stream: Some(thread_stream(thread_id)),
        event_type: None,
        command_id: None,
        limit: Some(limit),
    };
    let events = commands
        .read_events(filter)
        .await
        .map_err(|_| ReplayError::Internal)?;
    build_thread_replay(id, cursor, &events)
}

pub(super) fn build_thread_replay(
    id: &str,
    cursor: u64,
    events: &[StoredEvent],
) -> Result<ThreadReplay, ReplayError> {
    if events.len() > THREAD_REPLAY_MAX_EVENTS {
        return Err(ReplayError::SnapshotFallback);
    }
    let mut frames = Vec::with_capacity(events.len());
    let mut total_bytes = 0_usize;
    let mut last_cursor = cursor;
    for stored in events {
        let event_cursor = u64::try_from(stored.seq).map_err(|_| ReplayError::Internal)?;
        let event = decode_stored_event(stored)?;
        let frame = thread_update_envelope(id, event_cursor, &event)?;
        let bytes = encode_socket(&frame)
            .map_err(|_| ReplayError::Internal)?
            .len();
        total_bytes = total_bytes
            .checked_add(bytes)
            .ok_or(ReplayError::SnapshotFallback)?;
        if total_bytes > THREAD_REPLAY_MAX_BYTES {
            return Err(ReplayError::SnapshotFallback);
        }
        frames.push(frame);
        last_cursor = event_cursor;
    }
    Ok(ThreadReplay {
        frames,
        cursor: last_cursor,
    })
}

fn decode_stored_event(stored: &StoredEvent) -> Result<Event, ReplayError> {
    let mut event: Event = from_text(&stored.payload).map_err(|_| ReplayError::Internal)?;
    event.event_sequence = u64::try_from(stored.seq).map_err(|_| ReplayError::Internal)?;
    Ok(event)
}

pub(super) fn snapshot_for_projection(
    projection: ThreadProjection,
) -> Result<ThreadSnapshot, ReplayError> {
    let cursor = projection.position;
    let older_page_token = projection
        .older_page_token
        .as_ref()
        .map(|token| token.as_str().to_string());
    let has_older_items = projection.has_older_items;
    let projection = serde_json::to_value(&projection).map_err(|_| ReplayError::Internal)?;
    Ok(ThreadSnapshot {
        cursor,
        projection,
        older_page_token,
        has_older_items: Some(has_older_items),
    })
}

pub(super) fn thread_snapshot_envelope(id: &str, snapshot: &ThreadSnapshot) -> Option<Envelope> {
    let frame = frames::record_frame(
        EnvelopeKind::Snapshot,
        Some(id.to_string()),
        THREAD_STREAM,
        snapshot,
    );
    if frame.is_none() {
        log_encode_failed("thread_snapshot_encode_failed");
    }
    frame
}

pub(super) fn thread_marker_frame(id: &str) -> Option<Envelope> {
    let frame = frames::marker_frame(id, THREAD_STREAM, None);
    if frame.is_none() {
        log_encode_failed("thread_marker_encode_failed");
    }
    frame
}

pub(super) fn thread_update_envelope(
    id: &str,
    cursor: u64,
    event: &Event,
) -> Result<Envelope, ReplayError> {
    let update = ThreadUpdate {
        cursor,
        event: Some(event_json(event, cursor)?),
        text_chunk: None,
    };
    frames::record_frame(
        EnvelopeKind::Update,
        Some(id.to_string()),
        THREAD_STREAM,
        &update,
    )
    .ok_or(ReplayError::Internal)
}

fn event_json(event: &Event, sequence: u64) -> Result<JsonValue, ReplayError> {
    let wire = EventJson {
        event_sequence: sequence,
        event_id: &event.event_id,
        command_id: event.command_id.as_deref(),
        stream: &event.stream,
        stream_position: event.stream_position,
        event_type: &event.event_type,
        occurred_at: &event.occurred_at,
        run_id: event.run_id.as_deref(),
        turn_step_id: event.turn_step_id.as_deref(),
        payload: core_value_to_json(&event.payload)?,
    };
    serde_json::to_value(wire).map_err(|_| ReplayError::Internal)
}

fn core_value_to_json(value: &CoreValue) -> Result<JsonValue, ReplayError> {
    match value {
        CoreValue::Bool(inner) => Ok(JsonValue::Bool(*inner)),
        CoreValue::I64(inner) => Ok(JsonValue::Number(Number::from(*inner))),
        CoreValue::U64(inner) => Ok(JsonValue::Number(Number::from(*inner))),
        CoreValue::Text(inner) => Ok(JsonValue::String(inner.clone())),
        CoreValue::List(items) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                values.push(core_value_to_json(item)?);
            }
            Ok(JsonValue::Array(values))
        }
        CoreValue::Record(fields) => {
            let mut object = Map::new();
            for (name, field) in fields {
                object.insert(name.clone(), core_value_to_json(field)?);
            }
            Ok(JsonValue::Object(object))
        }
        CoreValue::Variant { tag, value } => {
            let mut object = Map::new();
            object.insert("tag".to_string(), JsonValue::String(tag.clone()));
            object.insert("value".to_string(), core_value_to_json(value)?);
            Ok(JsonValue::Object(object))
        }
    }
}

fn fail_subscribe(mut state: StreamState, id: &str, message: &'static str) -> (StreamState, bool) {
    let payload = internal_error(message);
    let alive = queue_error(&mut state, Some(id.to_string()), THREAD_STREAM, payload);
    (state, alive)
}

fn log_thread_part_error(error: &ThreadPartsError) {
    tracing::error!(
        component = COMPONENT,
        event = "thread_part_read_failed",
        error_tag = error.tag(),
        message = error.message()
    );
}

fn log_encode_failed(event: &'static str) {
    tracing::error!(
        component = COMPONENT,
        event = event,
        error_tag = "internal-error",
        message = ERROR_UPDATE_ENCODE
    );
}
