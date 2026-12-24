//! Thread subscription snapshot, replay and live update frames.

use std::collections::HashSet;

use raktar_core::{ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_TYPE_NOTICE, thread_stream};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, Event, FromValue, Value as CoreValue, from_text,
    record_field,
};
use raktar_store::StoredEvent;
use raktar_wire::{
    Envelope, EnvelopeKind, ErrorTag, TextChunk, TextChunkTargetKind, ThreadSnapshot, ThreadUpdate,
    Timestamp,
};
use serde::Serialize;
use serde_json::Value as JsonValue;

use super::super::frames::{self, THREAD_STREAM};
use super::catalog::latest_sequence;
use super::live::internal_error;
use super::replay::{Replay, ReplayError, read_replay};
use super::{
    CatalogSubscription, ERROR_EVENT_DECODE, ERROR_STORE_READ, ERROR_UPDATE_ENCODE, StreamState,
    SubscriptionKind, queue_error,
};
use crate::command_task::CommandHandle;
use crate::http::respond::{self, REASON_UNKNOWN_THREAD};
use crate::logging::COMPONENT;
use crate::thread_parts::{self, ThreadPartsError, ThreadProjection};

const UNKNOWN_THREAD_MESSAGE: &str = "the thread was not found";
const ERROR_THREAD_READ: &str = "the thread projection could not be read";
const ACTIVITY_ITEM_TEXT_FIELD: &str = "text";
const ACTIVITY_ITEM_STATUS_RUNNING: &str = "running";
const ACTIVITY_ITEM_STATUS_COMPLETED: &str = "completed";

#[derive(Clone, Copy)]
struct ThreadOptions {
    stream_text: bool,
    wait_for_marker: bool,
}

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

pub(super) async fn subscribe_thread(
    commands: &CommandHandle,
    state: StreamState,
    id: String,
    thread_id: String,
    cursor: Option<u64>,
    stream_text: bool,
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
        return fail_unknown_thread(state, id);
    };
    let options = ThreadOptions {
        stream_text,
        wait_for_marker,
    };
    match cursor {
        Some(cursor) => {
            resume_thread(commands, state, id, thread_id, cursor, projection, options).await
        }
        None => open_with_snapshot(state, id, &thread_id, projection, options),
    }
}

fn fail_unknown_thread(mut state: StreamState, id: String) -> (StreamState, bool) {
    let payload = respond::reason_payload(
        ErrorTag::NotFound,
        UNKNOWN_THREAD_MESSAGE,
        REASON_UNKNOWN_THREAD,
    );
    let alive = queue_error(&mut state, Some(id), THREAD_STREAM, payload);
    (state, alive)
}

async fn resume_thread(
    commands: &CommandHandle,
    state: StreamState,
    id: String,
    thread_id: String,
    cursor: u64,
    projection: ThreadProjection,
    options: ThreadOptions,
) -> (StreamState, bool) {
    let latest = match latest_sequence(commands).await {
        Ok(latest) => latest,
        Err(()) => return fail_subscribe(state, &id, ERROR_STORE_READ),
    };
    if cursor > latest {
        return open_with_snapshot(state, id, &thread_id, projection, options);
    }
    match read_replay(
        commands,
        SubscriptionKind::Thread,
        &id,
        cursor,
        latest,
        Some(thread_stream(&thread_id)),
        options.stream_text,
    )
    .await
    {
        Ok(replay) => register_replay(state, id, &thread_id, replay, options),
        Err(ReplayError::SnapshotFallback) => {
            open_with_snapshot(state, id, &thread_id, projection, options)
        }
        Err(ReplayError::Parse) => fail_subscribe(state, &id, ERROR_EVENT_DECODE),
        Err(ReplayError::Internal) => fail_subscribe(state, &id, ERROR_STORE_READ),
    }
}

fn open_with_snapshot(
    mut state: StreamState,
    id: String,
    thread_id: &str,
    projection: ThreadProjection,
    options: ThreadOptions,
) -> (StreamState, bool) {
    let snapshot = match snapshot_for_projection(projection) {
        Ok(snapshot) => snapshot,
        Err(_) => return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE),
    };
    let Some(frame) = thread_snapshot_envelope(&id, &snapshot) else {
        return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE);
    };
    let marker = if options.wait_for_marker {
        match thread_marker_frame(&id) {
            Some(frame) => Some(frame),
            None => return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE),
        }
    } else {
        None
    };
    let mut subscription =
        CatalogSubscription::new_thread(id.clone(), snapshot.cursor, thread_stream(thread_id))
            .with_stream_text(options.stream_text);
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
    replay: Replay,
    options: ThreadOptions,
) -> (StreamState, bool) {
    let cursor = replay.cursor;
    let mut subscription =
        CatalogSubscription::new_thread(id.clone(), cursor, thread_stream(thread_id))
            .with_stream_text(options.stream_text);
    for frame in replay.frames {
        subscription.first.push(frame);
    }
    if options.wait_for_marker {
        let Some(marker) = thread_marker_frame(&id) else {
            return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE);
        };
        subscription.first.push(marker);
    }
    state.subscriptions.push(subscription);
    (state, true)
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

pub(super) fn hidden_item_run_id(event: &Event) -> Option<String> {
    if event.event_type.as_str() != ACTIVITY_ITEM_CHANGED_EVENT {
        return None;
    }
    let payload = ActivityItemChanged::from_value(event.payload.clone()).ok()?;
    if payload.item.item_type == ACTIVITY_ITEM_TYPE_NOTICE {
        return None;
    }
    payload.item.run_id.or_else(|| event.run_id.clone())
}

pub(super) async fn collect_hidden_item_runs(
    commands: &CommandHandle,
    events: &[StoredEvent],
) -> Result<HashSet<String>, ReplayError> {
    let mut candidate_runs = HashSet::new();
    for stored in events {
        if stored.event_type.as_str() != ACTIVITY_ITEM_CHANGED_EVENT {
            continue;
        }
        let event: Event = from_text(&stored.payload).map_err(|_| ReplayError::Parse)?;
        if let Some(run_id) = hidden_item_run_id(&event) {
            candidate_runs.insert(run_id);
        }
    }
    let store = commands.store_handle();
    let mut hidden = HashSet::new();
    for run_id in candidate_runs {
        let is_hidden = thread_parts::run_items_hidden_for_run(&store, &run_id)
            .await
            .map_err(|error| {
                log_thread_part_error(&error);
                ReplayError::Internal
            })?;
        if is_hidden {
            hidden.insert(run_id);
        }
    }
    Ok(hidden)
}

pub(super) fn stored_event_is_hidden_item(
    stored: &StoredEvent,
    hidden_runs: &HashSet<String>,
) -> Result<bool, ReplayError> {
    if hidden_runs.is_empty() || stored.event_type.as_str() != ACTIVITY_ITEM_CHANGED_EVENT {
        return Ok(false);
    }
    let event: Event = from_text(&stored.payload).map_err(|_| ReplayError::Parse)?;
    Ok(hidden_item_run_id(&event).is_some_and(|run_id| hidden_runs.contains(&run_id)))
}

pub(super) fn thread_update_envelope(
    id: &str,
    cursor: u64,
    event: &Event,
    stream_text: bool,
) -> Result<Envelope, ReplayError> {
    let text_chunk = if stream_text {
        activity_item_chunk(event)
    } else {
        None
    };
    let update = match text_chunk {
        Some(chunk) => ThreadUpdate {
            cursor,
            event: None,
            text_chunk: Some(chunk),
        },
        None => ThreadUpdate {
            cursor,
            event: Some(event_json(event, cursor)?),
            text_chunk: None,
        },
    };
    frames::record_frame(
        EnvelopeKind::Update,
        Some(id.to_string()),
        THREAD_STREAM,
        &update,
    )
    .ok_or(ReplayError::Internal)
}

fn activity_item_chunk(event: &Event) -> Option<TextChunk> {
    if event.event_type.as_str() != ACTIVITY_ITEM_CHANGED_EVENT {
        return None;
    }
    let payload = ActivityItemChanged::from_value(event.payload.clone()).ok()?;
    if !status_allows_text_chunk(&payload.item.status) {
        return None;
    }
    let offset = payload.continues_from?;
    let text = item_body_text(&payload.item)?;
    let chunk = text_from_utf16(text, offset)?;
    let recorded_at = Timestamp::new(event.occurred_at.as_str()).ok()?;
    let updated_at = Timestamp::new(payload.item.updated_at.as_str()).ok()?;
    let is_final = (payload.item.status == ACTIVITY_ITEM_STATUS_COMPLETED).then_some(true);
    Some(TextChunk {
        target_kind: TextChunkTargetKind::ActivityItem,
        target_id: payload.item.item_id.clone(),
        offset,
        chunk: chunk.to_string(),
        recorded_at,
        is_final,
        updated_at: Some(updated_at),
        pair_updated_at: None,
    })
}

fn status_allows_text_chunk(status: &str) -> bool {
    status == ACTIVITY_ITEM_STATUS_RUNNING || status == ACTIVITY_ITEM_STATUS_COMPLETED
}

fn item_body_text(item: &ActivityItemRecord) -> Option<&str> {
    match record_field(&item.body, ACTIVITY_ITEM_TEXT_FIELD) {
        Ok(CoreValue::Text(text)) => Some(text.as_str()),
        _ => None,
    }
}

fn text_from_utf16(text: &str, offset: u64) -> Option<&str> {
    let target = usize::try_from(offset).ok()?;
    let mut units = 0usize;
    for (index, character) in text.char_indices() {
        if units == target {
            return text.get(index..);
        }
        units = units.checked_add(character.len_utf16())?;
    }
    if units == target { Some("") } else { None }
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
        payload: thread_parts::core_value_json(&event.payload)
            .map_err(|_| ReplayError::Internal)?,
    };
    serde_json::to_value(wire).map_err(|_| ReplayError::Internal)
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
