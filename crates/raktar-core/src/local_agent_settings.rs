use crate::settings_file::settings_file_guard;
use crate::text::{trim_white_space, utf16_length};
use crate::{CoreError, DecisionState, SettingsFileRejected};
use raktar_messages::{
    Event, FromValue, LocalAgentEnvironmentVariable, LocalAgentSettings, LocalAgentSettingsSaved,
    MessageError, ReadModelChange, ToValue, from_text, to_text,
};

/// Spec 15 B172 and the setting event rule: one saved local agent settings event.
pub const LOCAL_AGENT_SETTINGS_SAVED_EVENT: &str = "setting.local_agent_settings_saved";
pub const LOCAL_AGENT_SETTINGS_KIND: &str = "local_agent_settings";
/// Slice 1 runs one local ACP agent.
pub const LOCAL_PROVIDER_ID: &str = "local-acp";
/// Spec 06 B40: maximum name length in UTF-16 code units.
pub const ENVIRONMENT_NAME_MAX_CHARS: usize = 128;
/// Spec 04 input limits: configured provider id bound.
pub const PROVIDER_ID_MAX_CHARS: usize = 64;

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
}

/// Spec 06 B40 to B43, B168 and E11: decode one stored local agent settings row.
pub fn decode_local_agent_settings(
    record_text: &str,
) -> Result<LocalAgentSettings, SettingsFileRejected> {
    let settings: LocalAgentSettings = from_text(record_text).map_err(|_| SettingsFileRejected)?;
    normalize_local_agent_settings(settings).map_err(|_| SettingsFileRejected)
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
        executable: trim_white_space(&settings.executable).to_string(),
        arguments: settings.arguments,
        environment,
    })
}

fn normalize_environment_variable(
    variable: LocalAgentEnvironmentVariable,
) -> Result<LocalAgentEnvironmentVariable, CoreError> {
    let name = normalize_environment_name(&variable.name)?;
    Ok(LocalAgentEnvironmentVariable {
        name,
        value: variable.value,
        sensitive: variable.sensitive,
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
    let settings = normalize_local_agent_settings(command.settings.clone())?;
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
    let record_text =
        to_text(&settings).map_err(|error| CoreError::Message(MessageError::Write(error)))?;
    let read_model_change = ReadModelChange::Put {
        kind: LOCAL_AGENT_SETTINGS_KIND.to_string(),
        key: command.provider_id.clone(),
        record_text,
    };
    Ok(LocalAgentSettingsDecision {
        settings,
        event,
        read_model_change,
    })
}

pub(crate) fn apply_local_agent_settings_saved(
    state: DecisionState,
    event: &Event,
) -> Result<DecisionState, CoreError> {
    let saved = LocalAgentSettingsSaved::from_value(event.payload.clone())
        .map_err(|error| CoreError::Message(MessageError::Value(error)))?;
    validate_provider_id(&saved.provider_id)?;
    let settings = normalize_local_agent_settings(saved.settings)?;
    let mut next = state;
    if !next.settings_file_rejected() {
        next.replace_local_agent_settings(saved.provider_id, settings, event.stream_position);
    } else {
        next.environment_stream_position = event.stream_position;
    }
    Ok(next)
}

pub(crate) fn validate_provider_id(provider_id: &str) -> Result<(), CoreError> {
    if is_valid_provider_id(provider_id) {
        Ok(())
    } else {
        Err(CoreError::InvalidProviderId)
    }
}
