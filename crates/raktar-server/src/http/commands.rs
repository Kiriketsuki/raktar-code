//! Command operation mapping for the HTTP command route.

use axum::response::Response;
use raktar_core::{KeyboardBindingRule, Reply};
use raktar_wire::{
    ErrorPayload, ErrorTag, KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE, SERVER_SETTINGS_SAVE,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::respond;
use super::session::SCOPE_SETTINGS_UPDATE;
use crate::command_task::CommandOutcome;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CommandOperation {
    SaveServerSettings {
        display_name: Option<String>,
    },
    SaveKeyboardBinding {
        binding: KeyboardBindingRule,
        replaced_binding: Option<KeyboardBindingRule>,
    },
    ResetKeyboardBinding {
        default_binding: KeyboardBindingRule,
        replaced_binding: KeyboardBindingRule,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CommandParseError {
    UnknownOperation,
    InvalidPayload,
}

#[derive(Deserialize)]
struct KeyboardBindingRulePayload {
    action: String,
    chord: String,
    #[serde(default)]
    condition: Option<String>,
}

impl KeyboardBindingRulePayload {
    fn into_rule(self) -> KeyboardBindingRule {
        KeyboardBindingRule {
            action: self.action,
            chord: self.chord,
            condition: self.condition,
        }
    }
}

#[derive(Deserialize)]
struct KeyboardBindingSavePayload {
    binding: KeyboardBindingRulePayload,
    #[serde(default)]
    replaced_binding: Option<KeyboardBindingRulePayload>,
}

#[derive(Deserialize)]
struct KeyboardBindingResetPayload {
    default_binding: KeyboardBindingRulePayload,
    replaced_binding: KeyboardBindingRulePayload,
}

/// Scope that one command operation requires.
pub(super) fn required_scope(name: &str) -> Option<&'static str> {
    match name {
        SERVER_SETTINGS_SAVE => Some(SCOPE_SETTINGS_UPDATE),
        KEYBOARD_BINDING_SAVE | KEYBOARD_BINDING_RESET => Some(SCOPE_SETTINGS_UPDATE),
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
        KEYBOARD_BINDING_SAVE => parse_keyboard_binding_save(payload),
        KEYBOARD_BINDING_RESET => parse_keyboard_binding_reset(payload),
        _ => Err(CommandParseError::UnknownOperation),
    }
}

fn parse_server_settings_save(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload
        .as_object()
        .ok_or(CommandParseError::InvalidPayload)?;
    let display_name = match object.get("display_name") {
        None => None,
        Some(Value::String(display_name)) => Some(display_name.clone()),
        Some(_) => return Err(CommandParseError::InvalidPayload),
    };
    Ok(CommandOperation::SaveServerSettings { display_name })
}

fn parse_keyboard_binding_save(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let parsed: KeyboardBindingSavePayload =
        serde_json::from_value(payload.clone()).map_err(|_| CommandParseError::InvalidPayload)?;
    Ok(CommandOperation::SaveKeyboardBinding {
        binding: parsed.binding.into_rule(),
        replaced_binding: parsed
            .replaced_binding
            .map(KeyboardBindingRulePayload::into_rule),
    })
}

fn parse_keyboard_binding_reset(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let parsed: KeyboardBindingResetPayload =
        serde_json::from_value(payload.clone()).map_err(|_| CommandParseError::InvalidPayload)?;
    Ok(CommandOperation::ResetKeyboardBinding {
        default_binding: parsed.default_binding.into_rule(),
        replaced_binding: parsed.replaced_binding.into_rule(),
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
            reply: Reply::ServerSettingsSaved { display_name },
            cursor,
        } => respond::reply_response(
            id,
            name,
            json!({"cursor": cursor, "settings": {"display_name": display_name}}),
        ),
        CommandOutcome::Accepted {
            reply: Reply::KeyboardBindingSaved { binding },
            cursor,
        } => respond::reply_response(
            id,
            name,
            json!({"cursor": cursor, "binding": binding_json(&binding)}),
        ),
        CommandOutcome::Accepted {
            reply: Reply::KeyboardBindingReset { binding },
            cursor,
        } => respond::reply_response(
            id,
            name,
            json!({"cursor": cursor, "binding": binding_json(&binding)}),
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

fn binding_json(binding: &KeyboardBindingRule) -> Value {
    let mut map = Map::new();
    map.insert("action".to_string(), Value::String(binding.action.clone()));
    map.insert("chord".to_string(), Value::String(binding.chord.clone()));
    if let Some(condition) = &binding.condition {
        map.insert("condition".to_string(), Value::String(condition.clone()));
    }
    Value::Object(map)
}

/// Build the conflict response for a command id owned by another target.
pub(super) fn conflict_response(id: Option<String>, name: &str) -> Response {
    respond::error_response(
        id,
        name,
        ErrorPayload::new(ErrorTag::Conflict, "command id belongs to another target"),
    )
}
