use raktar_core::ApprovalRequestEndReason;
use raktar_messages::{
    FailureItem, RequestAnswer, RequestAnswerReply, TurnStartReply, TurnStopReply, TurnStopRequest,
};
use raktar_provider_acp::{
    AcpError, ActivityBody, ActivityItemChange, ActivityKind, ActivityStatus, ApprovalRequest,
    TurnEnd, TurnEvent, TurnStatus,
};
use tokio::sync::{mpsc, oneshot};

use super::super::data::{
    ApprovalRequestRecord, ApprovalStatus, ConversationStatus, ProviderEvent, ProviderInput,
    ProviderTurnStatus, TurnContext, TurnRecord, WorkerStatus,
};
use super::super::policy;
use super::start_support::acp_failure;
use super::state::{failure, lock_state, timestamp, update_approval_status, upsert_turn};
use super::text::StreamingText;
use super::{
    AgentRuntime, CloseReason, EVENT_APPROVAL_INPUT_REFUSED, EVENT_AUTO_APPROVAL_FAILED,
    EVENT_PENDING_CANCEL_FAILED, EVENT_REFUSED_CANCEL_FAILED, FinishedTurn, MSG_NO_ACTIVE_TURN,
    MSG_REQUEST_NOT_FOUND, MSG_SETTINGS_CHANGED, MSG_TURN_ALREADY_ACTIVE, PendingEntry,
    TAG_NO_ACTIVE_TURN, TAG_PROMPT_ERROR, TAG_REFUSED_APPROVAL_CANCELLED, TAG_REQUEST_NOT_FOUND,
    TAG_SETTINGS_CHANGED, TAG_STOP_TIMEOUT, TAG_TRANSPORT_CLOSED, TAG_TURN_ALREADY_ACTIVE,
    TurnExit, TurnStep, WorkerActor, WorkerCommand, WorkerStartReply,
};

impl WorkerActor {
    pub(super) async fn run_turn(
        &mut self,
        mut runtime: AgentRuntime,
        turn: TurnContext,
        inbox: &mut mpsc::Receiver<WorkerCommand>,
    ) -> bool {
        self.streaming_text = StreamingText::default();
        loop {
            let step = self.next_turn_step(&mut runtime, inbox).await;
            let Some(exit) = self.handle_turn_step(&mut runtime, &turn, step).await else {
                self.close_runtime_idle(runtime).await;
                return true;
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
                TurnExit::Closed {
                    reply,
                    send_close,
                    reason,
                    failure,
                } => {
                    if send_close {
                        self.close_runtime_idle(runtime).await;
                    } else {
                        self.close_runtime(runtime).await;
                    }
                    self.finish_worker_close().await;
                    self.complete_closed_turn(&turn, reason.turn_status(), failure)
                        .await;
                    let _ = reply.send(());
                    return true;
                }
            }
        }
    }

    async fn handle_turn_step(
        &mut self,
        runtime: &mut AgentRuntime,
        turn: &TurnContext,
        step: TurnStep,
    ) -> Option<TurnExit> {
        let exit = match step {
            TurnStep::Event(Ok(event)) => self.handle_turn_event(runtime, turn, event).await,
            TurnStep::Event(Err(error)) => {
                self.fail_transport_turn(turn, &error).await;
                TurnExit::Ended {
                    close_connection: true,
                }
            }
            TurnStep::Command(Some(command)) => {
                self.handle_turn_command(runtime, turn, command).await
            }
            TurnStep::Command(None) => {
                self.cancel_pending(ApprovalRequestEndReason::OrderlyClose)
                    .await;
                self.finish_cancelled_turn(turn).await;
                return None;
            }
            TurnStep::Quiet => {
                self.handle_quiet_tick(turn).await;
                TurnExit::Continue
            }
        };
        Some(exit)
    }

    async fn next_turn_step(
        &mut self,
        runtime: &mut AgentRuntime,
        inbox: &mut mpsc::Receiver<WorkerCommand>,
    ) -> TurnStep {
        let quiet_delay = self.text_quiet_delay();
        let next = runtime.connection.next_turn_event();
        tokio::pin!(next);
        let quiet = async move {
            match quiet_delay {
                Some(delay) => tokio::time::sleep(delay).await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::pin!(quiet);
        tokio::select! {
            result = &mut next => TurnStep::Event(result),
            command = inbox.recv() => TurnStep::Command(command),
            _ = &mut quiet => TurnStep::Quiet,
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
                self.handle_activity_change(turn, change).await;
                TurnExit::Continue
            }
            TurnEvent::ApprovalRequest(request) => {
                self.handle_approval(runtime, turn, request).await;
                TurnExit::Continue
            }
            TurnEvent::End(end) => {
                let finished = self.finish_turn(turn, end).await;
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
                let _ = reply.send(WorkerStartReply::Reply(TurnStartReply::Failed {
                    error: failure(TAG_TURN_ALREADY_ACTIVE, MSG_TURN_ALREADY_ACTIVE),
                }));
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
            WorkerCommand::Close { reply, reason } => {
                self.handle_close_command(runtime, turn, reply, reason)
                    .await
            }
        }
    }

    async fn handle_close_command(
        &mut self,
        runtime: &mut AgentRuntime,
        turn: &TurnContext,
        reply: oneshot::Sender<()>,
        reason: CloseReason,
    ) -> TurnExit {
        let had_pending = !self.pending.is_empty();
        let (changes, cancel_error) = runtime
            .connection
            .close_active_turn(reason.activity_status());
        if let Some(error) = cancel_error {
            self.log_event(EVENT_PENDING_CANCEL_FAILED, error.tag());
        }
        for change in changes {
            // Spec 05 B25: turning off a worker does not alter plan item status.
            if reason == CloseReason::SettingsChanged
                && matches!(change.kind, ActivityKind::Plan | ActivityKind::ProposedPlan)
            {
                continue;
            }
            self.handle_activity_change(turn, change).await;
        }
        self.cancel_pending(ApprovalRequestEndReason::OrderlyClose)
            .await;
        self.flush_held_text(turn, reason.activity_status()).await;
        let failure_item = if reason == CloseReason::SettingsChanged {
            let item = failure(TAG_SETTINGS_CHANGED, MSG_SETTINGS_CHANGED);
            self.emit_settings_changed_error(turn, &item).await;
            Some(item)
        } else {
            None
        };
        TurnExit::Closed {
            reply,
            send_close: !had_pending,
            reason,
            failure: failure_item,
        }
    }

    pub(super) async fn emit_settings_changed_error(&self, turn: &TurnContext, item: &FailureItem) {
        let change = ActivityItemChange {
            item_id: format!("{}-error", turn.turn_id),
            kind: ActivityKind::Error,
            status: ActivityStatus::Failed,
            streaming: false,
            body: ActivityBody::Error {
                tag: item.tag.clone(),
                code: item.code.clone(),
                message: item.message.clone(),
            },
        };
        self.emit_activity(turn, change).await;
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
        self.cancel_pending(ApprovalRequestEndReason::Stop).await;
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
                    self.fail_transport_turn(turn, &error).await;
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
            let step = {
                let next = runtime.connection.next_turn_event();
                tokio::pin!(next);
                let quiet = async {
                    match self.text_quiet_delay() {
                        Some(delay) => tokio::time::sleep(delay).await,
                        None => std::future::pending::<()>().await,
                    }
                };
                tokio::pin!(quiet);
                tokio::select! {
                    result = &mut next => Some(result),
                    _ = &mut quiet => None,
                }
            };
            let Some(result) = step else {
                self.handle_quiet_tick(turn).await;
                continue;
            };
            match result {
                Ok(TurnEvent::Activity(change)) => {
                    self.handle_activity_change(turn, change).await;
                }
                Ok(TurnEvent::ApprovalRequest(request)) => {
                    self.handle_approval(runtime, turn, request).await;
                }
                Ok(TurnEvent::End(end)) => {
                    let finished = self.finish_turn(turn, end).await;
                    return TurnExit::Ended {
                        close_connection: finished.transport_closed,
                    };
                }
                Err(error) => {
                    self.fail_transport_turn(turn, &error).await;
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
        if self
            .answer_automatic_approval(runtime, turn, &request)
            .await
        {
            return;
        }
        let unique_id = self.next_approval_id();
        let (record, driver_request_id) = self.new_approval_record(turn, request, &unique_id);
        self.pending
            .insert(unique_id.clone(), PendingEntry { driver_request_id });
        let reply = self
            .send_provider_input(ProviderInput::ApprovalRequested {
                thread_id: self.thread_id.clone(),
                run_id: turn.request.run_id.clone(),
                request_id: unique_id.clone(),
                kind: policy::request_kind_text(record.kind).to_string(),
                detail: record.prompt.clone(),
                paths_unknown: record.paths_unknown,
                reason: None,
            })
            .await;
        if reply == crate::command_task::ProviderInputReply::Refused {
            self.cancel_refused_approval(runtime, &unique_id, record);
            return;
        }
        self.publish_approval(record);
    }

    async fn answer_automatic_approval(
        &self,
        runtime: &mut AgentRuntime,
        turn: &TurnContext,
        request: &ApprovalRequest,
    ) -> bool {
        let outcome = policy::outcome_for_offloaded(
            turn.request.permission_mode,
            request.tool_kind,
            &request.changed_paths,
            &request.against_paths,
            &turn.request.folder,
            self.policy_denies(),
        )
        .await;
        let Some(answer) = policy::automatic_answer(outcome) else {
            return false;
        };
        if let Err(error) = runtime
            .connection
            .answer_approval_automatic(&request.request_id, answer)
        {
            self.log_warning(EVENT_AUTO_APPROVAL_FAILED, error.tag());
        }
        true
    }

    fn next_approval_id(&mut self) -> String {
        self.next_request_seq = self.next_request_seq.saturating_add(1);
        format!("{}-request-{}", self.worker_id, self.next_request_seq)
    }

    fn new_approval_record(
        &self,
        turn: &TurnContext,
        request: ApprovalRequest,
        request_id: &str,
    ) -> (ApprovalRequestRecord, String) {
        let driver_request_id = request.request_id;
        let record = ApprovalRequestRecord {
            request_id: request_id.to_string(),
            thread_id: self.thread_id.clone(),
            worker_id: self.worker_id.clone(),
            turn_id: turn.turn_id.clone(),
            kind: policy::request_kind_for(request.tool_kind),
            tool_kind: policy::map_tool_kind(request.tool_kind),
            prompt: request.prompt,
            changed_paths: policy::map_changed_paths(&request.changed_paths),
            against_paths: policy::map_changed_paths(&request.against_paths),
            readable_paths: request.readable_paths,
            paths_unknown: request.paths_unknown,
            status: ApprovalStatus::Pending,
        };
        (record, driver_request_id)
    }

    fn cancel_refused_approval(
        &mut self,
        runtime: &mut AgentRuntime,
        unique_id: &str,
        record: ApprovalRequestRecord,
    ) {
        let reason_tag = match self.pending.remove(unique_id) {
            Some(entry) => match runtime.connection.cancel_approval(&entry.driver_request_id) {
                Ok(()) => TAG_REFUSED_APPROVAL_CANCELLED,
                Err(error) => error.tag(),
            },
            None => TAG_REQUEST_NOT_FOUND,
        };
        self.log_warning(EVENT_APPROVAL_INPUT_REFUSED, reason_tag);
        self.publish_approval(ApprovalRequestRecord {
            status: ApprovalStatus::Cancelled,
            ..record
        });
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

    pub(super) async fn cancel_pending(&mut self, reason: ApprovalRequestEndReason) {
        let status = match reason.outcome() {
            raktar_messages::ApprovalRequestOutcome::Resolved => ApprovalStatus::Resolved,
            raktar_messages::ApprovalRequestOutcome::Cancelled => ApprovalStatus::Cancelled,
            raktar_messages::ApprovalRequestOutcome::Expired => ApprovalStatus::Expired,
        };
        let entries: Vec<String> = self.pending.drain().map(|(id, _)| id).collect();
        for request_id in entries {
            self.set_approval_status(&request_id, status);
            self.send_provider_input(ProviderInput::ApprovalEnded {
                thread_id: self.thread_id.clone(),
                request_id,
                reason,
            })
            .await;
        }
    }

    pub(super) async fn emit_activity(&self, turn: &TurnContext, change: ActivityItemChange) {
        self.publish(ProviderEvent::Activity {
            thread_id: self.thread_id.clone(),
            conversation_id: self.conversation_id.clone(),
            turn_id: turn.turn_id.clone(),
            item: change.clone(),
        });
        self.send_provider_input(ProviderInput::Activity {
            thread_id: turn.request.thread_id.clone(),
            run_id: turn.request.run_id.clone(),
            attempt_id: turn.request.attempt_id.clone(),
            turn_id: turn.turn_id.clone(),
            item: change,
        })
        .await;
    }

    async fn finish_turn(&mut self, turn: &TurnContext, end: TurnEnd) -> FinishedTurn {
        self.cancel_pending(ApprovalRequestEndReason::AgentExit)
            .await;
        if let Some(error) = end.pending_cancel_error {
            self.log_event(EVENT_PENDING_CANCEL_FAILED, error.tag());
        }
        let status = map_turn_status(end.status);
        // Flush held text before the error item so the text keeps its place.
        self.flush_held_text(turn, map_activity_status(end.status))
            .await;
        let failure_item = match end.error_item {
            Some(change) => {
                let (change, failure_item) = clean_error_item(change);
                self.emit_activity(turn, change).await;
                failure_item
            }
            None => None,
        };
        let transport_closed = failure_item
            .as_ref()
            .is_some_and(|item| item.tag == TAG_TRANSPORT_CLOSED);
        self.complete_turn(turn, status, failure_item).await;
        FinishedTurn { transport_closed }
    }

    async fn fail_transport_turn(&mut self, turn: &TurnContext, error: &AcpError) {
        let reason = if *error == AcpError::TransportClosed {
            ApprovalRequestEndReason::AgentExit
        } else {
            self.fail_worker(acp_failure(error));
            ApprovalRequestEndReason::FailedConnection
        };
        self.cancel_pending(reason).await;
        self.flush_held_text(turn, ActivityStatus::Failed).await;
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
            kind: super::super::data::ActivityKind::Error,
            status: super::super::data::ActivityStatus::Failed,
            streaming: false,
            body: ActivityBody::Error {
                tag: failure_item.tag.clone(),
                code: None,
                message: failure_item.message.clone(),
            },
        };
        self.emit_activity(turn, change).await;
        self.complete_turn(turn, ProviderTurnStatus::Failed, Some(failure_item))
            .await;
    }

    pub(super) async fn finish_cancelled_turn(&mut self, turn: &TurnContext) {
        self.finish_closed_turn(turn, CloseReason::Orderly).await;
    }

    pub(super) async fn finish_closed_turn(&mut self, turn: &TurnContext, reason: CloseReason) {
        self.flush_held_text(turn, reason.activity_status()).await;
        self.complete_turn(turn, reason.turn_status(), None).await;
    }

    pub(super) async fn cancel_refused_turn(
        &mut self,
        mut runtime: AgentRuntime,
        turn: &TurnContext,
    ) {
        self.cancel_pending(ApprovalRequestEndReason::AgentExit)
            .await;
        match runtime.connection.stop_turn().await {
            Ok(()) => {
                let status = match discard_until_end(&mut runtime).await {
                    Some(end) => map_turn_status(end.status),
                    None => ProviderTurnStatus::Interrupted,
                };
                self.complete_turn(turn, status, None).await;
                self.agent = Some(runtime);
            }
            Err(error) => {
                self.log_warning(EVENT_REFUSED_CANCEL_FAILED, error.tag());
                self.close_runtime(runtime).await;
                self.complete_turn(turn, ProviderTurnStatus::Interrupted, None)
                    .await;
            }
        }
    }

    pub(super) async fn complete_closed_turn(
        &mut self,
        turn: &TurnContext,
        status: ProviderTurnStatus,
        error: Option<FailureItem>,
    ) {
        self.complete_turn_inner(turn, status, error, false).await;
    }

    async fn complete_turn(
        &mut self,
        turn: &TurnContext,
        status: ProviderTurnStatus,
        error: Option<FailureItem>,
    ) {
        self.complete_turn_inner(turn, status, error, true).await;
    }

    async fn complete_turn_inner(
        &mut self,
        turn: &TurnContext,
        status: ProviderTurnStatus,
        error: Option<FailureItem>,
        keep_worker: bool,
    ) {
        self.flush_held_text(turn, provider_activity_status(status))
            .await;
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
        let was_active = self.conversation.status == ConversationStatus::Active;
        if was_active {
            self.conversation.status = ConversationStatus::Idle;
        }
        if keep_worker {
            self.conversation.worker_id = Some(self.worker_id.clone());
            self.publish_conversation();
            if self.record.status == WorkerStatus::Ready {
                self.publish_worker();
            }
        } else if was_active {
            self.publish_conversation();
        }
        self.active_turn = None;
        self.send_provider_input(ProviderInput::TurnEnded {
            thread_id: turn.request.thread_id.clone(),
            run_id: turn.request.run_id.clone(),
            attempt_id: turn.request.attempt_id.clone(),
            status,
        })
        .await;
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

fn map_activity_status(status: TurnStatus) -> ActivityStatus {
    match status {
        TurnStatus::Running => ActivityStatus::Running,
        TurnStatus::Completed => ActivityStatus::Completed,
        TurnStatus::Failed => ActivityStatus::Failed,
        TurnStatus::Interrupted => ActivityStatus::Interrupted,
        TurnStatus::Cancelled => ActivityStatus::Cancelled,
    }
}

fn provider_activity_status(status: ProviderTurnStatus) -> ActivityStatus {
    match status {
        ProviderTurnStatus::Running => ActivityStatus::Running,
        ProviderTurnStatus::Completed => ActivityStatus::Completed,
        ProviderTurnStatus::Failed => ActivityStatus::Failed,
        ProviderTurnStatus::Interrupted => ActivityStatus::Interrupted,
        ProviderTurnStatus::Cancelled => ActivityStatus::Cancelled,
    }
}

async fn discard_until_end(runtime: &mut AgentRuntime) -> Option<TurnEnd> {
    loop {
        match runtime.connection.next_turn_event().await {
            Ok(TurnEvent::End(end)) => return Some(end),
            Ok(_) => {}
            Err(_) => return None,
        }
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
