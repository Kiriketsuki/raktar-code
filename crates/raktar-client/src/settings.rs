//! Client calls for server settings and keyboard bindings.

use raktar_wire::{
    KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE, SERVER_SETTINGS_SAVE, SessionToken,
};
use serde_json::{Map, Value};

use crate::error::ClientError;
use crate::http::HttpClient;

/// One keyboard binding rule as sent in a command payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardBindingRule {
    pub action: String,
    pub chord: String,
    pub condition: Option<String>,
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
                "display_name".to_string(),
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

    pub async fn save_keyboard_binding(
        &self,
        session_token: &SessionToken,
        command_id: &str,
        binding: &KeyboardBindingRule,
        replaced_binding: Option<&KeyboardBindingRule>,
    ) -> Result<Value, ClientError> {
        let mut payload = Map::new();
        payload.insert("binding".to_string(), rule_json(binding));
        if let Some(replaced_binding) = replaced_binding {
            payload.insert("replaced_binding".to_string(), rule_json(replaced_binding));
        }
        self.send_command(
            session_token,
            command_id,
            KEYBOARD_BINDING_SAVE,
            Value::Object(payload),
        )
        .await
    }

    pub async fn reset_keyboard_binding(
        &self,
        session_token: &SessionToken,
        command_id: &str,
        default_binding: &KeyboardBindingRule,
        replaced_binding: &KeyboardBindingRule,
    ) -> Result<Value, ClientError> {
        let mut payload = Map::new();
        payload.insert("default_binding".to_string(), rule_json(default_binding));
        payload.insert("replaced_binding".to_string(), rule_json(replaced_binding));
        self.send_command(
            session_token,
            command_id,
            KEYBOARD_BINDING_RESET,
            Value::Object(payload),
        )
        .await
    }
}

fn rule_json(rule: &KeyboardBindingRule) -> Value {
    let mut map = Map::new();
    map.insert("action".to_string(), Value::String(rule.action.clone()));
    map.insert("chord".to_string(), Value::String(rule.chord.clone()));
    if let Some(condition) = &rule.condition {
        map.insert("condition".to_string(), Value::String(condition.clone()));
    }
    Value::Object(map)
}
