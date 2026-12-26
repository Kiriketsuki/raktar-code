//! Client calls for server settings and keyboard bindings.

use raktar_wire::{
    KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE, PAYLOAD_FIELD_BINDING,
    PAYLOAD_FIELD_DEFAULT_BINDING, PAYLOAD_FIELD_DISPLAY_NAME, PAYLOAD_FIELD_REPLACED_BINDING,
    SERVER_SETTINGS_RESET, SERVER_SETTINGS_SAVE, SessionToken,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::connection::ConnectionClient;
use crate::error::ClientError;
use crate::http::HttpClient;

const BAD_BINDING_RULE: &str = "the binding rule could not be encoded";
const BAD_BINDING_REPLY: &str = "the keyboard binding reply is not valid";
pub(crate) const BAD_RESET_REPLY: &str = "the server settings reset reply is not valid";

/// One rejected settings file problem reported by the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsFileProblem {
    pub kind: String,
    pub message: String,
}

/// The server settings view in a reset reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerSettingsView {
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<SettingsFileProblem>,
}

/// Reply of the server settings reset command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerSettingsResetReply {
    pub cursor: i64,
    pub settings: ServerSettingsView,
}

/// One keyboard binding rule as sent in a command payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindingRule {
    pub action: String,
    pub chord: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

/// One unreadable keyboard binding rule problem in a reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindingProblem {
    pub kind: String,
    pub place: usize,
    pub message: String,
}

/// The effective keyboard bindings and problems in a save or reset reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindingReply {
    pub cursor: i64,
    pub effective: Vec<BindingRule>,
    pub problems: Vec<BindingProblem>,
}

impl HttpClient {
    pub async fn save_server_settings(
        &self,
        session_token: &SessionToken,
        command_id: &str,
        display_name: Option<&str>,
    ) -> Result<Value, ClientError> {
        let mut payload = Map::new();
        if let Some(display_name) = display_name {
            payload.insert(
                PAYLOAD_FIELD_DISPLAY_NAME.to_string(),
                Value::String(display_name.to_string()),
            );
        }
        self.send_command(
            session_token,
            command_id,
            SERVER_SETTINGS_SAVE,
            Value::Object(payload),
        )
        .await
    }

    pub async fn reset_server_settings(
        &self,
        session_token: &SessionToken,
        command_id: &str,
    ) -> Result<ServerSettingsResetReply, ClientError> {
        let reply = self
            .send_command(
                session_token,
                command_id,
                SERVER_SETTINGS_RESET,
                Value::Object(Map::new()),
            )
            .await?;
        parse_reset_reply(reply)
    }

    pub async fn save_keyboard_binding(
        &self,
        session_token: &SessionToken,
        command_id: &str,
        binding: &BindingRule,
        replaced_binding: Option<&BindingRule>,
    ) -> Result<BindingReply, ClientError> {
        let mut payload = Map::new();
        payload.insert(PAYLOAD_FIELD_BINDING.to_string(), rule_json(binding)?);
        if let Some(replaced_binding) = replaced_binding {
            payload.insert(
                PAYLOAD_FIELD_REPLACED_BINDING.to_string(),
                rule_json(replaced_binding)?,
            );
        }
        let reply = self
            .send_command(
                session_token,
                command_id,
                KEYBOARD_BINDING_SAVE,
                Value::Object(payload),
            )
            .await?;
        parse_binding_reply(reply)
    }

    pub async fn reset_keyboard_binding(
        &self,
        session_token: &SessionToken,
        command_id: &str,
        default_binding: &BindingRule,
        replaced_binding: &BindingRule,
    ) -> Result<BindingReply, ClientError> {
        let mut payload = Map::new();
        payload.insert(
            PAYLOAD_FIELD_DEFAULT_BINDING.to_string(),
            rule_json(default_binding)?,
        );
        payload.insert(
            PAYLOAD_FIELD_REPLACED_BINDING.to_string(),
            rule_json(replaced_binding)?,
        );
        let reply = self
            .send_command(
                session_token,
                command_id,
                KEYBOARD_BINDING_RESET,
                Value::Object(payload),
            )
            .await?;
        parse_binding_reply(reply)
    }
}

impl ConnectionClient {
    /// Reset a rejected server settings file with spec 15.
    pub async fn reset_server_settings(
        &self,
        command_id: &str,
    ) -> Result<ServerSettingsResetReply, ClientError> {
        let reply = self
            .command(command_id, SERVER_SETTINGS_RESET, Value::Object(Map::new()))
            .await?;
        parse_reset_reply(reply)
    }
}

fn rule_json(rule: &BindingRule) -> Result<Value, ClientError> {
    serde_json::to_value(rule).map_err(|_| ClientError::protocol(BAD_BINDING_RULE))
}

fn parse_binding_reply(value: Value) -> Result<BindingReply, ClientError> {
    serde_json::from_value(value).map_err(|_| ClientError::protocol(BAD_BINDING_REPLY))
}

fn parse_reset_reply(value: Value) -> Result<ServerSettingsResetReply, ClientError> {
    serde_json::from_value(value).map_err(|_| ClientError::protocol(BAD_RESET_REPLY))
}
