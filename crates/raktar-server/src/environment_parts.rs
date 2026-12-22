//! Read functions for the server settings and keyboard bindings of an environment.

use raktar_core::binding_rules::{
    BINDING_RULE_KIND, BindingRule, EffectiveBindings, decode_saved_binding_rule,
    effective_bindings,
};
use raktar_core::{DISPLAY_NAME_KEY, ENVIRONMENT_SETTING_KIND};
use raktar_messages::{VALUE_VERSION, Value, read, record_field};
use serde::{Deserialize, Serialize};

use crate::logging::COMPONENT;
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
pub struct KeyboardBindingProblemRecord {
    pub kind: String,
    pub place: usize,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct KeyboardBindingsRecord {
    pub effective: Vec<KeyboardBindingRuleRecord>,
    pub problems: Vec<KeyboardBindingProblemRecord>,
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

/// Read the effective keyboard bindings and the unreadable rule problems.
pub async fn read_keyboard_bindings(
    store: &StoreHandle,
) -> Result<KeyboardBindingsRecord, EnvironmentPartsError> {
    let saved = read_saved_binding_rules(store).await?;
    let effective = effective_bindings(&saved);
    log_binding_problems(&effective);
    Ok(effective_record(effective))
}

async fn read_saved_binding_rules(
    store: &StoreHandle,
) -> Result<Vec<BindingRule>, EnvironmentPartsError> {
    let rows = store
        .read_model_rows(BINDING_RULE_KIND)
        .await
        .map_err(EnvironmentPartsError::Store)?;
    let mut saved = Vec::with_capacity(rows.len());
    for row in rows {
        let rule = decode_saved_binding_rule(&row.record_text)
            .map_err(|_| EnvironmentPartsError::Decode)?;
        saved.push(rule);
    }
    Ok(saved)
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

fn effective_record(effective: EffectiveBindings) -> KeyboardBindingsRecord {
    KeyboardBindingsRecord {
        effective: effective.bindings.into_iter().map(rule_record).collect(),
        problems: effective.problems.into_iter().map(problem_record).collect(),
    }
}

fn rule_record(rule: BindingRule) -> KeyboardBindingRuleRecord {
    KeyboardBindingRuleRecord {
        action: rule.action,
        chord: rule.chord,
        condition: rule.condition,
    }
}

fn problem_record(
    problem: raktar_core::binding_rules::BindingProblem,
) -> KeyboardBindingProblemRecord {
    KeyboardBindingProblemRecord {
        kind: problem.kind,
        place: problem.place,
        message: problem.message,
    }
}

fn log_binding_problems(effective: &EffectiveBindings) {
    for problem in &effective.problems {
        tracing::warn!(
            component = COMPONENT,
            event = "binding_rule_unreadable",
            kind = problem.kind.as_str(),
            place = problem.place,
            message = problem.message.as_str()
        );
    }
}
