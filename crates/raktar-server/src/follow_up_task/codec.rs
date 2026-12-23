use raktar_core::{
    ActionQueue, QueueKinds, QueuedAction, START_TURN_ACTION_KIND, startup_recovery,
};
use raktar_messages::{MessageError, VALUE_VERSION, read, write};
use raktar_store::{ActionRecord, ActionStatus as StoreActionStatus, Store};

use crate::store_task::StoreTaskError;

use super::error::FollowUpTaskError;

pub(crate) struct PreparedQueue {
    pub(crate) queue: ActionQueue,
    pub(crate) begun_starts: Vec<QueuedAction>,
}

pub(crate) fn prepare_queue(
    store: &mut Store,
    kinds: &QueueKinds,
    now_ms: i64,
) -> Result<PreparedQueue, FollowUpTaskError> {
    let rows = store
        .actions()
        .map_err(|error| FollowUpTaskError::Store(StoreTaskError::Store(error)))?;
    let mut actions = Vec::with_capacity(rows.len());
    for row in &rows {
        actions.push(decode_action(row)?);
    }
    let queue = startup_recovery(ActionQueue::with_actions(kinds.clone(), actions), now_ms);
    for action in queue.actions() {
        save_if_changed(store, &rows, action)?;
    }
    let begun_starts = queue
        .actions()
        .iter()
        .filter(|action| {
            action.kind == START_TURN_ACTION_KIND
                && action.status == raktar_messages::ActionStatus::Cancelled
                && rows.iter().any(|row| {
                    row.action_id == action.action_id && row.status == StoreActionStatus::Running
                })
        })
        .cloned()
        .collect();
    Ok(PreparedQueue {
        queue,
        begun_starts,
    })
}

fn save_if_changed(
    store: &mut Store,
    rows: &[ActionRecord],
    action: &QueuedAction,
) -> Result<(), FollowUpTaskError> {
    let Some(previous) = rows.iter().find(|row| row.action_id == action.action_id) else {
        return Ok(());
    };
    let next = encode_action(action)?;
    if next != *previous {
        store
            .save_action(&next)
            .map_err(|error| FollowUpTaskError::Store(StoreTaskError::Store(error)))?;
    }
    Ok(())
}

pub(crate) fn decode_action(row: &ActionRecord) -> Result<QueuedAction, FollowUpTaskError> {
    let decoded = read(&row.request_body)
        .map_err(|error| FollowUpTaskError::Message(MessageError::Read(error)))?;
    if decoded.value_version != VALUE_VERSION {
        return Err(FollowUpTaskError::Message(
            MessageError::UnsupportedValueVersion {
                found: decoded.value_version,
                expected: VALUE_VERSION,
            },
        ));
    }
    Ok(QueuedAction {
        action_id: row.action_id.clone(),
        command_id: row.command_id.clone(),
        thread_id: row.thread_id.clone(),
        kind: row.kind.clone(),
        request_body: decoded.value,
        status: to_message_status(row.status),
        attempt_count: u64::try_from(row.attempt_count)
            .map_err(|_| FollowUpTaskError::CorruptRow)?,
        available_at_ms: row.available_at,
        owner: row.owner.clone(),
        created_at_ms: row.created_at,
        updated_at_ms: row.updated_at,
        completed_at_ms: row.completed_at,
        last_error: row.last_error.clone(),
    })
}

pub(super) fn encode_action(action: &QueuedAction) -> Result<ActionRecord, FollowUpTaskError> {
    let request_body = write(&action.request_body, VALUE_VERSION)
        .map_err(|error| FollowUpTaskError::Message(MessageError::Write(error)))?;
    let attempt_count =
        i64::try_from(action.attempt_count).map_err(|_| FollowUpTaskError::CorruptRow)?;
    Ok(ActionRecord {
        action_id: action.action_id.clone(),
        command_id: action.command_id.clone(),
        thread_id: action.thread_id.clone(),
        kind: action.kind.clone(),
        request_body,
        status: to_store_status(action.status),
        attempt_count,
        available_at: action.available_at_ms,
        owner: action.owner.clone(),
        created_at: action.created_at_ms,
        updated_at: action.updated_at_ms,
        completed_at: action.completed_at_ms,
        last_error: action.last_error.clone(),
    })
}

fn to_message_status(status: StoreActionStatus) -> raktar_messages::ActionStatus {
    match status {
        StoreActionStatus::Pending => raktar_messages::ActionStatus::Pending,
        StoreActionStatus::Running => raktar_messages::ActionStatus::Running,
        StoreActionStatus::Succeeded => raktar_messages::ActionStatus::Succeeded,
        StoreActionStatus::Failed => raktar_messages::ActionStatus::Failed,
        StoreActionStatus::Cancelled => raktar_messages::ActionStatus::Cancelled,
    }
}

fn to_store_status(status: raktar_messages::ActionStatus) -> StoreActionStatus {
    match status {
        raktar_messages::ActionStatus::Pending => StoreActionStatus::Pending,
        raktar_messages::ActionStatus::Running => StoreActionStatus::Running,
        raktar_messages::ActionStatus::Succeeded => StoreActionStatus::Succeeded,
        raktar_messages::ActionStatus::Failed => StoreActionStatus::Failed,
        raktar_messages::ActionStatus::Cancelled => StoreActionStatus::Cancelled,
    }
}
