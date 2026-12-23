//! Startup expiry of approval requests left pending by an unwatched stop.

use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ApprovalRequestEndReason, ApprovalRequestEnded, DecisionState,
    approval_request_row_id, decide_approval_request_ended, read_activity_item_record,
    thread_stream,
};
use raktar_messages::{ActivityItemRecord, ApprovalRequestOutcome};
use raktar_store::{CommandStatus, CommitRequest, Store, TargetKind};

use super::commit::{apply_events, convert_read_model_change, encode_event};
use super::types::CommandSystemError;
use crate::follow_up_task::FollowUpConfig;
use crate::timestamp::ServerTime;

const EXPIRED_COMMAND_NAME: &str = "approval.request.expired";

pub(super) fn expire_pending_requests(
    store: &mut Store,
    state: DecisionState,
    config: &FollowUpConfig,
) -> Result<DecisionState, CommandSystemError> {
    let threads = state.pending_approval_threads();
    if threads.is_empty() {
        return Ok(state);
    }
    let time = config.clock.now().map_err(CommandSystemError::Clock)?;
    let mut current = state;
    for thread_id in threads {
        let requests = current.pending_request_ids(&thread_id);
        for request_id in requests {
            current = expire_one(store, current, &thread_id, &request_id, &time)?;
        }
    }
    Ok(current)
}

fn expire_one(
    store: &mut Store,
    state: DecisionState,
    thread_id: &str,
    request_id: &str,
    time: &ServerTime,
) -> Result<DecisionState, CommandSystemError> {
    let previous_row = load_request_row(store, request_id)?;
    let command_id = uuid::Uuid::new_v4().to_string();
    let input = ApprovalRequestEnded {
        command_id: command_id.clone(),
        event_id: uuid::Uuid::new_v4().to_string(),
        occurred_at: time.timestamp.clone(),
        thread_id: thread_id.to_string(),
        request_id: request_id.to_string(),
        outcome: ApprovalRequestOutcome::Expired,
        reason: Some(ApprovalRequestEndReason::StartAfterCrash),
        previous_row,
    };
    let decision =
        decide_approval_request_ended(&state, &input).map_err(CommandSystemError::Replay)?;
    let commit = build_commit(&decision, thread_id, &command_id, time)?;
    store.commit(commit).map_err(CommandSystemError::Store)?;
    apply_events(state, &decision.events).map_err(CommandSystemError::Replay)
}

fn load_request_row(
    store: &Store,
    request_id: &str,
) -> Result<Option<ActivityItemRecord>, CommandSystemError> {
    let row_id = approval_request_row_id(request_id);
    let Some(text) = store
        .read_model_row(ACTIVITY_ITEM_RECORD_KIND, &row_id)
        .map_err(CommandSystemError::Store)?
    else {
        return Ok(None);
    };
    read_activity_item_record(&text)
        .map(Some)
        .map_err(CommandSystemError::Replay)
}

fn build_commit(
    decision: &raktar_core::RunDecision,
    thread_id: &str,
    command_id: &str,
    time: &ServerTime,
) -> Result<CommitRequest, CommandSystemError> {
    let mut events = Vec::with_capacity(decision.events.len());
    for event in &decision.events {
        events.push(encode_event(event, time.unix_seconds).map_err(CommandSystemError::Command)?);
    }
    let read_model_changes = decision
        .read_model_changes
        .iter()
        .map(convert_read_model_change)
        .collect::<Result<Vec<_>, _>>()
        .map_err(CommandSystemError::Command)?;
    Ok(CommitRequest {
        command_id: command_id.to_string(),
        target_kind: TargetKind::Thread,
        target: thread_id.to_string(),
        target_stream: thread_stream(thread_id),
        command_name: EXPIRED_COMMAND_NAME.to_string(),
        accepted_at: time.unix_seconds,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events,
        read_model_changes,
        queued_actions: Vec::new(),
    })
}
