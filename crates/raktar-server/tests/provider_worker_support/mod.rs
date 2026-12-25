#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::common::TempHome;
use raktar_messages::{
    FailureItem, LocalAgentEnvironmentVariable, LocalAgentSettings, PermissionMode, TurnStartReply,
    TurnStartRequest, WorkStyle,
};
use raktar_server::command_task::CommandSystem;
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::{
    ActivityBody, ProviderActivityItem, ProviderEvent, ProviderTurnStatus, ProviderWorkerConfig,
    ProviderWorkerHandle,
};
use raktar_server::state_home;
use raktar_server::timestamp::SystemClock;
use raktar_store::Store;
use tokio::sync::broadcast::{self, error::RecvError};

pub const WAIT: Duration = crate::common::WAIT_TIMEOUT;
pub const POLL: Duration = Duration::from_millis(5);

pub struct WorkerRig {
    pub home: TempHome,
    pub system: CommandSystem,
    pub workers: ProviderWorkerHandle,
    pub workspace: PathBuf,
}

pub fn fast_config() -> ProviderWorkerConfig {
    ProviderWorkerConfig {
        clock: std::sync::Arc::new(SystemClock),
        startup_timeout: Duration::from_secs(3),
        stop_confirmation_timeout: Duration::from_millis(300),
        close_session_timeout: Duration::from_millis(500),
        stop_grace_ms: 500,
        resolve_timeout: Duration::from_secs(2),
        emergency_stop_wait: Duration::from_secs(2),
        deny_all_operations: false,
    }
}

pub async fn start_rig(name: &str, config: ProviderWorkerConfig) -> WorkerRig {
    let home = TempHome::new(name);
    let workspace = home.path.join("workspace");
    fs::create_dir_all(&workspace).expect("create workspace");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system =
        CommandSystem::start_with_follow_up(store, identity, FollowUpConfig::default())
            .expect("command system");
    let workers = system.start_provider_workers(config);
    WorkerRig {
        home,
        system,
        workers,
        workspace,
    }
}

pub async fn stop_rig(mut rig: WorkerRig) {
    rig.system.shutdown().await;
}

pub fn fake_agent_path() -> PathBuf {
    if let Some(path) = std::env::var_os("RAKTAR_FAKE_AGENT_BIN") {
        return PathBuf::from(path);
    }
    let current = std::env::current_exe().expect("current exe");
    let name = if cfg!(windows) {
        "raktar-fake-agent.exe"
    } else {
        "raktar-fake-agent"
    };
    let mut folder = current.parent();
    while let Some(ancestor) = folder {
        let candidate = ancestor.join(name);
        if candidate.is_file() {
            return candidate;
        }
        folder = ancestor.parent();
    }
    panic!("raktar-fake-agent binary was not found");
}

pub fn agent_settings(executable: &Path, arguments: &[String]) -> LocalAgentSettings {
    LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: executable.to_string_lossy().into_owned(),
        arguments: arguments.to_vec(),
        environment: Vec::new(),
    }
}

pub fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

pub fn env_var(name: &str, value: &str, sensitive: bool) -> LocalAgentEnvironmentVariable {
    LocalAgentEnvironmentVariable {
        name: name.to_string(),
        value: value.to_string(),
        sensitive,
        redacted: false,
    }
}

pub async fn save_agent(rig: &WorkerRig, command_id: &str, settings: LocalAgentSettings) {
    let outcome = rig
        .system
        .handle()
        .save_local_agent_settings(command_id, settings)
        .await
        .expect("save local agent settings");
    assert!(
        matches!(
            outcome,
            raktar_server::command_task::SettingsSaveOutcome::Saved(_)
        ),
        "settings save must be accepted: {outcome:?}"
    );
}

pub fn turn_request(
    thread_id: &str,
    folder: &Path,
    permission_mode: PermissionMode,
    work_style: WorkStyle,
) -> TurnStartRequest {
    TurnStartRequest {
        thread_id: thread_id.to_string(),
        run_id: format!("run-{thread_id}"),
        attempt_id: format!("attempt-{thread_id}"),
        configured_provider: raktar_core::LOCAL_PROVIDER_ID.to_string(),
        user_message: "Hello".to_string(),
        model: "default".to_string(),
        permission_mode,
        work_style,
        folder: folder.to_string_lossy().into_owned(),
    }
}

pub async fn next_event<F>(
    events: &mut broadcast::Receiver<ProviderEvent>,
    mut predicate: F,
) -> ProviderEvent
where
    F: FnMut(&ProviderEvent) -> bool,
{
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for provider event");
        match tokio::time::timeout(remaining, events.recv()).await {
            Ok(Ok(event)) if predicate(&event) => return event,
            Ok(Ok(_)) => {}
            Ok(Err(broadcast::error::RecvError::Lagged(_))) => {}
            Ok(Err(broadcast::error::RecvError::Closed)) => {
                panic!("provider event channel closed")
            }
            Err(_) => panic!("timed out waiting for provider event"),
        }
    }
}

pub fn activity_text(event: &ProviderEvent) -> Option<&str> {
    match event {
        ProviderEvent::Activity { item, .. } => match &item.body {
            raktar_server::provider_worker::ActivityBody::Text { text } => Some(text.as_str()),
            _ => None,
        },
        _ => None,
    }
}

pub fn turn_ended(event: &ProviderEvent) -> Option<(&str, Option<&FailureItem>)> {
    match event {
        ProviderEvent::TurnEnded { turn_id, error, .. } => Some((turn_id.as_str(), error.as_ref())),
        _ => None,
    }
}

pub async fn wait_snapshot<F>(
    rig: &WorkerRig,
    mut predicate: F,
) -> raktar_server::provider_worker::ProviderSnapshot
where
    F: FnMut(&raktar_server::provider_worker::ProviderSnapshot) -> bool,
{
    let deadline = Instant::now() + WAIT;
    loop {
        let snapshot = rig.workers.snapshot();
        if predicate(&snapshot) {
            return snapshot;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for worker state"
        );
        tokio::time::sleep(POLL).await;
    }
}

pub fn log_lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

pub fn counter_lines(path: &Path) -> usize {
    log_lines(path).len()
}

pub async fn wait_log_line(path: &Path, line: &str) {
    let deadline = Instant::now() + WAIT;
    loop {
        if log_lines(path).iter().any(|entry| entry == line) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for log line {line}"
        );
        tokio::time::sleep(POLL).await;
    }
}

pub async fn wait_counter(path: &Path, expected: usize) {
    let deadline = Instant::now() + WAIT;
    loop {
        if counter_lines(path) >= expected {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for counter");
        tokio::time::sleep(POLL).await;
    }
}

pub async fn wait_turn_end(
    events: &mut broadcast::Receiver<ProviderEvent>,
    turn_id: &str,
) -> (
    ProviderTurnStatus,
    Option<FailureItem>,
    Vec<ProviderActivityItem>,
) {
    let deadline = tokio::time::Instant::now() + WAIT;
    let mut items = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for turn end");
        match tokio::time::timeout(remaining, events.recv()).await {
            Ok(Ok(ProviderEvent::Activity {
                turn_id: ended_id,
                item,
                ..
            })) if ended_id == turn_id => items.push(item),
            Ok(Ok(ProviderEvent::TurnEnded {
                turn_id: ended_id,
                status,
                error,
                ..
            })) if ended_id == turn_id => return (status, error, items),
            Ok(Ok(_)) => {}
            Ok(Err(broadcast::error::RecvError::Lagged(_))) => {}
            Ok(Err(broadcast::error::RecvError::Closed)) => {
                panic!("provider event channel closed")
            }
            Err(_) => panic!("timed out waiting for turn end"),
        }
    }
}

pub struct TurnEndResult {
    pub status: ProviderTurnStatus,
    pub error: Option<FailureItem>,
    pub items: Vec<ProviderActivityItem>,
    pub resolved: bool,
}

pub async fn wait_turn_end_and_approval(
    events: &mut broadcast::Receiver<ProviderEvent>,
    turn_id: &str,
    expected_request: Option<&str>,
) -> TurnEndResult {
    let deadline = tokio::time::Instant::now() + WAIT;
    let mut items = Vec::new();
    let mut resolved = false;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for turn end");
        let event = match tokio::time::timeout(remaining, events.recv()).await {
            Ok(Ok(event)) => event,
            Ok(Err(RecvError::Lagged(_))) => continue,
            Ok(Err(RecvError::Closed)) => panic!("provider event channel closed"),
            Err(_) => panic!("timed out waiting for turn end"),
        };
        match event {
            ProviderEvent::Activity {
                turn_id: id, item, ..
            } if id == turn_id => items.push(item),
            ProviderEvent::ApprovalRequested(record)
                if expected_request.is_none() && record.turn_id == turn_id =>
            {
                panic!("unexpected approval request for turn {turn_id}")
            }
            ProviderEvent::ApprovalResolved { request_id }
                if expected_request == Some(request_id.as_str()) =>
            {
                resolved = true
            }
            ProviderEvent::TurnEnded {
                turn_id: id,
                status,
                error,
                ..
            } if id == turn_id => {
                return TurnEndResult {
                    status,
                    error,
                    items,
                    resolved,
                };
            }
            _ => {}
        }
    }
}

pub async fn start_accepted(
    rig: &WorkerRig,
    _events: &mut broadcast::Receiver<ProviderEvent>,
    request: TurnStartRequest,
) -> (String, String) {
    rig.system
        .handle()
        .seed_test_turn(&request.thread_id, &request.run_id, &request.attempt_id)
        .await
        .expect("seed test turn");
    match rig.workers.start_turn(request).await {
        TurnStartReply::Accepted {
            turn_id,
            conversation_id,
        } => (turn_id, conversation_id),
        TurnStartReply::Failed { error } => panic!("turn start failed: {error:?}"),
    }
}

pub async fn simple_turn(
    rig: &WorkerRig,
    request: TurnStartRequest,
) -> (
    ProviderTurnStatus,
    Option<FailureItem>,
    Vec<ProviderActivityItem>,
) {
    let mut events = rig.workers.subscribe();
    let (turn_id, _) = start_accepted(rig, &mut events, request).await;
    wait_turn_end(&mut events, &turn_id).await
}

pub fn activity_texts(items: &[ProviderActivityItem]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            ActivityBody::Text { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

pub fn has_text(items: &[ProviderActivityItem], needle: &str) -> bool {
    activity_texts(items)
        .iter()
        .any(|text| text.contains(needle))
}
