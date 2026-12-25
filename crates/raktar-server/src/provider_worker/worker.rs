mod approvals;
mod close;
mod model_error;
mod start;
mod start_conversation;
mod start_retry;
mod start_support;
mod state;
mod text;
mod turn;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use raktar_messages::{
    ConfiguredProviderRecord, FailureItem, RequestAnswer, RequestAnswerReply, TurnStartReply,
    TurnStartRequest, TurnStopReply, TurnStopRequest,
};
use raktar_provider_acp::{AcpConnection, AcpError, ActivityStatus, CapabilityReport, TurnEvent};
use tokio::sync::{broadcast, mpsc, oneshot, watch};

use super::config::{
    PROVIDER_INPUT_RETRY_BASE_DELAY, PROVIDER_INPUT_RETRY_MAX_DELAY, ProviderWorkerConfig,
};
use super::data::{
    ApprovalRequestRecord, ApprovalStatus, ConversationStatus, ProviderConversationRecord,
    ProviderEvent, ProviderInput, ProviderTurnStatus, ProviderWorkerRecord, TurnContext,
    WorkerStatus,
};
use crate::command_task::{CommandHandle, ProviderInputReply};
use crate::host_link::{HostLink, HostProcess};

use self::state::{
    failure, lock_state, timestamp, upsert_approval, upsert_conversation, upsert_worker,
};
use self::text::StreamingText;

const DRIVER_NAME: &str = "acp";
const EVENT_AUTO_APPROVAL_FAILED: &str = "provider_worker_auto_approval_failed";
const EVENT_APPROVAL_INPUT_REFUSED: &str = "provider_worker_approval_input_refused";
const EVENT_CLOSE_FAILED: &str = "provider_worker_close_failed";
const EVENT_CLOSE_SESSION_FAILED: &str = "provider_worker_close_session_failed";
const EVENT_CLOSE_TASK_FAILED: &str = "provider_worker_close_task_failed";
const EVENT_CLOSE_TIMEOUT: &str = "provider_worker_close_timeout";
const EVENT_CONVERSATION_LOAD_FAILED: &str = "provider_worker_conversation_load_failed";
const EVENT_PENDING_CANCEL_FAILED: &str = "provider_worker_pending_cancel_failed";
const EVENT_REFUSED_CANCEL_FAILED: &str = "provider_worker_refused_cancel_failed";
const TAG_AGENT_START_FAILED: &str = "agent-start-failed";
const TAG_CONVERSATION_OPEN_FAILED: &str = "conversation-open-failed";
const TAG_CONVERSATION_RESUME_FAILED: &str = "conversation-resume-failed";
const TAG_INVALID_FOLDER: &str = "invalid-folder";
const TAG_INTERRUPTED: &str = "interrupted";
const TAG_TURN_ALREADY_ACTIVE: &str = "turn-already-active";
const TAG_NO_ACTIVE_TURN: &str = "no-active-turn";
const TAG_REFUSED_APPROVAL_CANCELLED: &str = "refused-approval-cancelled";
const TAG_REQUEST_NOT_FOUND: &str = "request-not-found";
const TAG_STOP_TIMEOUT: &str = "stop-timeout";
const TAG_WORKER_CLOSED: &str = "worker-closed";
const TAG_TRANSPORT_CLOSED: &str = "transport-closed";
const TAG_PROMPT_ERROR: &str = "prompt-error";
const TAG_CLOSE_TASK_FAILED: &str = "close-task-failed";
const TAG_CLOSE_TIMEOUT: &str = "connection-close-timeout";
const TAG_CONVERSATION_RECORD_FAILED: &str = "conversation-record-failed";
pub(super) const TAG_SETTINGS_CHANGED: &str = "provider-settings-changed";
const MSG_TURN_ALREADY_ACTIVE: &str = "a turn is already active on this conversation";
const MSG_REQUEST_NOT_FOUND: &str = "approval request is not pending";
const MSG_NO_ACTIVE_TURN: &str = "no turn is active on this conversation";
const MSG_WORKER_CLOSED: &str = "the provider worker is closed";
const MSG_RESOLVE_TIMEOUT: &str = "The agent executable check timed out.";
const MSG_RESOLVE_FAILED: &str = "The agent executable check did not finish.";
const MSG_EXECUTABLE_EMPTY: &str = "The agent executable is not set.";
const MSG_FOLDER_MISSING: &str = "The workspace folder does not exist or is not a directory: ";
const MSG_INTERRUPTED: &str = "The turn start was stopped.";
const PROVIDER_INPUT_RETRY_FACTOR: u32 = 2;
const MSG_CONVERSATION_RECORD_FAILED: &str = "The conversation record could not be saved.";
pub(super) const MSG_SETTINGS_CHANGED: &str =
    "The agent settings changed and the server closed the worker.";

pub(crate) use self::state::ProviderMemory;
pub(crate) type SharedState = Arc<std::sync::Mutex<ProviderMemory>>;

pub(super) struct WorkerInit {
    pub(super) worker_id: String,
    pub(super) conversation_id: String,
    pub(super) thread_id: String,
    pub(super) native_conversation_id: Option<String>,
    pub(super) folder: String,
    pub(super) provider: ConfiguredProviderRecord,
    pub(super) config: ProviderWorkerConfig,
    pub(super) links: HostLink,
    pub(super) state: SharedState,
    pub(super) events: broadcast::Sender<ProviderEvent>,
    pub(super) commands: Option<CommandHandle>,
    pub(super) close_signal: watch::Receiver<bool>,
}

pub(super) enum WorkerStartReply {
    Reply(TurnStartReply),
    RestartForSettings,
}

pub(super) enum WorkerCommand {
    StartTurn {
        provider: ConfiguredProviderRecord,
        request: Box<TurnStartRequest>,
        reply: oneshot::Sender<WorkerStartReply>,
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
        reason: CloseReason,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CloseReason {
    Orderly,
    EmergencyStop,
    SettingsChanged,
}

impl CloseReason {
    pub(super) const fn activity_status(self) -> ActivityStatus {
        match self {
            Self::Orderly => ActivityStatus::Cancelled,
            Self::EmergencyStop | Self::SettingsChanged => ActivityStatus::Interrupted,
        }
    }

    pub(super) const fn turn_status(self) -> ProviderTurnStatus {
        match self {
            Self::Orderly => ProviderTurnStatus::Cancelled,
            Self::EmergencyStop => ProviderTurnStatus::Interrupted,
            Self::SettingsChanged => ProviderTurnStatus::Failed,
        }
    }
}

struct AgentRuntime {
    process: HostProcess,
    connection: AcpConnection,
    initialized: bool,
    loaded_conversation: bool,
}

struct PendingEntry {
    driver_request_id: String,
}

#[derive(Clone)]
pub(super) struct PendingConversationOpen {
    pub(super) native_conversation_id: String,
    pub(super) capability_report: Option<raktar_messages::CapabilityReport>,
    pub(super) replace_existing: bool,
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
    record: ProviderWorkerRecord,
    conversation: ProviderConversationRecord,
    agent: Option<AgentRuntime>,
    next_request_seq: u64,
    pending: HashMap<String, PendingEntry>,
    active_turn: Option<TurnContext>,
    conversation_open_attempted: bool,
    pending_conversation_open: Option<PendingConversationOpen>,
    commands: Option<CommandHandle>,
    close_signal: watch::Receiver<bool>,
    closing: bool,
    streaming_text: StreamingText,
}

enum StartPrepared {
    Started(Box<(AgentRuntime, TurnContext)>),
    Refused(Box<(AgentRuntime, TurnContext)>),
    Failed(FailureItem),
    Closed {
        reply: oneshot::Sender<()>,
        reason: CloseReason,
    },
}

enum TurnStep {
    Event(Result<TurnEvent, AcpError>),
    Command(Option<WorkerCommand>),
    Quiet,
}

enum StartStep {
    Done(Result<(), AcpError>),
    Command(Option<WorkerCommand>),
}

enum DriverStartOutcome {
    Started,
    Failed {
        error: FailureItem,
        retryable: bool,
    },
    Interrupted,
    CloseRequested {
        reply: oneshot::Sender<()>,
        reason: CloseReason,
    },
}

struct FinishedTurn {
    transport_closed: bool,
}

pub(super) fn spawn_worker(
    init: WorkerInit,
    inbox: mpsc::Receiver<WorkerCommand>,
    alive: Arc<AtomicBool>,
) {
    tokio::spawn(async move {
        let _record = run_worker(init, inbox).await;
        alive.store(false, Ordering::SeqCst);
    });
}

async fn run_worker(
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
        actor.close_worker(CloseReason::Orderly).await;
    } else if actor.record.status == WorkerStatus::Error {
        actor.release_conversation_worker().await;
    }
    actor.record
}

impl WorkerActor {
    fn new(init: WorkerInit) -> Self {
        let record = init_worker_record(&init);
        let conversation = init_conversation_record(&init);
        Self {
            worker_id: init.worker_id,
            conversation_id: init.conversation_id,
            thread_id: init.thread_id,
            provider: init.provider,
            config: init.config,
            links: init.links,
            state: init.state,
            events: init.events,
            record,
            conversation,
            agent: None,
            next_request_seq: 0,
            pending: HashMap::new(),
            active_turn: None,
            conversation_open_attempted: false,
            pending_conversation_open: None,
            commands: init.commands,
            close_signal: init.close_signal,
            closing: false,
            streaming_text: StreamingText::default(),
        }
    }

    pub(super) fn has_live_worker(&self) -> bool {
        self.agent.as_ref().is_some_and(|agent| {
            agent.initialized
                && agent.loaded_conversation
                && !agent.connection.is_transport_closed()
        })
    }

    pub(super) fn is_closing(&self) -> bool {
        self.closing || *self.close_signal.borrow()
    }

    pub(super) async fn send_provider_input(&self, input: ProviderInput) -> ProviderInputReply {
        self.send_provider_input_inner(input, None).await
    }

    pub(super) async fn send_provider_input_bounded(
        &self,
        input: ProviderInput,
        max_attempts: usize,
    ) -> ProviderInputReply {
        self.send_provider_input_inner(input, Some(max_attempts))
            .await
    }

    async fn send_provider_input_inner(
        &self,
        input: ProviderInput,
        max_attempts: Option<usize>,
    ) -> ProviderInputReply {
        let Some(commands) = &self.commands else {
            return ProviderInputReply::Accepted;
        };
        let mut attempts = 0usize;
        let mut delay = PROVIDER_INPUT_RETRY_BASE_DELAY;
        let mut close_signal = self.close_signal.clone();
        loop {
            attempts = attempts.saturating_add(1);
            match commands.submit_provider_input(input.clone()).await {
                Ok(ProviderInputReply::Accepted) => return ProviderInputReply::Accepted,
                Ok(ProviderInputReply::Refused) => return ProviderInputReply::Refused,
                Ok(ProviderInputReply::CommitFailed) => {
                    if self.is_closing() || max_attempts.is_some_and(|limit| attempts >= limit) {
                        self.log_commit_stopped(attempts);
                        return ProviderInputReply::CommitFailed;
                    }
                    self.log_commit_retry(attempts, delay);
                    tokio::select! {
                        () = tokio::time::sleep(delay) => {
                            delay = delay
                                .saturating_mul(PROVIDER_INPUT_RETRY_FACTOR)
                                .min(PROVIDER_INPUT_RETRY_MAX_DELAY);
                        }
                        _ = close_signal.wait_for(|closing| *closing) => {
                            self.log_commit_stopped(attempts);
                            return ProviderInputReply::CommitFailed;
                        }
                    }
                }
                Err(error) => {
                    self.log_input_dropped(error.tag());
                    return ProviderInputReply::Refused;
                }
            }
        }
    }

    fn log_commit_retry(&self, attempts: usize, delay: std::time::Duration) {
        tracing::warn!(
            component = crate::logging::COMPONENT,
            event = "provider_input_commit_retry",
            worker_id = self.worker_id.as_str(),
            attempts,
            delay_ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
            message = "provider input commit failed and will retry"
        );
    }

    fn log_commit_stopped(&self, attempts: usize) {
        tracing::warn!(
            component = crate::logging::COMPONENT,
            event = "provider_input_commit_stopped",
            worker_id = self.worker_id.as_str(),
            attempts,
            message = "provider input commit retries stopped"
        );
    }

    fn log_input_dropped(&self, error_tag: &str) {
        tracing::debug!(
            component = crate::logging::COMPONENT,
            event = "provider_input_dropped",
            error_tag,
            worker_id = self.worker_id.as_str(),
            message = "provider input was not accepted"
        );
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
                    let _ = reply.send(WorkerStartReply::Reply(TurnStartReply::Failed {
                        error: failure(
                            "worker-thread-conflict",
                            "The worker serves another thread.",
                        ),
                    }));
                    return false;
                }
                if self.active_turn.is_some() {
                    let _ = reply.send(WorkerStartReply::Reply(TurnStartReply::Failed {
                        error: failure(TAG_TURN_ALREADY_ACTIVE, MSG_TURN_ALREADY_ACTIVE),
                    }));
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
            WorkerCommand::Close { reply, reason } => {
                self.close_worker(reason).await;
                let _ = reply.send(());
                true
            }
        }
    }

    pub(super) fn publish(&self, event: ProviderEvent) {
        if self.events.send(event).is_err() {
            // No live subscriber needs this event.
        }
    }

    pub(super) fn publish_worker(&mut self) {
        self.record.updated_at = timestamp(&self.config);
        upsert_worker(&self.state, &self.record);
        self.publish(ProviderEvent::WorkerChanged(self.record.clone()));
    }

    pub(super) fn publish_conversation(&self) {
        upsert_conversation(&self.state, &self.conversation);
        self.publish(ProviderEvent::ConversationChanged(
            self.conversation.clone(),
        ));
    }

    pub(super) fn upsert_approval_record(&self, record: &ApprovalRequestRecord) {
        upsert_approval(&self.state, record);
    }

    pub(super) fn publish_approval(&self, record: ApprovalRequestRecord) {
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

    pub(super) fn log_event(&self, event: &'static str, error_tag: &'static str) {
        tracing::debug!(
            component = crate::logging::COMPONENT,
            event = event,
            error_tag = error_tag,
            worker_id = self.worker_id.as_str(),
            message = "provider worker event"
        );
    }

    pub(super) fn log_warning(&self, event: &'static str, error_tag: &'static str) {
        tracing::warn!(
            component = crate::logging::COMPONENT,
            event = event,
            error_tag = error_tag,
            worker_id = self.worker_id.as_str(),
            message = "provider worker warning"
        );
    }

    pub(super) fn log_conversation_load_failed(&self, error_tag: &str, message: &str) {
        tracing::warn!(
            component = crate::logging::COMPONENT,
            event = EVENT_CONVERSATION_LOAD_FAILED,
            error_tag = error_tag,
            worker_id = self.worker_id.as_str(),
            message = message
        );
    }

    pub(super) fn policy_denies(&self) -> bool {
        #[cfg(feature = "test-support")]
        {
            self.config.deny_all_operations
        }
        #[cfg(not(feature = "test-support"))]
        {
            false
        }
    }

    pub(super) fn fail_worker(&mut self, failure_item: FailureItem) -> FailureItem {
        self.record.status = WorkerStatus::Error;
        self.record.last_error = Some(failure_item.message.clone());
        self.publish_worker();
        failure_item
    }
}

fn init_worker_record(init: &WorkerInit) -> ProviderWorkerRecord {
    let timestamp = timestamp(&init.config);
    ProviderWorkerRecord {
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
    }
}

fn init_conversation_record(init: &WorkerInit) -> ProviderConversationRecord {
    let existing = {
        let state = lock_state(&init.state);
        state
            .snapshot
            .conversations
            .iter()
            .find(|conversation| conversation.id == init.conversation_id)
            .cloned()
    };
    let mut conversation = existing.unwrap_or_else(|| ProviderConversationRecord {
        id: init.conversation_id.clone(),
        thread_id: init.thread_id.clone(),
        configured_provider: init.provider.id.clone(),
        worker_id: None,
        native_conversation_id: None,
        status: ConversationStatus::Reserved,
    });
    conversation.worker_id = Some(init.worker_id.clone());
    conversation.configured_provider = init.provider.id.clone();
    if conversation.native_conversation_id.is_none() {
        conversation.native_conversation_id = init.native_conversation_id.clone();
    }
    conversation
}

enum TurnExit {
    Continue,
    Ended {
        close_connection: bool,
    },
    Closed {
        reply: oneshot::Sender<()>,
        send_close: bool,
        reason: CloseReason,
        failure: Option<FailureItem>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b207_settings_changed_close_reason_ends_open_items_interrupted_and_turn_failed() {
        assert_eq!(
            CloseReason::SettingsChanged.activity_status(),
            ActivityStatus::Interrupted
        );
        assert_eq!(
            CloseReason::SettingsChanged.turn_status(),
            ProviderTurnStatus::Failed
        );
    }
}
