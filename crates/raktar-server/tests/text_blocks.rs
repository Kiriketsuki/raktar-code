mod common;
mod provider_worker_support;
mod turn_support;

use std::sync::Arc;

use provider_worker_support::{
    WorkerRig, agent_settings, fake_agent_path, save_agent, start_rig, stop_rig,
};
use raktar_core::{ACTIVITY_ITEM_CHANGED_EVENT, DeliveryChoice};
use raktar_messages::{ActivityItemChanged, Event, FromValue, from_text};
use raktar_server::provider_worker::ProviderWorkerConfig;
use raktar_server::thread_parts::ThreadProjection;
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::EventFilter;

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

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        Ok(ServerTime {
            unix_seconds: FIXED_SECONDS,
            unix_millis: FIXED_MILLIS,
            timestamp: FIXED_TIME.to_string(),
        })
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
