use raktar_core::{
    ActionQueue, QueuedAction, cancel_action, claim, enqueue, fail_unknown_kind, record_failure,
    record_success,
};
use tokio::sync::mpsc;

use crate::command_task::{CommandHandle, FollowUpOutcome};
use crate::logging::COMPONENT;
use crate::store_task::StoreHandle;

use super::actions::{
    find_action, follow_up_result, handle_rule_result, persist_action, send_follow_up_result,
};
use super::codec::decode_action;
use super::config::{FollowUpConfig, UNKNOWN_ACTION_KIND_ERROR};
use super::error::{FollowUpTaskError, queue_error_tag};
use super::system::FollowUpControl;

pub(super) async fn process_action(
    mut queue: ActionQueue,
    action: QueuedAction,
    store: &StoreHandle,
    command: &CommandHandle,
    config: &FollowUpConfig,
    now_ms: i64,
    control: &mut mpsc::UnboundedReceiver<FollowUpControl>,
) -> Result<ActionQueue, FollowUpTaskError> {
    if !config.executor.can_run(&action.kind) {
        return fail_unreadable(queue, &action.action_id, store, command, now_ms).await;
    }
    let (claimed_state, result) = claim(queue, &action.action_id, &config.owner_id, now_ms);
    handle_rule_result(result)?;
    let claimed = find_action(&claimed_state, &action.action_id)?;
    persist_action(store, &claimed).await?;
    queue = claimed_state;
    let mut execution = config.executor.execute(&claimed);
    let outcome = loop {
        tokio::select! {
            result = &mut execution => break result,
            message = control.recv() => {
                let Some(message) = message else { return Err(FollowUpTaskError::Closed); };
                let current = config.clock.now().map_err(FollowUpTaskError::Clock)?.unix_millis;
                let (next, cancelled) =
                    apply_control(queue, message, store, command, current).await?;
                queue = next;
                if cancelled.as_deref() == Some(claimed.action_id.as_str()) {
                    return Ok(queue);
                }
            }
        }
    };
    finish_claimed(
        queue,
        &claimed.action_id,
        &config.owner_id,
        outcome,
        config,
        store,
        command,
    )
    .await
}

async fn finish_claimed(
    queue: ActionQueue,
    action_id: &str,
    owner_id: &str,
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
            let (next, result) = record_success(queue, action_id, owner_id, finished_at);
            (next, result, FollowUpOutcome::Succeeded)
        }
        Err(error) => {
            let (next, result) = record_failure(queue, action_id, owner_id, &error, finished_at);
            (next, result, FollowUpOutcome::Failed(error))
        }
    };
    handle_rule_result(result)?;
    let stored = find_action(&next, action_id)?;
    persist_action(store, &stored).await?;
    send_follow_up_result(command, follow_up_result(&stored, follow_outcome)).await?;
    Ok(next)
}

async fn fail_unreadable(
    queue: ActionQueue,
    action_id: &str,
    store: &StoreHandle,
    command: &CommandHandle,
    now_ms: i64,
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

pub(super) async fn apply_control(
    queue: ActionQueue,
    message: FollowUpControl,
    store: &StoreHandle,
    command: &CommandHandle,
    now_ms: i64,
) -> Result<(ActionQueue, Option<String>), FollowUpTaskError> {
    match message {
        #[cfg(feature = "test-support")]
        FollowUpControl::Wake => Ok((queue, None)),
        FollowUpControl::CommittedActions { actions } => {
            let mut next = queue;
            for row in &actions {
                let action = decode_action(row)?;
                next = enqueue(next, action);
            }
            Ok((next, None))
        }
        FollowUpControl::Cancel { action_id, reason } => {
            let (next, result) = cancel_action(queue, &action_id, &reason, now_ms);
            match result {
                Ok(()) => {
                    let stored = find_action(&next, &action_id)?;
                    persist_action(store, &stored).await?;
                    send_follow_up_result(
                        command,
                        follow_up_result(&stored, FollowUpOutcome::Cancelled(reason)),
                    )
                    .await?;
                    Ok((next, Some(action_id)))
                }
                Err(error) => {
                    tracing::debug!(
                        component = COMPONENT,
                        event = "action_cancel_refused",
                        action_id = action_id.as_str(),
                        error_tag = queue_error_tag(&error),
                        message = "follow-up cancellation was refused"
                    );
                    Ok((next, None))
                }
            }
        }
    }
}
