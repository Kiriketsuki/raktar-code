use std::path::Path;

use raktar_core::trim_white_space;
use raktar_host::{StartProcess, resolve_executable};
use raktar_launch::home_folder_from_env;
use raktar_messages::{
    ConfiguredProviderRecord, FailureItem, RequestAnswerReply, TurnStartReply, TurnStartRequest,
    TurnStopReply,
};
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, PermissionMode, SessionStart, TurnRequest,
};
use tokio::sync::{mpsc, oneshot};

use super::super::config::ProviderWorkerConfig;
use super::super::data::{
    ConversationStatus, ProviderEvent, ProviderInput, ProviderTurnStatus, TurnContext, TurnRecord,
    WorkerStatus, map_capability_report,
};
use super::super::policy;
use super::start_retry::{
    acp_failure, is_fatal_connection_error, max_start_tries, should_retry_start,
    start_result_outcome,
};
use super::state::{failure, next_turn_ordinal, timestamp, upsert_turn};
use super::{
    AgentRuntime, CloseReason, DriverStartOutcome, MSG_CONVERSATION_RECORD_FAILED,
    MSG_EXECUTABLE_EMPTY, MSG_FOLDER_MISSING, MSG_INTERRUPTED, MSG_REQUEST_NOT_FOUND,
    MSG_RESOLVE_FAILED, MSG_RESOLVE_TIMEOUT, MSG_TURN_ALREADY_ACTIVE, MSG_WORKER_CLOSED,
    StartPrepared, StartStep, TAG_AGENT_START_FAILED, TAG_CONVERSATION_OPEN_FAILED,
    TAG_CONVERSATION_RECORD_FAILED, TAG_CONVERSATION_RESUME_FAILED, TAG_INTERRUPTED,
    TAG_INVALID_FOLDER, TAG_REQUEST_NOT_FOUND, TAG_TRANSPORT_CLOSED, TAG_TURN_ALREADY_ACTIVE,
    TAG_WORKER_CLOSED, WorkerActor, WorkerCommand,
};
use crate::command_task::ProviderInputReply;
use crate::host_link::{HostProcess, environment_variables};

impl WorkerActor {
    pub(super) async fn run_turn_flow(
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
            StartPrepared::Refused(boxed) => {
                let (runtime, turn) = *boxed;
                let _ = reply.send(TurnStartReply::Failed {
                    error: failure(TAG_INTERRUPTED, MSG_INTERRUPTED),
                });
                self.cancel_refused_turn(runtime, &turn).await;
                false
            }
            StartPrepared::Closed {
                reply: close_reply,
                reason,
            } => {
                let _ = reply.send(TurnStartReply::Failed {
                    error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
                });
                self.close_worker(reason).await;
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
        if let Err(message) = check_folder(&request.folder) {
            return StartPrepared::Failed(failure(TAG_INVALID_FOLDER, &message));
        }
        let initial_native = self.conversation.native_conversation_id.clone();
        let max_tries = max_start_tries(self.worker_opened);
        for attempt in 1..=max_tries {
            let agent_call = wait_start_call(self.ensure_agent(&request.folder), inbox).await;
            if let Err(prepared) = self.finish_start_call(agent_call) {
                return prepared;
            }
            let conversation_call = wait_start_call(
                self.ensure_conversation(
                    &request.folder,
                    &request.run_id,
                    initial_native.is_some(),
                ),
                inbox,
            )
            .await;
            if let Err(prepared) = self.finish_start_call(conversation_call) {
                return prepared;
            }
            match self.driver_start_turn(request, inbox).await {
                DriverStartOutcome::Started => {
                    self.worker_opened = true;
                    return self.accept_started_turn(request).await;
                }
                DriverStartOutcome::Interrupted => {
                    return StartPrepared::Failed(failure(TAG_INTERRUPTED, MSG_INTERRUPTED));
                }
                DriverStartOutcome::CloseRequested { reply, reason } => {
                    return StartPrepared::Closed { reply, reason };
                }
                DriverStartOutcome::Failed { error, retryable } => {
                    if should_retry_start(retryable, attempt, max_tries) {
                        self.reset_for_start_retry(initial_native.clone()).await;
                        continue;
                    }
                    return self.finish_failed_start(error).await;
                }
            }
        }
        StartPrepared::Failed(failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED))
    }

    async fn reset_for_start_retry(&mut self, initial_native: Option<String>) {
        if let Some(runtime) = self.agent.take() {
            self.close_runtime(runtime).await;
        }
        self.conversation_open_attempted = false;
        self.conversation.native_conversation_id = initial_native;
    }

    async fn finish_failed_start(&mut self, error: FailureItem) -> StartPrepared {
        if error.tag == TAG_TRANSPORT_CLOSED
            && let Some(runtime) = self.agent.take()
        {
            self.close_runtime(runtime).await;
        }
        self.record_failed_turn();
        StartPrepared::Failed(error)
    }

    fn finish_start_call(
        &mut self,
        call: StartCall<Result<(), FailureItem>>,
    ) -> Result<(), StartPrepared> {
        match call {
            StartCall::Done(Ok(())) => Ok(()),
            StartCall::Done(Err(failure_item)) => {
                self.record_failed_turn();
                Err(StartPrepared::Failed(failure_item))
            }
            StartCall::Interrupted => Err(StartPrepared::Failed(failure(
                TAG_INTERRUPTED,
                MSG_INTERRUPTED,
            ))),
            StartCall::Close { reply, reason } => Err(StartPrepared::Closed { reply, reason }),
        }
    }

    async fn accept_started_turn(&mut self, request: &TurnStartRequest) -> StartPrepared {
        let Some(runtime) = self.agent.take() else {
            return StartPrepared::Failed(failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED));
        };
        let turn_id = uuid::Uuid::new_v4().to_string();
        let ordinal = next_turn_ordinal(&self.state, &self.conversation_id);
        let started_at = timestamp(&self.config);
        let turn = TurnContext {
            request: request.clone(),
            turn_id: turn_id.clone(),
            conversation_id: self.conversation_id.clone(),
            ordinal,
            started_at: started_at.clone(),
        };
        let record = TurnRecord {
            id: turn_id,
            conversation_id: self.conversation_id.clone(),
            ordinal,
            status: ProviderTurnStatus::Running,
            started_at,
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
        let reply = self
            .send_provider_input(ProviderInput::TurnStarted {
                thread_id: request.thread_id.clone(),
                run_id: request.run_id.clone(),
                attempt_id: request.attempt_id.clone(),
                provider_conversation_id: self.conversation_id.clone(),
            })
            .await;
        if reply == ProviderInputReply::Refused {
            return StartPrepared::Refused(Box::new((runtime, turn)));
        }
        StartPrepared::Started(Box::new((runtime, turn)))
    }

    fn record_failed_turn(&mut self) {
        let now = timestamp(&self.config);
        let record = TurnRecord {
            id: uuid::Uuid::new_v4().to_string(),
            conversation_id: self.conversation_id.clone(),
            ordinal: next_turn_ordinal(&self.state, &self.conversation_id),
            status: ProviderTurnStatus::Failed,
            started_at: now.clone(),
            completed_at: Some(now),
        };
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
                let exit = process.exit_code();
                process.stop().await;
                return Err(self.fail_worker(failed_start(
                    StartStepKind::OpenConversation,
                    &error,
                    exit,
                )));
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
                let exit = process.exit_code();
                self.close_runtime(AgentRuntime {
                    process,
                    connection,
                    loaded_conversation: false,
                })
                .await;
                Err(self.fail_worker(failed_start(StartStepKind::OpenConversation, &error, exit)))
            }
        }
    }

    async fn ensure_conversation(
        &mut self,
        folder: &str,
        run_id: &str,
        replace_existing: bool,
    ) -> Result<(), FailureItem> {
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
        match native_id {
            Some(native) => {
                self.reactivate_conversation(
                    &native,
                    folder,
                    opens_new_worker,
                    run_id,
                    replace_existing,
                )
                .await
            }
            None => {
                self.open_new_conversation(folder, run_id, replace_existing)
                    .await
            }
        }
    }

    async fn reactivate_conversation(
        &mut self,
        native: &str,
        folder: &str,
        opens_new_worker: bool,
        run_id: &str,
        replace_existing: bool,
    ) -> Result<(), FailureItem> {
        let Some(agent) = self.agent.as_mut() else {
            return Err(failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED));
        };
        let result = agent
            .connection
            .reactivate_session_detailed(native, Path::new(folder), opens_new_worker)
            .await;
        match result {
            Ok(start) => {
                let native = start.native_conversation_id.clone();
                self.apply_session_ready(start, native);
                self.report_capabilities().await;
                Ok(())
            }
            Err(failure) => {
                let exit = self
                    .agent
                    .as_ref()
                    .and_then(|agent| agent.process.exit_code());
                let log_text = load_error_log_text(&failure.error, failure.agent_text.as_deref());
                let error = failure.error;
                self.log_conversation_load_failed(error.tag(), &log_text);
                if can_open_new_after_load_error(&error) {
                    self.open_new_conversation(folder, run_id, replace_existing)
                        .await
                } else {
                    let step = if opens_new_worker {
                        StartStepKind::OpenConversation
                    } else {
                        StartStepKind::ResumeConversation
                    };
                    self.handle_session_error(&error, step, exit).await
                }
            }
        }
    }

    async fn open_new_conversation(
        &mut self,
        folder: &str,
        run_id: &str,
        replace_existing: bool,
    ) -> Result<(), FailureItem> {
        let Some(agent) = self.agent.as_mut() else {
            return Err(failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED));
        };
        let result = agent.connection.open_session(Path::new(folder)).await;
        match result {
            Ok(start) => {
                self.adopt_new_conversation(start, run_id, replace_existing)
                    .await
            }
            Err(error) => {
                let exit = self
                    .agent
                    .as_ref()
                    .and_then(|agent| agent.process.exit_code());
                self.handle_session_error(&error, StartStepKind::OpenConversation, exit)
                    .await
            }
        }
    }

    async fn adopt_new_conversation(
        &mut self,
        start: SessionStart,
        run_id: &str,
        replace_existing: bool,
    ) -> Result<(), FailureItem> {
        let native = start.native_conversation_id.clone();
        let capability_report = Some(map_capability_report(&start.capabilities));
        let reply = self
            .send_provider_input_once(ProviderInput::ConversationOpened {
                thread_id: self.thread_id.clone(),
                run_id: run_id.to_string(),
                native_conversation_id: native.clone(),
                capability_report,
                replace_existing,
            })
            .await;
        if reply != ProviderInputReply::Accepted {
            self.conversation.status = ConversationStatus::Error;
            self.publish_conversation();
            return Err(failure(
                TAG_CONVERSATION_RECORD_FAILED,
                MSG_CONVERSATION_RECORD_FAILED,
            ));
        }
        self.apply_session_ready(start, native);
        Ok(())
    }

    async fn report_capabilities(&self) {
        self.send_provider_input(ProviderInput::CapabilitiesReported {
            thread_id: self.thread_id.clone(),
            capability_report: map_capability_report(&self.record.capability_report),
        })
        .await;
    }

    fn apply_session_ready(&mut self, start: SessionStart, native: String) {
        if let Some(agent) = self.agent.as_mut() {
            agent.loaded_conversation = true;
        }
        self.record.capability_report = start.capabilities;
        self.record.last_error = None;
        if self.record.status == WorkerStatus::Ready {
            self.publish_worker();
        }
        self.conversation.native_conversation_id = Some(native);
        self.conversation.status = ConversationStatus::Idle;
        self.publish_conversation();
    }

    async fn handle_session_error(
        &mut self,
        error: &AcpError,
        step: StartStepKind,
        exit: Option<Option<i32>>,
    ) -> Result<(), FailureItem> {
        self.conversation.status = ConversationStatus::Error;
        self.publish_conversation();
        let failure_item = failed_start(step, error, exit);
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
            return DriverStartOutcome::Failed {
                error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
                retryable: false,
            };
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
                    biased;
                    command = inbox.recv() => StartStep::Command(command),
                    result = &mut start => StartStep::Done(result),
                }
            };
            match step {
                StartStep::Done(result) => return start_result_outcome(result),
                StartStep::Command(command) => match start_command_outcome(command) {
                    StartCommandOutcome::Continue => {}
                    StartCommandOutcome::Interrupted => {
                        return DriverStartOutcome::Interrupted;
                    }
                    StartCommandOutcome::Close { reply, reason } => {
                        return DriverStartOutcome::CloseRequested { reply, reason };
                    }
                },
            }
        }
    }
}

#[derive(Clone, Copy)]
enum StartStepKind {
    OpenConversation,
    ResumeConversation,
}

impl StartStepKind {
    fn tag(self) -> &'static str {
        match self {
            Self::OpenConversation => TAG_CONVERSATION_OPEN_FAILED,
            Self::ResumeConversation => TAG_CONVERSATION_RESUME_FAILED,
        }
    }

    fn step_message(self) -> &'static str {
        match self {
            Self::OpenConversation => "The agent could not open a conversation.",
            Self::ResumeConversation => "The agent could not resume a conversation.",
        }
    }
}

fn failed_start(step: StartStepKind, error: &AcpError, exit: Option<Option<i32>>) -> FailureItem {
    let Some(exit_code) = exit else {
        return acp_failure(error);
    };
    let (code, ending) = match exit_code {
        Some(code) => (
            Some(code.to_string()),
            format!("The agent process ended with exit code {code}."),
        ),
        None => (None, "The agent process ended by a signal.".to_string()),
    };
    if !uses_exit_code(error) {
        let base = acp_failure(error);
        return FailureItem {
            tag: base.tag,
            code,
            message: format!("{} {}", base.message, ending),
        };
    }
    FailureItem {
        tag: step.tag().to_string(),
        code,
        message: format!(
            "{} Check the agent installation and try again. {}",
            step.step_message(),
            ending
        ),
    }
}

fn uses_exit_code(error: &AcpError) -> bool {
    is_fatal_connection_error(error)
}

enum StartCall<T> {
    Done(T),
    Interrupted,
    Close {
        reply: oneshot::Sender<()>,
        reason: CloseReason,
    },
}

enum StartCommandOutcome {
    Continue,
    Interrupted,
    Close {
        reply: oneshot::Sender<()>,
        reason: CloseReason,
    },
}

async fn wait_start_call<T>(
    call: impl std::future::Future<Output = T>,
    inbox: &mut mpsc::Receiver<WorkerCommand>,
) -> StartCall<T> {
    tokio::pin!(call);
    loop {
        tokio::select! {
            biased;
            command = inbox.recv() => match start_command_outcome(command) {
                StartCommandOutcome::Continue => {}
                StartCommandOutcome::Interrupted => return StartCall::Interrupted,
                StartCommandOutcome::Close { reply, reason } => {
                    return StartCall::Close { reply, reason };
                }
            },
            output = &mut call => return StartCall::Done(output),
        }
    }
}

fn start_command_outcome(command: Option<WorkerCommand>) -> StartCommandOutcome {
    match command {
        Some(WorkerCommand::StopTurn { reply, .. }) => {
            let _ = reply.send(TurnStopReply::Stopped);
            StartCommandOutcome::Interrupted
        }
        Some(WorkerCommand::Close { reply, reason }) => {
            StartCommandOutcome::Close { reply, reason }
        }
        Some(WorkerCommand::Answer { reply, .. }) => {
            let _ = reply.send(RequestAnswerReply::Failed {
                error: failure(TAG_REQUEST_NOT_FOUND, MSG_REQUEST_NOT_FOUND),
            });
            StartCommandOutcome::Continue
        }
        Some(WorkerCommand::StartTurn { reply, .. }) => {
            let _ = reply.send(TurnStartReply::Failed {
                error: failure(TAG_TURN_ALREADY_ACTIVE, MSG_TURN_ALREADY_ACTIVE),
            });
            StartCommandOutcome::Continue
        }
        None => StartCommandOutcome::Interrupted,
    }
}

fn check_folder(folder: &str) -> Result<(), String> {
    let path = Path::new(folder);
    if !folder.trim().is_empty() && path.is_absolute() && path.is_dir() {
        return Ok(());
    }
    Err(format!("{MSG_FOLDER_MISSING}{folder}"))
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
    let home =
        home_folder_from_env(|name| std::env::var_os(name)).unwrap_or_else(|_| current.clone());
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

fn can_open_new_after_load_error(error: &AcpError) -> bool {
    matches!(
        error,
        AcpError::ReactivationUnsupported
            | AcpError::ProtocolError
            | AcpError::RejectedRequest
            | AcpError::SignInRequired { .. }
    )
}

fn load_error_log_text(error: &AcpError, agent_text: Option<&str>) -> String {
    match agent_text {
        Some(text) => {
            let home = home_folder_from_env(|name| std::env::var_os(name)).ok();
            let home_text = home.as_deref().and_then(|path| path.to_str());
            // Slice 1 has no session tool credential value to remove yet.
            policy::clean_load_error_log(text, home_text, &[])
        }
        None => policy::clean_error_message(&error.message()),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_start_keeps_acp_words_when_exit_code_is_present() {
        let error = AcpError::SignInRequired {
            methods: vec!["device".to_string()],
        };
        let item = failed_start(StartStepKind::OpenConversation, &error, Some(Some(1)));
        assert_eq!(item.tag, "sign-in-required");
        assert!(item.message.contains("sign-in"));
        assert_eq!(item.code.as_deref(), Some("1"));
    }

    #[test]
    fn failed_start_uses_step_words_for_a_broken_connection() {
        let item = failed_start(
            StartStepKind::OpenConversation,
            &AcpError::TransportClosed,
            Some(Some(7)),
        );
        assert_eq!(item.tag, "conversation-open-failed");
        assert!(item.message.contains("open a conversation"));
        assert_eq!(item.code.as_deref(), Some("7"));
    }
}
