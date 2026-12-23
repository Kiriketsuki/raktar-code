use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use raktar_core::trim_white_space;
use raktar_host::{StartProcess, resolve_executable};
use raktar_messages::{
    ConfiguredProviderRecord, FailureItem, RequestAnswer, RequestAnswerReply, TurnStartReply,
    TurnStartRequest, TurnStopReply, TurnStopRequest,
};
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, ActivityBody, ActivityItemChange, ApprovalRequest,
    CapabilityReport, PermissionMode, TurnEnd, TurnEvent, TurnRequest, TurnStatus,
};
use tokio::sync::{broadcast, mpsc, oneshot};

use super::config::{CONNECTION_CLOSE_TIMEOUT, ProviderWorkerConfig};
use super::data::{
    ApprovalRequestRecord, ApprovalStatus, ConversationStatus, ProviderConversationRecord,
    ProviderEvent, ProviderSnapshot, ProviderTurnStatus, ProviderWorkerRecord, TurnContext,
    TurnRecord, WorkerStatus,
};
use super::host_link::{HostLink, HostProcess, environment_variables};
use super::policy;

const DRIVER_NAME: &str = "acp";
const EVENT_AUTO_APPROVAL_FAILED: &str = "provider_worker_auto_approval_failed";
const EVENT_CLOSE_FAILED: &str = "provider_worker_close_failed";
const EVENT_CLOSE_SESSION_FAILED: &str = "provider_worker_close_session_failed";
const EVENT_CLOSE_TASK_FAILED: &str = "provider_worker_close_task_failed";
const EVENT_CLOSE_TIMEOUT: &str = "provider_worker_close_timeout";
const EVENT_PENDING_CANCEL_FAILED: &str = "provider_worker_pending_cancel_failed";
const TAG_AGENT_START_FAILED: &str = "agent-start-failed";
const TAG_INVALID_FOLDER: &str = "invalid-folder";
const TAG_INTERRUPTED: &str = "interrupted";
const TAG_TURN_ALREADY_ACTIVE: &str = "turn-already-active";
const TAG_NO_ACTIVE_TURN: &str = "no-active-turn";
const TAG_REQUEST_NOT_FOUND: &str = "request-not-found";
const TAG_STOP_TIMEOUT: &str = "stop-timeout";
const TAG_WORKER_CLOSED: &str = "worker-closed";
const TAG_TRANSPORT_CLOSED: &str = "transport-closed";
const TAG_PROMPT_ERROR: &str = "prompt-error";
const TAG_CLOSE_TASK_FAILED: &str = "close-task-failed";
const TAG_CLOSE_TIMEOUT: &str = "connection-close-timeout";
const MSG_TURN_ALREADY_ACTIVE: &str = "a turn is already active on this conversation";
const MSG_REQUEST_NOT_FOUND: &str = "approval request is not pending";
const MSG_NO_ACTIVE_TURN: &str = "no turn is active on this conversation";
const MSG_WORKER_CLOSED: &str = "the provider worker is closed";
const MSG_RESOLVE_TIMEOUT: &str = "The agent executable check timed out.";
const MSG_RESOLVE_FAILED: &str = "The agent executable check did not finish.";
const MSG_EXECUTABLE_EMPTY: &str = "The agent executable is not set.";
const MSG_FOLDER_MISSING: &str = "The workspace folder does not exist.";
const MSG_INTERRUPTED: &str = "The turn start was stopped.";

pub(crate) type SharedState = Arc<std::sync::Mutex<ProviderSnapshot>>;

#[derive(Default)]
pub(crate) struct IdCounters {
    worker: AtomicU64,
    conversation: AtomicU64,
    turn: AtomicU64,
}

impl IdCounters {
    pub(crate) fn next_worker(&self) -> String {
        format!("worker-{}", self.worker.fetch_add(1, Ordering::SeqCst) + 1)
    }

    pub(crate) fn next_conversation(&self) -> String {
        format!(
            "conversation-{}",
            self.conversation.fetch_add(1, Ordering::SeqCst) + 1
        )
    }

    pub(crate) fn next_turn(&self) -> String {
        format!("turn-{}", self.turn.fetch_add(1, Ordering::SeqCst) + 1)
    }
}

pub(super) struct WorkerInit {
    pub(super) worker_id: String,
    pub(super) conversation_id: String,
    pub(super) thread_id: String,
    pub(super) folder: String,
    pub(super) provider: ConfiguredProviderRecord,
    pub(super) config: ProviderWorkerConfig,
    pub(super) links: HostLink,
    pub(super) state: SharedState,
    pub(super) events: broadcast::Sender<ProviderEvent>,
    pub(super) counters: Arc<IdCounters>,
}

pub(super) enum WorkerCommand {
    StartTurn {
        provider: ConfiguredProviderRecord,
        request: Box<TurnStartRequest>,
        reply: oneshot::Sender<TurnStartReply>,
    },
    StopTurn {
        request: TurnStopRequest,
        reply: oneshot::Sender<TurnStopReply>,
    },
    Answer {
        answer: RequestAnswer,
        reply: oneshot::Sender<RequestAnswerReply>,
    },
    Close {
        reply: oneshot::Sender<()>,
    },
}

struct AgentRuntime {
    process: HostProcess,
    connection: AcpConnection,
    loaded_conversation: bool,
}

struct PendingEntry {
    driver_request_id: String,
}

struct WorkerActor {
    worker_id: String,
    conversation_id: String,
    thread_id: String,
    provider: ConfiguredProviderRecord,
    config: ProviderWorkerConfig,
    links: HostLink,
    state: SharedState,
    events: broadcast::Sender<ProviderEvent>,
    counters: Arc<IdCounters>,
    record: ProviderWorkerRecord,
    conversation: ProviderConversationRecord,
    agent: Option<AgentRuntime>,
    next_request_seq: u64,
    pending: HashMap<String, PendingEntry>,
    active_turn: Option<TurnContext>,
    conversation_open_attempted: bool,
}

enum StartPrepared {
    Started(Box<(AgentRuntime, TurnContext)>),
    Failed(FailureItem),
    Closed(oneshot::Sender<()>),
}

enum TurnStep {
    Event(Result<TurnEvent, AcpError>),
    Command(Option<WorkerCommand>),
}

enum StartStep {
    Done(Result<(), AcpError>),
    Command(Option<Box<WorkerCommand>>),
}

enum DriverStartOutcome {
    Started,
    Failed(FailureItem),
    Interrupted,
    CloseRequested(oneshot::Sender<()>),
}

struct FinishedTurn {
    transport_closed: bool,
}

pub(super) async fn run_worker(
    init: WorkerInit,
    mut inbox: mpsc::Receiver<WorkerCommand>,
) -> ProviderWorkerRecord {
    let mut actor = WorkerActor::new(init);
    loop {
        let Some(command) = inbox.recv().await else {
            break;
        };
        let should_exit = actor.handle_command(command, &mut inbox).await;
        if should_exit {
            break;
        }
    }
    if actor.record.status == WorkerStatus::Ready {
        actor.close_worker().await;
    } else if actor.record.status == WorkerStatus::Error {
        actor.release_conversation_worker().await;
    }
    actor.record
}

impl WorkerActor {
    fn new(init: WorkerInit) -> Self {
        let timestamp = timestamp(&init.config);
        let record = ProviderWorkerRecord {
            id: init.worker_id.clone(),
            configured_provider: init.provider.id.clone(),
            driver: DRIVER_NAME.to_string(),
            status: WorkerStatus::Error,
            folder: init.folder.clone(),
            model: None,
            capability_report: CapabilityReport::base(),
            last_error: None,
            created_at: timestamp.clone(),
            updated_at: timestamp,
        };
        let existing_conversation = {
            let state = lock_state(&init.state);
            state
                .conversations
                .iter()
                .find(|conversation| conversation.id == init.conversation_id)
                .cloned()
        };
        let mut conversation =
            existing_conversation.unwrap_or_else(|| ProviderConversationRecord {
                id: init.conversation_id.clone(),
                thread_id: init.thread_id.clone(),
                configured_provider: init.provider.id.clone(),
                worker_id: None,
                native_conversation_id: None,
                status: ConversationStatus::Reserved,
            });
        conversation.worker_id = Some(init.worker_id.clone());
        conversation.configured_provider = init.provider.id.clone();
        Self {
            worker_id: init.worker_id,
            conversation_id: init.conversation_id,
            thread_id: init.thread_id,
            provider: init.provider,
            config: init.config,
            links: init.links,
            state: init.state,
            events: init.events,
            counters: init.counters,
            record,
            conversation,
            agent: None,
            next_request_seq: 0,
            pending: HashMap::new(),
            active_turn: None,
            conversation_open_attempted: false,
        }
    }

    async fn handle_command(
        &mut self,
        command: WorkerCommand,
        inbox: &mut mpsc::Receiver<WorkerCommand>,
    ) -> bool {
        match command {
            WorkerCommand::StartTurn {
                provider,
                request,
                reply,
            } => {
                let request = *request;
                if request.thread_id != self.thread_id {
                    let _ = reply.send(TurnStartReply::Failed {
                        error: failure(
                            "worker-thread-conflict",
                            "The worker serves another thread.",
                        ),
                    });
                    return false;
                }
                if self.active_turn.is_some() {
                    let _ = reply.send(TurnStartReply::Failed {
                        error: failure(TAG_TURN_ALREADY_ACTIVE, MSG_TURN_ALREADY_ACTIVE),
                    });
                    return false;
                }
                self.run_turn_flow(provider, request, reply, inbox).await
            }
            WorkerCommand::StopTurn { reply, .. } => {
                let _ = reply.send(TurnStopReply::Failed {
                    error: failure(TAG_NO_ACTIVE_TURN, MSG_NO_ACTIVE_TURN),
                });
                false
            }
            WorkerCommand::Answer { reply, .. } => {
                let _ = reply.send(RequestAnswerReply::Failed {
                    error: failure(TAG_REQUEST_NOT_FOUND, MSG_REQUEST_NOT_FOUND),
                });
                false
            }
            WorkerCommand::Close { reply } => {
                self.close_worker().await;
                let _ = reply.send(());
                true
            }
        }
    }

    fn publish(&self, event: ProviderEvent) {
        if self.events.send(event).is_err() {
            // No live subscriber needs this event.
        }
    }

    fn publish_worker(&mut self) {
        self.record.updated_at = timestamp(&self.config);
        upsert_worker(&self.state, &self.record);
        self.publish(ProviderEvent::WorkerChanged(self.record.clone()));
    }

    fn publish_conversation(&self) {
        upsert_conversation(&self.state, &self.conversation);
        self.publish(ProviderEvent::ConversationChanged(
            self.conversation.clone(),
        ));
    }

    fn upsert_approval_record(&self, record: &ApprovalRequestRecord) {
        upsert_approval(&self.state, record);
    }

    fn publish_approval(&self, record: ApprovalRequestRecord) {
        self.upsert_approval_record(&record);
        match record.status {
            ApprovalStatus::Pending => self.publish(ProviderEvent::ApprovalRequested(record)),
            ApprovalStatus::Resolved => self.publish(ProviderEvent::ApprovalResolved {
                request_id: record.request_id,
            }),
            ApprovalStatus::Cancelled => self.publish(ProviderEvent::ApprovalCancelled {
                request_id: record.request_id,
            }),
            ApprovalStatus::Expired => self.publish(ProviderEvent::ApprovalExpired {
                request_id: record.request_id,
            }),
        }
    }

    fn log_event(&self, event: &'static str, error_tag: &'static str) {
        tracing::debug!(
            component = crate::logging::COMPONENT,
            event = event,
            error_tag = error_tag,
            worker_id = self.worker_id.as_str(),
            message = "provider worker event"
        );
    }

    fn policy_denies(&self) -> bool {
        #[cfg(feature = "test-support")]
        {
            self.config.deny_all_operations
        }
        #[cfg(not(feature = "test-support"))]
        {
            false
        }
    }

    fn fail_worker(&mut self, failure_item: FailureItem) -> FailureItem {
        self.record.status = WorkerStatus::Error;
        self.record.last_error = Some(failure_item.message.clone());
        self.publish_worker();
        failure_item
    }

    async fn run_turn_flow(
        &mut self,
        provider: ConfiguredProviderRecord,
        request: TurnStartRequest,
        reply: oneshot::Sender<TurnStartReply>,
        inbox: &mut mpsc::Receiver<WorkerCommand>,
    ) -> bool {
        self.provider = provider;
        self.conversation.configured_provider = self.provider.id.clone();
        match self.prepare_start(&request, inbox).await {
            StartPrepared::Started(boxed) => {
                let (runtime, turn) = *boxed;
                let accepted = TurnStartReply::Accepted {
                    turn_id: turn.turn_id.clone(),
                    conversation_id: turn.conversation_id.clone(),
                };
                let _ = reply.send(accepted);
                self.run_turn(runtime, turn, inbox).await
            }
            StartPrepared::Failed(failure_item) => {
                let _ = reply.send(TurnStartReply::Failed {
                    error: failure_item,
                });
                false
            }
            StartPrepared::Closed(close_reply) => {
                let _ = reply.send(TurnStartReply::Failed {
                    error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
                });
                self.close_worker().await;
                let _ = close_reply.send(());
                true
            }
        }
    }

    async fn prepare_start(
        &mut self,
        request: &TurnStartRequest,
        inbox: &mut mpsc::Receiver<WorkerCommand>,
    ) -> StartPrepared {
        if !folder_exists(&request.folder) {
            return StartPrepared::Failed(failure(TAG_INVALID_FOLDER, MSG_FOLDER_MISSING));
        }
        if let Err(failure_item) = self.ensure_agent(&request.folder).await {
            self.record_failed_turn();
            return StartPrepared::Failed(failure_item);
        }
        if let Err(failure_item) = self.ensure_conversation(&request.folder).await {
            self.record_failed_turn();
            return StartPrepared::Failed(failure_item);
        }
        match self.driver_start_turn(request, inbox).await {
            DriverStartOutcome::Started => self.accept_started_turn(request),
            DriverStartOutcome::Failed(failure_item) => {
                if failure_item.tag == TAG_TRANSPORT_CLOSED
                    && let Some(runtime) = self.agent.take()
                {
                    self.close_runtime(runtime).await;
                }
                self.record_failed_turn();
                StartPrepared::Failed(failure_item)
            }
            DriverStartOutcome::Interrupted => {
                StartPrepared::Failed(failure(TAG_INTERRUPTED, MSG_INTERRUPTED))
            }
            DriverStartOutcome::CloseRequested(close_reply) => StartPrepared::Closed(close_reply),
        }
    }

    fn accept_started_turn(&mut self, request: &TurnStartRequest) -> StartPrepared {
        let Some(runtime) = self.agent.take() else {
            return StartPrepared::Failed(failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED));
        };
        let turn_id = self.counters.next_turn();
        let ordinal = self.next_ordinal();
        let turn = TurnContext {
            request: request.clone(),
            turn_id: turn_id.clone(),
            conversation_id: self.conversation_id.clone(),
            ordinal,
        };
        let record = TurnRecord {
            id: turn_id,
            conversation_id: self.conversation_id.clone(),
            ordinal,
            status: ProviderTurnStatus::Running,
            started_at: timestamp(&self.config),
            completed_at: None,
        };
        self.conversation.status = ConversationStatus::Active;
        self.conversation.worker_id = Some(self.worker_id.clone());
        self.record.model = Some(request.model.clone());
        upsert_turn(&self.state, &record);
        self.publish(ProviderEvent::TurnChanged(record));
        self.publish_conversation();
        self.publish_worker();
        self.active_turn = Some(turn.clone());
        StartPrepared::Started(Box::new((runtime, turn)))
    }

    fn next_ordinal(&self) -> u64 {
        let state = lock_state(&self.state);
        let max = state
            .turns
            .iter()
            .filter(|turn| turn.conversation_id == self.conversation_id)
            .map(|turn| turn.ordinal)
            .max()
            .unwrap_or(0);
        max.saturating_add(1)
    }

    fn record_failed_turn(&mut self) {
        let record = TurnRecord {
            id: self.counters.next_turn(),
            conversation_id: self.conversation_id.clone(),
            ordinal: self.next_ordinal(),
            status: ProviderTurnStatus::Failed,
            started_at: timestamp(&self.config),
            completed_at: Some(timestamp(&self.config)),
        };
        upsert_turn(&self.state, &record);
        self.publish(ProviderEvent::TurnChanged(record));
    }

    async fn ensure_agent(&mut self, folder: &str) -> Result<(), FailureItem> {
        let closed = self
            .agent
            .as_ref()
            .is_some_and(|agent| agent.connection.is_transport_closed());
        if closed && let Some(runtime) = self.agent.take() {
            self.close_runtime(runtime).await;
        }
        if self.agent.is_none() {
            self.open_agent(folder).await?;
        }
        Ok(())
    }

    async fn open_agent(&mut self, folder: &str) -> Result<(), FailureItem> {
        let resolved = resolve_agent_program(&self.provider, &self.config).await;
        let program = match resolved {
            Ok(program) => program,
            Err(failure_item) => return Err(self.fail_worker(failure_item)),
        };
        let request = StartProcess {
            program: program.clone(),
            arguments: self.provider.arguments.clone(),
            environment: environment_variables(&self.provider.environment),
            remove_environment: Vec::new(),
            working_folder: folder.to_string(),
        };
        let mut process =
            match HostProcess::start(&self.links, request, self.config.stop_grace_ms).await {
                Ok(process) => process,
                Err(message) => {
                    return Err(self.fail_worker(failure(TAG_AGENT_START_FAILED, &message)));
                }
            };
        let Some((writer, reader)) = process.take_io() else {
            process.stop().await;
            return Err(self.fail_worker(failure(
                TAG_AGENT_START_FAILED,
                "The agent process has no input or output.",
            )));
        };
        let options = acp_options(&self.config, program);
        let mut connection = match AcpConnection::open(writer, reader, options).await {
            Ok(connection) => connection,
            Err(error) => {
                process.stop().await;
                return Err(self.fail_worker(acp_failure(&error)));
            }
        };
        match connection.initialize().await {
            Ok(outcome) => {
                self.record.capability_report = outcome.capabilities;
                self.record.status = WorkerStatus::Ready;
                self.record.last_error = None;
                self.publish_worker();
                self.agent = Some(AgentRuntime {
                    process,
                    connection,
                    loaded_conversation: false,
                });
                Ok(())
            }
            Err(error) => {
                self.close_runtime(AgentRuntime {
                    process,
                    connection,
                    loaded_conversation: false,
                })
                .await;
                Err(self.fail_worker(acp_failure(&error)))
            }
        }
    }

    async fn ensure_conversation(&mut self, folder: &str) -> Result<(), FailureItem> {
        let native_id = self.conversation.native_conversation_id.clone();
        let loaded = self
            .agent
            .as_ref()
            .is_some_and(|agent| agent.loaded_conversation);
        if native_id.is_some() && loaded {
            return Ok(());
        }
        let opens_new_worker = !self.conversation_open_attempted;
        self.conversation_open_attempted = true;
        let Some(agent) = self.agent.as_mut() else {
            return Err(failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED));
        };
        let path = Path::new(folder);
        let result = match native_id.as_deref() {
            Some(native) => {
                agent
                    .connection
                    .reactivate_session(native, path, opens_new_worker)
                    .await
            }
            None => agent.connection.open_session(path).await,
        };
        match result {
            Ok(start) => {
                if let Some(agent) = self.agent.as_mut() {
                    agent.loaded_conversation = true;
                }
                self.record.capability_report = start.capabilities;
                self.record.last_error = None;
                if self.record.status == WorkerStatus::Ready {
                    self.publish_worker();
                }
                self.conversation.native_conversation_id = Some(start.native_conversation_id);
                self.conversation.status = ConversationStatus::Idle;
                self.publish_conversation();
                Ok(())
            }
            Err(error) => self.handle_session_error(&error).await,
        }
    }

    async fn handle_session_error(&mut self, error: &AcpError) -> Result<(), FailureItem> {
        self.conversation.status = ConversationStatus::Error;
        self.publish_conversation();
        let failure_item = acp_failure(error);
        if is_fatal_connection_error(error) {
            if let Some(runtime) = self.agent.take() {
                self.close_runtime(runtime).await;
            }
            return Err(self.fail_worker(failure_item));
        }
        Err(failure_item)
    }

    async fn driver_start_turn(
        &mut self,
        request: &TurnStartRequest,
        inbox: &mut mpsc::Receiver<WorkerCommand>,
    ) -> DriverStartOutcome {
        let Some(agent) = self.agent.as_mut() else {
            return DriverStartOutcome::Failed(failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED));
        };
        let turn_request = TurnRequest {
            message: request.user_message.clone(),
            model: request.model.clone(),
            permission_mode: map_permission_mode(request.permission_mode),
            work_style: map_work_style(request.work_style),
        };
        let start = agent.connection.start_turn(turn_request);
        tokio::pin!(start);
        loop {
            let step = {
                tokio::select! {
                    result = &mut start => StartStep::Done(result),
                    command = inbox.recv() => StartStep::Command(command.map(Box::new)),
                }
            };
            match step {
                StartStep::Done(result) => return start_result_outcome(result),
                StartStep::Command(Some(command)) => match *command {
                    WorkerCommand::StopTurn { reply, .. } => {
                        let _ = reply.send(TurnStopReply::Stopped);
                        return DriverStartOutcome::Interrupted;
                    }
                    WorkerCommand::Close { reply } => {
                        return DriverStartOutcome::CloseRequested(reply);
                    }
                    WorkerCommand::Answer { reply, .. } => {
                        let _ = reply.send(RequestAnswerReply::Failed {
                            error: failure(TAG_REQUEST_NOT_FOUND, MSG_REQUEST_NOT_FOUND),
                        });
                    }
                    WorkerCommand::StartTurn { reply, .. } => {
                        let _ = reply.send(TurnStartReply::Failed {
                            error: failure(TAG_TURN_ALREADY_ACTIVE, MSG_TURN_ALREADY_ACTIVE),
                        });
                    }
                },
                StartStep::Command(None) => return DriverStartOutcome::Interrupted,
            }
        }
    }

    async fn run_turn(
        &mut self,
        mut runtime: AgentRuntime,
        turn: TurnContext,
        inbox: &mut mpsc::Receiver<WorkerCommand>,
    ) -> bool {
        loop {
            let step = {
                let next = runtime.connection.next_turn_event();
                tokio::pin!(next);
                tokio::select! {
                    result = &mut next => TurnStep::Event(result),
                    command = inbox.recv() => TurnStep::Command(command),
                }
            };
            let exit = match step {
                TurnStep::Event(Ok(event)) => {
                    self.handle_turn_event(&mut runtime, &turn, event).await
                }
                TurnStep::Event(Err(error)) => {
                    self.fail_transport_turn(&turn, &error);
                    TurnExit::Ended {
                        close_connection: true,
                    }
                }
                TurnStep::Command(Some(command)) => {
                    self.handle_turn_command(&mut runtime, &turn, command).await
                }
                TurnStep::Command(None) => {
                    self.cancel_pending(ApprovalStatus::Cancelled);
                    self.finish_cancelled_turn(&turn);
                    self.close_runtime_idle(runtime).await;
                    return true;
                }
            };
            match exit {
                TurnExit::Continue => {}
                TurnExit::Ended { close_connection } => {
                    let closed = close_connection || runtime.connection.is_transport_closed();
                    if closed {
                        self.close_runtime(runtime).await;
                    } else {
                        self.agent = Some(runtime);
                    }
                    return false;
                }
                TurnExit::Closed => {
                    self.close_runtime(runtime).await;
                    return true;
                }
            }
        }
    }

    async fn handle_turn_event(
        &mut self,
        runtime: &mut AgentRuntime,
        turn: &TurnContext,
        event: TurnEvent,
    ) -> TurnExit {
        match event {
            TurnEvent::Activity(change) => {
                self.emit_activity(turn, change);
                TurnExit::Continue
            }
            TurnEvent::ApprovalRequest(request) => {
                self.handle_approval(runtime, turn, request).await;
                TurnExit::Continue
            }
            TurnEvent::End(end) => {
                let finished = self.finish_turn(turn, end);
                TurnExit::Ended {
                    close_connection: finished.transport_closed,
                }
            }
        }
    }

    async fn handle_turn_command(
        &mut self,
        runtime: &mut AgentRuntime,
        turn: &TurnContext,
        command: WorkerCommand,
    ) -> TurnExit {
        match command {
            WorkerCommand::StartTurn { reply, .. } => {
                let _ = reply.send(TurnStartReply::Failed {
                    error: failure(TAG_TURN_ALREADY_ACTIVE, MSG_TURN_ALREADY_ACTIVE),
                });
                TurnExit::Continue
            }
            WorkerCommand::Answer { answer, reply } => {
                let result = self.answer_pending(runtime, answer);
                let _ = reply.send(result);
                TurnExit::Continue
            }
            WorkerCommand::StopTurn { request, reply } => {
                self.stop_active_turn(runtime, turn, &request, reply).await
            }
            WorkerCommand::Close { reply } => {
                self.cancel_pending(ApprovalStatus::Cancelled);
                self.finish_cancelled_turn(turn);
                self.finish_worker_close().await;
                let _ = reply.send(());
                TurnExit::Closed
            }
        }
    }

    async fn stop_active_turn(
        &mut self,
        runtime: &mut AgentRuntime,
        turn: &TurnContext,
        request: &TurnStopRequest,
        reply: oneshot::Sender<TurnStopReply>,
    ) -> TurnExit {
        if request.thread_id != self.thread_id
            || request.conversation_id != self.conversation_id
            || request.turn_id != turn.turn_id
        {
            let _ = reply.send(TurnStopReply::Failed {
                error: failure(TAG_NO_ACTIVE_TURN, MSG_NO_ACTIVE_TURN),
            });
            return TurnExit::Continue;
        }
        self.cancel_pending(ApprovalStatus::Cancelled);
        match runtime.connection.stop_turn().await {
            Ok(()) => {
                let exit = self.drain_until_end(runtime, turn).await;
                let _ = reply.send(TurnStopReply::Stopped);
                exit
            }
            Err(AcpError::StopTimeout) => {
                let error = failure(TAG_STOP_TIMEOUT, &AcpError::StopTimeout.message());
                let _ = reply.send(TurnStopReply::Failed { error });
                TurnExit::Continue
            }
            Err(error) => {
                let _ = reply.send(TurnStopReply::Failed {
                    error: acp_failure(&error),
                });
                if error == AcpError::TransportClosed {
                    self.fail_transport_turn(turn, &error);
                    TurnExit::Ended {
                        close_connection: true,
                    }
                } else {
                    TurnExit::Continue
                }
            }
        }
    }

    async fn drain_until_end(
        &mut self,
        runtime: &mut AgentRuntime,
        turn: &TurnContext,
    ) -> TurnExit {
        loop {
            match runtime.connection.next_turn_event().await {
                Ok(TurnEvent::Activity(change)) => self.emit_activity(turn, change),
                Ok(TurnEvent::ApprovalRequest(request)) => {
                    self.handle_approval(runtime, turn, request).await;
                }
                Ok(TurnEvent::End(end)) => {
                    let finished = self.finish_turn(turn, end);
                    return TurnExit::Ended {
                        close_connection: finished.transport_closed,
                    };
                }
                Err(error) => {
                    self.fail_transport_turn(turn, &error);
                    return TurnExit::Ended {
                        close_connection: true,
                    };
                }
            }
        }
    }

    async fn handle_approval(
        &mut self,
        runtime: &mut AgentRuntime,
        turn: &TurnContext,
        request: ApprovalRequest,
    ) {
        let outcome = policy::outcome_for(
            turn.request.permission_mode,
            request.tool_kind,
            &request.changed_paths,
            &turn.request.folder,
            self.policy_denies(),
        );
        if let Some(answer) = policy::automatic_answer(outcome) {
            if let Err(error) = runtime
                .connection
                .answer_approval_automatic(&request.request_id, answer)
            {
                self.log_event(EVENT_AUTO_APPROVAL_FAILED, error.tag());
            }
            return;
        }
        self.next_request_seq = self.next_request_seq.saturating_add(1);
        let unique_id = format!("{}-request-{}", self.worker_id, self.next_request_seq);
        let record = ApprovalRequestRecord {
            request_id: unique_id.clone(),
            thread_id: self.thread_id.clone(),
            worker_id: self.worker_id.clone(),
            turn_id: turn.turn_id.clone(),
            kind: policy::request_kind_for(request.tool_kind),
            tool_kind: policy::map_tool_kind(request.tool_kind),
            prompt: request.prompt,
            changed_paths: policy::map_changed_paths(&request.changed_paths),
            status: ApprovalStatus::Pending,
        };
        self.pending.insert(
            unique_id,
            PendingEntry {
                driver_request_id: request.request_id,
            },
        );
        self.publish_approval(record);
    }

    fn answer_pending(
        &mut self,
        runtime: &mut AgentRuntime,
        answer: RequestAnswer,
    ) -> RequestAnswerReply {
        let Some(entry) = self.pending.remove(&answer.request_id) else {
            return RequestAnswerReply::Failed {
                error: failure(TAG_REQUEST_NOT_FOUND, MSG_REQUEST_NOT_FOUND),
            };
        };
        let decision = policy::map_decision(answer.decision);
        match runtime
            .connection
            .answer_approval(&entry.driver_request_id, decision)
        {
            Ok(()) => {
                self.set_approval_status(&answer.request_id, ApprovalStatus::Resolved);
                RequestAnswerReply::Answered
            }
            Err(error) => {
                self.set_approval_status(&answer.request_id, ApprovalStatus::Cancelled);
                RequestAnswerReply::Failed {
                    error: acp_failure(&error),
                }
            }
        }
    }

    fn set_approval_status(&self, request_id: &str, status: ApprovalStatus) {
        let Some(updated) = update_approval_status(&self.state, request_id, status) else {
            return;
        };
        match status {
            ApprovalStatus::Resolved => self.publish(ProviderEvent::ApprovalResolved {
                request_id: updated.request_id,
            }),
            ApprovalStatus::Cancelled => self.publish(ProviderEvent::ApprovalCancelled {
                request_id: updated.request_id,
            }),
            ApprovalStatus::Expired => self.publish(ProviderEvent::ApprovalExpired {
                request_id: updated.request_id,
            }),
            ApprovalStatus::Pending => {}
        }
    }

    fn cancel_pending(&mut self, status: ApprovalStatus) {
        let ids: Vec<String> = self.pending.drain().map(|(id, _)| id).collect();
        for request_id in ids {
            self.set_approval_status(&request_id, status);
        }
    }

    fn emit_activity(&self, turn: &TurnContext, change: ActivityItemChange) {
        self.publish(ProviderEvent::Activity {
            thread_id: self.thread_id.clone(),
            conversation_id: self.conversation_id.clone(),
            turn_id: turn.turn_id.clone(),
            item: change,
        });
    }

    fn finish_turn(&mut self, turn: &TurnContext, end: TurnEnd) -> FinishedTurn {
        self.cancel_pending(ApprovalStatus::Cancelled);
        if let Some(error) = end.pending_cancel_error {
            self.log_event(EVENT_PENDING_CANCEL_FAILED, error.tag());
        }
        let status = map_turn_status(end.status);
        let failure_item = match end.error_item {
            Some(change) => {
                let (change, failure_item) = clean_error_item(change);
                self.emit_activity(turn, change);
                failure_item
            }
            None => None,
        };
        let transport_closed = failure_item
            .as_ref()
            .is_some_and(|item| item.tag == TAG_TRANSPORT_CLOSED);
        self.complete_turn(turn, status, failure_item);
        FinishedTurn { transport_closed }
    }

    fn fail_transport_turn(&mut self, turn: &TurnContext, error: &AcpError) {
        self.cancel_pending(ApprovalStatus::Cancelled);
        let failure_item = FailureItem {
            tag: if error.tag() == TAG_TRANSPORT_CLOSED {
                TAG_TRANSPORT_CLOSED.to_string()
            } else {
                error.tag().to_string()
            },
            code: None,
            message: error.message(),
        };
        let change = ActivityItemChange {
            item_id: format!("{}-error", turn.turn_id),
            kind: super::data::ActivityKind::Error,
            status: super::data::ActivityStatus::Failed,
            streaming: false,
            body: ActivityBody::Error {
                tag: failure_item.tag.clone(),
                code: None,
                message: failure_item.message.clone(),
            },
        };
        self.emit_activity(turn, change);
        self.complete_turn(turn, ProviderTurnStatus::Failed, Some(failure_item));
    }

    fn finish_cancelled_turn(&mut self, turn: &TurnContext) {
        self.complete_turn(turn, ProviderTurnStatus::Cancelled, None);
    }

    fn complete_turn(
        &mut self,
        turn: &TurnContext,
        status: ProviderTurnStatus,
        error: Option<FailureItem>,
    ) {
        let completed_at = timestamp(&self.config);
        let record = TurnRecord {
            id: turn.turn_id.clone(),
            conversation_id: self.conversation_id.clone(),
            ordinal: turn.ordinal,
            status,
            started_at: self.find_turn_started_at(&turn.turn_id, &completed_at),
            completed_at: Some(completed_at),
        };
        upsert_turn(&self.state, &record);
        self.publish(ProviderEvent::TurnChanged(record));
        if self.conversation.status == ConversationStatus::Active {
            self.conversation.status = ConversationStatus::Idle;
        }
        self.conversation.worker_id = Some(self.worker_id.clone());
        self.publish_conversation();
        if self.record.status == WorkerStatus::Ready {
            self.publish_worker();
        }
        self.active_turn = None;
        self.publish(ProviderEvent::TurnEnded {
            thread_id: self.thread_id.clone(),
            conversation_id: self.conversation_id.clone(),
            turn_id: turn.turn_id.clone(),
            status,
            error,
        });
    }

    fn find_turn_started_at(&self, turn_id: &str, fallback: &str) -> String {
        let state = lock_state(&self.state);
        state
            .turns
            .iter()
            .find(|turn| turn.id == turn_id)
            .map(|turn| turn.started_at.clone())
            .unwrap_or_else(|| fallback.to_string())
    }

    async fn close_worker(&mut self) {
        self.cancel_pending(ApprovalStatus::Cancelled);
        if let Some(turn) = self.active_turn.take() {
            self.finish_cancelled_turn(&turn);
        }
        if let Some(runtime) = self.agent.take() {
            self.close_runtime_idle(runtime).await;
        }
        self.finish_worker_close().await;
    }

    async fn finish_worker_close(&mut self) {
        if self.conversation.worker_id.is_some() {
            self.conversation.worker_id = None;
            if self.conversation.status == ConversationStatus::Active {
                self.conversation.status = ConversationStatus::Idle;
            }
            self.publish_conversation();
        }
        self.record.status = WorkerStatus::Stopped;
        self.record.updated_at = timestamp(&self.config);
        upsert_worker(&self.state, &self.record);
        self.publish(ProviderEvent::WorkerChanged(self.record.clone()));
    }

    async fn release_conversation_worker(&mut self) {
        if self.conversation.worker_id.is_some() {
            self.conversation.worker_id = None;
            self.publish_conversation();
        }
    }

    async fn close_runtime_idle(&mut self, runtime: AgentRuntime) {
        let AgentRuntime {
            process,
            connection,
            loaded_conversation,
        } = runtime;
        let can_close_session = loaded_conversation
            && connection.supports_close()
            && !connection.is_transport_closed()
            && self.pending.is_empty();
        if can_close_session && let Err(error) = connection.close_session().await {
            self.log_event(EVENT_CLOSE_SESSION_FAILED, error.tag());
        }
        self.close_connection(connection).await;
        process.stop().await;
    }

    async fn close_runtime(&mut self, runtime: AgentRuntime) {
        let AgentRuntime {
            process,
            connection,
            loaded_conversation: _,
        } = runtime;
        self.close_connection(connection).await;
        process.stop().await;
    }

    async fn close_connection(&self, connection: AcpConnection) {
        // The blocking task owns the connection and its driver thread until the thread ends.
        // When the limit passes, this call returns and the caller stops the agent process next.
        // Stopping the process closes its pipes, so the driver thread ends under that task.
        let joined = tokio::task::spawn_blocking(move || connection.close());
        match tokio::time::timeout(CONNECTION_CLOSE_TIMEOUT, joined).await {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(error))) => self.log_event(EVENT_CLOSE_FAILED, error.tag()),
            Ok(Err(_)) => self.log_event(EVENT_CLOSE_TASK_FAILED, TAG_CLOSE_TASK_FAILED),
            Err(_) => self.log_event(EVENT_CLOSE_TIMEOUT, TAG_CLOSE_TIMEOUT),
        }
    }
}

fn upsert_worker(state: &SharedState, record: &ProviderWorkerRecord) {
    let mut state = lock_state(state);
    if let Some(existing) = state
        .workers
        .iter_mut()
        .find(|worker| worker.id == record.id)
    {
        *existing = record.clone();
    } else {
        state.workers.push(record.clone());
    }
}

fn upsert_conversation(state: &SharedState, record: &ProviderConversationRecord) {
    let mut state = lock_state(state);
    if let Some(existing) = state
        .conversations
        .iter_mut()
        .find(|conversation| conversation.id == record.id)
    {
        *existing = record.clone();
    } else {
        state.conversations.push(record.clone());
    }
}

fn upsert_turn(state: &SharedState, record: &TurnRecord) {
    let mut state = lock_state(state);
    if let Some(existing) = state.turns.iter_mut().find(|turn| turn.id == record.id) {
        *existing = record.clone();
    } else {
        state.turns.push(record.clone());
    }
}

fn upsert_approval(state: &SharedState, record: &ApprovalRequestRecord) {
    let mut state = lock_state(state);
    if let Some(existing) = state
        .approvals
        .iter_mut()
        .find(|approval| approval.request_id == record.request_id)
    {
        *existing = record.clone();
    } else {
        state.approvals.push(record.clone());
    }
}

fn update_approval_status(
    state: &SharedState,
    request_id: &str,
    status: ApprovalStatus,
) -> Option<ApprovalRequestRecord> {
    let mut state = lock_state(state);
    let existing = state
        .approvals
        .iter_mut()
        .find(|approval| approval.request_id == request_id)?;
    existing.status = status;
    Some(existing.clone())
}

fn lock_state(state: &SharedState) -> std::sync::MutexGuard<'_, ProviderSnapshot> {
    match state.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn timestamp(config: &ProviderWorkerConfig) -> String {
    config
        .clock
        .now()
        .map(|time| time.timestamp)
        .unwrap_or_else(|_| String::new())
}

fn folder_exists(folder: &str) -> bool {
    let path = Path::new(folder);
    !folder.trim().is_empty() && path.is_absolute() && path.is_dir()
}

async fn resolve_agent_program(
    provider: &ConfiguredProviderRecord,
    config: &ProviderWorkerConfig,
) -> Result<String, FailureItem> {
    let executable = trim_white_space(&provider.executable).to_string();
    if executable.is_empty() {
        return Err(failure(TAG_AGENT_START_FAILED, MSG_EXECUTABLE_EMPTY));
    }
    let current = match std::env::current_dir() {
        Ok(current) => current,
        Err(_) => {
            return Err(failure(
                TAG_AGENT_START_FAILED,
                "The server working folder is not available.",
            ));
        }
    };
    let home = home_folder().unwrap_or_else(|| current.clone());
    let path_value = host_path_value();
    let environment = environment_variables(&provider.environment);
    let task_current = current.clone();
    let task = tokio::task::spawn_blocking(move || {
        resolve_executable(&executable, &path_value, &environment, &home, &task_current)
    });
    let resolved = match tokio::time::timeout(config.resolve_timeout, task).await {
        Err(_) => return Err(failure(TAG_AGENT_START_FAILED, MSG_RESOLVE_TIMEOUT)),
        Ok(Err(_)) => return Err(failure(TAG_AGENT_START_FAILED, MSG_RESOLVE_FAILED)),
        Ok(Ok(result)) => result,
    };
    match resolved {
        Ok(path) => Ok(path.to_string_lossy().into_owned()),
        Err(error) => Err(failure(TAG_AGENT_START_FAILED, error.message())),
    }
}

fn home_folder() -> Option<PathBuf> {
    #[cfg(windows)]
    let variable = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    #[cfg(not(windows))]
    let variable = std::env::var_os("HOME");
    variable.map(PathBuf::from)
}

fn host_path_value() -> String {
    std::env::var_os("PATH")
        .or_else(|| std::env::var_os("Path"))
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn acp_options(config: &ProviderWorkerConfig, program: String) -> AcpOptions {
    AcpOptions {
        initialize_timeout: config.startup_timeout,
        new_session_timeout: config.startup_timeout,
        load_session_timeout: config.startup_timeout,
        resume_session_timeout: config.startup_timeout,
        close_session_timeout: config.close_session_timeout,
        stop_confirmation_timeout: config.stop_confirmation_timeout,
        agent_program: Some(program),
        ..AcpOptions::default()
    }
}

fn start_result_outcome(result: Result<(), AcpError>) -> DriverStartOutcome {
    match result {
        Ok(()) => DriverStartOutcome::Started,
        Err(error @ AcpError::ModelNotAdvertised { .. }) => {
            DriverStartOutcome::Failed(failure("model-not-advertised", &error.message()))
        }
        Err(error) => DriverStartOutcome::Failed(acp_failure(&error)),
    }
}

fn acp_failure(error: &AcpError) -> FailureItem {
    let tag = match error {
        AcpError::InitializeTimeout
        | AcpError::SessionNewTimeout
        | AcpError::SessionLoadTimeout
        | AcpError::SessionResumeTimeout => "startup-timeout",
        AcpError::ModelNotAdvertised { .. } => "model-not-advertised",
        other => other.tag(),
    };
    failure(tag, &error.message())
}

fn is_fatal_connection_error(error: &AcpError) -> bool {
    matches!(
        error,
        AcpError::InitializeTimeout
            | AcpError::SessionNewTimeout
            | AcpError::SessionLoadTimeout
            | AcpError::SessionResumeTimeout
            | AcpError::TransportClosed
            | AcpError::MalformedFrame
            | AcpError::ProtocolVersion2
    )
}

fn map_permission_mode(mode: raktar_messages::PermissionMode) -> PermissionMode {
    match mode {
        raktar_messages::PermissionMode::AskFirst => PermissionMode::AskFirst,
        raktar_messages::PermissionMode::AcceptEdits => PermissionMode::AcceptEdits,
        raktar_messages::PermissionMode::RoutineActions => PermissionMode::RoutineActions,
        raktar_messages::PermissionMode::Unrestricted => PermissionMode::Unrestricted,
    }
}

fn map_work_style(style: raktar_messages::WorkStyle) -> raktar_provider_acp::WorkStyle {
    match style {
        raktar_messages::WorkStyle::Normal => raktar_provider_acp::WorkStyle::Normal,
        raktar_messages::WorkStyle::PlanOnly => raktar_provider_acp::WorkStyle::PlanOnly,
    }
}

fn map_turn_status(status: TurnStatus) -> ProviderTurnStatus {
    match status {
        TurnStatus::Running => ProviderTurnStatus::Running,
        TurnStatus::Completed => ProviderTurnStatus::Completed,
        TurnStatus::Failed => ProviderTurnStatus::Failed,
        TurnStatus::Interrupted => ProviderTurnStatus::Interrupted,
        TurnStatus::Cancelled => ProviderTurnStatus::Cancelled,
    }
}

fn clean_error_item(change: ActivityItemChange) -> (ActivityItemChange, Option<FailureItem>) {
    let ActivityItemChange {
        item_id,
        kind,
        status,
        streaming,
        body,
    } = change;
    match body {
        ActivityBody::Error { tag, code, message } => {
            let cleaned = if tag == TAG_PROMPT_ERROR || code.is_some() {
                (
                    tag.clone(),
                    code.as_deref().map(policy::clean_error_code),
                    policy::clean_error_message(&message),
                )
            } else {
                (tag, code, message)
            };
            let failure_item = FailureItem {
                tag: cleaned.0.clone(),
                code: cleaned.1.clone(),
                message: cleaned.2.clone(),
            };
            let mapped = ActivityItemChange {
                item_id,
                kind,
                status,
                streaming,
                body: ActivityBody::Error {
                    tag: cleaned.0,
                    code: cleaned.1,
                    message: cleaned.2,
                },
            };
            (mapped, Some(failure_item))
        }
        other => (
            ActivityItemChange {
                item_id,
                kind,
                status,
                streaming,
                body: other,
            },
            None,
        ),
    }
}

fn failure(tag: &str, message: &str) -> FailureItem {
    FailureItem {
        tag: tag.to_string(),
        code: None,
        message: message.to_string(),
    }
}

enum TurnExit {
    Continue,
    Ended { close_connection: bool },
    Closed,
}
