//! Read functions for the server settings and keyboard bindings of an environment.

use raktar_core::{
    DISPLAY_NAME_KEY, ENVIRONMENT_SETTING_KIND, KEYBOARD_BINDING_KIND, KeyboardBindingRule,
    SavedKeyboardBinding, decode_saved_keyboard_binding,
};
use raktar_messages::{VALUE_VERSION, Value, read, record_field};
use serde::{Deserialize, Serialize};

use crate::store_task::{StoreHandle, StoreTaskError};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ServerSettings {
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyboardBindingRuleRecord {
    pub action: String,
    pub chord: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedKeyboardBindingRecord {
    pub action: String,
    pub chord: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaces: Option<KeyboardBindingRuleRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvironmentPartsError {
    Store(StoreTaskError),
    Decode,
}

impl EnvironmentPartsError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Store(error) => error.tag(),
            Self::Decode => "environment-parts-decode-failed",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Store(error) => error.message(),
            Self::Decode => "stored environment part could not be decoded",
        }
    }
}

/// Read the saved server settings with their defaults.
pub async fn read_server_settings(
    store: &StoreHandle,
) -> Result<ServerSettings, EnvironmentPartsError> {
    let row = store
        .read_model_row(ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY)
        .await
        .map_err(EnvironmentPartsError::Store)?;
    match row {
        Some(record_text) => Ok(ServerSettings {
            display_name: decode_display_name(&record_text)?,
        }),
        None => Ok(ServerSettings::default()),
    }
}

/// Read the saved keyboard binding rules of the environment.
pub async fn read_saved_keyboard_bindings(
    store: &StoreHandle,
) -> Result<Vec<SavedKeyboardBindingRecord>, EnvironmentPartsError> {
    let rows = store
        .read_model_rows(KEYBOARD_BINDING_KIND)
        .await
        .map_err(EnvironmentPartsError::Store)?;
    let mut bindings = Vec::with_capacity(rows.len());
    for row in rows {
        let saved = decode_saved_keyboard_binding(&row.record_text)
            .map_err(|_| EnvironmentPartsError::Decode)?;
        bindings.push(saved_binding_record(saved));
    }
    Ok(bindings)
}

fn decode_display_name(record_text: &str) -> Result<String, EnvironmentPartsError> {
    let decoded = read(record_text).map_err(|_| EnvironmentPartsError::Decode)?;
    if decoded.value_version != VALUE_VERSION {
        return Err(EnvironmentPartsError::Decode);
    }
    let field = record_field(&decoded.value, DISPLAY_NAME_KEY)
        .map_err(|_| EnvironmentPartsError::Decode)?;
    match field {
        Value::Text(display_name) => Ok(display_name.clone()),
        _ => Err(EnvironmentPartsError::Decode),
    }
}

fn saved_binding_record(saved: SavedKeyboardBinding) -> SavedKeyboardBindingRecord {
    let SavedKeyboardBinding { binding, replaces } = saved;
    SavedKeyboardBindingRecord {
        action: binding.action,
        chord: binding.chord,
        condition: binding.condition,
        replaces: replaces.map(rule_record),
    }
}

fn rule_record(rule: KeyboardBindingRule) -> KeyboardBindingRuleRecord {
    KeyboardBindingRuleRecord {
        action: rule.action,
        chord: rule.chord,
        condition: rule.condition,
    }
}
