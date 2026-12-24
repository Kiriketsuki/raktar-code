//! Provider worker tasks: one task per provider worker (spec 05).

mod config;
mod conversation;
mod data;
mod error_text;
mod paths;
mod policy;
mod router;
mod settings;
mod worker;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use raktar_core::EmergencyStopOutcome;
use raktar_host::HostForceHandle;
use raktar_messages::{
    ConfiguredProviderRecord, FailureItem, RequestAnswer, RequestAnswerReply, TurnStartReply,
    TurnStartRequest, TurnStopReply, TurnStopRequest,
};
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::time::timeout;

use crate::command_task::CommandHandle;
use crate::host_link::{HostLink, HostLinkTasks, spawn_host_link};
use crate::store_task::StoreHandle;

use self::router::{RouterState, WorkerSlot, live_worker_commands, spawn_thread_worker_close};
use self::settings::load_provider;
use worker::{
    CloseReason, MSG_SETTINGS_CHANGED, SharedState, TAG_SETTINGS_CHANGED, WorkerCommand,
    WorkerInit, WorkerStartReply, run_worker,
};

pub use config::{
    CONNECTION_CLOSE_TIMEOUT, EMERGENCY_STOP_WAIT, EXECUTABLE_RESOLVE_TIMEOUT,
    ORDERLY_CLOSE_TIMEOUT, PROMPT_ERROR_CODE_MAX_CHARS, PROMPT_ERROR_EMPTY_MESSAGE,
    PROMPT_ERROR_MESSAGE_MAX_CHARS, ProviderWorkerConfig, SECRET_MARK, STARTUP_CALL_TIMEOUT,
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
const SETTINGS_CLOSE_BUFFER: Duration = Duration::from_secs(2);
const MAX_START_ATTEMPTS_ON_SETTINGS_CHANGE: usize = 5;
const TAG_WORKER_CLOSED: &str = "worker-closed";
const TAG_NO_ACTIVE_TURN: &str = "no-active-turn";
pub(crate) const TAG_REQUEST_NOT_FOUND: &str = "request-not-found";
const MSG_WORKER_CLOSED: &str = "the provider worker is closed";
const MSG_NO_ACTIVE_TURN: &str = "no turn is active on this conversation";
const MSG_REQUEST_NOT_FOUND: &str = "approval request is not pending";

enum StartAttempt {
    Done(TurnStartReply),
    RetryForSettings,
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
            state: Arc::new(Mutex::new(ProviderSnapshot::default())),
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
        lock_state(&self.state).clone()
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
        for _attempt in 0..MAX_START_ATTEMPTS_ON_SETTINGS_CHANGE {
            self.wait_thread_close(&request.thread_id).await;
            let gen_before = self.provider_generation(&request.configured_provider).await;
            let provider = match load_provider(&self.store, &request.configured_provider).await {
                Ok(provider) => provider,
                Err(error) => return TurnStartReply::Failed { error },
            };
            match self
                .send_start_turn(provider, request.clone(), gen_before)
                .await
            {
                StartAttempt::Done(reply) => return reply,
                StartAttempt::RetryForSettings => continue,
            }
        }
        TurnStartReply::Failed {
            error: failure(TAG_SETTINGS_CHANGED, MSG_SETTINGS_CHANGED),
        }
    }

    async fn provider_generation(&self, provider_id: &str) -> u64 {
        let router = self.router.lock().await;
        router.provider_generation(provider_id)
    }

    async fn wait_thread_close(&self, thread_id: &str) {
        let receiver = {
            let router = self.router.lock().await;
            router.closing_receiver(thread_id)
        };
        if let Some(mut receiver) = receiver {
            let _ = receiver.wait_for(|done| *done).await;
        }
    }

    async fn send_start_turn(
        &self,
        provider: ConfiguredProviderRecord,
        request: TurnStartRequest,
        gen_before: u64,
    ) -> StartAttempt {
        let (reply, reply_rx) = oneshot::channel();
        let command = WorkerCommand::StartTurn {
            provider: provider.clone(),
            request: Box::new(request.clone()),
            reply,
        };
        let mut router = self.router.lock().await;
        if router.provider_generation(&request.configured_provider) != gen_before {
            return StartAttempt::RetryForSettings;
        }
        if let Some(mut closing_rx) = router.closing_receiver(&request.thread_id) {
            drop(router);
            let _ = closing_rx.wait_for(|done| *done).await;
            return StartAttempt::RetryForSettings;
        }
        let commands = match live_worker_commands(&router, &request.thread_id) {
            Some(commands) => commands,
            None => match self
                .spawn_worker_for_turn(&mut router, provider, &request)
                .await
            {
                Ok(commands) => commands,
                Err(error) => return StartAttempt::Done(TurnStartReply::Failed { error }),
            },
        };
        if commands.send(command).await.is_err() {
            router.remove_thread(&request.thread_id);
            drop(router);
            return self
                .start_channel_closed(&request.configured_provider, gen_before)
                .await;
        }
        drop(router);
        match reply_rx.await {
            Ok(WorkerStartReply::Reply(reply)) => StartAttempt::Done(reply),
            Ok(WorkerStartReply::RestartForSettings) => StartAttempt::RetryForSettings,
            Err(_) => {
                self.start_channel_closed(&request.configured_provider, gen_before)
                    .await
            }
        }
    }

    async fn start_channel_closed(&self, provider_id: &str, gen_before: u64) -> StartAttempt {
        if self.provider_generation(provider_id).await != gen_before {
            StartAttempt::RetryForSettings
        } else {
            StartAttempt::Done(TurnStartReply::Failed {
                error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
            })
        }
    }

    async fn spawn_worker_for_turn(
        &self,
        router: &mut RouterState,
        provider: ConfiguredProviderRecord,
        request: &TurnStartRequest,
    ) -> Result<mpsc::Sender<WorkerCommand>, FailureItem> {
        let stored_native =
            conversation::read_stored_native_conversation(&self.store, &request.thread_id).await?;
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
            return Err(failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED));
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
            request.configured_provider.clone(),
            alive,
            commands.clone(),
        );
        Ok(commands)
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
                .conversations
                .iter()
                .rev()
                .find(|conversation| conversation.thread_id == thread_id)
                .map(|conversation| conversation.id.clone())
                .unwrap_or_default();
            let turn_id = state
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

    pub async fn close_provider_workers(&self, provider_id: &str) {
        let closing = {
            let mut router = self.router.lock().await;
            router.take_provider_workers(provider_id)
        };
        if closing.is_empty() {
            return;
        }
        let mut receivers = Vec::with_capacity(closing.len());
        for slot in closing {
            receivers.push(slot.receiver);
            spawn_thread_worker_close(
                slot.commands,
                slot.sender,
                slot.thread_id,
                Arc::clone(&self.router),
                slot.close_id,
                CloseReason::SettingsChanged,
            );
        }
        let deadline = tokio::time::Instant::now() + settings_close_wait(&self.config);
        for mut receiver in receivers {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if timeout(remaining, receiver.wait_for(|done| *done))
                .await
                .is_err()
            {
                break;
            }
        }
    }

    async fn start_thread_worker_close(
        &self,
        thread_id: &str,
        reason: CloseReason,
    ) -> Option<watch::Receiver<bool>> {
        let mut router = self.router.lock().await;
        if let Some(closing) = router.take_thread_worker(thread_id) {
            drop(router);
            spawn_thread_worker_close(
                closing.commands,
                closing.sender,
                closing.thread_id,
                Arc::clone(&self.router),
                closing.close_id,
                reason,
            );
            return Some(closing.receiver);
        }
        router.closing_receiver(thread_id)
    }

    pub async fn answer_request(&self, answer: RequestAnswer) -> RequestAnswerReply {
        let worker_id = {
            let state = lock_state(&self.state);
            state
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
            Ok(WorkerStartReply::Reply(reply)) => reply,
            Ok(WorkerStartReply::RestartForSettings) => TurnStartReply::Failed {
                error: failure(TAG_SETTINGS_CHANGED, MSG_SETTINGS_CHANGED),
            },
            Err(_) => TurnStartReply::Failed {
                error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
            },
        }
    }
}

fn spawn_worker(init: WorkerInit, inbox: mpsc::Receiver<WorkerCommand>, alive: Arc<AtomicBool>) {
    tokio::spawn(async move {
        let _record = run_worker(init, inbox).await;
        alive.store(false, Ordering::SeqCst);
    });
}

fn settings_close_wait(config: &ProviderWorkerConfig) -> Duration {
    config.close_session_timeout
        + CONNECTION_CLOSE_TIMEOUT
        + Duration::from_millis(config.stop_grace_ms)
        + SETTINGS_CLOSE_BUFFER
}

fn lock_state(state: &SharedState) -> std::sync::MutexGuard<'_, ProviderSnapshot> {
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

pub(super) fn failure(tag: &str, message: &str) -> FailureItem {
    FailureItem {
        tag: tag.to_string(),
        code: None,
        message: message.to_string(),
    }
}
