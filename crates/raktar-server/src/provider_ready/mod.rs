//! Provider onboarding ready check task.

mod check;
mod config;
mod events;
mod requests;
mod settings_source;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use raktar_core::{
    LOCAL_AGENT_SETTINGS_SAVED_EVENT, LOCAL_PROVIDER_ID, PROVIDER_RECORD_KIND, ProviderCheckResult,
    RecordProviderCheck, check_cache_lifetime_ms, decode_stored_provider_record,
};
use raktar_host::HostForceHandle;
use raktar_messages::{
    FromValue, LocalAgentSettings, LocalAgentSettingsSaved, ProviderRecord, ProviderStatus,
};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::{JoinError, JoinHandle};
use tokio::time::{Instant, MissedTickBehavior, sleep_until};
use uuid::Uuid;

use crate::command_task::{CommandHandle, LiveEvent};
use crate::host_link::{HostLink, HostLinkTasks, spawn_host_link};
use crate::logging::COMPONENT;
use crate::store_task::StoreHandle;
use crate::timestamp::ServerTime;

use events::{handle_ready_event, wait_for_event};
use requests::{CheckRequestSource, ReadyTrigger, TriggerInbox};
use settings_source::{load_local_settings, load_stored_settings};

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
const TASK_ERROR_EVENT: &str = "provider_check_task_failed";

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
    last_settings: Option<LocalAgentSettings>,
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
            last_settings: None,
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
    let settings = load_stored_settings(store).await;
    state.agent_enabled = settings.enabled;
    state.last_settings = Some(settings);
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
                let settings = match LocalAgentSettingsSaved::from_value(live_event.event.payload) {
                    Ok(saved) => saved.settings,
                    Err(_) => load_stored_settings(store).await,
                };
                state.last_settings = Some(settings.clone());
                apply_settings_change(settings.enabled, state, commands, store, links).await;
            }
        }
        Err(broadcast::error::RecvError::Lagged(_)) => {
            handle_live_lag(state, commands, store, links).await;
        }
        Err(broadcast::error::RecvError::Closed) => *live_open = false,
    }
}

fn settings_changed(state: &ReadyState, current: &LocalAgentSettings) -> bool {
    state.agent_enabled != current.enabled || state.last_settings.as_ref() != Some(current)
}

async fn handle_live_lag(
    state: &mut ReadyState,
    commands: &CommandHandle,
    store: &StoreHandle,
    links: &HostLink,
) {
    let current = load_stored_settings(store).await;
    if !settings_changed(state, &current) {
        return;
    }
    state.last_settings = Some(current.clone());
    apply_settings_change(current.enabled, state, commands, store, links).await;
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

async fn load_start_record(
    state: &mut ReadyState,
    commands: &CommandHandle,
    store: &StoreHandle,
    write_checking: bool,
) {
    if store.settings_file_rejected() {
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
        None if write_checking => {
            let _ = commit_checking(state, commands).await;
        }
        None => {}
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

async fn commit_disabled(state: &mut ReadyState, commands: &CommandHandle) {
    if state
        .last_record
        .as_ref()
        .is_some_and(|record| record.status == ProviderStatus::Disabled)
    {
        return;
    }
    let time = match state.config.clock.now() {
        Ok(time) => time,
        Err(error) => {
            log_clock_error(error.tag());
            return;
        }
    };
    let result = ProviderCheckResult::Disabled;
    let _ = commit_record(state, commands, &time, &result).await;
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

async fn commit_result_for_check(
    state: &mut ReadyState,
    commands: &CommandHandle,
    token: u64,
    time: &ServerTime,
    result: &ProviderCheckResult,
) {
    if state.check_token != token {
        return;
    }
    let _ = commit_record(state, commands, time, result).await;
}

async fn commit_record(
    state: &mut ReadyState,
    commands: &CommandHandle,
    time: &ServerTime,
    result: &ProviderCheckResult,
) -> bool {
    let input = record_input(time, result.clone());
    match commands.record_provider_check(input).await {
        Ok(record) => {
            state.last_record = Some(record);
            state.retry_at = None;
            state.consecutive_periodic_failures = 0;
            update_cache(state, result, time.unix_millis);
            true
        }
        Err(error) => {
            log_commit_error(error.tag());
            false
        }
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

fn log_task_error() {
    tracing::warn!(
        component = COMPONENT,
        event = TASK_ERROR_EVENT,
        message = "provider ready check task failed"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(enabled: bool, last: Option<LocalAgentSettings>) -> ReadyState {
        let mut s = ReadyState::new(ReadyCheckConfig::default(), Arc::default());
        s.agent_enabled = enabled;
        s.last_settings = last;
        s
    }

    #[test]
    fn settings_changed_detects_lagged_updates() {
        let on = LocalAgentSettings::default();
        let off = LocalAgentSettings {
            enabled: false,
            ..on.clone()
        };
        let other = LocalAgentSettings {
            executable: "other".to_string(),
            ..on.clone()
        };
        assert!(!settings_changed(&state(false, Some(off.clone())), &off));
        assert!(settings_changed(&state(false, Some(off)), &on));
        assert!(settings_changed(&state(true, Some(on.clone())), &other));
        assert!(settings_changed(&state(true, None), &on));
    }
}
