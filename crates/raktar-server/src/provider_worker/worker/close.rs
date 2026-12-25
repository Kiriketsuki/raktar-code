use raktar_core::ApprovalRequestEndReason;
use raktar_provider_acp::AcpConnection;

use super::super::config::CONNECTION_CLOSE_TIMEOUT;
use super::super::data::{ConversationStatus, ProviderEvent, WorkerStatus};
use super::state::{failure, timestamp, upsert_worker};
use super::{
    AgentRuntime, CloseReason, EVENT_CLOSE_FAILED, EVENT_CLOSE_SESSION_FAILED,
    EVENT_CLOSE_TASK_FAILED, EVENT_CLOSE_TIMEOUT, MSG_SETTINGS_CHANGED, TAG_CLOSE_TASK_FAILED,
    TAG_CLOSE_TIMEOUT, TAG_SETTINGS_CHANGED, WorkerActor,
};
use crate::host_link::log_agent_start_error_output;

impl WorkerActor {
    pub(super) async fn close_worker(&mut self, reason: CloseReason) {
        self.closing = true;
        let had_pending = !self.pending.is_empty();
        self.cancel_pending(ApprovalRequestEndReason::OrderlyClose)
            .await;
        if let Some(runtime) = self.agent.take() {
            if had_pending {
                self.close_runtime(runtime).await;
            } else {
                self.close_runtime_idle(runtime).await;
            }
        }
        self.finish_worker_close().await;
        if let Some(turn) = self.active_turn.take() {
            self.flush_held_text(&turn, reason.activity_status()).await;
            let failure_item = if reason == CloseReason::SettingsChanged {
                let item = failure(TAG_SETTINGS_CHANGED, MSG_SETTINGS_CHANGED);
                self.emit_settings_changed_error(&turn, &item).await;
                Some(item)
            } else {
                None
            };
            self.complete_closed_turn(&turn, reason.turn_status(), failure_item)
                .await;
        }
    }

    pub(super) async fn finish_worker_close(&mut self) {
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

    pub(super) async fn release_conversation_worker(&mut self) {
        if self.conversation.worker_id.is_some() {
            self.conversation.worker_id = None;
            self.publish_conversation();
        }
    }

    pub(super) async fn close_runtime_idle(&mut self, runtime: AgentRuntime) {
        self.pending_conversation_open = None;
        let can_close_session = runtime.initialized
            && runtime.loaded_conversation
            && runtime.connection.supports_close()
            && !runtime.connection.is_transport_closed()
            && self.pending.is_empty();
        if can_close_session && let Err(error) = runtime.connection.close_session().await {
            self.log_event(EVENT_CLOSE_SESSION_FAILED, error.tag());
        }
        self.close_runtime(runtime).await;
    }

    pub(super) async fn close_runtime(&mut self, runtime: AgentRuntime) {
        self.pending_conversation_open = None;
        let AgentRuntime {
            mut process,
            connection,
            initialized: _,
            loaded_conversation: _,
        } = runtime;
        process.begin_stop();
        self.close_connection(connection).await;
        process.stop().await;
    }

    pub(super) async fn close_failed_start_runtime(
        &mut self,
        runtime: AgentRuntime,
        cause: &str,
    ) -> Option<Option<i32>> {
        self.pending_conversation_open = None;
        let AgentRuntime {
            mut process,
            connection,
            initialized: _,
            loaded_conversation: _,
        } = runtime;
        process.begin_stop();
        self.close_connection(connection).await;
        let exit = process.exit_code();
        if let Some(excerpt) = process.take_error_output_excerpt() {
            log_agent_start_error_output(&self.provider.id, cause, exit.flatten(), &excerpt);
        }
        process.stop().await;
        exit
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
