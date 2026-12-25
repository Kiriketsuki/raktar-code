use raktar_core::ApprovalRequestEndReason;
use raktar_messages::{FailureItem, TurnStartReply, TurnStopReply, TurnStopRequest};
use raktar_provider_acp::{
    AcpError, ActivityBody, ActivityItemChange, ActivityKind, ActivityStatus, TurnEvent,
};
use tokio::sync::{mpsc, oneshot};

use super::super::data::{ProviderEvent, ProviderInput, TurnContext};
use super::start_retry::acp_failure;
use super::state::failure;
use super::text::StreamingText;
use super::{
    AgentRuntime, CloseReason, EVENT_PENDING_CANCEL_FAILED, MSG_NO_ACTIVE_TURN,
    MSG_SETTINGS_CHANGED, MSG_TURN_ALREADY_ACTIVE, TAG_NO_ACTIVE_TURN, TAG_SETTINGS_CHANGED,
    TAG_STOP_TIMEOUT, TAG_TURN_ALREADY_ACTIVE, TurnExit, TurnStep, WorkerActor, WorkerCommand,
    WorkerStartReply,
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
        self.closing = true;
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
}
