mod common;

use std::time::Instant;

use common::TempHome;
use common::catalog::{
    PROJECT_ID, create_thread_with_cursor, expect_frame, open_socket, seed_ready_project,
    socket_pass, test_clock,
};
use common::rig::Rig;
use common::ws::WebSocketClient;
use raktar_client::{ThreadAction, ThreadEvent, ThreadPhase, ThreadView};
use raktar_core::{ACTIVITY_ITEM_CHANGED_EVENT, thread_stream};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, Event, ToValue, VALUE_VERSION, Value, to_text,
};
use raktar_server::command_task::LiveEvent;
use raktar_server::state_home;
use raktar_store::{CommandStatus, CommitRequest, EventFilter, NewEvent, Store, TargetKind};
use raktar_wire::{Envelope, EnvelopeKind, ThreadSnapshot, ThreadUpdate};
use serde_json::json;

const FIXED_TIME: &str = "2027-01-01T00:00:00Z";
const UPDATED_TIME: &str = "2027-01-01T00:00:01Z";
const THREAD_ID: &str = "thread-1";
const SUBSCRIPTION_ID: &str = "sub";
const LOG_STEP_COUNT: usize = 100;
const LOG_STEP_BYTES: usize = 1024;
const MAX_LOG_PAYLOAD_BYTES: usize = 6_000_000;

fn activity_item(
    item_id: &str,
    ordinal: u64,
    text: &str,
    status: &str,
    updated_at: &str,
) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: item_id.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: None,
        attempt_id: None,
        ordinal,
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
        updated_at: updated_at.to_string(),
    }
}

fn activity_event(event_id: &str, item: ActivityItemRecord, continues_from: Option<u64>) -> Event {
    Event {
        event_sequence: 0,
        event_id: event_id.to_string(),
        command_id: None,
        stream: thread_stream(THREAD_ID),
        stream_position: 1,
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

fn new_event(event: &Event) -> NewEvent {
    NewEvent {
        event_id: event.event_id.clone(),
        stream: event.stream.clone(),
        stream_position: i64::try_from(event.stream_position).expect("position fits"),
        event_type: event.event_type.clone(),
        occurred_at: 1,
        run_id: None,
        turn_step_id: None,
        payload: to_text(event).expect("event text"),
        schema_version: i64::try_from(VALUE_VERSION).expect("version fits"),
    }
}

async fn commit_activity(rig: &Rig, command_id: &str, mut event: Event) -> u64 {
    let request = CommitRequest {
        command_id: command_id.to_string(),
        target_kind: TargetKind::Thread,
        target: THREAD_ID.to_string(),
        target_stream: thread_stream(THREAD_ID),
        command_name: "activity-item".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: vec![new_event(&event)],
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
    };
    let result = rig
        .system
        .store_handle()
        .commit(request)
        .await
        .expect("commit activity item");
    let cursor = u64::try_from(result.outcome_sequence).expect("cursor fits");
    event.event_sequence = cursor;
    assert!(rig.system.handle().broadcast_live_for_test(LiveEvent {
        sequence: result.outcome_sequence,
        event,
    }));
    cursor
}

fn apply_frame(view: ThreadView, now: Instant, frame: &Envelope) -> ThreadView {
    let (view, action) = match &frame.kind {
        EnvelopeKind::Snapshot => {
            let snapshot: ThreadSnapshot =
                serde_json::from_value(frame.payload.clone()).expect("thread snapshot");
            view.apply(ThreadEvent::Snapshot(snapshot), now)
        }
        EnvelopeKind::Update => {
            let update: ThreadUpdate =
                serde_json::from_value(frame.payload.clone()).expect("thread update");
            view.apply(ThreadEvent::Update(update), now)
        }
        EnvelopeKind::Marker => view.apply(ThreadEvent::Marker, now),
        other => panic!("unexpected frame kind: {other:?}"),
    };
    assert_eq!(action, ThreadAction::None);
    view
}

async fn setup_thread(name: &str) -> (Rig, u64) {
    let rig = Rig::spawn_in(TempHome::new(name), test_clock())
        .await
        .ready()
        .await;
    seed_ready_project(&rig, PROJECT_ID, "Work").await;
    let cursor = create_thread_with_cursor(
        &rig.system.handle(),
        "cmd-thread",
        THREAD_ID,
        PROJECT_ID,
        "First",
    )
    .await;
    (rig, u64::try_from(cursor).expect("cursor fits"))
}

fn subscribe_thread(client: &mut WebSocketClient, payload: serde_json::Value) {
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some(SUBSCRIPTION_ID),
        "thread",
        payload,
    );
}

async fn open_view(
    rig: &Rig,
    pass: &str,
    now: Instant,
    stream_text: bool,
    created_cursor: u64,
) -> (WebSocketClient, ThreadView) {
    let mut client = open_socket(rig.port, pass);
    let payload = if stream_text {
        json!({"thread_id": THREAD_ID, "stream_text": true, "wait_for_marker": true})
    } else {
        json!({"thread_id": THREAD_ID, "wait_for_marker": true})
    };
    subscribe_thread(&mut client, payload);
    let snapshot = expect_frame(&mut client);
    let marker = expect_frame(&mut client);
    let (view, _) = ThreadView::new().apply(ThreadEvent::ViewOpened, now);
    let view = apply_frame(view, now, &snapshot);
    assert_eq!(view.cursor(), Some(created_cursor));
    let view = apply_frame(view, now, &marker);
    assert_eq!(view.phase(), ThreadPhase::Live);
    (client, view)
}

fn apply_full_item(
    client: &mut WebSocketClient,
    view: ThreadView,
    now: Instant,
    cursor: u64,
    text: &str,
) -> ThreadView {
    let frame = expect_frame(client);
    assert_eq!(frame.kind, EnvelopeKind::Update);
    assert_eq!(frame.payload["cursor"], cursor);
    assert!(frame.payload.get("text_chunk").is_none());
    assert_eq!(frame.payload["event"]["type"], ACTIVITY_ITEM_CHANGED_EVENT);
    assert_eq!(
        frame.payload["event"]["payload"]["item"]["body"]["text"],
        text
    );
    let view = apply_frame(view, now, &frame);
    assert_eq!(view.cursor(), Some(cursor));
    view
}

fn assert_resumed_chunk(frame: &Envelope, cursor: u64) {
    assert_eq!(frame.kind, EnvelopeKind::Update);
    assert_eq!(frame.payload["cursor"], cursor);
    assert!(frame.payload.get("event").is_none());
    let chunk = &frame.payload["text_chunk"];
    assert_eq!(chunk["target_kind"], "activity_item");
    assert_eq!(chunk["target_id"], "item-1");
    assert_eq!(chunk["offset"], 3);
    assert_eq!(chunk["chunk"], "lo");
    assert_eq!(chunk["recorded_at"], FIXED_TIME);
    assert_eq!(chunk["updated_at"], UPDATED_TIME);
    assert_eq!(chunk["final"], true);
}

async fn resume_chunk_view(
    rig: &Rig,
    pass: &str,
    now: Instant,
    view: ThreadView,
    from_cursor: u64,
) -> (WebSocketClient, ThreadView) {
    let mut client = open_socket(rig.port, pass);
    subscribe_thread(
        &mut client,
        json!({
            "thread_id": THREAD_ID,
            "cursor": from_cursor,
            "stream_text": true,
            "wait_for_marker": true
        }),
    );
    let chunk_frame = expect_frame(&mut client);
    let cursor = from_cursor + 1;
    assert_resumed_chunk(&chunk_frame, cursor);
    let view = apply_frame(view, now, &chunk_frame);
    let marker = expect_frame(&mut client);
    let view = apply_frame(view, now, &marker);
    assert_eq!(view.cursor(), Some(cursor));
    assert_eq!(view.phase(), ThreadPhase::Live);
    (client, view)
}

fn item_value(view: &ThreadView, item_id: &str) -> serde_json::Value {
    view.projection().expect("projection")["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["item_id"].as_str() == Some(item_id))
        .cloned()
        .expect("item")
}

fn item_text(view: &ThreadView, item_id: &str) -> String {
    item_value(view, item_id)["body"]["text"]
        .as_str()
        .expect("item text")
        .to_string()
}

fn assert_stopped_item_frame(frame: &Envelope, cursor: u64, status: &str) {
    assert_eq!(frame.kind, EnvelopeKind::Update);
    assert_eq!(frame.payload["cursor"], cursor);
    assert!(frame.payload.get("text_chunk").is_none());
    assert_eq!(frame.payload["event"]["type"], ACTIVITY_ITEM_CHANGED_EVENT);
    let item = &frame.payload["event"]["payload"]["item"];
    assert_eq!(item["status"], status);
    assert_eq!(item["body"]["text"], "Hello");
}

async fn assert_stopped_step_sends_full_item(name: &str, status: &str) {
    let (rig, created_cursor) = setup_thread(name).await;
    let now = Instant::now();
    let pass = socket_pass(&rig);
    let (mut client, view) = open_view(&rig, &pass, now, true, created_cursor).await;
    let first = activity_item("item-1", 1, "Hel", "running", FIXED_TIME);
    let c1 = commit_activity(&rig, "cmd-item-1", activity_event("evt-1", first, None)).await;
    let view = apply_full_item(&mut client, view, now, c1, "Hel");
    let last = activity_item("item-1", 1, "Hello", status, UPDATED_TIME);
    let c2 = commit_activity(&rig, "cmd-item-2", activity_event("evt-2", last, Some(3))).await;
    let live = expect_frame(&mut client);
    assert_stopped_item_frame(&live, c2, status);
    let view = apply_frame(view, now, &live);
    assert_eq!(item_value(&view, "item-1")["status"], status);
    drop(client);
    let mut resumed = open_socket(rig.port, &pass);
    subscribe_thread(
        &mut resumed,
        json!({
            "thread_id": THREAD_ID,
            "cursor": c1,
            "stream_text": true,
            "wait_for_marker": true
        }),
    );
    let replay = expect_frame(&mut resumed);
    assert_stopped_item_frame(&replay, c2, status);
    let view = apply_frame(view, now, &replay);
    let marker = expect_frame(&mut resumed);
    let view = apply_frame(view, now, &marker);
    assert_eq!(view.cursor(), Some(c2));
    assert_eq!(item_value(&view, "item-1")["status"], status);
    drop(resumed);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b32_interrupted_last_step_is_a_whole_item_live_and_on_resume() {
    assert_stopped_step_sends_full_item("text-chunks-interrupted", "interrupted").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b32_failed_last_step_is_a_whole_item_live_and_on_resume() {
    assert_stopped_step_sends_full_item("text-chunks-failed", "failed").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn text_chunks_reach_thread_view_with_chunks_full_items_and_resume() {
    let (rig, created_cursor) = setup_thread("text-chunks-e2e").await;
    let now = Instant::now();
    let pass = socket_pass(&rig);
    let (mut chunk_client, chunk_view) = open_view(&rig, &pass, now, true, created_cursor).await;
    let (mut full_client, full_view) = open_view(&rig, &pass, now, false, created_cursor).await;
    let first = activity_item("item-1", 1, "Hel", "running", FIXED_TIME);
    let c1 = commit_activity(&rig, "cmd-item-1", activity_event("evt-1", first, None)).await;
    let chunk_view = apply_full_item(&mut chunk_client, chunk_view, now, c1, "Hel");
    let full_view = apply_full_item(&mut full_client, full_view, now, c1, "Hel");
    drop(chunk_client);
    let second = activity_item("item-1", 1, "Hello", "completed", UPDATED_TIME);
    let c2 = commit_activity(&rig, "cmd-item-2", activity_event("evt-2", second, Some(3))).await;
    let full_view = apply_full_item(&mut full_client, full_view, now, c2, "Hello");
    let (mut resumed_client, chunk_view) =
        resume_chunk_view(&rig, &pass, now, chunk_view, c1).await;
    assert_eq!(chunk_view.cursor(), Some(c2));
    assert_eq!(item_text(&chunk_view, "item-1"), "Hello");
    assert_eq!(item_value(&chunk_view, "item-1")["status"], "completed");
    assert_eq!(
        item_value(&chunk_view, "item-1")["updated_at"],
        UPDATED_TIME
    );
    let third = activity_item("item-2", 2, "New", "running", FIXED_TIME);
    let c3 = commit_activity(&rig, "cmd-item-3", activity_event("evt-3", third, None)).await;
    let chunk_view = apply_full_item(&mut resumed_client, chunk_view, now, c3, "New");
    let full_view = apply_full_item(&mut full_client, full_view, now, c3, "New");
    assert_eq!(item_text(&chunk_view, "item-2"), "New");
    assert_eq!(item_text(&full_view, "item-1"), "Hello");
    assert_eq!(item_text(&full_view, "item-2"), "New");
    drop(resumed_client);
    drop(full_client);
    rig.shutdown().await;
}

fn commit_log_step(store: &mut Store, step: usize) {
    let text = "x".repeat((step + 1) * LOG_STEP_BYTES);
    let status = if step + 1 == LOG_STEP_COUNT {
        "completed"
    } else {
        "running"
    };
    let item = activity_item("item-1", 1, &text, status, FIXED_TIME);
    let continues_from =
        (step > 0).then(|| u64::try_from(step * LOG_STEP_BYTES).expect("offset fits"));
    let event = activity_event(&format!("evt-{step}"), item, continues_from);
    let request = CommitRequest {
        command_id: format!("log-cmd-{step}"),
        target_kind: TargetKind::Thread,
        target: THREAD_ID.to_string(),
        target_stream: thread_stream(THREAD_ID),
        command_name: "activity-item".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: vec![new_event(&event)],
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
    };
    store.commit(request).expect("commit log step");
}

#[test]
fn a_100_kb_answer_in_steps_stays_within_the_event_log_bound() {
    let home = TempHome::new("text-chunks-log-size");
    let path = state_home::database_path(&home.path);
    let mut store = Store::open(&path).expect("open store");
    for step in 0..LOG_STEP_COUNT {
        commit_log_step(&mut store, step);
    }
    let events = store.read_events(&EventFilter::default()).expect("events");
    assert_eq!(events.len(), LOG_STEP_COUNT);
    let bytes: usize = events.iter().map(|event| event.payload.len()).sum();
    assert!(bytes <= MAX_LOG_PAYLOAD_BYTES);
}
