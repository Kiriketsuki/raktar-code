use raktar_core::ApprovalRequestEndReason;
use raktar_messages::FailureItem;
use raktar_provider_acp::{
    AcpError, ActivityBody, ActivityItemChange, ActivityStatus, TurnEnd, TurnEvent, TurnStatus,
};

use super::super::data::{
    ConversationStatus, ProviderEvent, ProviderInput, ProviderTurnStatus, TurnContext, TurnRecord,
    WorkerStatus,
};
use super::super::policy;
use super::start_retry::acp_failure;
use super::state::{remove_turn, timestamp};
use super::text::StreamingText;
use super::{
    AgentRuntime, CloseReason, EVENT_PENDING_CANCEL_FAILED, EVENT_REFUSED_CANCEL_FAILED,
    FinishedTurn, TAG_PROMPT_ERROR, TAG_TRANSPORT_CLOSED, WorkerActor,
};

impl WorkerActor {
    pub(super) async fn finish_turn(&mut self, turn: &TurnContext, end: TurnEnd) -> FinishedTurn {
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

    pub(super) async fn fail_transport_turn(&mut self, turn: &TurnContext, error: &AcpError) {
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
        self.publish_completed_turn_state(turn, status, keep_worker);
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

    fn publish_completed_turn_state(
        &mut self,
        turn: &TurnContext,
        status: ProviderTurnStatus,
        keep_worker: bool,
    ) {
        let completed_at = timestamp(&self.config);
        let record = TurnRecord {
            id: turn.turn_id.clone(),
            conversation_id: self.conversation_id.clone(),
            ordinal: turn.ordinal,
            status,
            started_at: turn.started_at.clone(),
            completed_at: Some(completed_at),
        };
        remove_turn(&self.state, &turn.turn_id);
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
        self.streaming_text = StreamingText::default();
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
    let (body, failure_item) = match body {
        ActivityBody::Error { tag, code, message } => {
            let (code, message) = if tag == TAG_PROMPT_ERROR || code.is_some() {
                (
                    code.as_deref().map(policy::clean_error_code),
                    policy::clean_error_message(&message),
                )
            } else {
                (code, message)
            };
            let failure_item = FailureItem {
                tag: tag.clone(),
                code: code.clone(),
                message: message.clone(),
            };
            (
                ActivityBody::Error { tag, code, message },
                Some(failure_item),
            )
        }
        other => (other, None),
    };
    (
        ActivityItemChange {
            item_id,
            kind,
            status,
            streaming,
            body,
        },
        failure_item,
    )
}
