//! Read functions for the server settings and keyboard bindings of an environment.

use raktar_core::binding_rules::{
    BINDING_RULE_KIND, BindingRule, EffectiveBindings, decode_saved_binding_rule,
    effective_bindings,
};
use raktar_core::{DISPLAY_NAME_KEY, ENVIRONMENT_SETTING_KIND};
use raktar_wire::SETTINGS_FILE_REJECTED;
use serde::{Deserialize, Serialize};

use crate::logging::COMPONENT;
use crate::profile::{EnvironmentProfile, build_profile_from_parts};
use crate::settings_file::{SETTINGS_FILE_REJECTED_MESSAGE, decode_display_name};
use crate::store_task::{StoreHandle, StoreTaskError};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ServerSettings {
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<SettingsFileProblemRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsFileProblemRecord {
    pub kind: String,
    pub message: String,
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

/// Engine issue #94 view of one provider model entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderModelView {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_flag: Option<bool>,
}

/// Engine issue #94 view of one provider record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderRecordView {
    pub provider_id: String,
    pub status: String,
    pub found: bool,
    pub version: Option<String>,
    pub sign_in_status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub checked_at: String,
    pub models: Vec<ProviderModelView>,
}

/// Engine issue #94 view of one local agent environment variable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalAgentVariableView {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// Engine issue #94 view of one local agent settings record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalAgentSettingsView {
    pub provider_id: String,
    pub enabled: bool,
    pub executable: String,
    pub arguments: Vec<String>,
    pub environment_variables: Vec<LocalAgentVariableView>,
}

/// Engine issue #94 interface view of the startup report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupReportView {
    pub start_folder: String,
    pub start_folder_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_project_created: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_thread: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_thread_created: Option<bool>,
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
    if store.settings_file_rejected() {
        return Ok(rejected_server_settings());
    }
    let row = store
        .read_model_row(ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY)
        .await
        .map_err(EnvironmentPartsError::Store)?;
    match row {
        Some(record_text) => Ok(ServerSettings {
            display_name: decode_display_name(&record_text)
                .map_err(|_| EnvironmentPartsError::Decode)?,
            problem: None,
        }),
        None => Ok(ServerSettings::default()),
    }
}

/// Build the environment profile from the current storage and settings.
pub async fn read_environment_profile(
    store: &StoreHandle,
    environment_identity: &str,
) -> Result<EnvironmentProfile, EnvironmentPartsError> {
    let settings = read_server_settings(store).await?;
    Ok(build_profile_from_parts(
        environment_identity.to_string(),
        Some(settings.display_name.as_str()),
        Some(store.schema_version()),
    ))
}

fn rejected_server_settings() -> ServerSettings {
    ServerSettings {
        display_name: String::new(),
        problem: Some(SettingsFileProblemRecord {
            kind: SETTINGS_FILE_REJECTED.to_string(),
            message: SETTINGS_FILE_REJECTED_MESSAGE.to_string(),
        }),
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

/// Engine issue #94 replaces this stub body.
pub async fn provider_records(
    _store: &StoreHandle,
) -> Result<Vec<ProviderRecordView>, EnvironmentPartsError> {
    Ok(Vec::new())
}

/// Engine issue #94 replaces this stub body.
pub async fn local_agent_settings(
    _store: &StoreHandle,
) -> Result<Vec<LocalAgentSettingsView>, EnvironmentPartsError> {
    Ok(Vec::new())
}

/// Engine issue #94 agrees the stub. Engine issue #104 replaces this stub body.
pub async fn startup_report(
    _store: &StoreHandle,
) -> Result<Option<StartupReportView>, EnvironmentPartsError> {
    Ok(None)
}
