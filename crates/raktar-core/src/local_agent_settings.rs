use crate::provider_settings_codec::{
    decode_provider_settings_value, encode_local_agent_settings_record,
};
use crate::settings_file::settings_file_guard;
use crate::text::{trim_white_space, utf16_length};
use crate::{CoreError, DecisionState};
use raktar_messages::{
    Event, LocalAgentEnvironmentVariable, LocalAgentSettings, LocalAgentSettingsSaved,
    MessageError, ReadModelChange, ToValue, Value, record_field,
};
use std::collections::{BTreeMap, BTreeSet};

/// Spec 15 B172 and the setting event rule: one saved local agent settings event.
pub const LOCAL_AGENT_SETTINGS_SAVED_EVENT: &str = "setting.local_agent_settings_saved";
pub const LOCAL_AGENT_SETTINGS_KIND: &str = "local_agent_settings";
/// Slice 1 runs one local ACP agent.
pub const LOCAL_PROVIDER_ID: &str = "local-acp";
/// Spec 06 B40: maximum name length in UTF-16 code units.
pub const ENVIRONMENT_NAME_MAX_CHARS: usize = 128;
/// Spec 04 input limits: configured provider id bound.
pub const PROVIDER_ID_MAX_CHARS: usize = 64;
/// Spec 05 B159 and its limits table: the local agent display name is nonblank after the trim.
pub const LOCAL_AGENT_DISPLAY_NAME_MIN_CHARS: usize = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveLocalAgentSettings {
    pub command_id: String,
    pub event_id: String,
    pub stream: String,
    pub occurred_at: String,
    pub provider_id: String,
    pub settings: LocalAgentSettings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalAgentSettingsDecision {
    pub settings: LocalAgentSettings,
    pub event: Event,
    pub read_model_change: ReadModelChange,
    pub value_record_changes: Vec<ValueRecordChange>,
}

/// Spec 15 B192, B193, B195 and B196: one value record change for a save.
#[derive(Clone, PartialEq, Eq)]
pub enum ValueRecordChange {
    Put {
        provider_id: String,
        variable: String,
        value: String,
    },
    Delete {
        provider_id: String,
        variable: String,
    },
}

impl std::fmt::Debug for ValueRecordChange {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Put {
                provider_id,
                variable,
                value: _,
            } => formatter
                .debug_struct("Put")
                .field("provider_id", provider_id)
                .field("variable", variable)
                .field("value", &"[redacted]")
                .finish(),
            Self::Delete {
                provider_id,
                variable,
            } => formatter
                .debug_struct("Delete")
                .field("provider_id", provider_id)
                .field("variable", variable)
                .finish(),
        }
    }
}

/// Spec 06 B40 and E11: check and normalize one local agent settings value.
pub fn normalize_local_agent_settings(
    settings: LocalAgentSettings,
) -> Result<LocalAgentSettings, CoreError> {
    let mut environment = Vec::with_capacity(settings.environment.len());
    for variable in settings.environment {
        environment.push(normalize_environment_variable(variable)?);
    }
    Ok(LocalAgentSettings {
        enabled: settings.enabled,
        display_name: normalize_display_name(settings.display_name)?,
        executable: trim_white_space(&settings.executable).to_string(),
        arguments: settings.arguments,
        environment,
    })
}

pub(crate) fn normalize_display_name(
    display_name: Option<String>,
) -> Result<Option<String>, CoreError> {
    let Some(display_name) = display_name else {
        return Ok(None);
    };
    let trimmed = trim_white_space(&display_name);
    if utf16_length(trimmed) < LOCAL_AGENT_DISPLAY_NAME_MIN_CHARS {
        return Err(CoreError::InvalidLocalAgentSettings);
    }
    Ok(Some(trimmed.to_string()))
}

pub(crate) fn normalize_environment_variable(
    variable: LocalAgentEnvironmentVariable,
) -> Result<LocalAgentEnvironmentVariable, CoreError> {
    let name = normalize_environment_name(&variable.name)?;
    Ok(LocalAgentEnvironmentVariable {
        name,
        value: variable.value,
        sensitive: variable.sensitive,
        redacted: variable.redacted,
    })
}

/// Spec 06 B40 and E11: trim the name, then check the length and character set.
pub fn normalize_environment_name(name: &str) -> Result<String, CoreError> {
    let trimmed = trim_white_space(name);
    if !is_valid_environment_name(trimmed) {
        return Err(CoreError::InvalidLocalAgentSettings);
    }
    Ok(trimmed.to_string())
}

pub fn is_valid_environment_name(name: &str) -> bool {
    if name.is_empty() || utf16_length(name) > ENVIRONMENT_NAME_MAX_CHARS {
        return false;
    }
    let mut characters = name.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// Spec 04 input limits: configured provider id bound and character set.
pub fn is_valid_provider_id(provider_id: &str) -> bool {
    if provider_id.is_empty() || provider_id != trim_white_space(provider_id) {
        return false;
    }
    if crate::text::utf16_length(provider_id) > PROVIDER_ID_MAX_CHARS {
        return false;
    }
    let mut characters = provider_id.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && characters.all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
}

pub(crate) fn decide_save_local_agent_settings(
    state: &DecisionState,
    command: &SaveLocalAgentSettings,
) -> Result<LocalAgentSettingsDecision, CoreError> {
    settings_file_guard(state).map_err(CoreError::SettingsFileRejected)?;
    validate_provider_id(&command.provider_id)?;
    let normalized = normalize_local_agent_settings(command.settings.clone())?;
    let (settings, value_record_changes) = plan_sensitive_values(
        &command.provider_id,
        state.local_agent_settings(&command.provider_id),
        normalized,
    );
    let stream_position = state
        .environment_stream_position()
        .checked_add(1)
        .ok_or(CoreError::StreamPositionOverflow)?;
    let payload = LocalAgentSettingsSaved {
        provider_id: command.provider_id.clone(),
        settings: settings.clone(),
    };
    let event = Event {
        event_sequence: 0,
        event_id: command.event_id.clone(),
        command_id: Some(command.command_id.clone()),
        stream: command.stream.clone(),
        stream_position,
        event_type: LOCAL_AGENT_SETTINGS_SAVED_EVENT.to_string(),
        occurred_at: command.occurred_at.clone(),
        run_id: None,
        turn_step_id: None,
        payload: payload.to_value(),
    };
    let record_text = encode_local_agent_settings_record(&settings)?;
    let read_model_change = ReadModelChange::Put {
        kind: LOCAL_AGENT_SETTINGS_KIND.to_string(),
        key: command.provider_id.clone(),
        record_text,
        thread_id: None,
        place: None,
    };
    Ok(LocalAgentSettingsDecision {
        settings,
        event,
        read_model_change,
        value_record_changes,
    })
}

fn plan_sensitive_values(
    provider_id: &str,
    previous: Option<&LocalAgentSettings>,
    incoming: LocalAgentSettings,
) -> (LocalAgentSettings, Vec<ValueRecordChange>) {
    let mut changes: BTreeMap<String, ValueRecordChange> = BTreeMap::new();
    let mut environment = Vec::with_capacity(incoming.environment.len());
    let mut new_names: BTreeSet<String> = BTreeSet::new();
    for variable in incoming.environment {
        new_names.insert(variable.name.clone());
        let sanitized = plan_environment_variable(provider_id, previous, &variable, &mut changes);
        environment.push(sanitized);
    }
    if let Some(previous) = previous {
        for variable in &previous.environment {
            if variable.sensitive && !new_names.contains(&variable.name) {
                changes.insert(
                    variable.name.clone(),
                    ValueRecordChange::Delete {
                        provider_id: provider_id.to_string(),
                        variable: variable.name.clone(),
                    },
                );
            }
        }
    }
    (
        LocalAgentSettings {
            enabled: incoming.enabled,
            display_name: incoming.display_name,
            executable: incoming.executable,
            arguments: incoming.arguments,
            environment,
        },
        changes.into_values().collect(),
    )
}

fn plan_environment_variable(
    provider_id: &str,
    previous: Option<&LocalAgentSettings>,
    variable: &LocalAgentEnvironmentVariable,
    changes: &mut BTreeMap<String, ValueRecordChange>,
) -> LocalAgentEnvironmentVariable {
    if !variable.sensitive {
        return plan_plain_variable(provider_id, variable, changes);
    }
    if variable.redacted {
        return plan_redacted_variable(provider_id, previous, variable, changes);
    }
    if variable.value.is_empty() {
        return plan_empty_sensitive_variable(provider_id, variable, changes);
    }
    plan_new_sensitive_variable(provider_id, variable, changes)
}

fn plan_plain_variable(
    provider_id: &str,
    variable: &LocalAgentEnvironmentVariable,
    changes: &mut BTreeMap<String, ValueRecordChange>,
) -> LocalAgentEnvironmentVariable {
    put_delete_record(provider_id, &variable.name, changes);
    LocalAgentEnvironmentVariable {
        name: variable.name.clone(),
        value: variable.value.clone(),
        sensitive: false,
        redacted: false,
    }
}

fn plan_redacted_variable(
    provider_id: &str,
    previous: Option<&LocalAgentSettings>,
    variable: &LocalAgentEnvironmentVariable,
    changes: &mut BTreeMap<String, ValueRecordChange>,
) -> LocalAgentEnvironmentVariable {
    if was_redacted_sensitive(previous, &variable.name) {
        changes.remove(&variable.name);
    } else {
        put_delete_record(provider_id, &variable.name, changes);
    }
    LocalAgentEnvironmentVariable {
        name: variable.name.clone(),
        value: String::new(),
        sensitive: true,
        redacted: true,
    }
}

fn was_redacted_sensitive(previous: Option<&LocalAgentSettings>, name: &str) -> bool {
    previous.is_some_and(|settings| {
        settings
            .environment
            .iter()
            .any(|variable| variable.name == name && variable.sensitive && variable.redacted)
    })
}

fn plan_empty_sensitive_variable(
    provider_id: &str,
    variable: &LocalAgentEnvironmentVariable,
    changes: &mut BTreeMap<String, ValueRecordChange>,
) -> LocalAgentEnvironmentVariable {
    put_delete_record(provider_id, &variable.name, changes);
    LocalAgentEnvironmentVariable {
        name: variable.name.clone(),
        value: String::new(),
        sensitive: true,
        redacted: false,
    }
}

fn plan_new_sensitive_variable(
    provider_id: &str,
    variable: &LocalAgentEnvironmentVariable,
    changes: &mut BTreeMap<String, ValueRecordChange>,
) -> LocalAgentEnvironmentVariable {
    changes.insert(
        variable.name.clone(),
        ValueRecordChange::Put {
            provider_id: provider_id.to_string(),
            variable: variable.name.clone(),
            value: variable.value.clone(),
        },
    );
    LocalAgentEnvironmentVariable {
        name: variable.name.clone(),
        value: String::new(),
        sensitive: true,
        redacted: true,
    }
}

fn put_delete_record(
    provider_id: &str,
    variable: &str,
    changes: &mut BTreeMap<String, ValueRecordChange>,
) {
    changes.insert(
        variable.to_string(),
        ValueRecordChange::Delete {
            provider_id: provider_id.to_string(),
            variable: variable.to_string(),
        },
    );
}

pub(crate) fn apply_local_agent_settings_saved(
    state: DecisionState,
    event: &Event,
) -> Result<DecisionState, CoreError> {
    let provider_id = extract_event_provider_id(&event.payload)?;
    validate_provider_id(&provider_id)?;
    let settings_value = record_field(&event.payload, "settings")
        .map_err(|error| CoreError::Message(MessageError::Value(error)))?;
    let settings = decode_provider_settings_value(settings_value, false)
        .map_err(|_| CoreError::InvalidLocalAgentSettings)?
        .into_settings();
    let mut next = state;
    if !next.settings_file_rejected() {
        next.replace_local_agent_settings(provider_id, settings, event.stream_position);
    } else {
        next.environment_stream_position = event.stream_position;
    }
    Ok(next)
}

fn extract_event_provider_id(payload: &Value) -> Result<String, CoreError> {
    match record_field(payload, "provider_id") {
        Ok(Value::Text(provider_id)) => Ok(provider_id.clone()),
        Ok(_) => Err(CoreError::InvalidProviderId),
        Err(error) => Err(CoreError::Message(MessageError::Value(error))),
    }
}

/// Spec 05 B206: true when a setting that affects live workers changes.
/// Display name does not count.
pub fn local_agent_worker_settings_changed(
    previous: Option<&LocalAgentSettings>,
    next: &LocalAgentSettings,
) -> bool {
    let default_previous = LocalAgentSettings::default();
    let previous = previous.unwrap_or(&default_previous);
    previous.enabled != next.enabled
        || previous.executable != next.executable
        || previous.arguments != next.arguments
        || previous.environment != next.environment
}

pub(crate) fn validate_provider_id(provider_id: &str) -> Result<(), CoreError> {
    if is_valid_provider_id(provider_id) {
        Ok(())
    } else {
        Err(CoreError::InvalidProviderId)
    }
}

#[cfg(test)]
mod tests {
    use super::local_agent_worker_settings_changed;
    use raktar_messages::{LocalAgentEnvironmentVariable, LocalAgentSettings};

    fn sample_settings() -> LocalAgentSettings {
        LocalAgentSettings {
            enabled: true,
            display_name: Some("Local Agent".to_string()),
            executable: "agent-bin".to_string(),
            arguments: vec!["--stdio".to_string()],
            environment: vec![LocalAgentEnvironmentVariable {
                name: "API_TOKEN".to_string(),
                value: String::new(),
                sensitive: true,
                redacted: true,
            }],
        }
    }

    #[test]
    fn b206_display_name_only_change_returns_false() {
        let previous = sample_settings();
        let mut next = previous.clone();
        next.display_name = Some("Renamed Agent".to_string());
        assert!(!local_agent_worker_settings_changed(Some(&previous), &next));
    }

    #[test]
    fn b206_same_settings_returns_false() {
        let previous = sample_settings();
        let next = previous.clone();
        assert!(!local_agent_worker_settings_changed(Some(&previous), &next));
    }

    #[test]
    fn b206_enabled_executable_argument_and_environment_changes_return_true() {
        let previous = sample_settings();

        let mut toggled = previous.clone();
        toggled.enabled = false;
        assert!(local_agent_worker_settings_changed(
            Some(&previous),
            &toggled
        ));

        let mut moved = previous.clone();
        moved.executable = "other-agent".to_string();
        assert!(local_agent_worker_settings_changed(Some(&previous), &moved));

        let mut rearged = previous.clone();
        rearged.arguments.push("--debug".to_string());
        assert!(local_agent_worker_settings_changed(
            Some(&previous),
            &rearged
        ));

        let mut reenv = previous.clone();
        reenv.environment.push(LocalAgentEnvironmentVariable {
            name: "MODE".to_string(),
            value: "fast".to_string(),
            sensitive: false,
            redacted: false,
        });
        assert!(local_agent_worker_settings_changed(Some(&previous), &reenv));
    }

    #[test]
    fn b206_default_previous_with_only_display_name_returns_false() {
        let next = LocalAgentSettings {
            display_name: Some("Local Agent".to_string()),
            ..LocalAgentSettings::default()
        };
        assert!(!local_agent_worker_settings_changed(None, &next));
    }
}
