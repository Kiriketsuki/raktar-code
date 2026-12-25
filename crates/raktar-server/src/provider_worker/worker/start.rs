use raktar_messages::{
    ConfiguredProviderRecord, FailureItem, RequestAnswerReply, TurnStartReply, TurnStartRequest,
    TurnStopReply,
};
use raktar_provider_acp::{AcpError, TurnRequest};
use tokio::sync::{mpsc, oneshot};

use super::super::data::{
    ConversationStatus, ProviderEvent, ProviderInput, ProviderTurnStatus, TurnContext, TurnRecord,
};
use super::model_error::model_error_failure;
use super::start_retry::{acp_failure, max_start_tries, should_retry_start, start_result_outcome};
use super::start_support::{check_folder, map_permission_mode, map_work_style};
use super::state::{failure, next_turn_ordinal, timestamp, upsert_turn};
use super::{
    CloseReason, DriverStartOutcome, MSG_INTERRUPTED, MSG_REQUEST_NOT_FOUND,
    MSG_TURN_ALREADY_ACTIVE, MSG_WORKER_CLOSED, StartPrepared, StartStep, TAG_INTERRUPTED,
    TAG_INVALID_FOLDER, TAG_REQUEST_NOT_FOUND, TAG_TRANSPORT_CLOSED, TAG_TURN_ALREADY_ACTIVE,
    TAG_WORKER_CLOSED, WorkerActor, WorkerCommand, WorkerStartReply,
};
use crate::command_task::ProviderInputReply;
use crate::host_link::log_agent_start_error_output;

impl WorkerActor {
    pub(super) async fn run_turn_flow(
        &mut self,
        provider: ConfiguredProviderRecord,
        request: TurnStartRequest,
        reply: oneshot::Sender<WorkerStartReply>,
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
                let _ = reply.send(WorkerStartReply::Reply(accepted));
                self.run_turn(runtime, turn, inbox).await
            }
            StartPrepared::Failed(failure_item) => {
                let _ = reply.send(WorkerStartReply::Reply(TurnStartReply::Failed {
                    error: failure_item,
                }));
                false
            }
            StartPrepared::Refused(boxed) => {
                let (runtime, turn) = *boxed;
                let _ = reply.send(WorkerStartReply::Reply(TurnStartReply::Failed {
                    error: failure(TAG_INTERRUPTED, MSG_INTERRUPTED),
                }));
                self.cancel_refused_turn(runtime, &turn).await;
                false
            }
            StartPrepared::Closed {
                reply: close_reply,
                reason,
            } => self.finish_closed_start(close_reply, reason, reply).await,
        }
    }

    async fn finish_closed_start(
        &mut self,
        close_reply: oneshot::Sender<()>,
        reason: CloseReason,
        reply: oneshot::Sender<WorkerStartReply>,
    ) -> bool {
        self.close_worker(reason).await;
        // A dropped close reply means the close caller stopped waiting.
        let _ = close_reply.send(());
        let start_reply = if reason == CloseReason::SettingsChanged {
            WorkerStartReply::RestartForSettings
        } else {
            WorkerStartReply::Reply(TurnStartReply::Failed {
                error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
            })
        };
        // A dropped start reply means the start caller stopped waiting.
        let _ = reply.send(start_reply);
        true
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
        let max_tries = max_start_tries(self.has_live_worker());
        let turn_request = build_turn_request(request);
        for attempt in 1..=max_tries {
            if let Err(prepared) = self
                .prepare_agent_and_conversation(&request.folder, initial_native.is_some(), inbox)
                .await
            {
                return prepared;
            }
            match self
                .driver_prepare_setup(request, &turn_request, inbox)
                .await
            {
                DriverStartOutcome::Started => {
                    return self
                        .commit_and_send_prompt(request, turn_request.message, inbox)
                        .await;
                }
                DriverStartOutcome::Interrupted => {
                    return StartPrepared::Failed(failure(TAG_INTERRUPTED, MSG_INTERRUPTED));
                }
                DriverStartOutcome::CloseRequested { reply, reason } => {
                    return StartPrepared::Closed { reply, reason };
                }
                DriverStartOutcome::Failed { error, retryable } => {
                    if should_retry_start(retryable, attempt, max_tries) {
                        self.reset_for_start_retry(initial_native.clone(), &error.tag)
                            .await;
                        continue;
                    }
                    return self.finish_failed_start(error).await;
                }
            }
        }
        StartPrepared::Failed(failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED))
    }

    async fn prepare_agent_and_conversation(
        &mut self,
        folder: &str,
        replace_existing: bool,
        inbox: &mut mpsc::Receiver<WorkerCommand>,
    ) -> Result<(), StartPrepared> {
        let agent_call = wait_start_call(self.ensure_agent(folder), inbox).await;
        self.finish_start_call(agent_call).await?;
        let conversation_call =
            wait_start_call(self.ensure_conversation(folder, replace_existing), inbox).await;
        self.finish_start_call(conversation_call).await
    }

    async fn commit_and_send_prompt(
        &mut self,
        request: &TurnStartRequest,
        message: String,
        inbox: &mut mpsc::Receiver<WorkerCommand>,
    ) -> StartPrepared {
        let commit_call =
            wait_start_call(self.commit_pending_conversation(&request.run_id), inbox).await;
        if let Some(early) = self.finish_commit_call(commit_call, inbox).await {
            return early;
        }
        if let Some(early) = self.check_pre_prompt_commands(inbox).await {
            return early;
        }
        let send_result = match self.agent.as_mut() {
            Some(agent) => {
                // Disable error output before the agent receives a prompt.
                agent.process.disable_error_output();
                agent.connection.send_prepared_prompt(message)
            }
            None => {
                return self
                    .finish_failed_start(failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED))
                    .await;
            }
        };
        match send_result {
            Ok(()) => self.accept_started_turn(request).await,
            Err(error) => self.finish_failed_start(acp_failure(&error)).await,
        }
    }

    async fn finish_commit_call(
        &mut self,
        call: StartCall<Result<(), FailureItem>>,
        inbox: &mut mpsc::Receiver<WorkerCommand>,
    ) -> Option<StartPrepared> {
        match call {
            StartCall::Done(Ok(())) => None,
            StartCall::Done(Err(_)) if self.is_closing() => {
                Some(self.wait_for_close_command(inbox).await)
            }
            StartCall::Done(Err(error)) => Some(self.finish_failed_start(error).await),
            StartCall::Interrupted => Some(StartPrepared::Failed(failure(
                TAG_INTERRUPTED,
                MSG_INTERRUPTED,
            ))),
            StartCall::Close { reply, reason } => Some(StartPrepared::Closed { reply, reason }),
        }
    }

    async fn check_pre_prompt_commands(
        &mut self,
        inbox: &mut mpsc::Receiver<WorkerCommand>,
    ) -> Option<StartPrepared> {
        if self.is_closing() {
            return Some(self.wait_for_close_command(inbox).await);
        }
        loop {
            match inbox.try_recv() {
                Ok(command) => match start_command_outcome(Some(command)) {
                    StartCommandOutcome::Continue => {}
                    StartCommandOutcome::Interrupted => {
                        return Some(StartPrepared::Failed(failure(
                            TAG_INTERRUPTED,
                            MSG_INTERRUPTED,
                        )));
                    }
                    StartCommandOutcome::Close { reply, reason } => {
                        return Some(StartPrepared::Closed { reply, reason });
                    }
                },
                Err(mpsc::error::TryRecvError::Empty) => return None,
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    return Some(StartPrepared::Failed(failure(
                        TAG_WORKER_CLOSED,
                        MSG_WORKER_CLOSED,
                    )));
                }
            }
        }
    }

    async fn wait_for_close_command(
        &self,
        inbox: &mut mpsc::Receiver<WorkerCommand>,
    ) -> StartPrepared {
        loop {
            match inbox.recv().await {
                Some(WorkerCommand::Close { reply, reason }) => {
                    return StartPrepared::Closed { reply, reason };
                }
                Some(command) => {
                    let _ = start_command_outcome(Some(command));
                }
                None => {
                    return StartPrepared::Failed(failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED));
                }
            }
        }
    }

    async fn reset_for_start_retry(&mut self, initial_native: Option<String>, cause: &str) {
        if let Some(runtime) = self.agent.take() {
            let _ = self.close_failed_start_runtime(runtime, cause).await;
        }
        self.conversation_open_attempted = false;
        self.pending_conversation_open = None;
        self.conversation.native_conversation_id = initial_native;
    }

    async fn finish_failed_start(&mut self, error: FailureItem) -> StartPrepared {
        if error.tag == TAG_TRANSPORT_CLOSED
            && let Some(runtime) = self.agent.take()
        {
            let _ = self.close_failed_start_runtime(runtime, &error.tag).await;
        } else if let Some(agent) = self.agent.as_ref()
            && let Some(excerpt) = agent.process.take_error_output_excerpt()
        {
            log_agent_start_error_output(
                &self.provider.id,
                &error.tag,
                agent.process.exit_code().flatten(),
                &excerpt,
            );
        }
        self.record_failed_turn();
        StartPrepared::Failed(error)
    }

    async fn finish_start_call(
        &mut self,
        call: StartCall<Result<(), FailureItem>>,
    ) -> Result<(), StartPrepared> {
        match call {
            StartCall::Done(Ok(())) => Ok(()),
            StartCall::Done(Err(failure_item)) => {
                self.record_failed_turn();
                Err(StartPrepared::Failed(failure_item))
            }
            StartCall::Interrupted => {
                if self.agent.as_ref().is_some_and(|agent| !agent.initialized)
                    && let Some(runtime) = self.agent.take()
                {
                    self.close_runtime(runtime).await;
                }
                Err(StartPrepared::Failed(failure(
                    TAG_INTERRUPTED,
                    MSG_INTERRUPTED,
                )))
            }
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

    async fn driver_prepare_setup(
        &mut self,
        request: &TurnStartRequest,
        turn_request: &TurnRequest,
        inbox: &mut mpsc::Receiver<WorkerCommand>,
    ) -> DriverStartOutcome {
        match self.await_driver_prepare_setup(turn_request, inbox).await {
            Ok(Err(AcpError::ModelNotAdvertised { model })) => {
                let error = model_error_failure(
                    self.commands.as_ref(),
                    &self.worker_id,
                    &request.thread_id,
                    &model,
                )
                .await;
                DriverStartOutcome::Failed {
                    error,
                    retryable: false,
                }
            }
            Ok(Err(AcpError::ModelRefused { model })) => {
                let error = model_error_failure(
                    self.commands.as_ref(),
                    &self.worker_id,
                    &request.thread_id,
                    &model,
                )
                .await;
                DriverStartOutcome::Failed {
                    error,
                    retryable: true,
                }
            }
            Ok(result) => start_result_outcome(result),
            Err(early) => early,
        }
    }

    async fn await_driver_prepare_setup(
        &mut self,
        turn_request: &TurnRequest,
        inbox: &mut mpsc::Receiver<WorkerCommand>,
    ) -> Result<Result<(), AcpError>, DriverStartOutcome> {
        let Some(agent) = self.agent.as_mut() else {
            return Err(DriverStartOutcome::Failed {
                error: failure(TAG_WORKER_CLOSED, MSG_WORKER_CLOSED),
                retryable: false,
            });
        };
        let setup = agent.connection.prepare_turn_setup(turn_request);
        tokio::pin!(setup);
        loop {
            let step = {
                tokio::select! {
                    biased;
                    command = inbox.recv() => StartStep::Command(command),
                    result = &mut setup => StartStep::Done(result),
                }
            };
            match step {
                StartStep::Done(result) => return Ok(result),
                StartStep::Command(command) => match start_command_outcome(command) {
                    StartCommandOutcome::Continue => {}
                    StartCommandOutcome::Interrupted => {
                        return Err(DriverStartOutcome::Interrupted);
                    }
                    StartCommandOutcome::Close { reply, reason } => {
                        return Err(DriverStartOutcome::CloseRequested { reply, reason });
                    }
                },
            }
        }
    }
}

fn build_turn_request(request: &TurnStartRequest) -> TurnRequest {
    TurnRequest {
        message: request.user_message.clone(),
        model: request.model.clone(),
        permission_mode: map_permission_mode(request.permission_mode),
        work_style: map_work_style(request.work_style),
    }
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
            let _ = reply.send(WorkerStartReply::Reply(TurnStartReply::Failed {
                error: failure(TAG_TURN_ALREADY_ACTIVE, MSG_TURN_ALREADY_ACTIVE),
            }));
            StartCommandOutcome::Continue
        }
        None => StartCommandOutcome::Interrupted,
    }
}
