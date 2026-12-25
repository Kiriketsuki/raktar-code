mod common;
mod provider_worker_support;
mod turn_support;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use provider_worker_support::{
    POLL, WAIT, WorkerRig, agent_settings, fake_agent_path, next_event, save_agent, start_rig,
    stop_rig,
};
use raktar_core::{ACTIVITY_ITEM_CHANGED_EVENT, DeliveryChoice};
use raktar_messages::{ActivityItemChanged, Event, FromValue, from_text};
use raktar_server::command_task::CommandSystem;
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::{
    ActivityBody, ActivityKind, ActivityStatus, ProviderEvent, ProviderWorkerConfig,
};
use raktar_server::state_home;
use raktar_server::thread_parts::ThreadProjection;
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::{EventFilter, Store};

const THREAD_ID: &str = "thread-1";
const USER_MESSAGE_ID: &str = "message-1";
const TEXT_FIELD: &str = "text";
const STREAM_FIRST_BLOCK: &str = "Start.\n\n";
const LONG_ANSWER_PARTS: usize = 2_000;
const LONG_ANSWER_PART_BYTES: usize = 50;
const LONG_ANSWER_BYTES: usize = 100_008;
const WRITE_TEST_PARTS: usize = 20_000;
const WRITE_TEST_PART_BYTES: usize = 5;
const WRITE_TEST_TEXT_BYTES: usize = 100_000;
// Fixed clock stops the 400 ms step and the 800 ms quiet release.
// The first turn also commits the conversation record.
const STORE_WRITE_BOUND_100KB: usize = 5;
const STORE_LATER_WRITE_BOUND_100KB: usize = 4;
const STORE_ACTIVITY_WRITE_BOUND_100KB: usize = 1;
// B140 stores the full text in the event payload and the row, so one step writes two copies of the text.
const STORE_BYTE_BOUND_100KB: usize = 2 * STORE_ACTIVITY_WRITE_BOUND_100KB * WRITE_TEST_TEXT_BYTES
    + STORE_WRITE_BOUND_100KB * STORE_WRITE_OVERHEAD_BOUND_BYTES;
const STORE_LATER_BYTE_BOUND_100KB: usize =
    2 * STORE_ACTIVITY_WRITE_BOUND_100KB * WRITE_TEST_TEXT_BYTES
        + STORE_LATER_WRITE_BOUND_100KB * STORE_WRITE_OVERHEAD_BOUND_BYTES;
// Each commit adds under 4 KiB for ids, command records, replies and record fields.
const STORE_WRITE_OVERHEAD_BOUND_BYTES: usize = 4_096;
const FIXED_SECONDS: i64 = 1_798_761_600;
const FIXED_MILLIS: i64 = 1_798_761_600_000;
const FIXED_TIME: &str = "2027-01-01T00:00:00Z";
const BEFORE_JUMP_SECONDS: i64 = 1_798_804_800;
const BEFORE_JUMP_MILLIS: i64 = 1_798_804_800_000;
const BEFORE_JUMP_TIME: &str = "2027-01-01T12:00:00Z";
const AFTER_JUMP_SECONDS: i64 = 1_798_801_200;
const AFTER_JUMP_MILLIS: i64 = 1_798_801_200_000;
const AFTER_JUMP_TIME: &str = "2027-01-01T11:00:00Z";
const MONO_START_MS: u64 = 1_000;
const MONO_AFTER_STEP_MS: u64 = 1_400;
const STREAM_TWO_FIRST_BLOCK: &str = "First block.\n\n";
const STREAM_TWO_SECOND_STEP: &str = "First block.\n\nSecond block.\n\n";
const STREAM_TWO_FULL: &str = "First block.\n\nSecond block.\n\nTail";

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        Ok(ServerTime {
            unix_seconds: FIXED_SECONDS,
            unix_millis: FIXED_MILLIS,
            timestamp: FIXED_TIME.to_string(),
        })
    }

    fn monotonic_ms(&self) -> u64 {
        0
    }
}

struct JumpBackClock {
    jumped_back: Arc<AtomicBool>,
    monotonic_ms: Arc<AtomicU64>,
}

impl Clock for JumpBackClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        if self.jumped_back.load(Ordering::SeqCst) {
            Ok(ServerTime {
                unix_seconds: AFTER_JUMP_SECONDS,
                unix_millis: AFTER_JUMP_MILLIS,
                timestamp: AFTER_JUMP_TIME.to_string(),
            })
        } else {
            Ok(ServerTime {
                unix_seconds: BEFORE_JUMP_SECONDS,
                unix_millis: BEFORE_JUMP_MILLIS,
                timestamp: BEFORE_JUMP_TIME.to_string(),
            })
        }
    }

    fn monotonic_ms(&self) -> u64 {
        self.monotonic_ms.load(Ordering::SeqCst)
    }
}

async fn start_rig_with_clock(name: &str, clock: Arc<dyn Clock>) -> WorkerRig {
    let home = common::TempHome::new(name);
    let workspace = home.path.join("workspace");
    std::fs::create_dir_all(&workspace).expect("create workspace");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let follow_up = FollowUpConfig {
        clock: clock.clone(),
        ..FollowUpConfig::default()
    };
    let mut system =
        CommandSystem::start_with_follow_up(store, identity, follow_up).expect("command system");
    let mut config = provider_worker_support::fast_config();
    config.clock = clock;
    let workers = system.start_provider_workers(config);
    WorkerRig {
        home,
        system,
        workers,
        workspace,
    }
}

async fn configure_stream_two_blocks(rig: &WorkerRig, second_file: &Path, end_file: &Path) {
    let arguments = vec![
        "--turn-script".to_string(),
        "stream-two-blocks".to_string(),
        "--stream-second-wait-for".to_string(),
        second_file.to_string_lossy().into_owned(),
        "--stream-end-wait-for".to_string(),
        end_file.to_string_lossy().into_owned(),
    ];
    save_agent(
        rig,
        "cmd-agent",
        agent_settings(&fake_agent_path(), &arguments),
    )
    .await;
    turn_support::seed_ready(rig, "project-1", THREAD_ID).await;
}

async fn start_stream_two_blocks_turn(rig: &WorkerRig) -> String {
    let handle = rig.system.handle();
    let reply = turn_support::send_message(
        &handle,
        "cmd-send-jump",
        THREAD_ID,
        USER_MESSAGE_ID,
        "Stream two blocks",
        DeliveryChoice::Automatic,
    )
    .await;
    let raktar_core::RunReply::MessageSent { run_id, .. } = reply else {
        panic!("expected MessageSent reply, got {reply:?}");
    };
    run_id
}

async fn wait_running_text(
    events: &mut tokio::sync::broadcast::Receiver<ProviderEvent>,
    expected: &str,
) {
    next_event(events, |event| match event {
        ProviderEvent::Activity { item, .. } => {
            item.kind == ActivityKind::Message
                && item.status == ActivityStatus::Running
                && matches!(&item.body, ActivityBody::Text { text } if text == expected)
        }
        _ => false,
    })
    .await;
}

async fn find_activity_event_updated_at(
    rig: &WorkerRig,
    run_id: &str,
    expected_text: &str,
) -> Option<String> {
    let stored = rig
        .system
        .store_handle()
        .read_events(EventFilter::default())
        .await
        .expect("stored events");
    for row in stored {
        if row.event_type != ACTIVITY_ITEM_CHANGED_EVENT {
            continue;
        }
        let event: Event = from_text(&row.payload).expect("decode event");
        let payload: ActivityItemChanged =
            ActivityItemChanged::from_value(event.payload).expect("decode activity payload");
        let item = &payload.item;
        if item.item_id != USER_MESSAGE_ID
            && item.run_id.as_deref() == Some(run_id)
            && item.item_type == raktar_core::ACTIVITY_ITEM_TYPE_MESSAGE
            && turn_support::body_text(item, TEXT_FIELD) == Some(expected_text)
        {
            return Some(item.updated_at.clone());
        }
    }
    None
}

async fn wait_activity_event_updated_at(
    rig: &WorkerRig,
    run_id: &str,
    expected_text: &str,
) -> String {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(updated_at) = find_activity_event_updated_at(rig, run_id, expected_text).await {
            return updated_at;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for activity event {expected_text:?}"
        );
        tokio::time::sleep(POLL).await;
    }
}

fn fixed_config() -> ProviderWorkerConfig {
    let mut config = provider_worker_support::fast_config();
    config.clock = Arc::new(FixedClock);
    config
}

async fn stream_rig(name: &str, parts: usize, part_bytes: usize, first_block: bool) -> WorkerRig {
    let rig = start_rig(name, fixed_config()).await;
    let mut arguments = vec![
        "--turn-script".to_string(),
        "stream-text".to_string(),
        "--stream-parts".to_string(),
        parts.to_string(),
        "--stream-part-bytes".to_string(),
        part_bytes.to_string(),
    ];
    if first_block {
        arguments.push("--stream-first-block".to_string());
    }
    save_agent(
        &rig,
        "cmd-agent",
        agent_settings(&fake_agent_path(), &arguments),
    )
    .await;
    turn_support::seed_ready(&rig, "project-1", THREAD_ID).await;
    rig
}

async fn run_turn(rig: &WorkerRig) -> ThreadProjection {
    run_turn_for(rig, "cmd-send-1", USER_MESSAGE_ID).await.1
}

async fn run_turn_for(
    rig: &WorkerRig,
    command_id: &str,
    message_id: &str,
) -> (String, ThreadProjection) {
    let handle = rig.system.handle();
    let reply = turn_support::send_message(
        &handle,
        command_id,
        THREAD_ID,
        message_id,
        "Stream the answer",
        DeliveryChoice::Automatic,
    )
    .await;
    let raktar_core::RunReply::MessageSent { run_id, .. } = reply else {
        panic!("expected MessageSent reply, got {reply:?}");
    };
    let projection = turn_support::wait_run_status(
        rig,
        THREAD_ID,
        &run_id,
        raktar_core::THREAD_STATUS_COMPLETED,
    )
    .await;
    (run_id, projection)
}

fn assistant_text(projection: &ThreadProjection) -> (String, String) {
    assistant_text_for_turn(projection, "", USER_MESSAGE_ID, false)
}

fn assistant_text_for_run(
    projection: &ThreadProjection,
    run_id: &str,
    user_message_id: &str,
) -> (String, String) {
    assistant_text_for_turn(projection, run_id, user_message_id, true)
}

fn assistant_text_for_turn(
    projection: &ThreadProjection,
    run_id: &str,
    user_message_id: &str,
    match_run: bool,
) -> (String, String) {
    let assistant: Vec<_> = projection
        .items
        .iter()
        .filter(|item| {
            item.item_id != user_message_id
                && (!match_run || item.run_id.as_deref() == Some(run_id))
                && item.item_type == raktar_core::ACTIVITY_ITEM_TYPE_MESSAGE
        })
        .collect();
    assert_eq!(assistant.len(), 1, "one assistant message item");
    let item_id = assistant[0].item_id.clone();
    let text = turn_support::body_text(assistant[0], TEXT_FIELD)
        .expect("assistant text")
        .to_string();
    (item_id, text)
}

async fn assistant_event_count(rig: &WorkerRig, item_id: &str) -> usize {
    let stored = rig
        .system
        .store_handle()
        .read_events(EventFilter::default())
        .await
        .expect("stored events");
    let mut count = 0usize;
    for row in stored {
        if row.event_type != ACTIVITY_ITEM_CHANGED_EVENT {
            continue;
        }
        let event: Event = from_text(&row.payload).expect("decode event");
        let payload: ActivityItemChanged =
            ActivityItemChanged::from_value(event.payload).expect("decode activity payload");
        if payload.item.item_id == item_id {
            count = count.saturating_add(1);
        }
    }
    count
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B133 and B140: a long answer makes few events and the final text is whole.
async fn b133_b140_long_answer_makes_few_events_and_the_final_text_is_whole() {
    let rig = stream_rig(
        "text-blocks-long",
        LONG_ANSWER_PARTS,
        LONG_ANSWER_PART_BYTES,
        true,
    )
    .await;
    let projection = run_turn(&rig).await;
    let (item_id, text) = assistant_text(&projection);
    let expected = format!(
        "{STREAM_FIRST_BLOCK}{}",
        "a".repeat(LONG_ANSWER_PARTS * LONG_ANSWER_PART_BYTES)
    );
    assert_eq!(text.len(), LONG_ANSWER_BYTES);
    assert_eq!(text, expected);
    let events = assistant_event_count(&rig, &item_id).await;
    assert!(events <= 3, "long answer made {events} item events");
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B140 and Owner note on the #431 review: count store writes and bytes.
async fn b140_100kb_in_20000_parts_store_writes_and_bytes() {
    let rig = stream_rig(
        "text-blocks-writes",
        WRITE_TEST_PARTS,
        WRITE_TEST_PART_BYTES,
        false,
    )
    .await;
    let store = rig.system.store_handle();
    store.reset_commit_write_stats();
    let (first_run, projection) = run_turn_for(&rig, "cmd-send-1", USER_MESSAGE_ID).await;
    let (item_id, text) = assistant_text_for_run(&projection, &first_run, USER_MESSAGE_ID);
    assert_eq!(text.len(), WRITE_TEST_TEXT_BYTES);
    assert_eq!(text, "a".repeat(WRITE_TEST_TEXT_BYTES));
    let events = assistant_event_count(&rig, &item_id).await;
    assert!(
        events <= STORE_ACTIVITY_WRITE_BOUND_100KB,
        "the whole answer made {events} item events"
    );
    let writes = store.commit_write_count();
    let bytes = store.commit_write_bytes();
    assert!(
        writes <= STORE_WRITE_BOUND_100KB,
        "the first turn made {writes} store writes"
    );
    assert!(
        bytes <= STORE_BYTE_BOUND_100KB,
        "the first turn made {writes} store writes and {bytes} bytes"
    );

    store.reset_commit_write_stats();
    let second_message = "message-2";
    let (second_run, projection) = run_turn_for(&rig, "cmd-send-2", second_message).await;
    let (second_item_id, second_text) =
        assistant_text_for_run(&projection, &second_run, second_message);
    assert_eq!(second_text, "a".repeat(WRITE_TEST_TEXT_BYTES));
    let second_events = assistant_event_count(&rig, &second_item_id).await;
    assert!(
        second_events <= STORE_ACTIVITY_WRITE_BOUND_100KB,
        "the later answer made {second_events} item events"
    );
    let later_writes = store.commit_write_count();
    let later_bytes = store.commit_write_bytes();
    assert!(
        later_writes <= STORE_LATER_WRITE_BOUND_100KB,
        "a later turn made {later_writes} store writes"
    );
    assert!(
        later_bytes <= STORE_LATER_BYTE_BOUND_100KB,
        "a later turn made {later_writes} store writes and {later_bytes} bytes"
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B136 and B140: a clock jump back still releases the next step after 400 ms.
async fn b136_b140_clock_jump_back_still_releases_next_step_after_400_ms() {
    let jumped_back = Arc::new(AtomicBool::new(false));
    let monotonic_ms = Arc::new(AtomicU64::new(MONO_START_MS));
    let clock: Arc<dyn Clock> = Arc::new(JumpBackClock {
        jumped_back: jumped_back.clone(),
        monotonic_ms: monotonic_ms.clone(),
    });
    let rig = start_rig_with_clock("text-blocks-clock-jump", clock).await;
    let second_file = rig.home.path.join("send-second.flag");
    let end_file = rig.home.path.join("send-end.flag");
    configure_stream_two_blocks(&rig, &second_file, &end_file).await;

    let mut events = rig.workers.subscribe();
    let run_id = start_stream_two_blocks_turn(&rig).await;
    wait_running_text(&mut events, STREAM_TWO_FIRST_BLOCK).await;
    let first_updated_at =
        wait_activity_event_updated_at(&rig, &run_id, STREAM_TWO_FIRST_BLOCK).await;
    assert_eq!(first_updated_at, BEFORE_JUMP_TIME);
    jumped_back.store(true, Ordering::SeqCst);
    monotonic_ms.store(MONO_AFTER_STEP_MS, Ordering::SeqCst);
    std::fs::write(&second_file, b"go").expect("write second marker");
    wait_running_text(&mut events, STREAM_TWO_SECOND_STEP).await;
    let second_updated_at =
        wait_activity_event_updated_at(&rig, &run_id, STREAM_TWO_SECOND_STEP).await;
    assert_eq!(second_updated_at, AFTER_JUMP_TIME);

    std::fs::write(&end_file, b"go").expect("write end marker");
    let projection = turn_support::wait_run_status(
        &rig,
        THREAD_ID,
        &run_id,
        raktar_core::THREAD_STATUS_COMPLETED,
    )
    .await;
    let (_, final_text) = assistant_text_for_run(&projection, &run_id, USER_MESSAGE_ID);
    assert_eq!(final_text, STREAM_TWO_FULL);
    stop_rig(rig).await;
}
