use raktar_core::{
    ActionQueue, CoreError, DecisionState, QueuedAction, TurnStartFailed, decide_turn_start_failed,
    decode_start_turn_ids, enqueue, thread_stream,
};
use raktar_messages::FailureItem;
use raktar_store::{CommandStatus, CommitRequest, TargetKind};

use super::action_records::records_from_requests;
use super::commit::{apply_events, convert_read_model_change, encode_event};
use super::types::CommandSystemError;
use crate::follow_up_task::{FollowUpConfig, decode_action};

const TURN_START_FAILED_COMMAND_NAME: &str = "turn.start.failed";
const START_ABANDONED_TAG: &str = "server-restart";
const START_ABANDONED_MESSAGE: &str = "The server restarted before the turn started.";

pub(super) fn clear_begun_starts(
    store: &mut raktar_store::Store,
    mut state: DecisionState,
    mut queue: ActionQueue,
    begun_starts: Vec<QueuedAction>,
    config: &FollowUpConfig,
) -> Result<(DecisionState, ActionQueue), CommandSystemError> {
    let time = config.clock.now().map_err(CommandSystemError::Clock)?;
    for action in begun_starts {
        let Some((next_state, next_queue)) = clear_one(store, &state, &queue, &action, &time)?
        else {
            continue;
        };
        state = next_state;
        queue = next_queue;
    }
    let state = super::startup_approvals::expire_pending_requests(store, state, config)?;
    Ok((state, queue))
}

fn clear_one(
    store: &mut raktar_store::Store,
    state: &DecisionState,
    queue: &ActionQueue,
    action: &QueuedAction,
    time: &crate::timestamp::ServerTime,
) -> Result<Option<(DecisionState, ActionQueue)>, CommandSystemError> {
    let Ok(ids) = decode_start_turn_ids(&action.request_body) else {
        log_start_clear_skipped("start-ids-invalid");
        return Ok(None);
    };
    let command_id = uuid::Uuid::new_v4().to_string();
    let input = TurnStartFailed {
        command_id: command_id.clone(),
        event_id: uuid::Uuid::new_v4().to_string(),
        occurred_at: time.timestamp.clone(),
        run_id: ids.run_id.clone(),
        attempt_id: ids.attempt_id.clone(),
        error: FailureItem {
            tag: START_ABANDONED_TAG.to_string(),
            code: None,
            message: START_ABANDONED_MESSAGE.to_string(),
        },
    };
    let decision = match decide_turn_start_failed(state, &input) {
        Ok(decision) => decision,
        Err(error) => {
            log_start_clear_core_error(&error);
            return Ok(None);
        }
    };
    let commit = build_commit(&decision, &ids.thread_id, &command_id, time)?;
    let result = store.commit(commit).map_err(CommandSystemError::Store)?;
    let next_state =
        apply_events(state.clone(), &decision.events).map_err(CommandSystemError::Replay)?;
    let mut next_queue = queue.clone();
    for row in &result.queued_actions {
        let action = decode_action(row).map_err(CommandSystemError::FollowUp)?;
        next_queue = enqueue(next_queue, action);
    }
    Ok(Some((next_state, next_queue)))
}

fn build_commit(
    decision: &raktar_core::RunDecision,
    thread_id: &str,
    command_id: &str,
    time: &crate::timestamp::ServerTime,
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
    let queued_actions = records_from_requests(&decision.queued_actions, time.unix_millis)
        .map_err(CommandSystemError::Command)?;
    Ok(CommitRequest {
        command_id: command_id.to_string(),
        target_kind: TargetKind::Thread,
        target: thread_id.to_string(),
        target_stream: thread_stream(thread_id),
        command_name: TURN_START_FAILED_COMMAND_NAME.to_string(),
        accepted_at: time.unix_seconds,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events,
        read_model_changes,
        queued_actions,
    })
}

fn log_start_clear_skipped(reason: &str) {
    tracing::warn!(
        component = crate::logging::COMPONENT,
        event = "startup_start_clear_skipped",
        reason = reason,
        message = "a begun start action could not be cleared"
    );
}

fn log_start_clear_core_error(error: &CoreError) {
    let reason = match error {
        CoreError::Run(raktar_core::RunError::InvalidRunState { .. }) => "run-not-starting",
        CoreError::Run(raktar_core::RunError::RunNotFound) => "run-missing",
        CoreError::Run(raktar_core::RunError::AttemptNotFound) => "attempt-missing",
        CoreError::Run(raktar_core::RunError::AttemptNotActive) => "attempt-not-active",
        _ => "core-rule",
    };
    tracing::warn!(
        component = crate::logging::COMPONENT,
        event = "startup_start_clear_failed",
        reason = reason,
        message = "a begun start action could not be cleared"
    );
}
