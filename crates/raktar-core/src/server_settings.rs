use crate::settings_file::settings_file_guard;
use crate::{CoreError, Decision, DecisionState, Reply, trim_white_space, utf16_length};
use raktar_messages::{
    Event, FromValue, MessageError, ReadModelChange, VALUE_VERSION, Value, record_field, write,
};

/// Spec 15 B172: the setting prefix marks this event as a settings file event.
pub const DISPLAY_NAME_SET_EVENT: &str = "setting.display_name_set";
/// Tag v0.1.0 wrote this event type before the setting prefix rename.
/// Keep it for replay and settings reset rules while new saves write `DISPLAY_NAME_SET_EVENT`.
pub const LEGACY_DISPLAY_NAME_SET_EVENT: &str = "environment.display_name_set";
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_file::{
        SETTINGS_FILE_RESET_EVENT, is_known_setting_event_type, is_setting_event_type,
    };
    use crate::{Command, apply, decide, rebuild};
    use raktar_messages::to_text;

    const TEST_STREAM: &str = "environment:env-legacy";
    const TEST_TIME: &str = "2026-12-25T10:00:00Z";
    const SAMPLE_NAME: &str = "Sample Desk";

    fn display_name_event(event_type: &str, name: &str, position: u64) -> Event {
        Event {
            event_sequence: 0,
            event_id: format!("evt-{position}"),
            command_id: Some(format!("cmd-{position}")),
            stream: TEST_STREAM.to_string(),
            stream_position: position,
            event_type: event_type.to_string(),
            occurred_at: TEST_TIME.to_string(),
            run_id: None,
            turn_step_id: None,
            payload: display_name_record(name),
        }
    }

    fn reset_event(position: u64) -> Event {
        Event {
            event_sequence: 0,
            event_id: format!("evt-reset-{position}"),
            command_id: Some(format!("cmd-reset-{position}")),
            stream: TEST_STREAM.to_string(),
            stream_position: position,
            event_type: SETTINGS_FILE_RESET_EVENT.to_string(),
            occurred_at: TEST_TIME.to_string(),
            run_id: None,
            turn_step_id: None,
            payload: Value::Record(Vec::new()),
        }
    }

    fn event_text(event: &Event) -> String {
        to_text(event).expect("encode event")
    }

    #[test]
    fn legacy_v0_1_0_display_name_event_replays_and_applies_like_current_event() {
        let old_event = display_name_event(LEGACY_DISPLAY_NAME_SET_EVENT, SAMPLE_NAME, 1);
        let new_event = display_name_event(DISPLAY_NAME_SET_EVENT, SAMPLE_NAME, 1);
        assert_eq!(
            apply(DecisionState::default(), &old_event),
            apply(DecisionState::default(), &new_event)
        );
        let from_old = rebuild(&[event_text(&old_event)]).expect("replay old event");
        let from_new = rebuild(&[event_text(&new_event)]).expect("replay new event");
        assert_eq!(from_old, from_new);
        assert_eq!(from_old.display_name(), Some(SAMPLE_NAME));

        let save = Command::SaveServerSettings(SaveServerSettings {
            command_id: "cmd-new".to_string(),
            event_id: "evt-new".to_string(),
            stream: TEST_STREAM.to_string(),
            occurred_at: TEST_TIME.to_string(),
            display_name: Some("Updated Desk".to_string()),
        });
        let decision = decide(&from_old, &save).expect("decide save");
        assert_eq!(decision.events[0].event_type, DISPLAY_NAME_SET_EVENT);
    }

    #[test]
    fn legacy_v0_1_0_display_name_event_shares_setting_key_and_reset_rules() {
        assert!(is_setting_event_type(LEGACY_DISPLAY_NAME_SET_EVENT));
        assert!(is_known_setting_event_type(LEGACY_DISPLAY_NAME_SET_EVENT));
        let over_limit = "x".repeat(DISPLAY_NAME_LIMIT + 1);
        let bad_old = event_text(&display_name_event(
            LEGACY_DISPLAY_NAME_SET_EVENT,
            &over_limit,
            1,
        ));
        let rejected = rebuild(std::slice::from_ref(&bad_old)).expect("bad last old rejects file");
        assert!(rejected.settings_file_rejected());

        let good_new = event_text(&display_name_event(DISPLAY_NAME_SET_EVENT, SAMPLE_NAME, 2));
        let superseded = rebuild(&[bad_old.clone(), good_new]).expect("new supersedes old");
        assert!(!superseded.settings_file_rejected());
        assert_eq!(superseded.display_name(), Some(SAMPLE_NAME));

        let reset = event_text(&reset_event(2));
        let after_reset = rebuild(&[bad_old, reset]).expect("reset clears old display name");
        assert!(!after_reset.settings_file_rejected());
        assert_eq!(after_reset.display_name(), None);
        assert_eq!(after_reset.environment_stream_position(), 2);
    }
}
