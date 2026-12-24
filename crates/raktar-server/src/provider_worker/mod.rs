//! Provider worker tasks: one task per provider worker (spec 05).

mod config;
mod conversation;
mod data;
mod error_text;
mod paths;
mod policy;
mod worker;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use raktar_core::{
    EmergencyStopOutcome, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, decode_local_agent_settings,
};
use raktar_host::HostForceHandle;
use raktar_messages::{
    ConfiguredProviderRecord, FailureItem, LocalAgentSettings, RequestAnswer, RequestAnswerReply,
    TurnStartReply, TurnStartRequest, TurnStopReply, TurnStopRequest,
};
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::time::timeout;

use crate::command_task::CommandHandle;
use crate::host_link::{HostLink, HostLinkTasks, spawn_host_link};
use crate::store_task::StoreHandle;
use crate::value_records::read_value_record;

use worker::{CloseReason, ProviderMemory, SharedState, WorkerCommand, WorkerInit, run_worker};

pub use config::{
    CONNECTION_CLOSE_TIMEOUT, EMERGENCY_STOP_WAIT, EXECUTABLE_RESOLVE_TIMEOUT,
    ORDERLY_CLOSE_TIMEOUT, PROMPT_ERROR_CODE_MAX_CHARS, PROMPT_ERROR_EMPTY_MESSAGE,
    PROMPT_ERROR_MESSAGE_MAX_CHARS, PROVIDER_INPUT_RETRY_BASE_DELAY,
    PROVIDER_INPUT_RETRY_MAX_DELAY, ProviderWorkerConfig, SECRET_MARK, STARTUP_CALL_TIMEOUT,
    STOP_CONFIRMATION_TIMEOUT, STOP_GRACE_MS, UNREADABLE_URL_MARK,
};
pub use data::{
    ActivityBody, ActivityKind, ActivityStatus, ApprovalRequestRecord, ApprovalStatus,
    ConversationStatus, PlanStep, PlanStepState, ProviderActivityItem, ProviderConversationRecord,
    ProviderEvent, ProviderInput, ProviderSnapshot, ProviderTurnStatus, ProviderWorkerRecord,
    TurnRecord, WorkerStatus,
};

#[cfg(feature = "test-support")]
pub fn approval_outcome_for_case(
    mode: raktar_messages::PermissionMode,
    tool_kind: raktar_provider_acp::ApprovalToolKind,
    changed_paths: &raktar_provider_acp::ChangedPaths,
    against_paths: &raktar_provider_acp::ChangedPaths,
    folder: &str,
) -> raktar_core::ApprovalOutcome {
    policy::outcome_for(mode, tool_kind, changed_paths, against_paths, folder, false)
}

const EVENT_CAPACITY: usize = 256;
const WORKER_COMMAND_CAPACITY: usize = 32;
const SHUTDOWN_WAIT: Duration = Duration::from_secs(6);
const TAG_UNKNOWN_PROVIDER: &str = "unknown-provider";
const TAG_PROVIDER_UNAVAILABLE: &str = "provider-unavailable";
const TAG_PROVIDER_DISABLED: &str = "provider-disabled";
const TAG_WORKER_CLOSED: &str = "worker-closed";
const TAG_NO_ACTIVE_TURN: &str = "no-active-turn";
pub(crate) const TAG_REQUEST_NOT_FOUND: &str = "request-not-found";
const MSG_UNKNOWN_PROVIDER: &str = "the configured provider is unknown";
const MSG_PROVIDER_UNAVAILABLE: &str = "the configured provider is unavailable";
const MSG_PROVIDER_DISABLED: &str = "The provider is disabled.";
const MSG_WORKER_CLOSED: &str = "the provider worker is closed";
const MSG_NO_ACTIVE_TURN: &str = "no turn is active on this conversation";
const MSG_REQUEST_NOT_FOUND: &str = "approval request is not pending";

struct WorkerSlot {
    thread_id: String,
    alive: Arc<AtomicBool>,
    commands: mpsc::Sender<WorkerCommand>,
}

#[derive(Default)]
struct RouterState {
    slots: HashMap<String, WorkerSlot>,
    thread_slot: HashMap<String, String>,
    closing: HashMap<String, (u64, watch::Sender<bool>)>,
    next_close_id: u64,
}

#[derive(Clone)]
pub struct ProviderWorkerHandle {
    store: StoreHandle,
    config: ProviderWorkerConfig,
    links: Arc<Mutex<Option<HostLink>>>,
    state: SharedState,
    events: broadcast::Sender<ProviderEvent>,
    router: Arc<tokio::sync::Mutex<RouterState>>,
    commands: Option<CommandHandle>,
}

pub struct ProviderWorkerSystem {
    handle: ProviderWorkerHandle,
    host_tasks: Option<HostLinkTasks>,
}

impl ProviderWorkerSystem {
    pub fn start(store: StoreHandle, config: ProviderWorkerConfig) -> Self {
        Self::start_with_commands(store, config, None)
    }

    pub(crate) fn start_connected(
        store: StoreHandle,
        config: ProviderWorkerConfig,
        commands: CommandHandle,
    ) -> Self {
        Self::start_with_commands(store, config, Some(commands))
    }

    fn start_with_commands(
        store: StoreHandle,
        config: ProviderWorkerConfig,
        commands: Option<CommandHandle>,
    ) -> Self {
        let host_tasks = spawn_host_link();
        let links = Arc::new(Mutex::new(Some(host_tasks.links.clone())));
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let handle = ProviderWorkerHandle {
            store,
            config,
            links,
            state: Arc::new(Mutex::new(ProviderMemory::default())),
            events,
            router: Arc::new(tokio::sync::Mutex::new(RouterState::default())),
            commands,
        };
        Self {
            handle,
            host_tasks: Some(host_tasks),
        }
    }

    pub fn handle(&self) -> ProviderWorkerHandle {
        self.handle.clone()
    }

    pub(crate) fn force_handle(&self) -> Option<HostForceHandle> {
        self.host_tasks
            .as_ref()
            .map(|tasks| tasks.links.force_handle())
    }

    pub async fn shutdown(mut self) {
        self.shutdown_in_place().await;
    }

    pub(crate) async fn shutdown_in_place(&mut self) {
        self.handle.close_all_workers().await;
        if let Ok(mut links) = self.handle.links.lock() {
            *links = None;
        }
        if let Some(tasks) = self.host_tasks.take() {
            drop(tasks.links);
            // The host tasks may finish after the wait limit.
            let _ = timeout(SHUTDOWN_WAIT, tasks.router_join).await;
            let _ = timeout(SHUTDOWN_WAIT, tasks.host_join).await;
        }
    }
}

impl ProviderWorkerHandle {
    pub fn subscribe(&self) -> broadcast::Receiver<ProviderEvent> {
        self.events.subscribe()
    }

    pub fn snapshot(&self) -> ProviderSnapshot {
        lock_state(&self.state).snapshot.clone()
    }

    pub fn reserve_conversation(
        &self,
        thread_id: &str,
        configured_provider: &str,
    ) -> ProviderConversationRecord {
        conversation::ensure_conversation_record(
            &self.state,
            &self.events,
            thread_id,
            configured_provider,
            None,
        )
    }

    pub async fn start_turn(&self, request: TurnStartRequest) -> TurnStartReply {
        let provider = match load_provider(&self.store, &request.configured_provider).await {
            Ok(provider) => provider,
            Err(error) => return TurnStartReply::Failed { error },
        };
        self.send_start_turn(provider, request).await
    }

    async fn send_start_turn(
        &self,
        provider: ConfiguredProviderRecord,
        request: TurnStartRequest,
    ) -> TurnStartReply {
        let (reply, reply_rx) = oneshot::channel();
        let command = WorkerCommand::StartTurn {
            provider: provider.clone(),
            request: Box::new(request.clone()),
            reply,
        };
        let mut router = self.router.lock().await;
        if let Some(commands) = live_worker_commands(&router, &request.thread_id) {
            if commands.send(command).await.is_err() {
                router.remove_thread(&request.thread_id);
                return TurnStartReply::Failed {
                    error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
                };
            }
        } else {
            let stored_native = match conversation::read_stored_native_conversation(
                &self.store,
                &request.thread_id,
            )
            .await
            {
                Ok(native) => native,
                Err(error) => return TurnStartReply::Failed { error },
            };
            let conversation = conversation::ensure_conversation_record(
                &self.state,
                &self.events,
                &request.thread_id,
                &request.configured_provider,
                stored_native,
            );
            let native_conversation_id = conversation.native_conversation_id.clone();
            let worker_id = uuid::Uuid::new_v4().to_string();
            let Some(worker_link) = lock_links(&self.links) else {
                return TurnStartReply::Failed {
                    error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
                };
            };
            let (commands, inbox) = mpsc::channel(WORKER_COMMAND_CAPACITY);
            let alive = Arc::new(AtomicBool::new(true));
            spawn_worker(
                WorkerInit {
                    worker_id: worker_id.clone(),
                    conversation_id: conversation.id,
                    thread_id: request.thread_id.clone(),
                    native_conversation_id,
                    folder: request.folder.clone(),
                    provider,
                    config: self.config.clone(),
                    links: worker_link,
                    state: Arc::clone(&self.state),
                    events: self.events.clone(),
                    commands: self.commands.clone(),
                },
                inbox,
                Arc::clone(&alive),
            );
            router.insert_worker(
                worker_id,
                request.thread_id.clone(),
                alive,
                commands.clone(),
            );
            if commands.send(command).await.is_err() {
                router.remove_thread(&request.thread_id);
                return TurnStartReply::Failed {
                    error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
                };
            }
        }
        drop(router);
        match reply_rx.await {
            Ok(reply) => reply,
            Err(_) => TurnStartReply::Failed {
                error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
            },
        }
    }

    pub async fn stop_turn(&self, request: TurnStopRequest) -> TurnStopReply {
        let commands = {
            let router = self.router.lock().await;
            live_worker_commands(&router, &request.thread_id)
        };
        let Some(commands) = commands else {
            return TurnStopReply::Failed {
                error: failure(TAG_NO_ACTIVE_TURN, MSG_NO_ACTIVE_TURN),
            };
        };
        let (reply, reply_rx) = oneshot::channel();
        if commands
            .send(WorkerCommand::StopTurn { request, reply })
            .await
            .is_err()
        {
            return TurnStopReply::Failed {
                error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
            };
        }
        match reply_rx.await {
            Ok(reply) => reply,
            Err(_) => TurnStopReply::Failed {
                error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
            },
        }
    }

    pub async fn stop_turn_for_thread(&self, thread_id: &str) -> TurnStopReply {
        let (conversation_id, turn_id) = {
            let state = lock_state(&self.state);
            let conversation_id = state
                .snapshot
                .conversations
                .iter()
                .rev()
                .find(|conversation| conversation.thread_id == thread_id)
                .map(|conversation| conversation.id.clone())
                .unwrap_or_default();
            let turn_id = state
                .snapshot
                .turns
                .iter()
                .rev()
                .find(|turn| {
                    turn.conversation_id == conversation_id
                        && turn.status == ProviderTurnStatus::Running
                })
                .map(|turn| turn.id.clone())
                .unwrap_or_default();
            (conversation_id, turn_id)
        };
        self.stop_turn(TurnStopRequest {
            thread_id: thread_id.to_string(),
            conversation_id,
            turn_id,
        })
        .await
    }

    pub async fn close_worker_for_thread(&self, thread_id: &str) -> bool {
        let Some(mut receiver) = self
            .start_thread_worker_close(thread_id, CloseReason::Orderly)
            .await
        else {
            return false;
        };
        matches!(
            timeout(SHUTDOWN_WAIT, receiver.wait_for(|done| *done)).await,
            Ok(Ok(_))
        )
    }

    pub async fn release_worker_orderly(&self, thread_id: &str) -> bool {
        let Some(mut receiver) = self
            .start_thread_worker_close(thread_id, CloseReason::Orderly)
            .await
        else {
            return true;
        };
        receiver.wait_for(|done| *done).await.is_ok()
    }

    pub async fn release_thread_worker(&self, thread_id: &str) -> bool {
        let Some(mut receiver) = self
            .start_thread_worker_close(thread_id, CloseReason::EmergencyStop)
            .await
        else {
            return true;
        };
        receiver.wait_for(|done| *done).await.is_ok()
    }

    pub async fn emergency_stop_thread(&self, thread_id: &str) -> EmergencyStopOutcome {
        let Some(mut receiver) = self
            .start_thread_worker_close(thread_id, CloseReason::EmergencyStop)
            .await
        else {
            return EmergencyStopOutcome::Released;
        };
        match timeout(
            self.config.emergency_stop_wait,
            receiver.wait_for(|done| *done),
        )
        .await
        {
            Ok(Ok(_)) => EmergencyStopOutcome::Released,
            Ok(Err(_)) | Err(_) => EmergencyStopOutcome::Releasing,
        }
    }

    async fn start_thread_worker_close(
        &self,
        thread_id: &str,
        reason: CloseReason,
    ) -> Option<watch::Receiver<bool>> {
        let mut router = self.router.lock().await;
        if let Some(worker_id) = router.thread_slot.get(thread_id).cloned() {
            let alive = router
                .slots
                .get(&worker_id)
                .is_some_and(|slot| slot.alive.load(Ordering::SeqCst));
            if alive {
                let slot = router.slots.remove(&worker_id)?;
                if router
                    .thread_slot
                    .get(thread_id)
                    .is_some_and(|stored| stored == &worker_id)
                {
                    router.thread_slot.remove(thread_id);
                }
                let close_id = router.next_close_id;
                router.next_close_id = router.next_close_id.wrapping_add(1);
                let (sender, receiver) = watch::channel(false);
                router
                    .closing
                    .insert(thread_id.to_string(), (close_id, sender.clone()));
                drop(router);
                spawn_thread_worker_close(
                    slot.commands,
                    sender,
                    thread_id.to_string(),
                    Arc::clone(&self.router),
                    close_id,
                    reason,
                );
                return Some(receiver);
            }
            router.remove_thread(thread_id);
        }
        router
            .closing
            .get(thread_id)
            .map(|(_, sender)| sender.subscribe())
    }

    pub async fn answer_request(&self, answer: RequestAnswer) -> RequestAnswerReply {
        let worker_id = {
            let state = lock_state(&self.state);
            state
                .snapshot
                .approvals
                .iter()
                .find(|approval| {
                    approval.request_id == answer.request_id
                        && approval.status == ApprovalStatus::Pending
                })
                .map(|approval| approval.worker_id.clone())
        };
        let Some(worker_id) = worker_id else {
            return RequestAnswerReply::Failed {
                error: failure(TAG_REQUEST_NOT_FOUND, MSG_REQUEST_NOT_FOUND),
            };
        };
        let commands = {
            let router = self.router.lock().await;
            router
                .slots
                .get(&worker_id)
                .filter(|slot| slot.alive.load(Ordering::SeqCst))
                .map(|slot| slot.commands.clone())
        };
        let Some(commands) = commands else {
            return RequestAnswerReply::Failed {
                error: failure(TAG_REQUEST_NOT_FOUND, MSG_REQUEST_NOT_FOUND),
            };
        };
        let (reply, reply_rx) = oneshot::channel();
        if commands
            .send(WorkerCommand::Answer { answer, reply })
            .await
            .is_err()
        {
            return RequestAnswerReply::Failed {
                error: failure(TAG_REQUEST_NOT_FOUND, MSG_REQUEST_NOT_FOUND),
            };
        }
        match reply_rx.await {
            Ok(reply) => reply,
            Err(_) => RequestAnswerReply::Failed {
                error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
            },
        }
    }

    pub async fn close_worker(&self, worker_id: &str) -> bool {
        let commands = {
            let mut router = self.router.lock().await;
            router.remove_worker(worker_id)
        };
        let Some(commands) = commands else {
            return false;
        };
        let (reply, reply_rx) = oneshot::channel();
        if commands
            .send(WorkerCommand::Close {
                reply,
                reason: CloseReason::Orderly,
            })
            .await
            .is_err()
        {
            return false;
        }
        matches!(timeout(SHUTDOWN_WAIT, reply_rx).await, Ok(Ok(())))
    }

    async fn close_all_workers(&self) {
        let slots = {
            let mut router = self.router.lock().await;
            let slots: Vec<WorkerSlot> = router.slots.drain().map(|(_, slot)| slot).collect();
            router.thread_slot.clear();
            slots
        };
        let mut receivers = Vec::with_capacity(slots.len());
        for slot in slots {
            let (reply, reply_rx) = oneshot::channel();
            if slot
                .commands
                .send(WorkerCommand::Close {
                    reply,
                    reason: CloseReason::Orderly,
                })
                .await
                .is_ok()
            {
                receivers.push(reply_rx);
            }
        }
        for receiver in receivers {
            // A worker may hit the wait limit; the host stop follows.
            let _ = timeout(SHUTDOWN_WAIT, receiver).await;
        }
    }

    #[cfg(feature = "test-support")]
    pub async fn start_turn_on_worker_for_test(
        &self,
        worker_id: &str,
        request: TurnStartRequest,
    ) -> TurnStartReply {
        let provider = match load_provider(&self.store, &request.configured_provider).await {
            Ok(provider) => provider,
            Err(error) => return TurnStartReply::Failed { error },
        };
        let commands = {
            let router = self.router.lock().await;
            router
                .slots
                .get(worker_id)
                .map(|slot| slot.commands.clone())
        };
        let Some(commands) = commands else {
            return TurnStartReply::Failed {
                error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
            };
        };
        let (reply, reply_rx) = oneshot::channel();
        if commands
            .send(WorkerCommand::StartTurn {
                provider,
                request: Box::new(request),
                reply,
            })
            .await
            .is_err()
        {
            return TurnStartReply::Failed {
                error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
            };
        }
        match reply_rx.await {
            Ok(reply) => reply,
            Err(_) => TurnStartReply::Failed {
                error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
            },
        }
    }
}

impl RouterState {
    fn insert_worker(
        &mut self,
        worker_id: String,
        thread_id: String,
        alive: Arc<AtomicBool>,
        commands: mpsc::Sender<WorkerCommand>,
    ) {
        self.thread_slot
            .insert(thread_id.clone(), worker_id.clone());
        self.slots.insert(
            worker_id,
            WorkerSlot {
                thread_id,
                alive,
                commands,
            },
        );
    }

    fn remove_worker(&mut self, worker_id: &str) -> Option<mpsc::Sender<WorkerCommand>> {
        let slot = self.slots.remove(worker_id)?;
        if self
            .thread_slot
            .get(&slot.thread_id)
            .is_some_and(|stored| stored == worker_id)
        {
            self.thread_slot.remove(&slot.thread_id);
        }
        Some(slot.commands)
    }

    fn remove_thread(&mut self, thread_id: &str) {
        if let Some(worker_id) = self.thread_slot.remove(thread_id) {
            self.slots.remove(&worker_id);
        }
    }
}

fn spawn_worker(init: WorkerInit, inbox: mpsc::Receiver<WorkerCommand>, alive: Arc<AtomicBool>) {
    tokio::spawn(async move {
        let _record = run_worker(init, inbox).await;
        alive.store(false, Ordering::SeqCst);
    });
}

fn spawn_thread_worker_close(
    commands: mpsc::Sender<WorkerCommand>,
    sender: watch::Sender<bool>,
    thread_id: String,
    router: Arc<tokio::sync::Mutex<RouterState>>,
    close_id: u64,
    reason: CloseReason,
) {
    tokio::spawn(async move {
        let (reply, reply_rx) = oneshot::channel();
        if commands
            .send(WorkerCommand::Close { reply, reason })
            .await
            .is_ok()
        {
            let _ = reply_rx.await;
        }
        sender.send_replace(true);
        let mut router = router.lock().await;
        if router
            .closing
            .get(&thread_id)
            .is_some_and(|(id, _)| *id == close_id)
        {
            router.closing.remove(&thread_id);
        }
    });
}

fn live_worker_commands(
    router: &RouterState,
    thread_id: &str,
) -> Option<mpsc::Sender<WorkerCommand>> {
    let worker_id = router.thread_slot.get(thread_id)?;
    let slot = router.slots.get(worker_id)?;
    if slot.alive.load(Ordering::SeqCst) {
        Some(slot.commands.clone())
    } else {
        None
    }
}

async fn load_provider(
    store: &StoreHandle,
    provider_id: &str,
) -> Result<ConfiguredProviderRecord, FailureItem> {
    if provider_id != LOCAL_PROVIDER_ID {
        return Err(failure(TAG_UNKNOWN_PROVIDER, MSG_UNKNOWN_PROVIDER));
    }
    let settings = load_worker_settings(store).await?;
    if !settings.enabled {
        return Err(failure(TAG_PROVIDER_DISABLED, MSG_PROVIDER_DISABLED));
    }
    Ok(ConfiguredProviderRecord {
        id: provider_id.to_string(),
        driver: "acp".to_string(),
        enabled: settings.enabled,
        executable: settings.executable,
        arguments: settings.arguments,
        environment: settings.environment,
    })
}

async fn load_worker_settings(store: &StoreHandle) -> Result<LocalAgentSettings, FailureItem> {
    if store.settings_file_rejected() {
        return Ok(LocalAgentSettings::default());
    }
    let row = store
        .read_model_row(LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID)
        .await
        .map_err(|error| failure(TAG_PROVIDER_UNAVAILABLE, error.message()))?;
    let mut settings = match row {
        Some(text) => decode_local_agent_settings(&text)
            .map_err(|_| failure(TAG_PROVIDER_UNAVAILABLE, MSG_PROVIDER_UNAVAILABLE))?,
        None => LocalAgentSettings::default(),
    };
    resolve_sensitive_values(store, &mut settings).await?;
    Ok(settings)
}

async fn resolve_sensitive_values(
    store: &StoreHandle,
    settings: &mut LocalAgentSettings,
) -> Result<(), FailureItem> {
    let state_home = store.state_home();
    for variable in &mut settings.environment {
        if !variable.sensitive || !variable.redacted {
            continue;
        }
        // Spec 15 E27: an absent record is empty and an unreadable record names the variable.
        match resolve_sensitive_value(state_home, &variable.name).await? {
            Some(value) => variable.value = value,
            None => variable.value = String::new(),
        }
    }
    Ok(())
}

async fn resolve_sensitive_value(
    state_home: &Path,
    variable: &str,
) -> Result<Option<String>, FailureItem> {
    let home = state_home.to_path_buf();
    let name = variable.to_string();
    let joined =
        tokio::task::spawn_blocking(move || read_value_record(&home, LOCAL_PROVIDER_ID, &name))
            .await;
    match joined {
        Ok(Ok(record)) => Ok(record),
        Ok(Err(_)) | Err(_) => {
            let message = format!("The value record for {} cannot be read.", variable);
            Err(failure(TAG_PROVIDER_UNAVAILABLE, &message))
        }
    }
}

fn lock_state(state: &SharedState) -> std::sync::MutexGuard<'_, ProviderMemory> {
    match state.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn lock_links(links: &Arc<Mutex<Option<HostLink>>>) -> Option<HostLink> {
    match links.lock() {
        Ok(guard) => guard.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

fn failure(tag: &str, message: &str) -> FailureItem {
    FailureItem {
        tag: tag.to_string(),
        code: None,
        message: message.to_string(),
    }
}
