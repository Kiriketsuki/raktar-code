//! Proof test for spec 05 A44 and B140 committed text block survival across mid-turn crash.
//! Drives the command system and provider worker with an injected clock to avoid timer races.

mod common;
mod provider_worker_support;
mod turn_support;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use common::TempHome;
use common::process::{kill_matching_process, wait_process_gone};
use provider_worker_support::{
    WorkerRig, agent_settings, fake_agent_path, fast_config, next_event, save_agent,
};
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_CANCELLED,
    ACTIVITY_ITEM_STATUS_RUNNING, ACTIVITY_ITEM_TYPE_MESSAGE, ACTIVITY_ITEM_TYPE_NOTICE,
    DeliveryChoice, RESTART_NOTICE_TEXT, TEXT_STEP_INTERVAL_MS, THREAD_STATUS_CANCELLED,
    read_activity_item_record,
};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, Event, FromValue, Value, from_text, record_field,
};
use raktar_server::command_task::CommandSystem;
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::{ActivityBody, ActivityKind, ActivityStatus, ProviderEvent};
use raktar_server::state_home;
use raktar_server::thread_parts::{ThreadProjection, thread_projection};
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::{EventFilter, Store};

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const AGENT_COMMAND_ID: &str = "cmd-agent-stream-restart";
const SEND_COMMAND_ID: &str = "cmd-send-stream-restart";
const USER_MESSAGE_ID: &str = "message-1";
const TEXT_FIELD: &str = "text";
const USER_PROMPT: &str = "Stream two blocks";
const SECOND_FLAG_FILE: &str = "send-second.flag";
const END_FLAG_FILE: &str = "send-end.flag";
const AGENT_PID_FILE: &str = "agent.pid";
const FLAG_MARKER_BYTES: &[u8] = b"go";
const WORKSPACE_FOLDER: &str = "workspace";
const STREAM_TWO_FIRST_BLOCK: &str = "First block.\n\n";
const STREAM_TWO_COMMITTED: &str = "First block.\n\nSecond block.\n\n";
const HELD_TAIL: &str = "Tail";
const SINGLE_ITEM_COUNT: usize = 1;
const FIXED_SECONDS: i64 = 1_798_761_600;
const FIXED_MILLIS: i64 = 1_798_761_600_000;
const FIXED_TIME: &str = "2027-01-01T00:00:00Z";
const MONO_START_MS: u64 = 1_000;
const MONO_AFTER_STEP_MS: u64 = MONO_START_MS + TEXT_STEP_INTERVAL_MS;
const RUNTIME_THREADS: usize = 2;
const AGENT_GONE_WAIT: Duration = Duration::from_secs(15);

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

struct ProcessCleanupGuard {
    program_name: String,
    home_marker: String,
    pid_file: String,
    armed: bool,
}

impl ProcessCleanupGuard {
    fn new(home: &TempHome, pid_file: String) -> Self {
        let program_name = fake_agent_path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        let home_marker = home.path.to_string_lossy().into_owned();
        Self {
            program_name,
            home_marker,
            pid_file,
            armed: true,
        }
    }

    fn kill_and_wait(&mut self) {
        if !self.armed {
            return;
        }
        self.armed = false;
        if let Some(pid) = read_pid_if_present(&self.pid_file) {
            kill_matching_process(pid, &self.program_name, &self.home_marker);
            assert!(
                wait_process_gone(pid, AGENT_GONE_WAIT),
                "fake agent process {pid} stayed alive after crash"
            );
        }
    }
}

impl Drop for ProcessCleanupGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Some(pid) = read_pid_if_present(&self.pid_file) {
            kill_matching_process(pid, &self.program_name, &self.home_marker);
            let _gone = wait_process_gone(pid, AGENT_GONE_WAIT);
        }
    }
}

struct CommittedBlock {
    run_id: String,
    item_id: String,
}

fn build_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(RUNTIME_THREADS)
        .enable_all()
        .build()
        .expect("build runtime")
}

fn read_pid_if_present(path: &str) -> Option<u32> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(text.trim().parse::<u32>().expect("parse agent pid")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("read agent pid file failed: {error}"),
    }
}

fn start_rig_at(home: TempHome, workspace: &Path, clock: Arc<dyn Clock>) -> WorkerRig {
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let follow_up = FollowUpConfig {
        clock: clock.clone(),
        ..FollowUpConfig::default()
    };
    let mut system =
        CommandSystem::start_with_follow_up(store, identity, follow_up).expect("start system");
    let mut config = fast_config();
    config.clock = clock;
    let workers = system.start_provider_workers(config);
    WorkerRig {
        home,
        system,
        workers,
        workspace: workspace.to_path_buf(),
    }
}

async fn configure_stream_agent(
    rig: &WorkerRig,
    second_flag: &Path,
    end_flag: &Path,
    pid_file: &Path,
) {
    let arguments = vec![
        "--turn-script".to_string(),
        "stream-two-blocks".to_string(),
        "--stream-second-wait-for".to_string(),
        second_flag.to_string_lossy().into_owned(),
        "--stream-end-wait-for".to_string(),
        end_flag.to_string_lossy().into_owned(),
        "--pid-file".to_string(),
        pid_file.to_string_lossy().into_owned(),
    ];
    save_agent(
        rig,
        AGENT_COMMAND_ID,
        agent_settings(&fake_agent_path(), &arguments),
    )
    .await;
    turn_support::seed_ready(rig, PROJECT_ID, THREAD_ID).await;
}

async fn wait_running_text(
    events: &mut tokio::sync::broadcast::Receiver<ProviderEvent>,
    expected: &str,
) {
    next_event(events, |event| match event {
        ProviderEvent::Activity { item, .. } => {
            if item.kind != ActivityKind::Message || item.status != ActivityStatus::Running {
                return false;
            }
            if let ActivityBody::Text { text } = &item.body {
                assert!(
                    !text.contains(HELD_TAIL),
                    "held tail leaked during streaming: {text:?}"
                );
                return text == expected;
            }
            false
        }
        _ => false,
    })
    .await;
}

fn assistant_item_for_run<'a>(
    projection: &'a ThreadProjection,
    run_id: &str,
) -> Option<&'a ActivityItemRecord> {
    projection.items.iter().find(|item| {
        item.item_id != USER_MESSAGE_ID
            && item.item_type == ACTIVITY_ITEM_TYPE_MESSAGE
            && item.run_id.as_deref() == Some(run_id)
    })
}

fn activity_text(item: &ActivityItemRecord) -> &str {
    match record_field(&item.body, TEXT_FIELD) {
        Ok(Value::Text(text)) => text.as_str(),
        other => panic!("expected text field, got {other:?}"),
    }
}

async fn wait_committed_text(
    rig: &WorkerRig,
    run_id: &str,
    expected_text: &str,
) -> ActivityItemRecord {
    let projection = turn_support::wait_projection(rig, THREAD_ID, |projection| {
        let Some(item) = assistant_item_for_run(projection, run_id) else {
            return false;
        };
        let text = activity_text(item);
        assert!(
            !text.contains(HELD_TAIL),
            "held tail leaked into projection before crash: {text:?}"
        );
        item.status == ACTIVITY_ITEM_STATUS_RUNNING && text == expected_text
    })
    .await;
    assistant_item_for_run(&projection, run_id)
        .expect("committed assistant item")
        .clone()
}

async fn stream_two_blocks_and_abandon(
    home: TempHome,
    workspace: &Path,
    second_flag: &Path,
    end_flag: &Path,
    pid_file: &Path,
) -> (TempHome, CommittedBlock) {
    let monotonic_ms = Arc::new(AtomicU64::new(MONO_START_MS));
    let clock: Arc<dyn Clock> = Arc::new(StepClock {
        monotonic_ms: monotonic_ms.clone(),
    });
    let rig = start_rig_at(home, workspace, clock);
    configure_stream_agent(&rig, second_flag, end_flag, pid_file).await;
    let mut events = rig.workers.subscribe();
    let run_id = turn_support::send_run_id(
        &rig.system.handle(),
        SEND_COMMAND_ID,
        THREAD_ID,
        USER_MESSAGE_ID,
        USER_PROMPT,
        DeliveryChoice::Automatic,
    )
    .await;
    wait_running_text(&mut events, STREAM_TWO_FIRST_BLOCK).await;
    let first = wait_committed_text(&rig, &run_id, STREAM_TWO_FIRST_BLOCK).await;
    monotonic_ms.store(MONO_AFTER_STEP_MS, Ordering::SeqCst);
    std::fs::write(second_flag, FLAG_MARKER_BYTES).expect("write second flag");
    wait_running_text(&mut events, STREAM_TWO_COMMITTED).await;
    let second = wait_committed_text(&rig, &run_id, STREAM_TWO_COMMITTED).await;
    assert_eq!(second.item_id, first.item_id);
    let WorkerRig {
        home,
        system,
        workers,
        ..
    } = rig;
    // Abandon the server without orderly shutdown to simulate a mid-turn crash.
    std::mem::forget(workers);
    std::mem::forget(system);
    (
        home,
        CommittedBlock {
            run_id,
            item_id: second.item_id,
        },
    )
}

fn assert_restarted_projection(projection: &ThreadProjection, committed: &CommittedBlock) {
    let run = projection
        .runs
        .iter()
        .find(|row| row.run_id == committed.run_id)
        .expect("restarted run row");
    assert_eq!(run.status, THREAD_STATUS_CANCELLED);
    let assistant: Vec<&ActivityItemRecord> = projection
        .items
        .iter()
        .filter(|item| {
            item.item_id != USER_MESSAGE_ID
                && item.item_type == ACTIVITY_ITEM_TYPE_MESSAGE
                && item.run_id.as_deref() == Some(committed.run_id.as_str())
        })
        .collect();
    assert_eq!(assistant.len(), SINGLE_ITEM_COUNT);
    assert_eq!(assistant[0].item_id, committed.item_id);
    assert_eq!(assistant[0].status, ACTIVITY_ITEM_STATUS_CANCELLED);
    assert_eq!(activity_text(assistant[0]), STREAM_TWO_COMMITTED);
    assert!(projection.items.iter().any(|item| {
        item.run_id.as_deref() == Some(committed.run_id.as_str())
            && item.item_type == ACTIVITY_ITEM_TYPE_NOTICE
            && activity_text(item).contains(RESTART_NOTICE_TEXT)
    }));
}

fn assert_stored_item_and_events(home: &TempHome, committed: &CommittedBlock) {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let row_text = store
        .read_model_row(ACTIVITY_ITEM_RECORD_KIND, &committed.item_id)
        .expect("read activity item row")
        .expect("stored assistant item row");
    let item = read_activity_item_record(&row_text).expect("decode stored assistant item");
    assert_eq!(item.item_id, committed.item_id);
    assert_eq!(item.run_id.as_deref(), Some(committed.run_id.as_str()));
    assert_eq!(item.item_type, ACTIVITY_ITEM_TYPE_MESSAGE);
    assert_eq!(item.status, ACTIVITY_ITEM_STATUS_CANCELLED);
    assert_eq!(activity_text(&item), STREAM_TWO_COMMITTED);
    for row in store
        .read_model_rows(ACTIVITY_ITEM_RECORD_KIND)
        .expect("read activity item rows")
    {
        assert!(
            !row.record_text.contains(HELD_TAIL),
            "held tail appeared in stored activity row {}",
            row.key
        );
    }
    assert_stored_events(&store, &committed.item_id);
}

fn assert_stored_events(store: &Store, assistant_item_id: &str) {
    let events = store
        .read_events(&EventFilter::default())
        .expect("read stored events");
    let mut last_text: Option<String> = None;
    for row in events {
        assert!(
            !row.payload.contains(HELD_TAIL),
            "held tail appeared in stored event {}",
            row.event_id
        );
        if row.event_type != ACTIVITY_ITEM_CHANGED_EVENT {
            continue;
        }
        let event: Event = from_text(&row.payload).expect("decode event");
        let payload = ActivityItemChanged::from_value(event.payload).expect("decode item event");
        if payload.item.item_id == assistant_item_id {
            last_text = Some(activity_text(&payload.item).to_string());
        }
    }
    assert_eq!(
        last_text.as_deref(),
        Some(STREAM_TWO_COMMITTED),
        "latest activity item event must hold the last committed block"
    );
}

// Spec 05 A44 and B140: committed blocks survive a mid-turn crash without held tail text.
#[test]
fn spec05_a44_02_committed_text_blocks_survive_mid_turn_kill_without_held_tail() {
    let home = TempHome::new("proof-data-text-restart");
    let workspace = home.path.join(WORKSPACE_FOLDER);
    std::fs::create_dir_all(&workspace).expect("create workspace");
    let second_flag = home.path.join(SECOND_FLAG_FILE);
    let end_flag = home.path.join(END_FLAG_FILE);
    let pid_file = home.path.join(AGENT_PID_FILE);
    let pid_file_text = pid_file.to_string_lossy().into_owned();
    let mut cleanup = ProcessCleanupGuard::new(&home, pid_file_text);

    let (home, committed) = {
        let runtime = build_runtime();
        let result = runtime.block_on(stream_two_blocks_and_abandon(
            home,
            &workspace,
            &second_flag,
            &end_flag,
            &pid_file,
        ));
        runtime.shutdown_background();
        result
    };
    cleanup.kill_and_wait();

    let runtime = build_runtime();
    runtime.block_on(async {
        let identity = load_or_create_environment_identity(&home.path).expect("identity");
        let store = Store::open(state_home::database_path(&home.path)).expect("open store");
        let mut system =
            CommandSystem::start_with_follow_up(store, identity, FollowUpConfig::default())
                .expect("restart system");
        system.start_provider_workers(fast_config());
        let projection = thread_projection(&system.store_handle(), THREAD_ID)
            .await
            .expect("read projection")
            .expect("thread projection");
        assert_restarted_projection(&projection, &committed);
        system.shutdown().await;
    });
    assert_stored_item_and_events(&home, &committed);
}
