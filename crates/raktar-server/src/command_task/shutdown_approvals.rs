//! Orderly shutdown cancellation of pending approval requests.

use raktar_core::{
    ApprovalRequestEndReason, ApprovalRequestEnded, DecisionState, decide_approval_request_ended,
};
use raktar_messages::ApprovalRequestOutcome;

use super::commit::apply_events;
use super::run_commands::build_run_commit;
use super::system::CommandContext;
use crate::logging::COMPONENT;
use crate::timestamp::ServerTime;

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
        let Some(next) = cancel_one_request(current, context, &thread_id, request_id).await else {
            break;
        };
        current = next;
    }
}

async fn cancel_one_request(
    current: DecisionState,
    context: &CommandContext,
    thread_id: &str,
    request_id: String,
) -> Option<DecisionState> {
    let time = match context.clock.now() {
        Ok(time) => time,
        Err(error) => {
            log_cancel_failed(error.tag());
            return None;
        }
    };
    let command_id = uuid::Uuid::new_v4().to_string();
    let input = end_input(&command_id, &time, thread_id, request_id);
    let decision = match decide_approval_request_ended(&current, &input) {
        Ok(decision) => decision,
        Err(_) => {
            log_cancel_failed("core-rule");
            return Some(current);
        }
    };
    let commit = match build_run_commit(
        &command_id,
        SHUTDOWN_COMMAND_NAME,
        thread_id,
        &decision,
        &time,
        false,
    ) {
        Ok(commit) => commit,
        Err(error) => {
            log_cancel_failed(error.tag());
            return Some(current);
        }
    };
    if let Err(error) = context.store.commit(commit).await {
        log_cancel_failed(error.tag());
        return Some(current);
    }
    match apply_events(current.clone(), &decision.events) {
        Ok(next) => Some(next),
        Err(_) => {
            log_cancel_failed("state-apply");
            None
        }
    }
}

fn end_input(
    command_id: &str,
    time: &ServerTime,
    thread_id: &str,
    request_id: String,
) -> ApprovalRequestEnded {
    ApprovalRequestEnded {
        command_id: command_id.to_string(),
        event_id: uuid::Uuid::new_v4().to_string(),
        occurred_at: time.timestamp.clone(),
        thread_id: thread_id.to_string(),
        request_id,
        outcome: ApprovalRequestOutcome::Cancelled,
        reason: Some(ApprovalRequestEndReason::OrderlyClose),
        previous_row: None,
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
