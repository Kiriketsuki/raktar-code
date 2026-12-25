use raktar_core::ApprovalRequestEndReason;
use raktar_messages::{RequestAnswer, RequestAnswerReply};
use raktar_provider_acp::ApprovalRequest;

use super::super::data::{
    ApprovalRequestRecord, ApprovalStatus, ProviderEvent, ProviderInput, TurnContext,
};
use super::super::policy;
use super::start_retry::acp_failure;
use super::state::{failure, remove_approval};
use super::{
    AgentRuntime, EVENT_APPROVAL_INPUT_REFUSED, EVENT_AUTO_APPROVAL_FAILED, MSG_REQUEST_NOT_FOUND,
    PendingEntry, TAG_REFUSED_APPROVAL_CANCELLED, TAG_REQUEST_NOT_FOUND, WorkerActor,
};

impl WorkerActor {
    pub(super) async fn handle_approval(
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
        // Record the pending approval before streaming it so an immediate answer reaches this worker.
        self.upsert_approval_record(&record);
        let reply = self
            .send_provider_input(ProviderInput::ApprovalRequested {
                thread_id: self.thread_id.clone(),
                run_id: turn.request.run_id.clone(),
                request_id: unique_id.clone(),
                turn_id: turn.turn_id.clone(),
                tool_item_id: record.tool_item_id.clone(),
                kind: policy::request_kind_text(record.kind).to_string(),
                detail: record.prompt.clone(),
                paths_unknown: record.paths_unknown,
                reason: record.reason.clone(),
            })
            .await;
        #[cfg(feature = "test-support")]
        crate::test_gates::pause_approval_after_input(&self.thread_id).await;
        if reply == crate::command_task::ProviderInputReply::Refused {
            self.cancel_refused_approval(runtime, &unique_id, record);
            return;
        }
        self.publish(ProviderEvent::ApprovalRequested(record));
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
            reason: clean_reason(request.reason),
            changed_paths: policy::map_changed_paths(&request.changed_paths),
            against_paths: policy::map_changed_paths(&request.against_paths),
            readable_paths: request.readable_paths,
            paths_unknown: request.paths_unknown,
            tool_item_id: request.tool_item_id,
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

    pub(super) fn answer_pending(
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
        if status == ApprovalStatus::Pending {
            return;
        }
        let Some(removed) = remove_approval(&self.state, request_id) else {
            return;
        };
        match status {
            ApprovalStatus::Resolved => self.publish(ProviderEvent::ApprovalResolved {
                request_id: removed.request_id,
            }),
            ApprovalStatus::Cancelled => self.publish(ProviderEvent::ApprovalCancelled {
                request_id: removed.request_id,
            }),
            ApprovalStatus::Expired => self.publish(ProviderEvent::ApprovalExpired {
                request_id: removed.request_id,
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
}

fn clean_reason(raw: Option<String>) -> Option<String> {
    let text = raw?;
    let cleaned = policy::clean_agent_text(&text);
    if cleaned.trim().is_empty() {
        None
    } else {
        Some(cleaned)
    }
}
