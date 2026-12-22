use raktar_messages::Event;

use crate::DecisionState;
use crate::server_settings::DISPLAY_NAME_SET_EVENT;

/// Prefix of every event type that holds one setting of the settings file.
pub const SETTING_EVENT_PREFIX: &str = "setting.";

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

/// Mark the settings file rejected and restore its settings to defaults.
/// The server calls this only at its start under spec 15 B165.
pub fn reject_settings_file(state: DecisionState) -> DecisionState {
    let mut next = state;
    next.settings_file_rejected = true;
    next.display_name = None;
    next
}

/// True when the event type marks one setting of the settings file.
pub fn is_setting_event_type(event_type: &str) -> bool {
    event_type.starts_with(SETTING_EVENT_PREFIX)
}

/// True when this version can apply the setting event type.
/// Add each new settings event type here.
pub fn is_known_setting_event_type(event_type: &str) -> bool {
    matches!(event_type, DISPLAY_NAME_SET_EVENT)
}

/// Replay hook for one stored event during start replay.
/// Returns Some for every event type of the settings file.
/// Unknown setting types and replaced values move the stream position on.
/// The last value of a known setting applies, or rejects the file when unreadable.
/// Returns None for event types outside the settings file.
pub fn replay_setting_event(
    state: DecisionState,
    event: &Event,
    is_last_of_setting: bool,
) -> Option<DecisionState> {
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
