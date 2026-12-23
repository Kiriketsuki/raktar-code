use crate::settings_file::settings_file_guard;
use crate::{CoreError, Decision, DecisionState, Reply, trim_white_space, utf16_length};
use raktar_messages::{
    Event, FromValue, MessageError, ReadModelChange, VALUE_VERSION, Value, record_field, write,
};

/// Spec 15 B172: the setting prefix marks this event as a settings file event.
pub const DISPLAY_NAME_SET_EVENT: &str = "setting.display_name_set";
pub const ENVIRONMENT_SETTING_KIND: &str = "environment_setting";
pub const DISPLAY_NAME_KEY: &str = "display_name";
pub const DISPLAY_NAME_LIMIT: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveServerSettings {
    pub command_id: String,
    pub event_id: String,
    pub stream: String,
    pub occurred_at: String,
    pub display_name: Option<String>,
}

pub(crate) fn decide_save_server_settings(
    state: &DecisionState,
    command: &SaveServerSettings,
) -> Result<Decision, CoreError> {
    settings_file_guard(state).map_err(CoreError::SettingsFileRejected)?;
    let Some(display_name) = command.display_name.as_deref() else {
        return Ok(Decision {
            events: Vec::new(),
            read_model_changes: Vec::new(),
            queued_actions: Vec::new(),
            cancelled_action_ids: Vec::new(),
            reply: Reply::ServerSettingsSaved {
                display_name: state.display_name().unwrap_or_default().to_string(),
            },
            dropped_rule_count: 0,
        });
    };
    let display_name = normalize_display_name(display_name)?;
    let stream_position = state
        .environment_stream_position
        .checked_add(1)
        .ok_or(CoreError::StreamPositionOverflow)?;
    let payload = display_name_record(&display_name);
    let event = Event {
        event_sequence: 0,
        event_id: command.event_id.clone(),
        command_id: Some(command.command_id.clone()),
        stream: command.stream.clone(),
        stream_position,
        event_type: DISPLAY_NAME_SET_EVENT.to_string(),
        occurred_at: command.occurred_at.clone(),
        run_id: None,
        turn_step_id: None,
        payload: payload.clone(),
    };
    let record_text = write(&payload, VALUE_VERSION)
        .map_err(|error| CoreError::Message(MessageError::Write(error)))?;
    let read_model_changes = vec![ReadModelChange::Put {
        kind: ENVIRONMENT_SETTING_KIND.to_string(),
        key: DISPLAY_NAME_KEY.to_string(),
        record_text,
        thread_id: None,
        place: None,
    }];
    Ok(Decision {
        events: vec![event],
        read_model_changes,
        queued_actions: Vec::new(),
        cancelled_action_ids: Vec::new(),
        reply: Reply::ServerSettingsSaved { display_name },
        dropped_rule_count: 0,
    })
}

pub(crate) fn apply_display_name_set(
    state: DecisionState,
    event: &Event,
) -> Result<DecisionState, CoreError> {
    let display_name = normalize_display_name(&payload_display_name(&event.payload)?)?;
    let mut next_state = state;
    if !next_state.settings_file_rejected() {
        next_state.display_name = Some(display_name);
    }
    next_state.environment_stream_position = event.stream_position;
    Ok(next_state)
}

fn normalize_display_name(display_name: &str) -> Result<String, CoreError> {
    // Spec 15 B166: apply the trim of B42 first, then the display name bound of B43.
    let trimmed = trim_white_space(display_name);
    let units = utf16_length(trimmed);
    if units > DISPLAY_NAME_LIMIT {
        return Err(CoreError::DisplayNameTooLong {
            units,
            limit: DISPLAY_NAME_LIMIT,
        });
    }
    Ok(trimmed.to_string())
}

fn display_name_record(display_name: &str) -> Value {
    Value::Record(vec![(
        DISPLAY_NAME_KEY.to_string(),
        Value::Text(display_name.to_string()),
    )])
}

fn payload_display_name(payload: &Value) -> Result<String, CoreError> {
    let field = record_field(payload, DISPLAY_NAME_KEY)
        .map_err(|error| CoreError::Message(MessageError::Value(error)))?;
    String::from_value(field.clone())
        .map_err(|error| CoreError::Message(MessageError::Value(error)))
}
