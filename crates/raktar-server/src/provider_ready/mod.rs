//! Provider onboarding ready check task.

mod check;
mod config;
mod host_link;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use raktar_core::{
    LOCAL_AGENT_SETTINGS_KIND, LOCAL_AGENT_SETTINGS_SAVED_EVENT, LOCAL_PROVIDER_ID,
    PROVIDER_RECORD_KIND, ProviderCheckResult, RecordProviderCheck, check_cache_lifetime_ms,
    decode_local_agent_settings, decode_stored_provider_record,
};
use raktar_messages::{LocalAgentSettings, ProviderRecord, ProviderStatus};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior, sleep_until};
use uuid::Uuid;

use crate::command_task::{CommandHandle, LiveEvent};
use crate::logging::COMPONENT;
use crate::store_task::StoreHandle;
use crate::timestamp::ServerTime;

use host_link::{HostLink, HostLinkTasks, spawn_host_link};

pub use config::{
    AGENT_VERSION_MAX_CHARS, MODEL_UPDATE_WAIT_TIMEOUT, PERIODIC_CHECK_INTERVAL,
    PERIODIC_FAILURE_RETRY_INTERVAL, PROVIDER_CHECK_TIMEOUT, ReadyCheckConfig,
    SESSION_DELETE_LIMIT,
};

const TRIGGER_CAPACITY: usize = 32;
const SHUTDOWN_WAIT: Duration = Duration::from_secs(6);
const UNKNOWN_PROVIDER_REASON: &str = "unknown-provider";
const TASK_CLOSED_REASON: &str = "ready-check-closed";
const CLOCK_ERROR_EVENT: &str = "provider_check_clock_error";
const COMMIT_ERROR_EVENT: &str = "provider_check_commit_failed";
const READ_ERROR_EVENT: &str = "provider_check_read_failed";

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

enum ReadyTrigger {
    CheckRequest { reply: oneshot::Sender<()> },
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
        let (reply, reply_rx) = oneshot::channel();
        self.triggers
            .send(ReadyTrigger::CheckRequest { reply })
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

    pub async fn shutdown(mut self) {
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

struct ReadyState {
    config: ReadyCheckConfig,
    status: Arc<Mutex<ReadyCheckStatus>>,
    last_record: Option<ProviderRecord>,
    cache_expires_at_ms: Option<i64>,
    cache_lifetime_ms: i64,
    consecutive_periodic_failures: u32,
    retry_at: Option<Instant>,
    settings_file_rejected: bool,
}

impl ReadyState {
    fn new(config: ReadyCheckConfig, status: Arc<Mutex<ReadyCheckStatus>>, rejected: bool) -> Self {
        Self {
            config,
            status,
            last_record: None,
            cache_expires_at_ms: None,
            cache_lifetime_ms: 0,
            consecutive_periodic_failures: 0,
            retry_at: None,
            settings_file_rejected: rejected,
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
}

async fn run_ready_task(
    commands: CommandHandle,
    store: StoreHandle,
    config: ReadyCheckConfig,
    mut triggers: mpsc::Receiver<ReadyTrigger>,
    links: HostLink,
    status: Arc<Mutex<ReadyCheckStatus>>,
    mut shutdown: oneshot::Receiver<()>,
) {
    let mut state = ReadyState::new(config.clone(), status, store.settings_file_rejected());
    let mut live = commands.subscribe();
    let mut live_open = true;
    run_initial_check(&mut state, &commands, &store, &links).await;
    let mut periodic = tokio::time::interval_at(
        Instant::now() + config.periodic_interval,
        config.periodic_interval,
    );
    periodic.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let retry_deadline = state.next_periodic_tick();
        tokio::select! {
            biased;
            _ = &mut shutdown => break,
            trigger = triggers.recv() => {
                let Some(trigger) = trigger else { break; };
                handle_trigger(trigger, &mut state, &commands, &store, &links).await;
            }
            event = live.recv(), if live_open => {
                handle_live_event(event, &mut live_open, &mut state, &commands, &store, &links)
                    .await;
            }
            _ = periodic.tick() => {
                handle_periodic_tick(&mut state, &commands, &store, &links).await;
            }
            _ = sleep_until_optional(retry_deadline), if retry_deadline.is_some() => {
                handle_retry_tick(&mut state, &commands, &store, &links).await;
            }
        }
    }
}

async fn run_initial_check(
    state: &mut ReadyState,
    commands: &CommandHandle,
    store: &StoreHandle,
    links: &HostLink,
) {
    load_start_record(state, commands, store).await;
    // The record update is published through the command path.
    perform_check(state, commands, store, links, CheckKind::Fresh).await;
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
        Ok(live_event) if live_event.event.event_type == LOCAL_AGENT_SETTINGS_SAVED_EVENT => {
            state.clear_cache();
            // The record update is published through the command path.
            perform_check(state, commands, store, links, CheckKind::Fresh).await;
        }
        Ok(_) => {}
        Err(broadcast::error::RecvError::Lagged(_)) => {}
        Err(broadcast::error::RecvError::Closed) => *live_open = false,
    }
}

async fn handle_periodic_tick(
    state: &mut ReadyState,
    commands: &CommandHandle,
    store: &StoreHandle,
    links: &HostLink,
) {
    update_status(&state.status, |status| {
        status.periodic_ticks = status.periodic_ticks.saturating_add(1);
    });
    // The record update is published through the command path.
    perform_check(state, commands, store, links, CheckKind::Periodic).await;
}

async fn handle_retry_tick(
    state: &mut ReadyState,
    commands: &CommandHandle,
    store: &StoreHandle,
    links: &HostLink,
) {
    state.retry_at = None;
    // The record update is published through the command path.
    perform_check(state, commands, store, links, CheckKind::Periodic).await;
}

async fn sleep_until_optional(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => sleep_until(deadline).await,
        None => std::future::pending::<()>().await,
    }
}

async fn handle_trigger(
    trigger: ReadyTrigger,
    state: &mut ReadyState,
    commands: &CommandHandle,
    store: &StoreHandle,
    links: &HostLink,
) {
    match trigger {
        ReadyTrigger::CheckRequest { reply } => {
            // The record update is published through the command path.
            perform_check(state, commands, store, links, CheckKind::Fresh).await;
            // The requester may have dropped its reply receiver.
            let _ = reply.send(());
        }
    }
}

async fn load_start_record(state: &mut ReadyState, commands: &CommandHandle, store: &StoreHandle) {
    if state.settings_file_rejected {
        return;
    }
    let row = match store
        .read_model_row(PROVIDER_RECORD_KIND, LOCAL_PROVIDER_ID)
        .await
    {
        Ok(row) => row,
        Err(error) => {
            log_read_error(error.tag());
            return;
        }
    };
    let existing = row.and_then(|text| decode_stored_provider_record(&text).ok());
    match existing {
        Some(record) => state.last_record = Some(record),
        None => {
            // A check failure is logged by commit_checking.
            let _ = commit_checking(state, commands).await;
        }
    }
}

async fn commit_checking(
    state: &mut ReadyState,
    commands: &CommandHandle,
) -> Option<ProviderRecord> {
    let time = match state.config.clock.now() {
        Ok(time) => time,
        Err(error) => {
            log_clock_error(error.tag());
            return None;
        }
    };
    let input = record_input(&time, ProviderCheckResult::Checking);
    match commands.record_provider_check(input).await {
        Ok(record) => {
            state.last_record = Some(record.clone());
            Some(record)
        }
        Err(error) => {
            log_commit_error(error.tag());
            None
        }
    }
}

fn record_input(time: &ServerTime, result: ProviderCheckResult) -> RecordProviderCheck {
    RecordProviderCheck {
        command_id: Uuid::new_v4().to_string(),
        event_id: Uuid::new_v4().to_string(),
        stream: String::new(),
        occurred_at: time.timestamp.clone(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: time.timestamp.clone(),
        result,
    }
}

async fn load_local_settings(state: &ReadyState, store: &StoreHandle) -> LocalAgentSettings {
    if state.settings_file_rejected {
        return LocalAgentSettings::default();
    }
    match store
        .read_model_row(LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID)
        .await
    {
        Ok(Some(text)) => match decode_local_agent_settings(&text) {
            Ok(settings) => settings,
            Err(_) => {
                log_read_error("settings-file-rejected");
                LocalAgentSettings::default()
            }
        },
        Ok(None) => LocalAgentSettings::default(),
        Err(error) => {
            log_read_error(error.tag());
            LocalAgentSettings::default()
        }
    }
}

async fn perform_check(
    state: &mut ReadyState,
    commands: &CommandHandle,
    store: &StoreHandle,
    links: &HostLink,
    kind: CheckKind,
) -> Option<ProviderCheckResult> {
    if kind == CheckKind::Periodic && cache_is_fresh(state) {
        return None;
    }
    let settings = load_local_settings(state, store).await;
    update_status(&state.status, |status| {
        status.checks_run = status.checks_run.saturating_add(1);
    });
    let result = check::run_provider_check(links.clone(), settings, &state.config).await;
    let time = match state.config.clock.now() {
        Ok(time) => time,
        Err(error) => {
            log_clock_error(error.tag());
            return Some(result);
        }
    };
    if suppress_periodic_failure(state, &result, kind) {
        return Some(result);
    }
    commit_result(state, commands, &time, &result).await;
    Some(result)
}

fn cache_is_fresh(state: &ReadyState) -> bool {
    let Some(expires_at) = state.cache_expires_at_ms else {
        return false;
    };
    match state.config.clock.now() {
        Ok(now) => now.unix_millis < expires_at,
        Err(_) => false,
    }
}

fn suppress_periodic_failure(
    state: &mut ReadyState,
    result: &ProviderCheckResult,
    kind: CheckKind,
) -> bool {
    if kind != CheckKind::Periodic || !is_detection_failure(result) {
        return false;
    }
    let was_ready = state
        .last_record
        .as_ref()
        .is_some_and(|record| record.status == ProviderStatus::Ready);
    if !was_ready || state.consecutive_periodic_failures > 0 {
        return false;
    }
    state.consecutive_periodic_failures = 1;
    state.cache_expires_at_ms = None;
    state.retry_at = Some(Instant::now() + state.config.periodic_retry_interval);
    update_status(&state.status, |status| {
        status.consecutive_periodic_failures = 1;
        status.cache_expires_at_ms = None;
    });
    true
}

fn is_detection_failure(result: &ProviderCheckResult) -> bool {
    matches!(
        result,
        ProviderCheckResult::NotFound | ProviderCheckResult::DetectionError { .. }
    )
}

async fn commit_result(
    state: &mut ReadyState,
    commands: &CommandHandle,
    time: &ServerTime,
    result: &ProviderCheckResult,
) {
    if state.settings_file_rejected {
        return;
    }
    let input = record_input(time, result.clone());
    match commands.record_provider_check(input).await {
        Ok(record) => {
            state.last_record = Some(record);
            state.retry_at = None;
            state.consecutive_periodic_failures = 0;
            update_cache(state, result, time.unix_millis);
        }
        Err(error) => log_commit_error(error.tag()),
    }
}

fn update_cache(state: &mut ReadyState, result: &ProviderCheckResult, now_ms: i64) {
    let lifetime = check_cache_lifetime_ms(result, state.cache_lifetime_ms);
    if lifetime > 0 {
        state.cache_lifetime_ms = lifetime;
        state.cache_expires_at_ms = Some(now_ms.saturating_add(lifetime));
    } else {
        state.cache_lifetime_ms = 0;
        state.cache_expires_at_ms = None;
    }
    let expires_at = state.cache_expires_at_ms;
    let lifetime_value = state.cache_lifetime_ms;
    update_status(&state.status, |status| {
        status.last_check_finished_ms = Some(now_ms);
        status.consecutive_periodic_failures = 0;
        status.cache_expires_at_ms = expires_at;
        status.cache_lifetime_ms = lifetime_value;
    });
}

fn update_status(
    status: &Arc<Mutex<ReadyCheckStatus>>,
    change: impl FnOnce(&mut ReadyCheckStatus),
) {
    let mut guard = lock_status(status);
    change(&mut guard);
}

fn lock_status(status: &Arc<Mutex<ReadyCheckStatus>>) -> MutexGuard<'_, ReadyCheckStatus> {
    match status.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn log_clock_error(tag: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = CLOCK_ERROR_EVENT,
        error_tag = tag,
        message = "server clock failed during the provider ready check"
    );
}

fn log_commit_error(tag: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = COMMIT_ERROR_EVENT,
        error_tag = tag,
        message = "provider record commit failed"
    );
}

fn log_read_error(tag: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = READ_ERROR_EVENT,
        error_tag = tag,
        message = "provider settings read failed"
    );
}
