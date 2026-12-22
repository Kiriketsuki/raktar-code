//! Command operation mapping for the HTTP command route.

use axum::response::Response;
use raktar_core::Reply;
use raktar_wire::{ErrorPayload, ErrorTag};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::respond;
use super::session::SCOPE_SETTINGS_UPDATE;
use crate::command_task::{CommandOutcome, SET_DISPLAY_NAME_COMMAND_NAME};

/// Constant operation name of set display name.
pub const SET_DISPLAY_NAME_OPERATION: &str = SET_DISPLAY_NAME_COMMAND_NAME;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CommandOperation {
    SetDisplayName { display_name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CommandParseError {
    UnknownOperation,
    InvalidPayload,
}

#[derive(Deserialize)]
struct SetDisplayNamePayload {
    display_name: String,
}

/// Scope that one command operation requires.
pub(super) fn required_scope(name: &str) -> Option<&'static str> {
    match name {
        SET_DISPLAY_NAME_OPERATION => Some(SCOPE_SETTINGS_UPDATE),
        _ => None,
    }
}

/// Check the operation payload at the HTTP boundary.
pub(super) fn parse_operation(
    name: &str,
    payload: &Value,
) -> Result<CommandOperation, CommandParseError> {
    match name {
        SET_DISPLAY_NAME_OPERATION => parse_set_display_name(payload),
        _ => Err(CommandParseError::UnknownOperation),
    }
}

fn parse_set_display_name(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let parsed: SetDisplayNamePayload =
        serde_json::from_value(payload.clone()).map_err(|_| CommandParseError::InvalidPayload)?;
    Ok(CommandOperation::SetDisplayName {
        display_name: parsed.display_name,
    })
}

/// Build the reply or rejection response for one command outcome.
pub(super) fn outcome_response(
    id: Option<String>,
    name: &str,
    outcome: CommandOutcome,
) -> Response {
    match outcome {
        CommandOutcome::Accepted {
            reply: Reply::DisplayNameSet { display_name },
            cursor,
        } => respond::reply_response(
            id,
            name,
            json!({"cursor": cursor, "display_name": display_name}),
        ),
        CommandOutcome::Rejected { rejection, .. } => {
            let mut details = Map::new();
            details.insert("reason".to_string(), Value::String(rejection.tag));
            let payload = ErrorPayload::new(ErrorTag::InvalidRequest, rejection.message)
                .with_details(details);
            respond::error_response(id, name, payload)
        }
    }
}

/// Build the conflict response for a command id owned by another target.
pub(super) fn conflict_response(id: Option<String>, name: &str) -> Response {
    respond::error_response(
        id,
        name,
        ErrorPayload::new(ErrorTag::Conflict, "command id belongs to another target"),
    )
}
