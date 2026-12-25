//! Read functions for the server settings and keyboard bindings of an environment.

use raktar_core::binding_rules::{
    BINDING_RULE_KIND, BindingRule, EffectiveBindings, decode_saved_binding_rule,
    effective_bindings,
};
use raktar_core::{
    DISPLAY_NAME_KEY, ENVIRONMENT_SETTING_KIND, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID,
    PROVIDER_RECORD_KIND, STARTUP_REPORT_KEY, STARTUP_REPORT_KIND, decode_local_agent_settings,
    decode_stored_provider_record, read_startup_report_record,
};
use raktar_messages::{ProviderRecord, ProviderStatus, SignInStatus};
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permission_modes: Vec<String>,
}

/// Engine issue #94 view of one local agent environment variable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalAgentVariableView {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub sensitive: bool,
    pub redacted: bool,
}

/// Engine issue #94 view of one local agent settings record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalAgentSettingsView {
    pub provider_id: String,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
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
        store.state_home(),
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

/// Spec 02 B157: read every provider record in configured provider id order.
pub async fn provider_records(
    store: &StoreHandle,
) -> Result<Vec<ProviderRecordView>, EnvironmentPartsError> {
    if store.settings_file_rejected() {
        return Ok(Vec::new());
    }
    let mut rows = store
        .read_model_rows(PROVIDER_RECORD_KIND)
        .await
        .map_err(EnvironmentPartsError::Store)?;
    rows.sort_by(|left, right| left.key.cmp(&right.key));
    let mut records = Vec::with_capacity(rows.len());
    for row in rows {
        let record = decode_stored_provider_record(&row.record_text)
            .map_err(|_| EnvironmentPartsError::Decode)?;
        records.push(provider_record_view(row.key, record));
    }
    Ok(records)
}

/// Spec 02 B162 and B163: redact each sensitive environment value to its name.
pub async fn local_agent_settings(
    store: &StoreHandle,
) -> Result<Vec<LocalAgentSettingsView>, EnvironmentPartsError> {
    if store.settings_file_rejected() {
        return Ok(Vec::new());
    }
    let row = store
        .read_model_row(LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID)
        .await
        .map_err(EnvironmentPartsError::Store)?;
    let Some(record_text) = row else {
        return Ok(Vec::new());
    };
    let settings =
        decode_local_agent_settings(&record_text).map_err(|_| EnvironmentPartsError::Decode)?;
    Ok(vec![local_agent_settings_view(settings)])
}

/// Spec 02 B166 and spec 07 Data: read the current startup report row.
pub async fn startup_report(
    store: &StoreHandle,
) -> Result<Option<StartupReportView>, EnvironmentPartsError> {
    let row = store
        .read_model_row(STARTUP_REPORT_KIND, STARTUP_REPORT_KEY)
        .await
        .map_err(EnvironmentPartsError::Store)?;
    let Some(record_text) = row else {
        return Ok(None);
    };
    let record =
        read_startup_report_record(&record_text).map_err(|_| EnvironmentPartsError::Decode)?;
    Ok(Some(startup_report_view(record)))
}

fn startup_report_view(record: raktar_core::StartupReportRecord) -> StartupReportView {
    StartupReportView {
        start_folder: record.start_folder,
        start_folder_name: record.start_folder_name,
        startup_project: record.startup_project,
        startup_project_created: record.startup_project_created,
        startup_thread: record.startup_thread,
        startup_thread_created: record.startup_thread_created,
    }
}

fn provider_record_view(provider_id: String, record: ProviderRecord) -> ProviderRecordView {
    ProviderRecordView {
        provider_id,
        status: provider_status_text(record.status).to_string(),
        found: record.found,
        version: record.version,
        sign_in_status: sign_in_status_text(record.sign_in_status).to_string(),
        message: record.message,
        checked_at: record.checked_at,
        models: record
            .models
            .into_iter()
            .map(|entry| ProviderModelView {
                id: entry.id,
                name: entry.name,
                default_flag: Some(entry.default_flag),
            })
            .collect(),
        permission_modes: record.permission_modes,
    }
}

fn provider_status_text(status: ProviderStatus) -> &'static str {
    match status {
        ProviderStatus::Ready => "ready",
        ProviderStatus::Warning => "warning",
        ProviderStatus::Error => "error",
        ProviderStatus::Disabled => "disabled",
    }
}

fn sign_in_status_text(status: SignInStatus) -> &'static str {
    match status {
        SignInStatus::Unknown => "unknown",
        SignInStatus::Unauthenticated => "unauthenticated",
        SignInStatus::Authenticated => "authenticated",
    }
}

/// Engine issue #441 reply view of one local agent settings record.
pub fn local_agent_settings_view(
    settings: raktar_messages::LocalAgentSettings,
) -> LocalAgentSettingsView {
    LocalAgentSettingsView {
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        enabled: settings.enabled,
        display_name: settings.display_name,
        executable: settings.executable,
        arguments: settings.arguments,
        environment_variables: settings
            .environment
            .into_iter()
            .map(|variable| LocalAgentVariableView {
                name: variable.name,
                value: (!variable.sensitive).then_some(variable.value),
                sensitive: variable.sensitive,
                redacted: variable.sensitive && variable.redacted,
            })
            .collect(),
    }
}
