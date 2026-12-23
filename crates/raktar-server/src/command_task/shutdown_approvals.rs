//! Orderly shutdown cancellation of pending approval requests.

use raktar_core::{
    ApprovalRequestEndReason, ApprovalRequestEnded, DecisionState, decide_approval_request_ended,
};
use raktar_messages::ApprovalRequestOutcome;

use super::commit::apply_events;
use super::run_commands::build_run_commit;
use super::system::CommandContext;
use crate::logging::COMPONENT;

const SHUTDOWN_COMMAND_NAME: &str = "approval.shutdown.cancelled";
const EVENT_CANCEL_FAILED: &str = "shutdown_approval_cancel_failed";

pub(super) async fn cancel_pending_requests(state: &DecisionState, context: &CommandContext) {
    let mut current = state.clone();
    let mut targets = Vec::new();
    for thread_id in current.pending_approval_threads() {
        for request_id in current.pending_request_ids(&thread_id) {
            targets.push((thread_id.clone(), request_id));
        }
    }
    for (thread_id, request_id) in targets {
        let time = match context.clock.now() {
            Ok(time) => time,
            Err(error) => {
                log_cancel_failed(error.tag());
                return;
            }
        };
        let command_id = uuid::Uuid::new_v4().to_string();
        let input = ApprovalRequestEnded {
            command_id: command_id.clone(),
            event_id: uuid::Uuid::new_v4().to_string(),
            occurred_at: time.timestamp.clone(),
            thread_id: thread_id.clone(),
            request_id,
            outcome: ApprovalRequestOutcome::Cancelled,
            reason: Some(ApprovalRequestEndReason::OrderlyClose),
            previous_row: None,
        };
        let decision = match decide_approval_request_ended(&current, &input) {
            Ok(decision) => decision,
            Err(_) => {
                log_cancel_failed("core-rule");
                continue;
            }
        };
        let commit = match build_run_commit(
            &command_id,
            SHUTDOWN_COMMAND_NAME,
            &thread_id,
            &decision,
            &time,
            false,
        ) {
            Ok(commit) => commit,
            Err(error) => {
                log_cancel_failed(error.tag());
                continue;
            }
        };
        if let Err(error) = context.store.commit(commit).await {
            log_cancel_failed(error.tag());
            continue;
        }
        match apply_events(current.clone(), &decision.events) {
            Ok(next) => current = next,
            Err(_) => {
                log_cancel_failed("state-apply");
                return;
            }
        }
    }
}

fn log_cancel_failed(error_tag: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = EVENT_CANCEL_FAILED,
        error_tag = error_tag,
        message = "a pending approval request could not be cancelled at shutdown"
    );
}
