//! Integration tests for spec 05 text streaming and holding with an injected clock.
//! Covers rows A23-2, A23-3, and A24L-4.

mod common;
mod provider_worker_support;
mod turn_support;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use common::TempHome;
use common::catalog::{
    PROJECT_ID, create_thread_with_cursor, expect_frame, open_socket, seed_ready_project,
    socket_pass,
};
use common::rig::{HOST, RIG_SECRET, Rig};
use common::ws::WebSocketClient;
use provider_worker_support::{agent_settings, fake_agent_path, fast_config};
use raktar_client::{ThreadAction, ThreadEvent, ThreadPhase, ThreadView};
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_STATUS_COMPLETED, ACTIVITY_ITEM_STATUS_RUNNING,
    ACTIVITY_ITEM_TYPE_MESSAGE, ACTIVITY_ITEM_TYPE_REASONING, DeliveryChoice,
    TEXT_STEP_INTERVAL_MS, THREAD_STATUS_COMPLETED, utf16_length,
};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, Event, FromValue, Value, from_text, record_field,
};
use raktar_server::command_task::CommandSystem;
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::ProviderWorkerHandle;
use raktar_server::runtime::RuntimeState;
use raktar_server::state_home;
use raktar_server::thread_parts::ThreadProjection;
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::{EventFilter, Store};
use raktar_wire::{Envelope, EnvelopeKind, ThreadSnapshot, ThreadUpdate};
use serde_json::json;

const THREAD_ID: &str = "thread-1";
const USER_MESSAGE_ID: &str = "message-1";
const SUBSCRIPTION_ID: &str = "sub";
const THREAD_STREAM: &str = "thread";
const TEXT_FIELD: &str = "text";
const TITLE_FIELD: &str = "title";
const OUTPUT_FIELD: &str = "output";
const STEPS_FIELD: &str = "steps";
const ITEM_TYPE_PLAN: &str = "plan";
const ITEM_TYPE_PROPOSED_PLAN: &str = "proposed_plan";
const ITEM_TYPE_COMMAND: &str = "command";
const SECOND_FLAG_FILE: &str = "send-second.flag";
const END_FLAG_FILE: &str = "send-end.flag";
const FLAG_MARKER_BYTES: &[u8] = b"go";
const FIXED_SECONDS: i64 = 1_798_761_600;
const FIXED_MILLIS: i64 = 1_798_761_600_000;
const FIXED_TIME: &str = "2027-01-01T00:00:00Z";
const MONO_START_MS: u64 = 1_000;
const MONO_AFTER_STEP_MS: u64 = MONO_START_MS + TEXT_STEP_INTERVAL_MS;
const STREAM_FIRST_BLOCK: &str = "First block.\n\n";
const STREAM_SECOND_BLOCK: &str = "Second block.\n\n";
const STREAM_TWO_COMMITTED: &str = "First block.\n\nSecond block.\n\n";
const HELD_FIRST_BLOCK: &str = "First block.\n\n";
const HELD_PARTIAL_TAIL: &str = "Partial text without block end";
const HELD_FULL_TEXT: &str = "First block.\n\nPartial text without block end";
const HELD_PLAN_STEP: &str = "Step while text is held";
const HELD_PROPOSED_PLAN_TEXT: &str = "Proposed plan text without block end";
const HELD_TOOL_TITLE: &str = "Tool while text is held";
const HELD_TOOL_OUTPUT: &str = "Tool output while text is held.";
const THOUGHT_FIRST_BLOCK: &str = "First thought.\n\n";
const THOUGHT_COMMITTED: &str = "First thought.\n\nSecond thought.\n\n";
const THOUGHT_TAIL: &str = "Tail thought";
const THOUGHT_COMPLETED: &str = "First thought.\n\nSecond thought.\n\nTail thought";
const FIRST_EVENT_COUNT: usize = 1;
const SECOND_EVENT_COUNT: usize = 2;

struct StepClock {
    monotonic_ms: Arc<AtomicU64>,
}

impl Clock for StepClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        Ok(ServerTime {
            unix_seconds: FIXED_SECONDS,
            unix_millis: FIXED_MILLIS,
            timestamp: FIXED_TIME.to_string(),
        })
    }

    fn monotonic_ms(&self) -> u64 {
        self.monotonic_ms.load(Ordering::SeqCst)
    }
}

struct StreamRig {
    rig: Rig,
    workers: ProviderWorkerHandle,
    monotonic_ms: Arc<AtomicU64>,
}

impl StreamRig {
    fn advance_step(&self) {
        self.monotonic_ms
            .store(MONO_AFTER_STEP_MS, Ordering::SeqCst);
    }

    async fn wait_projection<F>(&self, mut predicate: F) -> ThreadProjection
    where
        F: FnMut(&ThreadProjection) -> bool,
    {
        let deadline = tokio::time::Instant::now() + common::WAIT_TIMEOUT;
        loop {
            let projection = raktar_server::thread_parts::thread_projection(
                &self.rig.system.store_handle(),
                THREAD_ID,
            )
            .await
            .expect("projection query")
            .expect("thread projection");
            if predicate(&projection) {
                return projection;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for thread projection"
            );
            tokio::time::sleep(provider_worker_support::POLL).await;
        }
    }

    async fn wait_completed(&self, run_id: &str) -> ThreadProjection {
        self.wait_projection(|projection| {
            projection
                .runs
                .iter()
                .any(|run| run.run_id == run_id && run.status == THREAD_STATUS_COMPLETED)
        })
        .await
    }

    async fn shutdown(self) {
        drop(self.workers);
        self.rig.shutdown().await;
    }
}

async fn setup_stream_thread(rig: &Rig, command_id: &str, agent_args: &[String]) -> u64 {
    let outcome = rig
        .system
        .handle()
        .save_local_agent_settings(command_id, agent_settings(&fake_agent_path(), agent_args))
        .await
        .expect("save agent settings");
    assert!(matches!(
        outcome,
        raktar_server::command_task::SettingsSaveOutcome::Saved(_)
    ));
    seed_ready_project(rig, PROJECT_ID, "Work").await;
    let cursor = create_thread_with_cursor(
        &rig.system.handle(),
        "cmd-thread",
        THREAD_ID,
        PROJECT_ID,
        "Stream thread",
    )
    .await;
    u64::try_from(cursor).expect("cursor fits")
}

async fn spawn_stream_rig(
    home: TempHome,
    command_id: &str,
    agent_args: Vec<String>,
) -> (StreamRig, u64) {
    let monotonic_ms = Arc::new(AtomicU64::new(MONO_START_MS));
    let clock: Arc<dyn Clock> = Arc::new(StepClock {
        monotonic_ms: monotonic_ms.clone(),
    });
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let follow_up = FollowUpConfig {
        clock: clock.clone(),
        ..FollowUpConfig::default()
    };
    let mut system = CommandSystem::start_with_follow_up(store, identity.clone(), follow_up)
        .expect("start command system");
    let mut config = fast_config();
    config.clock = clock.clone();
    let workers = system.start_provider_workers(config);
    let state = HttpState::new(
        home.path.clone(),
        identity,
        RuntimeState::new(RIG_SECRET.to_string()),
        clock,
    );
    let listener = tokio::net::TcpListener::bind((HOST, 0))
        .await
        .expect("bind listener");
    let port = listener.local_addr().expect("local addr").port();
    let server = HttpServer::spawn(listener, state.clone());
    let rig = Rig {
        home,
        state,
        server,
        port,
        system,
    }
    .ready()
    .await;
    let cursor = setup_stream_thread(&rig, command_id, &agent_args).await;
    let stream_rig = StreamRig {
        rig,
        workers,
        monotonic_ms,
    };
    (stream_rig, cursor)
}

fn flag_arg(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn two_wait_args(script: &str, second_flag: &Path, end_flag: &Path) -> Vec<String> {
    vec![
        "--turn-script".to_string(),
        script.to_string(),
        "--stream-second-wait-for".to_string(),
        flag_arg(second_flag),
        "--stream-end-wait-for".to_string(),
        flag_arg(end_flag),
    ]
}

fn write_flag(path: &Path) {
    std::fs::write(path, FLAG_MARKER_BYTES).expect("write flag file");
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

fn open_view(
    rig: &Rig,
    pass: &str,
    now: Instant,
    stream_text: bool,
    created_cursor: u64,
) -> (WebSocketClient, ThreadView) {
    let mut client = open_socket(rig.port, pass);
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some(SUBSCRIPTION_ID),
        THREAD_STREAM,
        json!({
            "thread_id": THREAD_ID,
            "stream_text": stream_text,
            "wait_for_marker": true
        }),
    );
    let snapshot = expect_frame(&mut client);
    let marker = expect_frame(&mut client);
    let (view, _) = ThreadView::new().apply(ThreadEvent::ViewOpened, now);
    let view = apply_frame(view, now, &snapshot);
    assert_eq!(view.cursor(), Some(created_cursor));
    let view = apply_frame(view, now, &marker);
    assert_eq!(view.phase(), ThreadPhase::Live);
    (client, view)
}

fn wait_assistant_item_frame(
    client: &mut WebSocketClient,
    mut view: ThreadView,
    now: Instant,
    run_id: &str,
) -> (ThreadView, Envelope) {
    loop {
        let frame = expect_frame(client);
        let is_assistant_event = frame.kind == EnvelopeKind::Update
            && frame.payload["event"]["type"] == ACTIVITY_ITEM_CHANGED_EVENT
            && frame.payload["event"]["payload"]["item"]["type"] == ACTIVITY_ITEM_TYPE_MESSAGE
            && frame.payload["event"]["payload"]["item"]["run_id"].as_str() == Some(run_id)
            && frame.payload["event"]["payload"]["item"]["item_id"].as_str()
                != Some(USER_MESSAGE_ID);
        view = apply_frame(view, now, &frame);
        if is_assistant_event {
            return (view, frame);
        }
    }
}

fn wait_item_update_for(
    client: &mut WebSocketClient,
    mut view: ThreadView,
    now: Instant,
    item_id: &str,
) -> (ThreadView, Envelope) {
    loop {
        let frame = expect_frame(client);
        let matches_chunk = frame.payload["text_chunk"]["target_id"].as_str() == Some(item_id);
        let matches_event = frame.payload["event"]["type"] == ACTIVITY_ITEM_CHANGED_EVENT
            && frame.payload["event"]["payload"]["item"]["item_id"].as_str() == Some(item_id);
        view = apply_frame(view, now, &frame);
        if frame.kind == EnvelopeKind::Update && (matches_chunk || matches_event) {
            return (view, frame);
        }
    }
}

fn stored_item_events(home: &TempHome, item_id: &str) -> Vec<ActivityItemChanged> {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let rows = store
        .read_events(&EventFilter::default())
        .expect("read events");
    let mut matched = Vec::new();
    for row in rows {
        if row.event_type != ACTIVITY_ITEM_CHANGED_EVENT {
            continue;
        }
        let event: Event = from_text(&row.payload).expect("decode event");
        let payload = ActivityItemChanged::from_value(event.payload).expect("decode item event");
        if payload.item.item_id == item_id {
            matched.push(payload);
        }
    }
    matched
}

fn field_text<'a>(item: &'a ActivityItemRecord, field: &str) -> Option<&'a str> {
    match record_field(&item.body, field) {
        Ok(Value::Text(text)) => Some(text.as_str()),
        _ => None,
    }
}

fn assert_running_chunk_frame(frame: &Envelope, item_id: &str, offset: u64) {
    assert!(frame.payload.get("event").is_none());
    let chunk = &frame.payload["text_chunk"];
    assert_eq!(chunk["target_kind"], "activity_item");
    assert_eq!(chunk["target_id"], item_id);
    assert_eq!(chunk["offset"], offset);
    assert_eq!(chunk["chunk"], STREAM_SECOND_BLOCK);
    assert!(chunk.get("final").is_none());
}

fn assert_running_full_frame(frame: &Envelope, item_id: &str, expected_text: &str) {
    assert!(frame.payload.get("text_chunk").is_none());
    assert_eq!(frame.payload["event"]["type"], ACTIVITY_ITEM_CHANGED_EVENT);
    let item = &frame.payload["event"]["payload"]["item"];
    assert_eq!(item["item_id"], item_id);
    assert_eq!(item["status"], ACTIVITY_ITEM_STATUS_RUNNING);
    assert_eq!(item["body"]["text"], expected_text);
}

fn assert_second_running_event(home: &TempHome, item_id: &str, expected_offset: u64) {
    let events = stored_item_events(home, item_id);
    assert_eq!(events.len(), SECOND_EVENT_COUNT);
    assert_eq!(events[1].item.status, ACTIVITY_ITEM_STATUS_RUNNING);
    assert_eq!(
        field_text(&events[1].item, TEXT_FIELD),
        Some(STREAM_TWO_COMMITTED)
    );
    assert_eq!(events[1].continues_from, Some(expected_offset));
}

// Spec 05 A45 and B141 (row A23-2): running step sends chunk to stream client and full item otherwise.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a45_b141_running_block_step_sends_chunk_and_full_item() {
    let home = TempHome::new("spec05-text-chunk-vs-full");
    let second_flag = home.path.join(SECOND_FLAG_FILE);
    let end_flag = home.path.join(END_FLAG_FILE);
    let agent_args = two_wait_args("stream-two-blocks", &second_flag, &end_flag);
    let (stream_rig, created_cursor) = spawn_stream_rig(home, "cmd-agent-a23-2", agent_args).await;
    let now = Instant::now();
    let pass = socket_pass(&stream_rig.rig);
    let (mut client_a, view_a) = open_view(&stream_rig.rig, &pass, now, true, created_cursor);
    let (mut client_b, view_b) = open_view(&stream_rig.rig, &pass, now, false, created_cursor);
    let run_id = turn_support::send_run_id(
        &stream_rig.rig.system.handle(),
        "cmd-send-a23-2",
        THREAD_ID,
        USER_MESSAGE_ID,
        "Stream two blocks",
        DeliveryChoice::Automatic,
    )
    .await;
    let (view_a, first_a) = wait_assistant_item_frame(&mut client_a, view_a, now, &run_id);
    let (view_b, first_b) = wait_assistant_item_frame(&mut client_b, view_b, now, &run_id);
    let item_id = first_a.payload["event"]["payload"]["item"]["item_id"]
        .as_str()
        .expect("assistant item id")
        .to_string();
    assert_running_full_frame(&first_a, &item_id, STREAM_FIRST_BLOCK);
    assert_running_full_frame(&first_b, &item_id, STREAM_FIRST_BLOCK);
    assert_eq!(
        stored_item_events(&stream_rig.rig.home, &item_id).len(),
        FIRST_EVENT_COUNT
    );
    stream_rig.advance_step();
    write_flag(&second_flag);
    let (_, second_a) = wait_item_update_for(&mut client_a, view_a, now, &item_id);
    let (_, second_b) = wait_item_update_for(&mut client_b, view_b, now, &item_id);
    let offset = u64::try_from(utf16_length(STREAM_FIRST_BLOCK)).expect("offset fits");
    assert_running_chunk_frame(&second_a, &item_id, offset);
    assert_running_full_frame(&second_b, &item_id, STREAM_TWO_COMMITTED);
    assert_second_running_event(&stream_rig.rig.home, &item_id, offset);
    write_flag(&end_flag);
    stream_rig.wait_completed(&run_id).await;
    drop(client_a);
    drop(client_b);
    stream_rig.shutdown().await;
}

fn plan_has_step(item: &ActivityItemRecord, expected: &str) -> bool {
    let Ok(Value::List(steps)) = record_field(&item.body, STEPS_FIELD) else {
        return false;
    };
    steps.iter().any(
        |step| matches!(record_field(step, TEXT_FIELD), Ok(Value::Text(text)) if text == expected),
    )
}

fn assistant_messages<'a>(
    projection: &'a ThreadProjection,
    run_id: &str,
) -> Vec<&'a ActivityItemRecord> {
    projection
        .items
        .iter()
        .filter(|item| {
            item.item_id != USER_MESSAGE_ID
                && item.item_type == ACTIVITY_ITEM_TYPE_MESSAGE
                && item.run_id.as_deref() == Some(run_id)
        })
        .collect()
}

fn has_plan_tool_and_first_block(projection: &ThreadProjection, run_id: &str) -> bool {
    let has_plan = projection
        .items
        .iter()
        .any(|item| item.item_type == ITEM_TYPE_PLAN && plan_has_step(item, HELD_PLAN_STEP));
    let has_proposed_plan = projection.items.iter().any(|item| {
        item.item_type == ITEM_TYPE_PROPOSED_PLAN
            && field_text(item, TEXT_FIELD) == Some(HELD_PROPOSED_PLAN_TEXT)
    });
    let has_tool = projection.items.iter().any(|item| {
        item.item_type == ITEM_TYPE_COMMAND
            && field_text(item, TITLE_FIELD) == Some(HELD_TOOL_TITLE)
            && field_text(item, OUTPUT_FIELD) == Some(HELD_TOOL_OUTPUT)
    });
    let has_first_block = assistant_messages(projection, run_id)
        .iter()
        .any(|item| field_text(item, TEXT_FIELD) == Some(HELD_FIRST_BLOCK));
    has_plan && has_proposed_plan && has_tool && has_first_block
}

// Spec 05 A42 and B133 (row A23-3): partial text stays held while plan and tool updates commit.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a42_b133_held_partial_text_waits_behind_plan_and_tool() {
    let home = TempHome::new("spec05-hold-text-plan-tool");
    let end_flag = home.path.join(END_FLAG_FILE);
    let agent_args = vec![
        "--turn-script".to_string(),
        "hold-text-with-plan-and-tool".to_string(),
        "--stream-end-wait-for".to_string(),
        flag_arg(&end_flag),
    ];
    let (stream_rig, _) = spawn_stream_rig(home, "cmd-agent-a23-3", agent_args).await;
    let run_id = turn_support::send_run_id(
        &stream_rig.rig.system.handle(),
        "cmd-send-a23-3",
        THREAD_ID,
        USER_MESSAGE_ID,
        "Hold text with plan and tool",
        DeliveryChoice::Automatic,
    )
    .await;
    let held = stream_rig
        .wait_projection(|projection| has_plan_tool_and_first_block(projection, &run_id))
        .await;
    let running = assistant_messages(&held, &run_id);
    assert_eq!(running.len(), FIRST_EVENT_COUNT);
    assert_eq!(field_text(running[0], TEXT_FIELD), Some(HELD_FIRST_BLOCK));
    assert!(
        !field_text(running[0], TEXT_FIELD)
            .unwrap_or_default()
            .contains(HELD_PARTIAL_TAIL),
        "partial text leaked before block end"
    );
    write_flag(&end_flag);
    let done = stream_rig.wait_completed(&run_id).await;
    let messages = assistant_messages(&done, &run_id);
    assert_eq!(messages.len(), FIRST_EVENT_COUNT);
    assert_eq!(field_text(messages[0], TEXT_FIELD), Some(HELD_FULL_TEXT));
    stream_rig.shutdown().await;
}

fn reasoning_for_run<'a>(
    projection: &'a ThreadProjection,
    run_id: &str,
) -> Option<&'a ActivityItemRecord> {
    projection.items.iter().find(|item| {
        item.item_type == ACTIVITY_ITEM_TYPE_REASONING && item.run_id.as_deref() == Some(run_id)
    })
}

async fn wait_running_reasoning(
    stream_rig: &StreamRig,
    run_id: &str,
    expected_text: &str,
) -> String {
    let projection = stream_rig
        .wait_projection(|projection| {
            let Some(item) = reasoning_for_run(projection, run_id) else {
                return false;
            };
            let text = field_text(item, TEXT_FIELD).unwrap_or_default();
            assert!(
                !text.contains(THOUGHT_TAIL),
                "tail thought leaked early: {text:?}"
            );
            item.status == ACTIVITY_ITEM_STATUS_RUNNING && text == expected_text
        })
        .await;
    reasoning_for_run(&projection, run_id)
        .expect("running reasoning item")
        .item_id
        .clone()
}

// Spec 05 A42 and B133 (row A24L-4): thought blocks stream by step and hold the tail until end.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a42_b133_thought_blocks_stream_and_hold_tail_until_end() {
    let home = TempHome::new("spec05-thought-blocks");
    let second_flag = home.path.join(SECOND_FLAG_FILE);
    let end_flag = home.path.join(END_FLAG_FILE);
    let agent_args = two_wait_args("stream-two-thought-blocks", &second_flag, &end_flag);
    let (stream_rig, _) = spawn_stream_rig(home, "cmd-agent-a24l-4", agent_args).await;
    let run_id = turn_support::send_run_id(
        &stream_rig.rig.system.handle(),
        "cmd-send-a24l-4",
        THREAD_ID,
        USER_MESSAGE_ID,
        "Stream two thought blocks",
        DeliveryChoice::Automatic,
    )
    .await;
    let first_id = wait_running_reasoning(&stream_rig, &run_id, THOUGHT_FIRST_BLOCK).await;
    stream_rig.advance_step();
    write_flag(&second_flag);
    let second_id = wait_running_reasoning(&stream_rig, &run_id, THOUGHT_COMMITTED).await;
    assert_eq!(second_id, first_id);
    write_flag(&end_flag);
    let done = stream_rig.wait_completed(&run_id).await;
    let completed = reasoning_for_run(&done, &run_id).expect("completed reasoning item");
    assert_eq!(completed.item_id, first_id);
    assert_eq!(completed.status, ACTIVITY_ITEM_STATUS_COMPLETED);
    assert_eq!(field_text(completed, TEXT_FIELD), Some(THOUGHT_COMPLETED));
    stream_rig.shutdown().await;
}
