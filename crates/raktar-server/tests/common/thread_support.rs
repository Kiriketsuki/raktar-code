use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::{TempHome, WAIT_TIMEOUT};
use raktar_core::{
    LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult, RecordProviderCheck,
    THREAD_RECORD_KIND, ThreadRecord, WORK_STYLE_NORMAL, read_project_record, read_thread_record,
};
use raktar_messages::from_text;
use raktar_server::command_task::{
    CommandHandle, CommandOutcome, CommandReply, CommandSystem, CreateThreadInput,
    ThreadCreateOutcome, ThreadCreateReply,
};
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::state_home;
use raktar_server::test_actions::{TestActionExecutor, test_queue_kinds};
use raktar_server::thread_parts::ThreadProjection;
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::{EventFilter, Store};

pub const FIXED_TIME: &str = "2027-01-15T08:00:00Z";
pub const MODEL: &str = "default";

pub struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        Ok(ServerTime {
            unix_seconds: 1_800_000_000,
            unix_millis: 1_800_000_000_000,
            timestamp: FIXED_TIME.to_string(),
        })
    }
}

fn start_system(home: &TempHome, clock: Arc<dyn Clock>) -> CommandSystem {
    let identity = raktar_server::identity::load_or_create_environment_identity(&home.path)
        .expect("load identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let config = FollowUpConfig {
        clock,
        executor: Arc::new(TestActionExecutor),
        kinds: test_queue_kinds(),
        owner_id: "thread-test".to_string(),
    };
    CommandSystem::start_with_follow_up(store, identity, config).expect("start command system")
}

struct FixedTime {
    timestamp: String,
    unix_seconds: i64,
}

pub struct MutableClock {
    time: Mutex<FixedTime>,
}

impl MutableClock {
    pub fn new(timestamp: &str, unix_seconds: i64) -> Arc<Self> {
        Arc::new(Self {
            time: Mutex::new(FixedTime {
                timestamp: timestamp.to_string(),
                unix_seconds,
            }),
        })
    }

    pub fn set(&self, timestamp: &str, unix_seconds: i64) {
        let mut time = self.time.lock().expect("clock lock");
        time.timestamp = timestamp.to_string();
        time.unix_seconds = unix_seconds;
    }
}

impl Clock for MutableClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        let time = self.time.lock().expect("clock lock");
        Ok(ServerTime {
            unix_seconds: time.unix_seconds,
            unix_millis: time.unix_seconds * 1_000,
            timestamp: time.timestamp.clone(),
        })
    }
}

fn work_folder(home: &TempHome) -> PathBuf {
    let folder = home.path.join("work");
    fs::create_dir_all(&folder).expect("create work folder");
    folder
}

pub async fn seed_provider(handle: &CommandHandle, command_id: &str, result: ProviderCheckResult) {
    let input = RecordProviderCheck {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        stream: String::new(),
        occurred_at: FIXED_TIME.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: FIXED_TIME.to_string(),
        result,
    };
    tokio::time::timeout(WAIT_TIMEOUT, handle.record_provider_check(input))
        .await
        .expect("provider check timeout")
        .expect("provider check result");
}

pub async fn setup_ready(name: &str) -> (TempHome, CommandSystem, CommandHandle, PathBuf) {
    setup_ready_with_clock(name, Arc::new(FixedClock)).await
}

pub async fn setup_ready_with_clock(
    name: &str,
    clock: Arc<dyn Clock>,
) -> (TempHome, CommandSystem, CommandHandle, PathBuf) {
    let home = TempHome::new(name);
    let folder = work_folder(&home);
    let system = start_system(&home, clock);
    let handle = system.handle();
    seed_provider(
        &handle,
        "cmd-provider-ready",
        ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    )
    .await;
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.create_project(
            "cmd-project",
            "project-1",
            "Project",
            &folder.to_string_lossy(),
            false,
        ),
    )
    .await
    .expect("project timeout")
    .expect("project result");
    assert!(matches!(reply.outcome, CommandOutcome::Accepted { .. }));
    (home, system, handle, folder)
}

pub async fn create_thread(
    handle: &CommandHandle,
    command_id: &str,
    thread_id: Option<&str>,
    project_id: &str,
    title: &str,
) -> ThreadCreateReply {
    tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.create_thread(CreateThreadInput {
            command_id,
            thread_id,
            project_id,
            title,
            provider: LOCAL_PROVIDER_ID,
            model: MODEL,
            permission_mode: PERMISSION_MODE_UNRESTRICTED,
            work_style: WORK_STYLE_NORMAL,
        }),
    )
    .await
    .expect("create thread timeout")
    .expect("create thread result")
}

pub async fn rename_thread(
    handle: &CommandHandle,
    command_id: &str,
    thread_id: &str,
    title: &str,
) -> CommandReply {
    tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.rename_thread(command_id, thread_id, title),
    )
    .await
    .expect("rename timeout")
    .expect("rename result")
}

pub async fn delete_thread(
    handle: &CommandHandle,
    command_id: &str,
    thread_id: &str,
) -> CommandReply {
    tokio::time::timeout(WAIT_TIMEOUT, handle.delete_thread(command_id, thread_id))
        .await
        .expect("delete timeout")
        .expect("delete result")
}

pub async fn retire_thread(
    handle: &CommandHandle,
    command_id: &str,
    thread_id: &str,
) -> CommandReply {
    tokio::time::timeout(WAIT_TIMEOUT, handle.retire_thread(command_id, thread_id))
        .await
        .expect("retire timeout")
        .expect("retire result")
}

pub fn accepted_create(reply: &ThreadCreateReply) -> (&str, &ThreadProjection, i64) {
    match &reply.outcome {
        ThreadCreateOutcome::Accepted {
            thread_id,
            projection,
            cursor,
        } => (thread_id, projection.as_ref(), *cursor),
        other => panic!("expected accepted create, got {other:?}"),
    }
}

pub fn rejected_create(reply: &ThreadCreateReply) -> (String, String, i64) {
    match &reply.outcome {
        ThreadCreateOutcome::Rejected { rejection, cursor } => {
            (rejection.tag.clone(), rejection.message.clone(), *cursor)
        }
        other => panic!("expected rejected create, got {other:?}"),
    }
}

pub fn accepted_cursor(reply: &CommandReply) -> i64 {
    match &reply.outcome {
        CommandOutcome::Accepted { cursor, .. } => *cursor,
        other => panic!("expected accepted reply, got {other:?}"),
    }
}

pub fn rejected_reply(reply: &CommandReply) -> (String, String, i64) {
    match &reply.outcome {
        CommandOutcome::Rejected { rejection, cursor } => {
            (rejection.tag.clone(), rejection.message.clone(), *cursor)
        }
        other => panic!("expected rejection, got {other:?}"),
    }
}

pub fn stored_events(home: &TempHome) -> Vec<raktar_messages::Event> {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    store
        .read_events(&EventFilter::default())
        .expect("read events")
        .into_iter()
        .map(|row| from_text(&row.payload).expect("decode event"))
        .collect()
}

pub fn stored_event_types(home: &TempHome) -> Vec<String> {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    store
        .read_events(&EventFilter::default())
        .expect("read events")
        .into_iter()
        .map(|row| row.event_type)
        .collect()
}

pub fn thread_rows(home: &TempHome) -> Vec<(String, ThreadRecord)> {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    store
        .read_model_rows(THREAD_RECORD_KIND)
        .expect("read model rows")
        .into_iter()
        .map(|row| {
            let record = read_thread_record(&row.record_text).expect("decode thread record");
            (row.key, record)
        })
        .collect()
}

pub fn active_project_count(home: &TempHome) -> usize {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    store
        .read_model_rows("project")
        .expect("project rows")
        .into_iter()
        .filter(|row| {
            let record = read_project_record(&row.record_text).expect("decode project");
            record.deleted_at.is_none()
        })
        .count()
}
