use raktar_messages::{
    ActionRequest, ActionStatus as MessageStatus, MessageError, VALUE_VERSION, write,
};
use raktar_store::{ActionRecord, ActionStatus};

use super::types::CommandError;

pub(super) fn records_from_requests(
    requests: &[ActionRequest],
    created_at_ms: i64,
) -> Result<Vec<ActionRecord>, CommandError> {
    let mut records = Vec::with_capacity(requests.len());
    for request in requests {
        records.push(record_from_request(request, created_at_ms)?);
    }
    Ok(records)
}

fn record_from_request(
    request: &ActionRequest,
    created_at_ms: i64,
) -> Result<ActionRecord, CommandError> {
    let request_body = write(&request.request_body, VALUE_VERSION)
        .map_err(|error| CommandError::Encode(MessageError::Write(error)))?;
    let attempt_count =
        i64::try_from(request.attempt_count).map_err(|_| CommandError::NumberRange)?;
    Ok(ActionRecord {
        action_id: request.action_id.clone(),
        command_id: request.command_id.clone(),
        thread_id: request.thread_id.clone(),
        kind: request.kind.clone(),
        request_body,
        status: store_status(&request.status),
        attempt_count,
        available_at: created_at_ms,
        owner: request.owner.clone(),
        created_at: created_at_ms,
        updated_at: created_at_ms,
        completed_at: None,
        last_error: request.last_error.clone(),
    })
}

fn store_status(status: &MessageStatus) -> ActionStatus {
    match status {
        MessageStatus::Pending => ActionStatus::Pending,
        MessageStatus::Running => ActionStatus::Running,
        MessageStatus::Succeeded => ActionStatus::Succeeded,
        MessageStatus::Failed => ActionStatus::Failed,
        MessageStatus::Cancelled => ActionStatus::Cancelled,
    }
}
