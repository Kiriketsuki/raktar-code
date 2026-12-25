//! Provider onboarding ready check task.

mod check;
mod config;
mod events;
mod records;
mod requests;
mod settings_source;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use raktar_core::{LOCAL_AGENT_SETTINGS_SAVED_EVENT, LOCAL_PROVIDER_ID, ProviderCheckResult};
use raktar_host::HostForceHandle;
use raktar_messages::{FromValue, LocalAgentSettingsSaved, ProviderRecord};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::{JoinError, JoinHandle};
use tokio::time::{Instant, MissedTickBehavior, sleep_until};

use crate::command_task::{CommandHandle, LiveEvent};
use crate::host_link::{HostLink, HostLinkTasks, spawn_host_link};
use crate::store_task::StoreHandle;

use events::{handle_ready_event, wait_for_event};
use records::{
    cache_is_fresh, commit_checking, commit_disabled, commit_result_for_check, load_start_record,
    lock_status, log_clock_error, log_task_error, suppress_periodic_failure, update_status,
};
use requests::{CheckRequestSource, ReadyTrigger, TriggerInbox};
use settings_source::{
    SettingsFingerprint, commit_other_unavailable_providers, fingerprint_for_settings,
    load_local_settings, load_settings_fingerprint,
};

pub use config::{
    AGENT_VERSION_MAX_CHARS, MODEL_UPDATE_WAIT_TIMEOUT, PERIODIC_CHECK_INTERVAL,
    PERIODIC_FAILURE_RETRY_INTERVAL, PROVIDER_CHECK_TIMEOUT, ReadyCheckConfig,
    SESSION_DELETE_LIMIT,
};

const TRIGGER_CAPACITY: usize = 32;
const SHUTDOWN_WAIT: Duration = Duration::from_secs(6);
const UNKNOWN_PROVIDER_REASON: &str = "unknown-provider";
const TASK_CLOSED_REASON: &str = "ready-check-closed";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReadyCheckStatus {
    pub checks_run: u64,
    pub periodic_ticks: u64,
    pub consecutive_periodic_failures: u32,
    pub last_check_finished_ms: Option<i64>,
    pub cache_expires_at_ms: Option<i64>,
    pub cache_lifetime_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadyCheckError {
    pub reason: String,
    pub message: String,
}

impl ReadyCheckError {
    fn new(reason: &str, message: &str) -> Self {
        Self {
            reason: reason.to_string(),
            message: message.to_string(),
        }
    }
}

#[derive(Clone)]
pub struct ReadyCheckHandle {
    triggers: mpsc::Sender<ReadyTrigger>,
    status: Arc<Mutex<ReadyCheckStatus>>,
}

impl ReadyCheckHandle {
    /// Spec 06 B34: bypass the cache and run the ready check again.
    pub async fn request_check(&self, provider_id: Option<&str>) -> Result<(), ReadyCheckError> {
        if let Some(provider_id) = provider_id
            && provider_id != LOCAL_PROVIDER_ID
        {
            return Err(ReadyCheckError::new(
                UNKNOWN_PROVIDER_REASON,
                "the configured provider is unknown",
            ));
        }
        let source = match provider_id {
            Some(_) => CheckRequestSource::Local,
            None => CheckRequestSource::Shared,
        };
        let (reply, reply_rx) = oneshot::channel();
        self.triggers
            .send(ReadyTrigger { source, reply })
            .await
            .map_err(|_| ReadyCheckError::new(TASK_CLOSED_REASON, "ready check task is closed"))?;
        reply_rx
            .await
            .map_err(|_| ReadyCheckError::new(TASK_CLOSED_REASON, "ready check task is closed"))
    }

    pub fn status(&self) -> ReadyCheckStatus {
        lock_status(&self.status).clone()
    }
}

pub struct ReadyCheckSystem {
    handle: ReadyCheckHandle,
    shutdown: Option<oneshot::Sender<()>>,
    join: Option<JoinHandle<()>>,
    host_tasks: Option<HostLinkTasks>,
}

impl ReadyCheckSystem {
    pub(crate) fn start(
        commands: CommandHandle,
        store: StoreHandle,
        config: ReadyCheckConfig,
    ) -> Self {
        let host_tasks = spawn_host_link();
        let links = host_tasks.links.clone();
        let (trigger_tx, trigger_rx) = mpsc::channel(TRIGGER_CAPACITY);
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let status = Arc::new(Mutex::new(ReadyCheckStatus::default()));
        let task_status = Arc::clone(&status);
        let join = tokio::spawn(run_ready_task(
            commands,
            store,
            config,
            trigger_rx,
            links,
            task_status,
            shutdown_rx,
        ));
        Self {
            handle: ReadyCheckHandle {
                triggers: trigger_tx,
                status,
            },
            shutdown: Some(shutdown_tx),
            join: Some(join),
            host_tasks: Some(host_tasks),
        }
    }

    pub fn handle(&self) -> ReadyCheckHandle {
        self.handle.clone()
    }

    pub(crate) fn force_handle(&self) -> Option<HostForceHandle> {
        self.host_tasks
            .as_ref()
            .map(|tasks| tasks.links.force_handle())
    }

    pub(crate) fn begin_host_shutdown(&self) {
        if let Some(tasks) = self.host_tasks.as_ref() {
            tasks.links.begin_shutdown();
        }
    }

    pub async fn shutdown(mut self) {
        self.shutdown_in_place().await;
    }

    pub(crate) async fn shutdown_in_place(&mut self) {
        self.begin_host_shutdown();
        if let Some(sender) = self.shutdown.take() {
            // The task may have already stopped before this shutdown.
            let _ = sender.send(());
        }
        if let Some(join) = self.join.take() {
            // A slow task is detached after the wait limit.
            let _ = tokio::time::timeout(SHUTDOWN_WAIT, join).await;
        }
        if let Some(tasks) = self.host_tasks.take() {
            drop(tasks.links);
            // The host task may finish after the wait limit.
            let _ = tokio::time::timeout(SHUTDOWN_WAIT, tasks.router_join).await;
            // The host task may finish after the wait limit.
            let _ = tokio::time::timeout(SHUTDOWN_WAIT, tasks.host_join).await;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CheckKind {
    Fresh,
    Periodic,
}

struct CheckCompletion {
    token: u64,
    kind: CheckKind,
    result: ProviderCheckResult,
}

struct RunningCheck {
    token: u64,
    share_shared: bool,
    handle: JoinHandle<CheckCompletion>,
    replies: Vec<oneshot::Sender<()>>,
}

struct ReadyState {
    config: ReadyCheckConfig,
    status: Arc<Mutex<ReadyCheckStatus>>,
    last_record: Option<ProviderRecord>,
    cache_expires_at_ms: Option<i64>,
    cache_lifetime_ms: i64,
    consecutive_periodic_failures: u32,
    retry_at: Option<Instant>,
    agent_enabled: bool,
    last_fingerprint: Option<SettingsFingerprint>,
    check_token: u64,
    running_check: Option<RunningCheck>,
}

impl ReadyState {
    fn new(config: ReadyCheckConfig, status: Arc<Mutex<ReadyCheckStatus>>) -> Self {
        Self {
            config,
            status,
            last_record: None,
            cache_expires_at_ms: None,
            cache_lifetime_ms: 0,
            consecutive_periodic_failures: 0,
            retry_at: None,
            agent_enabled: true,
            last_fingerprint: None,
            check_token: 0,
            running_check: None,
        }
    }

    fn clear_cache(&mut self) {
        self.cache_expires_at_ms = None;
        self.cache_lifetime_ms = 0;
        self.retry_at = None;
        self.consecutive_periodic_failures = 0;
    }

    fn next_periodic_tick(&self) -> Option<Instant> {
        self.retry_at
    }

    fn next_check_token(&mut self) -> u64 {
        self.check_token = self.check_token.wrapping_add(1);
        self.check_token
    }

    fn invalidate_check_token(&mut self) {
        self.check_token = self.check_token.wrapping_add(1);
    }
}

async fn run_ready_task(
    commands: CommandHandle,
    store: StoreHandle,
    config: ReadyCheckConfig,
    triggers: mpsc::Receiver<ReadyTrigger>,
    links: HostLink,
    status: Arc<Mutex<ReadyCheckStatus>>,
    mut shutdown: oneshot::Receiver<()>,
) {
    let mut state = ReadyState::new(config.clone(), status);
    let mut live = commands.subscribe();
    let mut live_open = true;
    let mut inbox = TriggerInbox::new(triggers);
    run_initial_check(&mut state, &commands, &store, &links).await;
    let mut periodic = tokio::time::interval_at(
        Instant::now() + config.periodic_interval,
        config.periodic_interval,
    );
    periodic.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        #[cfg(feature = "test-support")]
        crate::test_gates::pause_ready_live_loop(&store.state_home().to_string_lossy()).await;
        let event = wait_for_event(
            &mut state,
            &mut inbox,
            &mut live,
            live_open,
            &mut periodic,
            &mut shutdown,
        )
        .await;
        let keep_running = handle_ready_event(
            event,
            &mut state,
            &mut live_open,
            &commands,
            &store,
            &links,
            &mut inbox,
        )
        .await;
        if !keep_running {
            break;
        }
    }
}

async fn run_initial_check(
    state: &mut ReadyState,
    commands: &CommandHandle,
    store: &StoreHandle,
    links: &HostLink,
) {
    commit_other_unavailable_providers(&state.config, commands, store).await;
    let fingerprint = load_settings_fingerprint(store).await;
    state.agent_enabled = fingerprint.enabled();
    state.last_fingerprint = Some(fingerprint);
    load_start_record(state, commands, store, state.agent_enabled).await;
    if !state.agent_enabled {
        commit_disabled(state, commands).await;
        return;
    }
    start_scheduled_check(state, store, links, CheckKind::Fresh);
}

async fn handle_live_event(
    event: Result<LiveEvent, broadcast::error::RecvError>,
    live_open: &mut bool,
    state: &mut ReadyState,
    commands: &CommandHandle,
    store: &StoreHandle,
    links: &HostLink,
) {
    match event {
        Ok(live_event) => {
            if live_event.event.event_type == LOCAL_AGENT_SETTINGS_SAVED_EVENT {
                let fingerprint =
                    match LocalAgentSettingsSaved::from_value(live_event.event.payload) {
                        Ok(saved) => fingerprint_for_settings(store, saved.settings).await,
                        Err(_) => load_settings_fingerprint(store).await,
                    };
                let enabled = fingerprint.enabled();
                state.last_fingerprint = Some(fingerprint);
                apply_settings_change(enabled, state, commands, store, links).await;
            }
        }
        Err(broadcast::error::RecvError::Lagged(_)) => {
            handle_live_lag(state, commands, store, links).await;
        }
        Err(broadcast::error::RecvError::Closed) => *live_open = false,
    }
}

fn settings_changed(state: &ReadyState, current: &SettingsFingerprint) -> bool {
    current.differs_from(state.agent_enabled, state.last_fingerprint.as_ref())
}

async fn handle_live_lag(
    state: &mut ReadyState,
    commands: &CommandHandle,
    store: &StoreHandle,
    links: &HostLink,
) {
    let current = load_settings_fingerprint(store).await;
    if !settings_changed(state, &current) {
        return;
    }
    let enabled = current.enabled();
    state.last_fingerprint = Some(current);
    apply_settings_change(enabled, state, commands, store, links).await;
}

async fn handle_periodic_tick(state: &mut ReadyState, store: &StoreHandle, links: &HostLink) {
    update_status(&state.status, |status| {
        status.periodic_ticks = status.periodic_ticks.saturating_add(1);
    });
    if state.agent_enabled && state.running_check.is_none() {
        start_scheduled_check(state, store, links, CheckKind::Periodic);
    }
}

async fn handle_retry_tick(state: &mut ReadyState, store: &StoreHandle, links: &HostLink) {
    state.retry_at = None;
    if state.agent_enabled && state.running_check.is_none() {
        start_scheduled_check(state, store, links, CheckKind::Periodic);
    }
}

async fn sleep_until_optional(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => sleep_until(deadline).await,
        None => std::future::pending::<()>().await,
    }
}

fn start_scheduled_check(
    state: &mut ReadyState,
    store: &StoreHandle,
    links: &HostLink,
    kind: CheckKind,
) {
    if !state.agent_enabled || state.running_check.is_some() {
        return;
    }
    if kind == CheckKind::Periodic && cache_is_fresh(state) {
        return;
    }
    start_check(state, store, links, kind, false, Vec::new());
}

fn start_check(
    state: &mut ReadyState,
    store: &StoreHandle,
    links: &HostLink,
    kind: CheckKind,
    share_shared: bool,
    replies: Vec<oneshot::Sender<()>>,
) {
    update_status(&state.status, |status| {
        status.checks_run = status.checks_run.saturating_add(1);
    });
    let token = state.next_check_token();
    let config = state.config.clone();
    let task_store = store.clone();
    let task_links = links.clone();
    let handle = tokio::spawn(async move {
        let result = run_check_work(task_links, task_store, config).await;
        CheckCompletion {
            token,
            kind,
            result,
        }
    });
    state.running_check = Some(RunningCheck {
        token,
        share_shared,
        handle,
        replies,
    });
}

async fn run_check_work(
    links: HostLink,
    store: StoreHandle,
    config: ReadyCheckConfig,
) -> ProviderCheckResult {
    match load_local_settings(&store).await {
        Ok(settings) => check::run_provider_check(links, settings, &config).await,
        Err(message) => ProviderCheckResult::DetectionError { message },
    }
}

fn stop_running_check(state: &mut ReadyState) -> Vec<oneshot::Sender<()>> {
    state.invalidate_check_token();
    let Some(running) = state.running_check.take() else {
        return Vec::new();
    };
    running.handle.abort();
    running.replies
}

fn send_replies(replies: Vec<oneshot::Sender<()>>) {
    for reply in replies {
        // The requester may have dropped its reply receiver.
        let _ = reply.send(());
    }
}

async fn apply_settings_change(
    enabled: bool,
    state: &mut ReadyState,
    commands: &CommandHandle,
    store: &StoreHandle,
    links: &HostLink,
) {
    let was_enabled = state.agent_enabled;
    let replies = stop_running_check(state);
    state.agent_enabled = enabled;
    state.clear_cache();
    if !enabled {
        commit_disabled(state, commands).await;
        send_replies(replies);
        return;
    }
    if !was_enabled {
        let _ = commit_checking(state, commands).await;
    }
    start_check(state, store, links, CheckKind::Fresh, false, replies);
}

async fn handle_check_finished(
    outcome: Result<CheckCompletion, JoinError>,
    state: &mut ReadyState,
    commands: &CommandHandle,
) {
    let Some(running) = state.running_check.take() else {
        return;
    };
    let replies = running.replies;
    let completion = match outcome {
        Ok(completion) => completion,
        Err(_) => {
            log_task_error();
            send_replies(replies);
            return;
        }
    };
    if completion.token != running.token || completion.token != state.check_token {
        send_replies(replies);
        return;
    }
    finish_completed_check(completion, state, commands).await;
    send_replies(replies);
}

async fn finish_completed_check(
    completion: CheckCompletion,
    state: &mut ReadyState,
    commands: &CommandHandle,
) {
    let time = match state.config.clock.now() {
        Ok(time) => time,
        Err(error) => {
            log_clock_error(error.tag());
            return;
        }
    };
    if suppress_periodic_failure(state, &completion.result, completion.kind) {
        return;
    }
    commit_result_for_check(state, commands, completion.token, &time, &completion.result).await;
}
