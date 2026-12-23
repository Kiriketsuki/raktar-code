//! Command operation mapping for the HTTP command route.

use axum::response::Response;
use raktar_core::Reply;
use raktar_core::binding_rules::{BINDING_LIST_FULL_REASON, BindingProblem, BindingRule};
use raktar_wire::{
    ErrorPayload, ErrorTag, KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE, PAYLOAD_FIELD_ACTION,
    PAYLOAD_FIELD_BINDING, PAYLOAD_FIELD_CHORD, PAYLOAD_FIELD_CONDITION,
    PAYLOAD_FIELD_DEFAULT_BINDING, PAYLOAD_FIELD_DISPLAY_NAME, PAYLOAD_FIELD_REPLACED_BINDING,
    SERVER_SETTINGS_RESET, SERVER_SETTINGS_SAVE, SETTINGS_FILE_NOT_REJECTED,
    SETTINGS_FILE_REJECTED,
};
use serde_json::{Map, Value, json};

use super::respond;
use super::session::{SCOPE_PROVIDERS_CONFIGURE, SCOPE_SETTINGS_UPDATE};
use crate::command_task::{CommandOutcome, Rejection};

const SETTINGS_UPDATE_SCOPES: &[&str] = &[SCOPE_SETTINGS_UPDATE];
const SETTINGS_RESET_SCOPES: &[&str] = &[SCOPE_SETTINGS_UPDATE, SCOPE_PROVIDERS_CONFIGURE];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CommandOperation {
    SaveServerSettings {
        display_name: Option<String>,
    },
    ResetServerSettings,
    SaveKeyboardBinding {
        binding: BindingRule,
        replaced_binding: Option<BindingRule>,
    },
    ResetKeyboardBinding {
        default_binding: BindingRule,
        replaced_binding: BindingRule,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CommandParseError {
    UnknownOperation,
    InvalidPayload,
}

/// Scopes that one command operation requires, in check order.
pub(super) fn required_scopes(name: &str) -> Option<&'static [&'static str]> {
    match name {
        SERVER_SETTINGS_SAVE | KEYBOARD_BINDING_SAVE | KEYBOARD_BINDING_RESET => {
            Some(SETTINGS_UPDATE_SCOPES)
        }
        SERVER_SETTINGS_RESET => Some(SETTINGS_RESET_SCOPES),
        _ => None,
    }
}

/// Check the operation payload at the HTTP boundary.
pub(super) fn parse_operation(
    name: &str,
    payload: &Value,
) -> Result<CommandOperation, CommandParseError> {
    match name {
        SERVER_SETTINGS_SAVE => parse_server_settings_save(payload),
        SERVER_SETTINGS_RESET => parse_server_settings_reset(payload),
        KEYBOARD_BINDING_SAVE => parse_keyboard_binding_save(payload),
        KEYBOARD_BINDING_RESET => parse_keyboard_binding_reset(payload),
        _ => Err(CommandParseError::UnknownOperation),
    }
}

fn parse_server_settings_reset(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    payload_object(payload)?;
    Ok(CommandOperation::ResetServerSettings)
}

fn parse_server_settings_save(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    let display_name = match object.get(PAYLOAD_FIELD_DISPLAY_NAME) {
        None => None,
        Some(Value::String(display_name)) => Some(display_name.clone()),
        Some(_) => return Err(CommandParseError::InvalidPayload),
    };
    Ok(CommandOperation::SaveServerSettings { display_name })
}

fn parse_keyboard_binding_save(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    let binding_field = object
        .get(PAYLOAD_FIELD_BINDING)
        .ok_or(CommandParseError::InvalidPayload)?;
    let binding = parse_binding_rule(binding_field)?;
    let replaced_binding = optional_binding_rule(object, PAYLOAD_FIELD_REPLACED_BINDING)?;
    Ok(CommandOperation::SaveKeyboardBinding {
        binding,
        replaced_binding,
    })
}

fn parse_keyboard_binding_reset(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    let default_field = object
        .get(PAYLOAD_FIELD_DEFAULT_BINDING)
        .ok_or(CommandParseError::InvalidPayload)?;
    let replaced_field = object
        .get(PAYLOAD_FIELD_REPLACED_BINDING)
        .ok_or(CommandParseError::InvalidPayload)?;
    Ok(CommandOperation::ResetKeyboardBinding {
        default_binding: parse_binding_rule(default_field)?,
        replaced_binding: parse_binding_rule(replaced_field)?,
    })
}

fn payload_object(payload: &Value) -> Result<&Map<String, Value>, CommandParseError> {
    payload.as_object().ok_or(CommandParseError::InvalidPayload)
}

fn parse_binding_rule(value: &Value) -> Result<BindingRule, CommandParseError> {
    let object = payload_object(value)?;
    Ok(BindingRule {
        action: required_string(object, PAYLOAD_FIELD_ACTION)?,
        chord: required_string(object, PAYLOAD_FIELD_CHORD)?,
        condition: optional_string(object, PAYLOAD_FIELD_CONDITION)?,
    })
}

fn optional_binding_rule(
    object: &Map<String, Value>,
    name: &str,
) -> Result<Option<BindingRule>, CommandParseError> {
    match object.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => parse_binding_rule(value).map(Some),
    }
}

fn required_string(object: &Map<String, Value>, name: &str) -> Result<String, CommandParseError> {
    match object.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(CommandParseError::InvalidPayload),
    }
}

fn optional_string(
    object: &Map<String, Value>,
    name: &str,
) -> Result<Option<String>, CommandParseError> {
    match object.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(CommandParseError::InvalidPayload),
    }
}

/// Build the reply or rejection response for one command outcome.
pub(super) fn outcome_response(
    id: Option<String>,
    name: &str,
    outcome: CommandOutcome,
) -> Response {
    match outcome {
        CommandOutcome::Accepted { reply, cursor } => accepted_response(id, name, *reply, cursor),
        CommandOutcome::Rejected { rejection, .. } => rejected_response(id, name, rejection),
    }
}

fn accepted_response(id: Option<String>, name: &str, reply: Reply, cursor: i64) -> Response {
    match reply {
        Reply::ServerSettingsSaved { display_name } => respond::reply_response(
            id,
            name,
            json!({"cursor": cursor, "settings": {"display_name": display_name}}),
        ),
        Reply::BindingRuleSaved {
            effective,
            problems,
        }
        | Reply::BindingRuleReset {
            effective,
            problems,
        } => {
            let payload = json!({
                "cursor": cursor,
                "effective": effective.iter().map(rule_json).collect::<Vec<_>>(),
                "problems": problems.iter().map(problem_json).collect::<Vec<_>>(),
            });
            respond::reply_response(id, name, payload)
        }
        // Spec 07: the project create HTTP route arrives in its own issue.
        Reply::ProjectCreated { .. } => respond::internal_error_response(id, name),
        Reply::ThreadCreated { .. }
        | Reply::ThreadRenamed
        | Reply::ThreadDeleted
        | Reply::ThreadRetired => respond::internal_error_response(id, name),
    }
}

fn rejected_response(id: Option<String>, name: &str, rejection: Rejection) -> Response {
    if rejection.tag == BINDING_LIST_FULL_REASON {
        return respond::conflict_with_reason(
            id,
            name,
            BINDING_LIST_FULL_REASON,
            &rejection.message,
        );
    }
    if rejection.tag == SETTINGS_FILE_REJECTED {
        return respond::conflict_with_reason(id, name, SETTINGS_FILE_REJECTED, &rejection.message);
    }
    if rejection.tag == SETTINGS_FILE_NOT_REJECTED {
        return respond::conflict_with_reason(
            id,
            name,
            SETTINGS_FILE_NOT_REJECTED,
            &rejection.message,
        );
    }
    let mut details = Map::new();
    details.insert("reason".to_string(), Value::String(rejection.tag));
    let payload =
        ErrorPayload::new(ErrorTag::InvalidRequest, rejection.message).with_details(details);
    respond::error_response(id, name, payload)
}

fn rule_json(binding: &BindingRule) -> Value {
    let mut map = Map::new();
    map.insert(
        PAYLOAD_FIELD_ACTION.to_string(),
        Value::String(binding.action.clone()),
    );
    map.insert(
        PAYLOAD_FIELD_CHORD.to_string(),
        Value::String(binding.chord.clone()),
    );
    if let Some(condition) = &binding.condition {
        map.insert(
            PAYLOAD_FIELD_CONDITION.to_string(),
            Value::String(condition.clone()),
        );
    }
    Value::Object(map)
}

fn problem_json(problem: &BindingProblem) -> Value {
    json!({
        "kind": problem.kind.as_str(),
        "place": problem.place,
        "message": problem.message.as_str(),
    })
}

/// Build the conflict response for a command id owned by another target.
pub(super) fn conflict_response(id: Option<String>, name: &str) -> Response {
    respond::error_response(
        id,
        name,
        ErrorPayload::new(ErrorTag::Conflict, "command id belongs to another target"),
    )
}
