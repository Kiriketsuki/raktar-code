use super::super::frames;
use super::live::dispatch_live_event;
use super::replay::{ReplayError, build_replay};
use super::thread::{snapshot_for_projection, thread_snapshot_envelope};
use super::{CatalogSubscription, StreamState, SubscriptionKind};
use crate::command_task::LiveEvent;
use crate::thread_parts::{PageToken, ThreadProjection};
use raktar_core::{ThreadRecord, thread_stream};
use raktar_messages::{Event, Value};
use raktar_store::StoredEvent;
use raktar_wire::{
    EnvelopeKind, THREAD_REPLAY_MAX_BYTES, THREAD_REPLAY_MAX_EVENTS, ThreadSnapshot,
};
use serde_json::json;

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
            deleted_at: None,
        },
        runs: Vec::new(),
        pending_requests: Vec::new(),
        items: Vec::new(),
        has_older_items: has_older,
        older_page_token: token.map(PageToken::from_ordinal),
        position,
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
        build_replay(SubscriptionKind::Thread, "sub", 0, &events),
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
        build_replay(SubscriptionKind::Thread, "sub", 0, &[stored]),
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
