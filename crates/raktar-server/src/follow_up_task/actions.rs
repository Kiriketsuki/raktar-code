use raktar_core::{ActionQueue, ActionQueueError, QueuedAction};

use crate::command_task::{CommandHandle, FollowUpOutcome, FollowUpResult};
use crate::store_task::StoreHandle;

use super::codec::encode_action;
use super::error::FollowUpTaskError;

pub(super) fn find_action(
    queue: &ActionQueue,
    action_id: &str,
) -> Result<QueuedAction, FollowUpTaskError> {
    queue
        .action(action_id)
        .cloned()
        .ok_or(FollowUpTaskError::CorruptRow)
}

pub(super) fn handle_rule_result(
    result: Result<(), ActionQueueError>,
) -> Result<(), FollowUpTaskError> {
    result.map_err(FollowUpTaskError::Queue)
}

pub(super) async fn persist_action(
    store: &StoreHandle,
    action: &QueuedAction,
) -> Result<(), FollowUpTaskError> {
    let record = encode_action(action)?;
    store
        .save_action(record)
        .await
        .map_err(FollowUpTaskError::Store)
}

pub(super) async fn send_follow_up_result(
    command: &CommandHandle,
    result: FollowUpResult,
) -> Result<(), FollowUpTaskError> {
    command
        .submit_follow_up_result(result)
        .await
        .map_err(FollowUpTaskError::Command)
}

pub(super) fn follow_up_result(action: &QueuedAction, outcome: FollowUpOutcome) -> FollowUpResult {
    FollowUpResult {
        action_id: action.action_id.clone(),
        thread_id: action.thread_id.clone(),
        kind: action.kind.clone(),
        outcome,
    }
}
