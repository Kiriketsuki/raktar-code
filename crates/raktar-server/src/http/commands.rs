//! Command operation mapping for the HTTP command route.

mod parse;
mod reply;

use axum::response::Response;
use raktar_wire::{ErrorPayload, ErrorTag};

use super::respond;

pub(super) use parse::{
    CommandOperation, CreateThreadOperation, EditQueuedMessageOperation, EnvironmentOperation,
    RunOrProviderOperation, SendMessageOperation, ThreadOperation, parse_operation,
    required_scopes,
};
pub(super) use reply::{
    check_request_records_response, outcome_response, run_command_response, settings_save_response,
    thread_create_response,
};

/// Build the conflict response for a command id owned by another target.
pub(super) fn conflict_response(id: Option<String>, name: &str) -> Response {
    respond::error_response(
        id,
        name,
        ErrorPayload::new(ErrorTag::Conflict, "command id belongs to another target"),
    )
}
