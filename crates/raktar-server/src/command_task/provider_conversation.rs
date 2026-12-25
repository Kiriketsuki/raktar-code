//! Command task commit of the native conversation id. Issue #503.

use raktar_core::{
    DecisionState, RecordThreadCapabilities, RecordThreadConversation, THREAD_CONVERSATION_EVENT,
    THREAD_CONVERSATION_RECORD_KIND, ThreadConversationDecision, decide_record_thread_capabilities,
    decide_record_thread_conversation, thread_stream,
};
use raktar_messages::CapabilityReport;
use raktar_store::{CommandStatus as StoreCommandStatus, CommitRequest, TargetKind};

use super::commit::{apply_events, broadcast_live_events, convert_read_model_change, encode_event};
use super::provider_inputs::{
    ProviderStamp, log_provider_commit_error, log_provider_skipped, log_provider_store_error,
    log_provider_thread_mismatch, run_thread, stamp_provider_input,
};
use super::system::CommandContext;
use super::types::{CommandError, CommandTaskError, ProviderInputReply};
use crate::timestamp::ServerTime;

enum ConversationDecisionOutcome {
    Ready(ThreadConversationDecision),
    Refused,
    CommitFailed,
}

pub(super) async fn handle_conversation_opened(
    state: DecisionState,
    context: &CommandContext,
    thread_id: String,
    run_id: String,
    native_conversation_id: String,
    capability_report: Option<CapabilityReport>,
    allow_replace_existing: bool,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    let Some(stamp) = stamp_provider_input(context) else {
        return Ok((state, ProviderInputReply::CommitFailed));
    };
    let mut decision = match build_conversation_decision(
        &state,
        context,
        &stamp,
        &thread_id,
        run_id,
        native_conversation_id,
        allow_replace_existing,
    )
    .await
    {
        ConversationDecisionOutcome::Ready(decision) => decision,
        ConversationDecisionOutcome::Refused => return Ok((state, ProviderInputReply::Refused)),
        ConversationDecisionOutcome::CommitFailed => {
            return Ok((state, ProviderInputReply::CommitFailed));
        }
    };
    append_capabilities(&state, &mut decision, &stamp, &thread_id, capability_report);
    commit_thread_conversation(
        state,
        context,
        &stamp.command_id,
        &thread_id,
        &decision,
        &stamp.time,
    )
    .await
}

async fn build_conversation_decision(
    state: &DecisionState,
    context: &CommandContext,
    stamp: &ProviderStamp,
    thread_id: &str,
    run_id: String,
    native_conversation_id: String,
    allow_replace_existing: bool,
) -> ConversationDecisionOutcome {
    let Some(run_thread_id) = run_thread(state, &run_id) else {
        log_provider_skipped(THREAD_CONVERSATION_EVENT);
        return ConversationDecisionOutcome::Refused;
    };
    if run_thread_id != thread_id {
        log_provider_thread_mismatch(THREAD_CONVERSATION_EVENT);
        return ConversationDecisionOutcome::Refused;
    }
    let Some(replace_existing) =
        read_replace_existing(context, thread_id, allow_replace_existing).await
    else {
        return ConversationDecisionOutcome::CommitFailed;
    };
    let input = RecordThreadConversation {
        command_id: stamp.command_id.clone(),
        event_id: stamp.event_id.clone(),
        occurred_at: stamp.time.timestamp.clone(),
        thread_id: thread_id.to_string(),
        run_id,
        native_conversation_id,
        replace_existing,
    };
    match decide_record_thread_conversation(state, &input) {
        Ok(decision) => ConversationDecisionOutcome::Ready(decision),
        Err(_) => {
            log_provider_skipped(THREAD_CONVERSATION_EVENT);
            ConversationDecisionOutcome::Refused
        }
    }
}

async fn read_replace_existing(
    context: &CommandContext,
    thread_id: &str,
    allow_replace_existing: bool,
) -> Option<bool> {
    if !allow_replace_existing {
        return Some(false);
    }
    match context
        .store
        .read_model_row(THREAD_CONVERSATION_RECORD_KIND, thread_id)
        .await
    {
        Ok(row) => Some(row.is_some()),
        Err(error) => {
            log_provider_store_error(THREAD_CONVERSATION_EVENT, error.tag());
            None
        }
    }
}

fn append_capabilities(
    state: &DecisionState,
    decision: &mut ThreadConversationDecision,
    stamp: &ProviderStamp,
    thread_id: &str,
    capability_report: Option<CapabilityReport>,
) {
    let Some(capability_report) = capability_report else {
        return;
    };
    let after_conversation = match apply_events(state.clone(), &decision.events) {
        Ok(after) => after,
        Err(_) => {
            tracing::warn!(
                component = super::super::logging::COMPONENT,
                event = "conversation_capabilities_apply_failed",
                message = "conversation events could not be applied before capability check"
            );
            return;
        }
    };
    let cap_input = RecordThreadCapabilities {
        command_id: stamp.command_id.clone(),
        event_id: format!("{}:capabilities", stamp.event_id),
        occurred_at: stamp.time.timestamp.clone(),
        thread_id: thread_id.to_string(),
        capability_report,
    };
    match decide_record_thread_capabilities(&after_conversation, &cap_input) {
        Ok(cap_decision) => {
            decision.events.extend(cap_decision.events);
            decision
                .read_model_changes
                .extend(cap_decision.read_model_changes);
        }
        Err(_) => {
            tracing::warn!(
                component = super::super::logging::COMPONENT,
                event = "conversation_capabilities_decision_failed",
                message = "thread capabilities could not be appended to conversation open"
            );
        }
    }
}

async fn commit_thread_conversation(
    state: DecisionState,
    context: &CommandContext,
    command_id: &str,
    thread_id: &str,
    decision: &ThreadConversationDecision,
    time: &ServerTime,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    let commit = match build_thread_conversation_commit(command_id, thread_id, decision, time) {
        Ok(commit) => commit,
        Err(error) => {
            log_provider_commit_error(THREAD_CONVERSATION_EVENT, error.tag());
            return Ok((state, ProviderInputReply::Refused));
        }
    };
    let result = match context.store.commit(commit).await {
        Ok(result) => result,
        Err(error) => {
            log_provider_commit_error(THREAD_CONVERSATION_EVENT, error.tag());
            return Ok((state, ProviderInputReply::CommitFailed));
        }
    };
    if result.repeat {
        log_provider_skipped(THREAD_CONVERSATION_EVENT);
        return Ok((state, ProviderInputReply::Accepted));
    }
    let next = match apply_events(state, &decision.events) {
        Ok(next) => next,
        Err(error) => {
            return Err(CommandTaskError::StateApply {
                command_id: command_id.to_string(),
                error,
            });
        }
    };
    if let Err(error) = broadcast_live_events(
        context,
        TargetKind::Thread,
        result.outcome_sequence,
        &result,
        &decision.events,
        &decision.read_model_changes,
    ) {
        log_provider_commit_error(THREAD_CONVERSATION_EVENT, error.tag());
    }
    Ok((next, ProviderInputReply::Accepted))
}

fn build_thread_conversation_commit(
    command_id: &str,
    thread_id: &str,
    decision: &ThreadConversationDecision,
    time: &ServerTime,
) -> Result<CommitRequest, CommandError> {
    let events = decision
        .events
        .iter()
        .map(|event| encode_event(event, time.unix_seconds))
        .collect::<Result<Vec<_>, _>>()?;
    let read_model_changes = decision
        .read_model_changes
        .iter()
        .map(convert_read_model_change)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(CommitRequest {
        command_id: command_id.to_string(),
        target_kind: TargetKind::Thread,
        target: thread_id.to_string(),
        target_stream: thread_stream(thread_id),
        command_name: THREAD_CONVERSATION_EVENT.to_string(),
        accepted_at: time.unix_seconds,
        status: StoreCommandStatus::Accepted,
        error: None,
        reply_text: None,
        events,
        read_model_changes,
        queued_actions: Vec::new(),
    })
}
