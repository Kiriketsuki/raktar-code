//! Approval request handlers for provider inputs.

use raktar_core::{
    ApprovalRequestEndReason, ApprovalRequestEnded as CoreApprovalRequestEnded,
    ApprovalRequestPending as CoreApprovalRequestPending, DecisionState,
    decide_approval_request_ended, decide_approval_request_pending,
};

use super::super::provider_worker::ProviderInput;
use super::provider_activity::namespaced_item_id;
use super::provider_inputs::{
    commit_provider_decision, log_provider_skipped, log_provider_thread_mismatch, run_thread,
    stamp_provider_input,
};
use super::system::CommandContext;
use super::types::{CommandTaskError, ProviderInputReply};

const APPROVAL_REQUESTED_COMMAND_NAME: &str = "approval.requested";
const APPROVAL_ENDED_COMMAND_NAME: &str = "approval.ended";

pub(super) async fn handle_approval_provider_input(
    state: DecisionState,
    context: &CommandContext,
    input: ProviderInput,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    match input {
        ProviderInput::ApprovalRequested {
            thread_id,
            run_id,
            request_id,
            turn_id,
            tool_item_id,
            kind,
            detail,
            paths_unknown,
            reason,
        } => {
            let tool_item_id = tool_item_id
                .as_deref()
                .map(|id| namespaced_item_id(&turn_id, id));
            handle_approval_requested(
                state,
                context,
                thread_id,
                run_id,
                request_id,
                kind,
                detail,
                paths_unknown,
                reason,
                tool_item_id,
            )
            .await
        }
        ProviderInput::ApprovalEnded {
            thread_id,
            request_id,
            reason,
        } => handle_approval_ended(state, context, thread_id, request_id, reason).await,
        _ => Ok((state, ProviderInputReply::Refused)),
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_approval_requested(
    state: DecisionState,
    context: &CommandContext,
    thread_id: String,
    run_id: String,
    request_id: String,
    kind: String,
    detail: String,
    paths_unknown: bool,
    reason: Option<String>,
    tool_item_id: Option<String>,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    let Some(stamp) = stamp_provider_input(context) else {
        return Ok((state, ProviderInputReply::CommitFailed));
    };
    let Some(run_thread_id) = run_thread(&state, &run_id) else {
        log_provider_skipped(APPROVAL_REQUESTED_COMMAND_NAME);
        return Ok((state, ProviderInputReply::Refused));
    };
    if run_thread_id != thread_id {
        log_provider_thread_mismatch(APPROVAL_REQUESTED_COMMAND_NAME);
        return Ok((state, ProviderInputReply::Refused));
    }
    let input = CoreApprovalRequestPending {
        command_id: stamp.command_id.clone(),
        event_id: stamp.event_id.clone(),
        occurred_at: stamp.time.timestamp.clone(),
        run_id,
        request_id,
        kind,
        detail,
        paths_unknown,
        reason,
        tool_item_id,
    };
    let result = decide_approval_request_pending(&state, &input);
    commit_provider_decision(
        state,
        context,
        &stamp.command_id,
        APPROVAL_REQUESTED_COMMAND_NAME,
        &run_thread_id,
        result,
        &stamp.time,
    )
    .await
}

async fn handle_approval_ended(
    state: DecisionState,
    context: &CommandContext,
    thread_id: String,
    request_id: String,
    reason: ApprovalRequestEndReason,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    let Some(stamp) = stamp_provider_input(context) else {
        return Ok((state, ProviderInputReply::CommitFailed));
    };
    let input = CoreApprovalRequestEnded {
        command_id: stamp.command_id.clone(),
        event_id: stamp.event_id.clone(),
        occurred_at: stamp.time.timestamp.clone(),
        thread_id: thread_id.clone(),
        request_id,
        reason,
        previous_row: None,
    };
    let result = decide_approval_request_ended(&state, &input);
    commit_provider_decision(
        state,
        context,
        &stamp.command_id,
        APPROVAL_ENDED_COMMAND_NAME,
        &thread_id,
        result,
        &stamp.time,
    )
    .await
}
