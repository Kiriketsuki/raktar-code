mod common;

use std::sync::Arc;
use std::time::Duration;

use common::QUIET_WAIT;
use common::http::{issue_pass, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use raktar_core::{
    LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult, RecordProviderCheck,
    THREAD_RENAMED_EVENT, THREAD_RETIRED_EVENT, WORK_STYLE_NORMAL, thread_stream,
};
use raktar_messages::{Event, VALUE_VERSION, Value, to_text};
use raktar_server::command_task::{
    CommandOutcome, CommandReply, CreateThreadInput, LiveEvent, ThreadCreateOutcome,
};
use raktar_store::{CommandStatus, CommitRequest, NewEvent, TargetKind};
use raktar_wire::{Envelope, EnvelopeKind};
use serde_json::{Value as JsonValue, json};

const BASE_SECONDS: i64 = 1_798_761_600;
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const THREAD_ID: &str = "thread-1";
const LAG_EVENTS: usize = 513;
const OVERFLOW_EVENTS: usize = 1_001;
const SEED_EVENT_TYPE: &str = THREAD_RENAMED_EVENT;

fn session_token(port: u16) -> String {
    let response = start_session(port, &token_for_seconds(BASE_SECONDS));
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn open_socket(port: u16, session: &str) -> WebSocketClient {
    let response = issue_pass(port, session);
    assert_eq!(response.status, 200);
    let pass = response.json()["payload"]["pass"]
        .as_str()
        .expect("pass")
        .to_string();
    match connect(port, &format!("/v1/socket?pass={pass}")) {
        Handshake::Open(client) => client,
        Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
    }
}

fn expect_frame(client: &mut WebSocketClient) -> Envelope {
    match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed while waiting for a frame"),
        WsRead::Timeout => panic!("timed out waiting for a frame"),
    }
}

fn subscribe_thread(client: &mut WebSocketClient, id: &str, thread_id: &str, extra: JsonValue) {
    let mut payload = json!({"thread_id": thread_id});
    if let (Some(target), Some(extra)) = (payload.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            target.insert(key.clone(), value.clone());
        }
    }
    client.send_envelope(EnvelopeKind::Subscribe, Some(id), "thread", payload);
}

fn assert_thread_snapshot(envelope: &Envelope, id: &str, cursor: u64) {
    assert_eq!(envelope.kind, EnvelopeKind::Snapshot);
    assert_eq!(envelope.id.as_deref(), Some(id));
    assert_eq!(envelope.name, "thread");
    assert_eq!(envelope.payload["cursor"], cursor);
    assert_eq!(
        envelope.payload["projection"]["thread"]["thread_id"],
        THREAD_ID
    );
    assert_eq!(envelope.payload["has_older_items"], false);
    assert!(envelope.payload.get("older_page_token").is_none());
}
fn assert_thread_marker(envelope: &Envelope, id: &str) {
    assert_eq!(envelope.kind, EnvelopeKind::Marker);
    assert_eq!(envelope.id.as_deref(), Some(id));
    assert_eq!(envelope.name, "thread");
    assert_eq!(envelope.payload, json!({}));
}
fn assert_thread_update(envelope: &Envelope, id: &str, cursor: u64, event_type: &str) {
    assert_eq!(envelope.kind, EnvelopeKind::Update);
    assert_eq!(envelope.id.as_deref(), Some(id));
    assert_eq!(envelope.name, "thread");
    assert_eq!(envelope.payload["cursor"], cursor);
    assert_eq!(envelope.payload["event"]["type"], event_type);
    assert_eq!(envelope.payload["event"]["event_sequence"], cursor);
    assert_eq!(
        envelope.payload["event"]["stream"],
        thread_stream(THREAD_ID)
    );
    assert!(envelope.payload.get("text_chunk").is_none());
}
fn accepted_cursor(reply: CommandReply) -> u64 {
    match reply.outcome {
        CommandOutcome::Accepted { cursor, .. } => {
            u64::try_from(cursor).expect("cursor is positive")
        }
        other => panic!("expected accepted reply, got {other:?}"),
    }
}
async fn seed_provider(rig: &Rig) {
    let handle = rig.system.handle();
    let check = RecordProviderCheck {
        command_id: "cmd-provider".to_string(),
        event_id: "evt-provider".to_string(),
        stream: String::new(),
        occurred_at: "2027-01-01T00:00:00Z".to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: "2027-01-01T00:00:00Z".to_string(),
        result: ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    };
    handle
        .record_provider_check(check)
        .await
        .expect("provider check");
}
async fn create_project(rig: &Rig) {
    let folder = rig.home.path.join("work");
    std::fs::create_dir_all(&folder).expect("work folder");
    let project = rig
        .system
        .handle()
        .create_project(
            "cmd-project",
            "project-1",
            "Project",
            &folder.to_string_lossy(),
            false,
        )
        .await
        .expect("project");
    assert!(matches!(project.outcome, CommandOutcome::Accepted { .. }));
}

async fn prepare_rig(name: &str) -> (Rig, u64) {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn(name, Arc::clone(&clock)).await.ready().await;
    seed_provider(&rig).await;
    create_project(&rig).await;
    let created = rig
        .system
        .handle()
        .create_thread(CreateThreadInput {
            command_id: "cmd-thread",
            thread_id: Some(THREAD_ID),
            project_id: "project-1",
            title: "First",
            provider: LOCAL_PROVIDER_ID,
            model: "default",
            permission_mode: PERMISSION_MODE_UNRESTRICTED,
            work_style: WORK_STYLE_NORMAL,
        })
        .await
        .expect("thread");
    let cursor = match created.outcome {
        ThreadCreateOutcome::Accepted { cursor, .. } => {
            u64::try_from(cursor).expect("cursor is positive")
        }
        other => panic!("expected accepted thread, got {other:?}"),
    };
    (rig, cursor)
}

async fn rename_thread(rig: &Rig, command_id: &str, title: &str) -> u64 {
    let reply = rig
        .system
        .handle()
        .rename_thread(command_id, THREAD_ID, title)
        .await
        .expect("rename");
    accepted_cursor(reply)
}

async fn retire_thread(rig: &Rig, command_id: &str) -> u64 {
    let reply = rig
        .system
        .handle()
        .retire_thread(command_id, THREAD_ID)
        .await
        .expect("retire");
    accepted_cursor(reply)
}

async fn delete_thread(rig: &Rig, command_id: &str) -> u64 {
    let reply = rig
        .system
        .handle()
        .delete_thread(command_id, THREAD_ID)
        .await
        .expect("delete");
    accepted_cursor(reply)
}

fn seed_event(index: usize, sequence: i64) -> Event {
    Event {
        event_sequence: u64::try_from(sequence).expect("sequence is positive"),
        event_id: format!("seed-event-{index}"),
        command_id: None,
        stream: thread_stream(THREAD_ID),
        stream_position: u64::try_from(index + 1).expect("position is positive"),
        event_type: SEED_EVENT_TYPE.to_string(),
        occurred_at: "2027-01-01T00:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload: Value::Record(Vec::new()),
    }
}

fn new_seed_event(event: &Event) -> NewEvent {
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

async fn seed_thread_events(rig: &Rig, count: usize) -> Vec<LiveEvent> {
    let events: Vec<Event> = (0..count).map(|index| seed_event(index, 0)).collect();
    let request = CommitRequest {
        command_id: "seed-command".to_string(),
        target_kind: TargetKind::Thread,
        target: THREAD_ID.to_string(),
        target_stream: thread_stream(THREAD_ID),
        command_name: "seed".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: events.iter().map(new_seed_event).collect(),
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
    };
    let result = rig
        .system
        .store_handle()
        .commit(request)
        .await
        .expect("seed commit");
    let count_i64 = i64::try_from(count).expect("count fits");
    let first_sequence = result
        .outcome_sequence
        .checked_sub(count_i64 - 1)
        .expect("first sequence");
    events
        .into_iter()
        .enumerate()
        .map(|(offset, mut event)| {
            let offset = i64::try_from(offset).expect("offset fits");
            let sequence = first_sequence + offset;
            event.event_sequence = u64::try_from(sequence).expect("sequence is positive");
            LiveEvent { sequence, event }
        })
        .collect()
}

fn broadcast_all(rig: &Rig, live: Vec<LiveEvent>) {
    let handle = rig.system.handle();
    for event in live {
        assert!(handle.broadcast_live_for_test(event));
    }
}

async fn run_blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(work).await {
        Ok(value) => value,
        Err(_) => panic!("blocking task failed"),
    }
}

fn current_thread_runtime() -> tokio::runtime::Runtime {
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => panic!("build runtime"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a23_b145_b31_thread_marker_precedes_live_thread_events() {
    let (rig, created_cursor) = prepare_rig("socket-thread-events").await;
    let session = session_token(rig.port);
    let mut client = open_socket(rig.port, &session);
    subscribe_thread(
        &mut client,
        "sub",
        THREAD_ID,
        json!({"wait_for_marker": true}),
    );
    assert_thread_snapshot(&expect_frame(&mut client), "sub", created_cursor);
    let renamed = rename_thread(&rig, "cmd-rename", "Renamed").await;
    assert_thread_marker(&expect_frame(&mut client), "sub");
    let update = expect_frame(&mut client);
    assert_thread_update(&update, "sub", renamed, THREAD_RENAMED_EVENT);
    assert_eq!(update.payload["event"]["payload"]["title"], "Renamed");
    let retired = retire_thread(&rig, "cmd-retire").await;
    let update = expect_frame(&mut client);
    assert_thread_update(&update, "sub", retired, THREAD_RETIRED_EVENT);
    assert_eq!(update.payload["event"]["payload"]["retired"], true);
    let deleted = delete_thread(&rig, "cmd-delete").await;
    let update = expect_frame(&mut client);
    assert_thread_update(&update, "sub", deleted, "thread.deleted");
    assert!(matches!(client.recv(QUIET_WAIT), WsRead::Timeout));
    client.send_envelope(EnvelopeKind::Subscribe, Some("after"), "catalog", json!({}));
    assert_eq!(expect_frame(&mut client).kind, EnvelopeKind::Snapshot);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a11_b33_thread_resume_replays_above_cursor_then_marker_has_no_cursor() {
    let (rig, created_cursor) = prepare_rig("socket-thread-replay").await;
    let session = session_token(rig.port);
    let mut client = open_socket(rig.port, &session);
    let renamed = rename_thread(&rig, "cmd-rename", "Renamed").await;
    let retired = retire_thread(&rig, "cmd-retire").await;
    subscribe_thread(
        &mut client,
        "sub",
        THREAD_ID,
        json!({"cursor": created_cursor, "wait_for_marker": true}),
    );
    let first = expect_frame(&mut client);
    assert_thread_update(&first, "sub", renamed, THREAD_RENAMED_EVENT);
    let second = expect_frame(&mut client);
    assert_thread_update(&second, "sub", retired, THREAD_RETIRED_EVENT);
    assert_thread_marker(&expect_frame(&mut client), "sub");
    let deleted = delete_thread(&rig, "cmd-delete").await;
    let live = expect_frame(&mut client);
    assert_thread_update(&live, "sub", deleted, "thread.deleted");
    assert!(matches!(client.recv(QUIET_WAIT), WsRead::Timeout));
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a39_b188_thread_lag_fills_gap_in_order_without_snapshot() {
    let runtime = current_thread_runtime();
    runtime.block_on(async {
        let (rig, created_cursor) = prepare_rig("socket-thread-a39-fill").await;
        let session = session_token(rig.port);
        let port = rig.port;
        let mut client = run_blocking(move || {
            let mut client = open_socket(port, &session);
            subscribe_thread(
                &mut client,
                "sub",
                THREAD_ID,
                json!({"wait_for_marker": true}),
            );
            assert_thread_snapshot(&expect_frame(&mut client), "sub", created_cursor);
            assert_thread_marker(&expect_frame(&mut client), "sub");
            client
        })
        .await;
        let events = seed_thread_events(&rig, LAG_EVENTS).await;
        broadcast_all(&rig, events);
        let frames = run_blocking(move || {
            let frames: Vec<Envelope> = std::iter::from_fn(|| Some(expect_frame(&mut client)))
                .take(LAG_EVENTS)
                .collect();
            assert!(matches!(client.recv(QUIET_WAIT), WsRead::Timeout));
            frames
        })
        .await;
        assert_eq!(frames.len(), LAG_EVENTS);
        for (index, frame) in frames.iter().enumerate() {
            let cursor = created_cursor + u64::try_from(index + 1).expect("offset");
            assert_thread_update(frame, "sub", cursor, SEED_EVENT_TYPE);
        }
        rig.shutdown().await;
    });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a39_b188_thread_lag_over_window_ends_subscription_with_window_full() {
    let runtime = current_thread_runtime();
    runtime.block_on(async {
        let (rig, created_cursor) = prepare_rig("socket-thread-a39-overflow").await;
        let session = session_token(rig.port);
        let port = rig.port;
        let mut client = run_blocking(move || {
            let mut client = open_socket(port, &session);
            subscribe_thread(
                &mut client,
                "sub",
                THREAD_ID,
                json!({"wait_for_marker": true}),
            );
            assert_thread_snapshot(&expect_frame(&mut client), "sub", created_cursor);
            assert_thread_marker(&expect_frame(&mut client), "sub");
            client
        })
        .await;
        let events = seed_thread_events(&rig, OVERFLOW_EVENTS).await;
        broadcast_all(&rig, events);
        let error = run_blocking(move || expect_frame(&mut client)).await;
        assert_eq!(error.kind, EnvelopeKind::Error);
        assert_eq!(error.name, "thread");
        assert_eq!(error.payload["tag"], "internal-error");
        assert_eq!(error.payload["retryable"], true);
        assert_eq!(error.payload["details"]["reason"], "window-full");
        rig.shutdown().await;
    });
}
