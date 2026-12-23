#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use crate::common::{TempHome, unique_name};
use raktar_core::{
    LOCAL_PROVIDER_ID, PROVIDER_NOT_CONFIGURED_MESSAGE, PROVIDER_RECORD_KIND,
    decode_stored_provider_record,
};
use raktar_messages::{LocalAgentSettings, ProviderRecord, ProviderStatus, SignInStatus};
use raktar_server::command_task::{CommandSystem, SettingsSaveOutcome};
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_ready::{ReadyCheckConfig, ReadyCheckHandle};
use raktar_server::state_home;
use raktar_server::test_actions::{TestActionExecutor, test_queue_kinds};
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::{EventFilter, Store};

pub const BASE_MILLIS: i64 = 1_798_761_600_000;
pub const WAIT: Duration = Duration::from_secs(10);
pub const POLL: Duration = Duration::from_millis(5);
pub const SLOW_HANDSHAKE_MS: &str = "400";
pub const LONG_HANDSHAKE_MS: &str = "60000";
pub const UPSERT_SETTING_ROW: &str = "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text";
// Both limits exceed WAIT, so a model wait ends only at an agent update.
const LONG_MODEL_WAIT: Duration = Duration::from_secs(60);
const LONG_CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const PID_FILE_WAIT: Duration = Duration::from_secs(10);
const PROCESS_EXIT_WAIT: Duration = Duration::from_secs(10);
const PROCESS_POLL: Duration = Duration::from_millis(20);

pub struct AdvanceClock {
    millis: AtomicI64,
}

impl AdvanceClock {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            millis: AtomicI64::new(BASE_MILLIS),
        })
    }

    pub fn set_millis(&self, millis: i64) {
        self.millis.store(millis, Ordering::SeqCst);
    }

    pub fn advance_seconds(&self, seconds: i64) {
        let current = self.millis.load(Ordering::SeqCst);
        self.set_millis(current + seconds * 1_000);
    }
}

impl Clock for AdvanceClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        let unix_millis = self.millis.load(Ordering::SeqCst);
        let unix_seconds = unix_millis / 1_000;
        let second = unix_seconds.rem_euclid(60);
        Ok(ServerTime {
            unix_seconds,
            unix_millis,
            timestamp: format!("2027-01-01T00:00:{second:02}Z"),
        })
    }
}

pub struct ReadyRig {
    pub home: TempHome,
    pub system: CommandSystem,
    pub clock: Arc<AdvanceClock>,
    pub handle: ReadyCheckHandle,
}

pub fn base_config(clock: Arc<AdvanceClock>) -> ReadyCheckConfig {
    ReadyCheckConfig {
        clock,
        check_timeout: Duration::from_secs(15),
        model_update_wait: Duration::from_millis(300),
        periodic_interval: Duration::from_secs(300),
        periodic_retry_interval: Duration::from_secs(30),
        session_delete_limit: Duration::from_secs(2),
    }
}

pub fn long_wait_config(clock: Arc<AdvanceClock>) -> ReadyCheckConfig {
    let mut config = base_config(clock);
    config.check_timeout = LONG_CHECK_TIMEOUT;
    config.model_update_wait = LONG_MODEL_WAIT;
    config
}

pub fn follow_up(clock: Arc<AdvanceClock>) -> FollowUpConfig {
    FollowUpConfig {
        clock,
        executor: Arc::new(TestActionExecutor),
        kinds: test_queue_kinds(),
        owner_id: unique_name("ready-follow-up"),
    }
}

pub async fn start_rig(name: &str, clock: Arc<AdvanceClock>, config: ReadyCheckConfig) -> ReadyRig {
    let home = TempHome::new(name);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start_with_follow_up(store, identity, follow_up(clock.clone()))
        .expect("command system");
    let handle = system.start_ready_check(config);
    ReadyRig {
        home,
        system,
        clock,
        handle,
    }
}

pub async fn start_default(name: &str) -> ReadyRig {
    let clock = AdvanceClock::new();
    let config = base_config(clock.clone());
    let rig = start_rig(name, clock, config).await;
    wait_initial_record(&rig).await;
    rig
}

pub async fn stop_rig(mut rig: ReadyRig) {
    rig.system.shutdown().await;
}

pub fn fake_agent_path() -> PathBuf {
    if let Some(path) = std::env::var_os("RAKTAR_FAKE_AGENT_BIN") {
        return PathBuf::from(path);
    }
    let current = std::env::current_exe().expect("current exe");
    let names = if cfg!(windows) {
        ["raktar-fake-agent.exe".to_string()]
    } else {
        ["raktar-fake-agent".to_string()]
    };
    let mut folder = current.parent();
    while let Some(ancestor) = folder {
        for name in &names {
            let candidate = ancestor.join(name);
            if candidate.is_file() {
                return candidate;
            }
        }
        folder = ancestor.parent();
    }
    panic!("raktar-fake-agent binary was not found");
}

pub fn agent_settings(executable: &Path, arguments: &[&str]) -> LocalAgentSettings {
    LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: executable.to_string_lossy().into_owned(),
        arguments: arguments.iter().map(|arg| (*arg).to_string()).collect(),
        environment: Vec::new(),
    }
}

pub async fn save_agent(rig: &ReadyRig, command_id: &str, settings: LocalAgentSettings) {
    let outcome = rig
        .system
        .handle()
        .save_local_agent_settings(command_id, settings)
        .await
        .expect("save local agent settings");
    assert!(
        matches!(outcome, SettingsSaveOutcome::Saved(_)),
        "settings save must be accepted: {outcome:?}"
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordEntry {
    pub provider_id: String,
    pub record: ProviderRecord,
}

pub async fn current_records(rig: &ReadyRig) -> Vec<RecordEntry> {
    let store = rig.system.store_handle();
    let row = store
        .read_model_row(PROVIDER_RECORD_KIND, LOCAL_PROVIDER_ID)
        .await
        .expect("provider record row");
    let Some(text) = row else {
        return Vec::new();
    };
    let Ok(record) = decode_stored_provider_record(&text) else {
        return Vec::new();
    };
    vec![RecordEntry {
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        record,
    }]
}

pub async fn wait_for_record<F>(rig: &ReadyRig, predicate: F) -> ProviderRecord
where
    F: Fn(&ProviderRecord) -> bool,
{
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(entry) = current_records(rig)
            .await
            .into_iter()
            .find(|entry| entry.provider_id == LOCAL_PROVIDER_ID)
            && predicate(&entry.record)
        {
            return entry.record;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the provider record"
        );
        tokio::time::sleep(POLL).await;
    }
}

pub async fn wait_initial_record(rig: &ReadyRig) {
    let record = wait_for_record(rig, |record| {
        record.status == ProviderStatus::Warning
            && !record.found
            && record.message.as_deref() == Some(PROVIDER_NOT_CONFIGURED_MESSAGE)
    })
    .await;
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
}

pub async fn wait_status<F>(rig: &ReadyRig, predicate: F)
where
    F: Fn(&raktar_server::provider_ready::ReadyCheckStatus) -> bool,
{
    let deadline = Instant::now() + WAIT;
    loop {
        if predicate(&rig.handle.status()) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for status");
        tokio::time::sleep(POLL).await;
    }
}

pub async fn wait_ready(rig: &ReadyRig) -> ProviderRecord {
    wait_for_record(rig, |record| record.status == ProviderStatus::Ready).await
}

pub fn entry<'a>(models: &'a [(String, String, bool)], id: &str) -> &'a (String, String, bool) {
    models
        .iter()
        .find(|(model_id, _, _)| model_id == id)
        .expect("model entry")
}

pub fn model_pairs(record: &ProviderRecord) -> Vec<(String, String, bool)> {
    record
        .models
        .iter()
        .map(|entry| (entry.id.clone(), entry.name.clone(), entry.default_flag))
        .collect()
}

pub fn counter_lines(path: &Path) -> usize {
    fs::read_to_string(path)
        .map(|text| text.lines().count())
        .unwrap_or(0)
}

pub async fn wait_counter(path: &Path, expected: usize) {
    let deadline = Instant::now() + WAIT;
    loop {
        if counter_lines(path) >= expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for run counter"
        );
        tokio::time::sleep(POLL).await;
    }
}

pub async fn stored_event_count(rig: &ReadyRig) -> usize {
    rig.system
        .handle()
        .read_events(EventFilter::default())
        .await
        .expect("stored events")
        .len()
}

pub async fn start_slow_agent_check(rig: &ReadyRig, tag: &str) -> (u32, LocalAgentSettings) {
    let binary = fake_agent_path();
    let pid_file = rig.home.path.join(format!("{tag}.pid"));
    let pid_text = pid_file.to_string_lossy().into_owned();
    let settings = agent_settings(
        &binary,
        &[
            "--models",
            "a=Alpha,b=Beta",
            "--slow-handshake-ms",
            LONG_HANDSHAKE_MS,
            "--pid-file",
            &pid_text,
        ],
    );
    save_agent(rig, &format!("start-{tag}"), settings.clone()).await;
    let pid = wait_pid_file(&pid_file).await;
    (pid, settings)
}

async fn wait_pid_file(path: &Path) -> u32 {
    let deadline = Instant::now() + PID_FILE_WAIT;
    loop {
        if let Ok(text) = fs::read_to_string(path)
            && let Ok(pid) = text.trim().parse::<u32>()
        {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the agent pid file"
        );
        tokio::time::sleep(PROCESS_POLL).await;
    }
}

pub async fn wait_process_ended(pid: u32) {
    let deadline = Instant::now() + PROCESS_EXIT_WAIT;
    loop {
        if !process_alive(pid) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the agent process stayed alive after the stop"
        );
        tokio::time::sleep(PROCESS_POLL).await;
    }
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    let filter = format!("PID eq {pid}");
    let output = Command::new("tasklist.exe")
        .args(["/FI", &filter, "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist runs");
    let text = String::from_utf8_lossy(&output.stdout);
    text.contains(&format!("\"{pid}\""))
}

#[cfg(not(windows))]
fn process_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}
