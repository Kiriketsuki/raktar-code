use raktar_core::{
    ActionQueue, QueuedAction, cancel_action, claim, enqueue, fail_unknown_kind, record_failure,
    record_success,
};

use crate::command_task::{CommandHandle, FollowUpOutcome};
use crate::logging::COMPONENT;
use crate::store_task::StoreHandle;

use super::actions::{
    find_action, follow_up_result, handle_rule_result, persist_action, send_follow_up_result,
};
use super::codec::decode_action;
use super::config::{FollowUpConfig, UNKNOWN_ACTION_KIND_ERROR};
use super::error::{FollowUpTaskError, queue_error_tag};

pub(super) async fn claim_for_run(
    queue: ActionQueue,
    action_id: &str,
    config: &FollowUpConfig,
    now_ms: i64,
    store: &StoreHandle,
) -> Result<(ActionQueue, QueuedAction), FollowUpTaskError> {
    let (claimed_state, result) = claim(queue, action_id, &config.owner_id, now_ms);
    handle_rule_result(result)?;
    let claimed = find_action(&claimed_state, action_id)?;
    persist_action(store, &claimed).await?;
    Ok((claimed_state, claimed))
}

pub(super) async fn finish_running(
    queue: ActionQueue,
    action_id: &str,
    outcome: Result<(), String>,
    config: &FollowUpConfig,
    store: &StoreHandle,
    command: &CommandHandle,
) -> Result<ActionQueue, FollowUpTaskError> {
    let finished_at = config
        .clock
        .now()
        .map_err(FollowUpTaskError::Clock)?
        .unix_millis;
    let (next, result, follow_outcome) = match outcome {
        Ok(()) => {
            let (next, result) = record_success(queue, action_id, &config.owner_id, finished_at);
            (next, result, FollowUpOutcome::Succeeded)
        }
        Err(error) => {
            let (next, result) =
                record_failure(queue, action_id, &config.owner_id, &error, finished_at);
            (next, result, FollowUpOutcome::Failed(error))
        }
    };
    handle_rule_result(result)?;
    let stored = find_action(&next, action_id)?;
    persist_action(store, &stored).await?;
    send_follow_up_result(command, follow_up_result(&stored, follow_outcome)).await?;
    Ok(next)
}

pub(super) async fn fail_unreadable_action(
    queue: ActionQueue,
    action_id: &str,
    now_ms: i64,
    store: &StoreHandle,
    command: &CommandHandle,
) -> Result<ActionQueue, FollowUpTaskError> {
    let error = UNKNOWN_ACTION_KIND_ERROR.to_string();
    let (next, result) = fail_unknown_kind(queue, action_id, &error, now_ms);
    handle_rule_result(result)?;
    let stored = find_action(&next, action_id)?;
    persist_action(store, &stored).await?;
    send_follow_up_result(
        command,
        follow_up_result(&stored, FollowUpOutcome::Unreadable(error)),
    )
    .await?;
    Ok(next)
}

pub(super) async fn cancel_queued_action(
    queue: ActionQueue,
    action_id: &str,
    reason: &str,
    now_ms: i64,
    store: &StoreHandle,
    command: &CommandHandle,
) -> Result<(ActionQueue, bool), FollowUpTaskError> {
    let (next, result) = cancel_action(queue, action_id, reason, now_ms);
    match result {
        Ok(()) => {
            let stored = find_action(&next, action_id)?;
            persist_action(store, &stored).await?;
            send_follow_up_result(
                command,
                follow_up_result(&stored, FollowUpOutcome::Cancelled(reason.to_string())),
            )
            .await?;
            Ok((next, true))
        }
        Err(error) => {
            tracing::debug!(
                component = COMPONENT,
                event = "action_cancel_refused",
                action_id = action_id,
                error_tag = queue_error_tag(&error),
                message = "follow-up cancellation was refused"
            );
            Ok((next, false))
        }
    }
}

pub(super) fn enqueue_actions(
    queue: ActionQueue,
    actions: &[raktar_store::ActionRecord],
) -> Result<ActionQueue, FollowUpTaskError> {
    let mut next = queue;
    for row in actions {
        let action = decode_action(row)?;
        next = enqueue(next, action);
    }
    Ok(next)
}
