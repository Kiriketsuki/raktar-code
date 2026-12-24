use super::super::frames;
use super::live::dispatch_live_event;
use super::replay::{ReplayError, build_replay};
use super::thread::{snapshot_for_projection, thread_snapshot_envelope, thread_update_envelope};
use super::{CatalogSubscription, StreamState, SubscriptionKind};
use crate::command_task::LiveEvent;
use crate::thread_parts::{PageToken, ThreadProjection};
use raktar_core::{ACTIVITY_ITEM_CHANGED_EVENT, ThreadRecord, thread_stream};
use raktar_messages::{ActivityItemChanged, ActivityItemRecord, Event, ToValue, Value, to_text};
use raktar_store::StoredEvent;
use raktar_wire::{
    EnvelopeKind, THREAD_REPLAY_MAX_BYTES, THREAD_REPLAY_MAX_EVENTS, ThreadSnapshot,
};
use serde_json::json;

const FIXED_TIME: &str = "2027-01-01T00:00:00Z";

fn stored(seq: i64, stream: &str, event_type: &str) -> StoredEvent {
    StoredEvent {
        seq,
        event_id: format!("event-{seq}"),
        command_id: None,
        stream: stream.to_string(),
        stream_position: 1,
        event_type: event_type.to_string(),
        occurred_at: 0,
        run_id: None,
        turn_step_id: None,
        payload: String::new(),
        schema_version: 1,
    }
}

fn thread_projection(position: u64, has_older: bool, token: Option<u64>) -> ThreadProjection {
    ThreadProjection {
        thread: ThreadRecord {
            thread_id: "thread-1".to_string(),
            project_id: "project-1".to_string(),
            title: "First".to_string(),
            status: "idle".to_string(),
            provider: "local-acp".to_string(),
            model: "default".to_string(),
            permission_mode: "unrestricted".to_string(),
            work_style: "normal_work".to_string(),
            retired: false,
            retired_at: None,
            created_at: "2027-01-01T00:00:00Z".to_string(),
            updated_at: "2027-01-01T00:00:00Z".to_string(),
            last_visited_at: None,
            deleted_at: None,
        },
        runs: Vec::new(),
        attempts: Vec::new(),
        pending_requests: Vec::new(),
        items: Vec::new(),
        has_older_items: has_older,
        older_page_token: token.map(PageToken::from_ordinal),
        position,
        capability_report: None,
    }
}

fn thread_event(sequence: u64, thread_id: &str, event_type: &str) -> Event {
    Event {
        event_sequence: sequence,
        event_id: format!("event-{thread_id}-{sequence}"),
        command_id: None,
        stream: thread_stream(thread_id),
        stream_position: 1,
        event_type: event_type.to_string(),
        occurred_at: "2027-01-01T00:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload: Value::Record(Vec::new()),
    }
}

fn thread_live(sequence: i64, thread_id: &str, event_type: &str) -> LiveEvent {
    let sequence_u64 = u64::try_from(sequence).expect("positive sequence");
    LiveEvent {
        sequence,
        event: thread_event(sequence_u64, thread_id, event_type),
    }
}

fn item(item_id: &str, text: &str, status: &str) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: item_id.to_string(),
        thread_id: "thread-1".to_string(),
        run_id: None,
        attempt_id: None,
        ordinal: 1,
        item_type: "message".to_string(),
        status: status.to_string(),
        body: Value::Record(vec![
            ("role".to_string(), Value::Text("assistant".to_string())),
            ("maker".to_string(), Value::Text("agent".to_string())),
            ("text".to_string(), Value::Text(text.to_string())),
            (
                "created_at".to_string(),
                Value::Text(FIXED_TIME.to_string()),
            ),
        ]),
        updated_at: FIXED_TIME.to_string(),
    }
}

fn activity_event(sequence: u64, item: ActivityItemRecord, continues_from: Option<u64>) -> Event {
    Event {
        event_sequence: sequence,
        event_id: format!("item-event-{sequence}"),
        command_id: None,
        stream: thread_stream("thread-1"),
        stream_position: sequence,
        event_type: ACTIVITY_ITEM_CHANGED_EVENT.to_string(),
        occurred_at: FIXED_TIME.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: ActivityItemChanged {
            item,
            continues_from,
        }
        .to_value(),
    }
}

fn stored_activity(seq: i64, event: &Event) -> StoredEvent {
    StoredEvent {
        seq,
        event_id: event.event_id.clone(),
        command_id: None,
        stream: event.stream.clone(),
        stream_position: i64::try_from(event.stream_position).expect("position fits"),
        event_type: event.event_type.clone(),
        occurred_at: 0,
        run_id: None,
        turn_step_id: None,
        payload: to_text(event).expect("event text"),
        schema_version: 1,
    }
}

fn held_thread_subscription(id: &str) -> CatalogSubscription {
    let mut subscription =
        CatalogSubscription::new_thread(id.to_string(), 0, thread_stream("thread-1"));
    let snapshot = ThreadSnapshot {
        cursor: 0,
        projection: json!({}),
        older_page_token: None,
        has_older_items: Some(false),
    };
    let frame = thread_snapshot_envelope(id, &snapshot).expect("snapshot frame");
    subscription.first.push(frame);
    let marker = frames::marker_frame(id, frames::THREAD_STREAM, None).expect("marker frame");
    subscription.first.push(marker);
    subscription
}

#[test]
fn a9_b31_b145_thread_snapshot_carries_cursor_projection_and_page_fields() {
    let projection = thread_projection(9, true, Some(7));
    let frame = snapshot_for_projection(projection.clone())
        .and_then(|snapshot| {
            thread_snapshot_envelope("sub", &snapshot).ok_or(ReplayError::Internal)
        })
        .expect("snapshot frame");
    assert_eq!(frame.kind, EnvelopeKind::Snapshot);
    assert_eq!(frame.name, "thread");
    assert_eq!(frame.payload["cursor"], 9);
    assert_eq!(frame.payload["older_page_token"], "7");
    assert_eq!(frame.payload["has_older_items"], true);
    assert_eq!(
        frame.payload["projection"]["thread"]["thread_id"],
        "thread-1"
    );
    assert_eq!(frame.payload["projection"]["position"], 9);
    let minimal = snapshot_for_projection(ThreadProjection {
        has_older_items: false,
        older_page_token: None,
        ..projection
    })
    .expect("minimal snapshot");
    let minimal_frame = thread_snapshot_envelope("sub", &minimal).expect("minimal frame");
    assert!(minimal_frame.payload.get("older_page_token").is_none());
    assert_eq!(minimal_frame.payload["has_older_items"], false);
}

#[test]
fn a11_b35_thread_replay_over_event_bound_falls_back_to_snapshot() {
    let count = THREAD_REPLAY_MAX_EVENTS + 1;
    let events: Vec<StoredEvent> = (0..count)
        .map(|index| {
            let seq = i64::try_from(index + 1).expect("sequence fits");
            stored(seq, "thread:thread-1", "thread.renamed")
        })
        .collect();
    assert!(matches!(
        build_replay(SubscriptionKind::Thread, "sub", 0, &events, false),
        Err(ReplayError::SnapshotFallback)
    ));
}

#[test]
fn a11_b35_thread_replay_over_byte_bound_falls_back_to_snapshot() {
    let mut event = thread_event(1, "thread-1", "thread.renamed");
    event.event_id = "e".repeat(THREAD_REPLAY_MAX_BYTES + 1);
    let stored = StoredEvent {
        seq: 1,
        event_id: "event-1".to_string(),
        command_id: None,
        stream: "thread:thread-1".to_string(),
        stream_position: 1,
        event_type: "thread.renamed".to_string(),
        occurred_at: 0,
        run_id: None,
        turn_step_id: None,
        payload: raktar_messages::to_text(&event).expect("event text"),
        schema_version: 1,
    };
    assert!(matches!(
        build_replay(SubscriptionKind::Thread, "sub", 0, &[stored], false),
        Err(ReplayError::SnapshotFallback)
    ));
}

#[test]
fn b31_thread_live_event_matches_only_its_thread_stream() {
    let mut state = StreamState::new();
    state.subscriptions = vec![CatalogSubscription::new_thread(
        "sub".to_string(),
        4,
        thread_stream("thread-1"),
    )];
    let (next, alive) = dispatch_live_event(state, thread_live(5, "thread-2", "thread.renamed"));
    state = next;
    assert!(alive);
    assert!(state.next_frame().is_none());
    let (next, alive) = dispatch_live_event(state, thread_live(6, "thread-1", "thread.renamed"));
    state = next;
    assert!(alive);
    let frame = state.next_frame().expect("thread update");
    assert_eq!(frame.kind, EnvelopeKind::Update);
    assert_eq!(frame.payload["cursor"], 6);
    assert_eq!(state.subscriptions.first().map(|sub| sub.cursor), Some(6));
}

#[test]
fn a38_b187_thread_first_frames_held_overflow_ends_only_that_subscription() {
    let mut state = StreamState::new();
    state.subscriptions = vec![
        held_thread_subscription("held"),
        CatalogSubscription::new_thread("healthy".to_string(), 1_000, thread_stream("thread-1")),
    ];
    for sequence in 1..=1_001_i64 {
        let (next, alive) =
            dispatch_live_event(state, thread_live(sequence, "thread-1", "thread.renamed"));
        state = next;
        assert!(alive);
    }
    let frames: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
    let error = frames
        .iter()
        .find(|frame| frame.id.as_deref() == Some("held") && frame.kind == EnvelopeKind::Error)
        .expect("held error");
    assert_eq!(error.name, "thread");
    assert_eq!(error.payload["tag"], "internal-error");
    assert_eq!(error.payload["retryable"], true);
    assert_eq!(error.payload["details"]["reason"], "window-full");
    assert!(
        !frames
            .iter()
            .any(|frame| frame.id.as_deref() == Some("held") && frame.kind != EnvelopeKind::Error)
    );
    assert!(frames.iter().any(|frame| {
        frame.id.as_deref() == Some("healthy")
            && frame.kind == EnvelopeKind::Update
            && frame.payload["cursor"] == 1_001
    }));
    let (mut state, alive) =
        dispatch_live_event(state, thread_live(1_002, "thread-1", "thread.renamed"));
    assert!(alive);
    let frames: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].id.as_deref(), Some("healthy"));
    assert_eq!(frames[0].payload["cursor"], 1_002);
}

#[test]
fn b32_b141_thread_update_chunk_uses_utf16_offset_and_times() {
    let event = activity_event(6, item("item-1", "Hi 😀 there", "running"), Some(5));
    let frame = thread_update_envelope("sub", 6, &event, true).expect("frame");
    assert_eq!(frame.kind, EnvelopeKind::Update);
    assert_eq!(frame.name, "thread");
    assert_eq!(frame.payload["cursor"], 6);
    assert!(frame.payload.get("event").is_none());
    let chunk = &frame.payload["text_chunk"];
    assert_eq!(chunk["target_kind"], "activity_item");
    assert_eq!(chunk["target_id"], "item-1");
    assert_eq!(chunk["offset"], 5);
    assert_eq!(chunk["chunk"], " there");
    assert_eq!(chunk["recorded_at"], FIXED_TIME);
    assert_eq!(chunk["updated_at"], FIXED_TIME);
    assert!(chunk.get("final").is_none());
}

#[test]
fn b32_chunk_marks_final_when_item_completed_and_full_update_without_stream_text() {
    let event = activity_event(7, item("item-1", "Hello world", "completed"), Some(5));
    let chunk_frame = thread_update_envelope("sub", 7, &event, true).expect("chunk");
    assert_eq!(chunk_frame.payload["text_chunk"]["final"], true);
    let full_frame = thread_update_envelope("sub", 7, &event, false).expect("full");
    assert!(full_frame.payload.get("text_chunk").is_none());
    assert_eq!(full_frame.payload["cursor"], 7);
    assert_eq!(
        full_frame.payload["event"]["type"],
        ACTIVITY_ITEM_CHANGED_EVENT
    );
    assert_eq!(
        full_frame.payload["event"]["payload"]["item"]["body"]["text"],
        "Hello world"
    );
}

#[test]
fn b32_b141_thread_update_sends_whole_item_without_continues_from() {
    let event = activity_event(8, item("item-1", "New text", "running"), None);
    let frame = thread_update_envelope("sub", 8, &event, true).expect("frame");
    assert!(frame.payload.get("text_chunk").is_none());
    assert_eq!(
        frame.payload["event"]["payload"]["item"]["body"]["text"],
        "New text"
    );
}

#[test]
fn b32_stopped_item_status_sends_the_whole_item_in_place_of_a_chunk() {
    for status in ["interrupted", "failed", "cancelled"] {
        let event = activity_event(9, item("item-1", "Hello", status), Some(3));
        let frame = thread_update_envelope("sub", 9, &event, true).expect("frame");
        assert!(frame.payload.get("text_chunk").is_none(), "status {status}");
        assert_eq!(frame.payload["event"]["type"], ACTIVITY_ITEM_CHANGED_EVENT);
        assert_eq!(frame.payload["event"]["payload"]["item"]["status"], status);
        assert_eq!(
            frame.payload["event"]["payload"]["item"]["body"]["text"],
            "Hello"
        );
    }
}

#[test]
fn b32_b141_running_and_completed_steps_still_send_text_parts() {
    for (status, is_final) in [("running", None), ("completed", Some(true))] {
        let event = activity_event(10, item("item-1", "Hello", status), Some(3));
        let frame = thread_update_envelope("sub", 10, &event, true).expect("frame");
        assert!(frame.payload.get("event").is_none(), "status {status}");
        let chunk = &frame.payload["text_chunk"];
        assert_eq!(chunk["chunk"], "lo");
        match is_final {
            Some(value) => assert_eq!(chunk["final"], value),
            None => assert!(chunk.get("final").is_none()),
        }
    }
}

#[test]
fn b33_b188_thread_chunk_frame_is_the_same_for_live_and_replay() {
    let event = activity_event(6, item("item-1", "Hello world", "completed"), Some(5));
    let mut state = StreamState::new();
    state.subscriptions = vec![
        CatalogSubscription::new_thread("sub".to_string(), 5, thread_stream("thread-1"))
            .with_stream_text(true),
    ];
    let live = LiveEvent {
        sequence: 6,
        event: event.clone(),
    };
    let (mut state, alive) = dispatch_live_event(state, live);
    assert!(alive);
    let live_frame = state.next_frame().expect("live chunk");
    assert_eq!(live_frame.payload["text_chunk"]["chunk"], " world");
    let replay = build_replay(
        SubscriptionKind::Thread,
        "sub",
        5,
        &[stored_activity(6, &event)],
        true,
    )
    .expect("replay");
    assert_eq!(replay.cursor, 6);
    assert_eq!(replay.frames.len(), 1);
    assert_eq!(replay.frames[0].payload, live_frame.payload);
}

#[test]
fn b7_text_chunk_live_update_goes_through_the_subscription_window() {
    let event = activity_event(6, item("item-1", "Hello world", "completed"), Some(5));
    let mut state = StreamState::new();
    state.subscriptions = vec![
        CatalogSubscription::new_thread("sub".to_string(), 5, thread_stream("thread-1"))
            .with_stream_text(true),
    ];
    let live = LiveEvent { sequence: 6, event };
    let (mut state, alive) = dispatch_live_event(state, live);
    assert!(alive);
    assert_eq!(
        state
            .subscriptions
            .first()
            .expect("sub")
            .window
            .item_count(),
        1
    );
    let frame = state.next_frame().expect("frame");
    assert!(frame.payload.get("text_chunk").is_some());
    assert_eq!(
        state
            .subscriptions
            .first()
            .expect("sub")
            .window
            .item_count(),
        0
    );
}
