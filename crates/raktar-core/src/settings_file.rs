use raktar_messages::{Event, Value};

use crate::local_agent_settings::LOCAL_AGENT_SETTINGS_SAVED_EVENT;
use crate::provider::PROVIDER_RECORD_SAVED_EVENT;
use crate::server_settings::{DISPLAY_NAME_SET_EVENT, LEGACY_DISPLAY_NAME_SET_EVENT};
use crate::{CoreError, Decision, DecisionState, Reply};

/// Spec 15 B172: every setting event starts with this prefix.
/// A build choice of Raktar Code.
/// A version that does not know the setting can still tell it is a setting event.
pub const SETTING_EVENT_PREFIX: &str = "setting.";

/// Spec 15 B172 and B180: the reset event marks where further settings events count.
pub const SETTINGS_FILE_RESET_EVENT: &str = "setting.settings_file_reset";

/// Error value while the server holds a rejected settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsFileRejected;

/// Refuse a settings file save while the server holds a rejected file.
pub fn settings_file_guard(state: &DecisionState) -> Result<(), SettingsFileRejected> {
    if state.settings_file_rejected() {
        Err(SettingsFileRejected)
    } else {
        Ok(())
    }
}

/// Spec 15 B160: mark the settings file rejected and restore its settings to defaults.
/// The server calls this only at its start under spec 15 B165.
pub fn reject_settings_file(state: DecisionState) -> DecisionState {
    let mut next = state;
    next.settings_file_rejected = true;
    next.display_name = None;
    next.local_agent_settings.clear();
    next.provider_records.clear();
    next
}

/// Spec 15 B178 and B181: reset the settings file settings to their unsaved state.
pub fn reset_settings_file(state: DecisionState) -> DecisionState {
    let mut next = state;
    next.settings_file_rejected = false;
    next.display_name = None;
    next.local_agent_settings.clear();
    next
}

pub(crate) fn apply_settings_file_reset(state: DecisionState, event: &Event) -> DecisionState {
    reset_settings_file(state).with_stream_position(event.stream_position)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetServerSettings {
    pub command_id: String,
    pub event_id: String,
    pub stream: String,
    pub occurred_at: String,
}

pub(crate) fn decide_reset_server_settings(
    state: &DecisionState,
    command: &ResetServerSettings,
) -> Result<Decision, CoreError> {
    // Spec 15 B177 and E25: accept a reset only while the settings file is rejected.
    if !state.settings_file_rejected() {
        return Err(CoreError::SettingsFileNotRejected);
    }
    let stream_position = state
        .environment_stream_position()
        .checked_add(1)
        .ok_or(CoreError::StreamPositionOverflow)?;
    let event = Event {
        event_sequence: 0,
        event_id: command.event_id.clone(),
        command_id: Some(command.command_id.clone()),
        stream: command.stream.clone(),
        stream_position,
        event_type: SETTINGS_FILE_RESET_EVENT.to_string(),
        occurred_at: command.occurred_at.clone(),
        run_id: None,
        turn_step_id: None,
        payload: Value::Record(Vec::new()),
    };
    Ok(Decision {
        events: vec![event],
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
        cancelled_action_ids: Vec::new(),
        reply: Reply::ServerSettingsSaved {
            display_name: String::new(),
        },
        dropped_rule_count: 0,
    })
}

/// Spec 15 B171 and B172: true when the event type marks a setting of the settings file.
pub fn is_setting_event_type(event_type: &str) -> bool {
    event_type.starts_with(SETTING_EVENT_PREFIX) || event_type == LEGACY_DISPLAY_NAME_SET_EVENT
}

/// Spec 15 B171 and B174: true when this version can apply the setting event type.
/// Add each new settings event type here.
pub fn is_known_setting_event_type(event_type: &str) -> bool {
    matches!(
        event_type,
        DISPLAY_NAME_SET_EVENT
            | LEGACY_DISPLAY_NAME_SET_EVENT
            | PROVIDER_RECORD_SAVED_EVENT
            | LOCAL_AGENT_SETTINGS_SAVED_EVENT
    )
}

/// Spec 15 B180: the last reset event marks where settings events start to count.
pub(crate) fn last_reset_event_index(events: &[Event]) -> Option<usize> {
    events
        .iter()
        .rposition(|event| event.event_type == SETTINGS_FILE_RESET_EVENT)
}

/// Spec 15 B180: settings events before the last reset event do not count.
/// The saved provider record is not a settings file setting, so it always counts.
pub(crate) fn is_before_last_reset(
    index: usize,
    last_reset: Option<usize>,
    event_type: &str,
) -> bool {
    last_reset.is_some_and(|reset| {
        index < reset
            && is_setting_event_type(event_type)
            && event_type != PROVIDER_RECORD_SAVED_EVENT
    })
}

/// Replay hook for one stored event during start replay.
/// Spec 15 B171 to B174: unknown setting events are ignored and stay in the log.
/// Spec 15 B174: only the last event of a known setting holds its value.
/// Spec 15 B160 and B166: an unreadable last value rejects the whole settings file.
/// Returns Some for every event type of the settings file.
/// Returns None for event types outside the settings file, so 03 E12 keeps the stop.
pub fn replay_setting_event(
    state: DecisionState,
    event: &Event,
    is_last_of_setting: bool,
) -> Option<DecisionState> {
    if event.event_type == SETTINGS_FILE_RESET_EVENT {
        return Some(apply_settings_file_reset(state, event));
    }
    if !is_setting_event_type(&event.event_type) {
        return None;
    }
    let keep_defaults = state.settings_file_rejected()
        || !is_known_setting_event_type(&event.event_type)
        || !is_last_of_setting;
    if keep_defaults {
        return Some(state.with_stream_position(event.stream_position));
    }
    let next = match crate::apply(state.clone(), event) {
        Ok(next) => next,
        Err(_) => reject_settings_file(state).with_stream_position(event.stream_position),
    };
    Some(next)
}
