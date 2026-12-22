use crate::{CoreError, Decision, DecisionState, Reply};
use raktar_messages::{
    ErrorKind, Event, FromValue, MessageError, ReadModelChange, VALUE_VERSION, Value, read,
    record_field, write,
};

pub const KEYBOARD_BINDING_SAVED_EVENT: &str = "environment.keyboard_binding_saved";
pub const KEYBOARD_BINDING_RESET_EVENT: &str = "environment.keyboard_binding_reset";
pub const KEYBOARD_BINDING_KIND: &str = "keyboard_binding";
pub const NEW_THREAD_ACTION: &str = "new_thread";
pub const NEW_THREAD_PRIMARY_CHORD: &str = "primary+n";
pub const NEW_THREAD_SECONDARY_CHORD: &str = "primary+shift+o";
pub const NEW_THREAD_DEFAULT_CONDITION: &str = "terminal_not_focused";
const ACTION_FIELD: &str = "action";
const CHORD_FIELD: &str = "chord";
const CONDITION_FIELD: &str = "condition";
const REPLACES_FIELD: &str = "replaces";
const BINDING_FIELD: &str = "binding";
const REPLACED_BINDING_FIELD: &str = "replaced_binding";
const DEFAULT_BINDING_FIELD: &str = "default_binding";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardBindingRule {
    pub action: String,
    pub chord: String,
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedKeyboardBinding {
    pub binding: KeyboardBindingRule,
    pub replaces: Option<KeyboardBindingRule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveKeyboardBinding {
    pub command_id: String,
    pub event_id: String,
    pub stream: String,
    pub occurred_at: String,
    pub binding: KeyboardBindingRule,
    pub replaced_binding: Option<KeyboardBindingRule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetKeyboardBinding {
    pub command_id: String,
    pub event_id: String,
    pub stream: String,
    pub occurred_at: String,
    pub default_binding: KeyboardBindingRule,
    pub replaced_binding: KeyboardBindingRule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingPlatform {
    MacOs,
    Other,
}

pub fn default_new_thread_bindings() -> Vec<KeyboardBindingRule> {
    vec![
        KeyboardBindingRule {
            action: NEW_THREAD_ACTION.to_string(),
            chord: NEW_THREAD_PRIMARY_CHORD.to_string(),
            condition: Some(NEW_THREAD_DEFAULT_CONDITION.to_string()),
        },
        KeyboardBindingRule {
            action: NEW_THREAD_ACTION.to_string(),
            chord: NEW_THREAD_SECONDARY_CHORD.to_string(),
            condition: Some(NEW_THREAD_DEFAULT_CONDITION.to_string()),
        },
    ]
}

pub fn binding_conflicts(
    active: &[KeyboardBindingRule],
    candidate: &KeyboardBindingRule,
    platform: BindingPlatform,
) -> Vec<KeyboardBindingRule> {
    let Some(candidate_chord) = canonical_chord(&candidate.chord, platform) else {
        return Vec::new();
    };
    active
        .iter()
        .filter(|other| !same_binding(other, candidate))
        .filter(|other| {
            canonical_chord(&other.chord, platform).as_deref() == Some(candidate_chord.as_str())
        })
        .filter(|other| {
            conditions_conflict(candidate.condition.as_deref(), other.condition.as_deref())
        })
        .cloned()
        .collect()
}

pub fn decode_saved_keyboard_binding(record_text: &str) -> Result<SavedKeyboardBinding, CoreError> {
    let decoded =
        read(record_text).map_err(|error| CoreError::Message(MessageError::Read(error)))?;
    if decoded.value_version != VALUE_VERSION {
        return Err(CoreError::Message(MessageError::UnsupportedValueVersion {
            found: decoded.value_version,
            expected: VALUE_VERSION,
        }));
    }
    let binding = rule_from_flat(&decoded.value)?;
    let replaces = optional_field(&decoded.value, REPLACES_FIELD)?
        .map(rule_from_value)
        .transpose()?;
    Ok(SavedKeyboardBinding { binding, replaces })
}

pub(crate) fn decide_save_keyboard_binding(
    state: &DecisionState,
    command: &SaveKeyboardBinding,
) -> Result<Decision, CoreError> {
    validate_rule(&command.binding)?;
    if let Some(replaced) = &command.replaced_binding {
        validate_rule(replaced)?;
    }
    let stream_position = next_stream_position(state)?;
    let next_bindings = save_overrides(
        state.saved_keyboard_bindings(),
        command.binding.clone(),
        command.replaced_binding.clone(),
    );
    let payload = save_payload(&command.binding, command.replaced_binding.as_ref());
    let event = event_parts(
        command.command_id.clone(),
        command.event_id.clone(),
        command.stream.clone(),
        command.occurred_at.clone(),
        stream_position,
        KEYBOARD_BINDING_SAVED_EVENT,
        payload,
    );
    let read_model_changes =
        binding_read_model_changes(state.saved_keyboard_bindings(), &next_bindings)?;
    Ok(Decision {
        events: vec![event],
        read_model_changes,
        reply: Reply::KeyboardBindingSaved {
            binding: command.binding.clone(),
        },
        dropped_rule_count: 0,
    })
}

pub(crate) fn decide_reset_keyboard_binding(
    state: &DecisionState,
    command: &ResetKeyboardBinding,
) -> Result<Decision, CoreError> {
    validate_rule(&command.default_binding)?;
    validate_rule(&command.replaced_binding)?;
    let stream_position = next_stream_position(state)?;
    let next_bindings = reset_overrides(
        state.saved_keyboard_bindings(),
        &command.default_binding,
        &command.replaced_binding,
    );
    let payload = reset_payload(&command.default_binding, &command.replaced_binding);
    let event = event_parts(
        command.command_id.clone(),
        command.event_id.clone(),
        command.stream.clone(),
        command.occurred_at.clone(),
        stream_position,
        KEYBOARD_BINDING_RESET_EVENT,
        payload,
    );
    let read_model_changes =
        binding_read_model_changes(state.saved_keyboard_bindings(), &next_bindings)?;
    Ok(Decision {
        events: vec![event],
        read_model_changes,
        reply: Reply::KeyboardBindingReset {
            binding: command.default_binding.clone(),
        },
        dropped_rule_count: 0,
    })
}

pub(crate) fn apply_keyboard_binding_saved(
    state: DecisionState,
    event: &Event,
) -> Result<DecisionState, CoreError> {
    let (binding, replaced) = parse_save_payload(&event.payload)?;
    validate_rule(&binding)?;
    if let Some(replaced) = &replaced {
        validate_rule(replaced)?;
    }
    let next_bindings = save_overrides(state.saved_keyboard_bindings(), binding, replaced);
    let mut next_state = state;
    next_state.keyboard_bindings = next_bindings;
    next_state.environment_stream_position = event.stream_position;
    Ok(next_state)
}

pub(crate) fn apply_keyboard_binding_reset(
    state: DecisionState,
    event: &Event,
) -> Result<DecisionState, CoreError> {
    let (default_binding, replaced_binding) = parse_reset_payload(&event.payload)?;
    validate_rule(&default_binding)?;
    validate_rule(&replaced_binding)?;
    let next_bindings = reset_overrides(
        state.saved_keyboard_bindings(),
        &default_binding,
        &replaced_binding,
    );
    let mut next_state = state;
    next_state.keyboard_bindings = next_bindings;
    next_state.environment_stream_position = event.stream_position;
    Ok(next_state)
}

fn validate_rule(rule: &KeyboardBindingRule) -> Result<(), CoreError> {
    if rule.action.is_empty() {
        return Err(CoreError::KeyboardBindingActionEmpty);
    }
    if rule.chord.is_empty() {
        return Err(CoreError::KeyboardBindingChordEmpty);
    }
    Ok(())
}

fn next_stream_position(state: &DecisionState) -> Result<u64, CoreError> {
    state
        .environment_stream_position
        .checked_add(1)
        .ok_or(CoreError::StreamPositionOverflow)
}

fn save_overrides(
    current: &[SavedKeyboardBinding],
    binding: KeyboardBindingRule,
    replaced: Option<KeyboardBindingRule>,
) -> Vec<SavedKeyboardBinding> {
    let mut next = current.to_vec();
    if let Some(replaced_rule) = replaced {
        if let Some(entry) = next.iter_mut().find(|entry| entry.binding == replaced_rule) {
            entry.binding = binding;
            return next;
        }
        if let Some(entry) = next
            .iter_mut()
            .find(|entry| entry.replaces.as_ref() == Some(&replaced_rule))
        {
            entry.binding = binding;
            return next;
        }
        next.push(SavedKeyboardBinding {
            binding,
            replaces: Some(replaced_rule),
        });
    } else if !next.iter().any(|entry| entry.binding == binding) {
        next.push(SavedKeyboardBinding {
            binding,
            replaces: None,
        });
    }
    next
}

fn reset_overrides(
    current: &[SavedKeyboardBinding],
    default_binding: &KeyboardBindingRule,
    replaced_binding: &KeyboardBindingRule,
) -> Vec<SavedKeyboardBinding> {
    let mut next = current.to_vec();
    if let Some(index) = next
        .iter()
        .position(|entry| entry.binding == *replaced_binding)
    {
        next.remove(index);
        return next;
    }
    if let Some(index) = next
        .iter()
        .position(|entry| entry.replaces.as_ref() == Some(default_binding))
    {
        next.remove(index);
    }
    next
}

fn binding_read_model_changes(
    old: &[SavedKeyboardBinding],
    new: &[SavedKeyboardBinding],
) -> Result<Vec<ReadModelChange>, CoreError> {
    let old_rows = encoded_rows(old)?;
    let new_rows = encoded_rows(new)?;
    let mut changes = Vec::new();
    for (old_key, _) in &old_rows {
        if !new_rows.iter().any(|(new_key, _)| new_key == old_key) {
            changes.push(ReadModelChange::Delete {
                kind: KEYBOARD_BINDING_KIND.to_string(),
                key: old_key.clone(),
            });
        }
    }
    for (new_key, new_text) in &new_rows {
        let same = old_rows
            .iter()
            .any(|(old_key, old_text)| old_key == new_key && old_text == new_text);
        if !same {
            changes.push(ReadModelChange::Put {
                kind: KEYBOARD_BINDING_KIND.to_string(),
                key: new_key.clone(),
                record_text: new_text.clone(),
            });
        }
    }
    Ok(changes)
}

fn encoded_rows(bindings: &[SavedKeyboardBinding]) -> Result<Vec<(String, String)>, CoreError> {
    let mut rows = Vec::with_capacity(bindings.len());
    for saved in bindings {
        let slot = saved.replaces.as_ref().unwrap_or(&saved.binding);
        let key = value_text(&rule_value(slot))?;
        let record_text = value_text(&saved_binding_value(saved))?;
        rows.push((key, record_text));
    }
    Ok(rows)
}

fn saved_binding_value(saved: &SavedKeyboardBinding) -> Value {
    let mut fields = rule_fields_value(&saved.binding);
    if let Some(replaces) = &saved.replaces {
        fields.push((REPLACES_FIELD.to_string(), rule_value(replaces)));
    }
    Value::Record(fields)
}

fn rule_value(rule: &KeyboardBindingRule) -> Value {
    Value::Record(rule_fields_value(rule))
}

fn rule_fields_value(rule: &KeyboardBindingRule) -> Vec<(String, Value)> {
    let mut fields = vec![
        (ACTION_FIELD.to_string(), Value::Text(rule.action.clone())),
        (CHORD_FIELD.to_string(), Value::Text(rule.chord.clone())),
    ];
    if let Some(condition) = &rule.condition {
        fields.push((CONDITION_FIELD.to_string(), Value::Text(condition.clone())));
    }
    fields
}

fn value_text(value: &Value) -> Result<String, CoreError> {
    write(value, VALUE_VERSION).map_err(|error| CoreError::Message(MessageError::Write(error)))
}

fn save_payload(binding: &KeyboardBindingRule, replaced: Option<&KeyboardBindingRule>) -> Value {
    let mut fields = vec![(BINDING_FIELD.to_string(), rule_value(binding))];
    if let Some(replaced) = replaced {
        fields.push((REPLACED_BINDING_FIELD.to_string(), rule_value(replaced)));
    }
    Value::Record(fields)
}

fn reset_payload(default_binding: &KeyboardBindingRule, replaced: &KeyboardBindingRule) -> Value {
    Value::Record(vec![
        (
            DEFAULT_BINDING_FIELD.to_string(),
            rule_value(default_binding),
        ),
        (REPLACED_BINDING_FIELD.to_string(), rule_value(replaced)),
    ])
}

fn parse_save_payload(
    payload: &Value,
) -> Result<(KeyboardBindingRule, Option<KeyboardBindingRule>), CoreError> {
    let binding = rule_from_value(required_field(payload, BINDING_FIELD)?)?;
    let replaced = optional_field(payload, REPLACED_BINDING_FIELD)?
        .map(rule_from_value)
        .transpose()?;
    Ok((binding, replaced))
}

fn parse_reset_payload(
    payload: &Value,
) -> Result<(KeyboardBindingRule, KeyboardBindingRule), CoreError> {
    let default_binding = rule_from_value(required_field(payload, DEFAULT_BINDING_FIELD)?)?;
    let replaced_binding = rule_from_value(required_field(payload, REPLACED_BINDING_FIELD)?)?;
    Ok((default_binding, replaced_binding))
}

fn rule_from_flat(value: &Value) -> Result<KeyboardBindingRule, CoreError> {
    let action = required_text(value, ACTION_FIELD)?;
    let chord = required_text(value, CHORD_FIELD)?;
    let condition = optional_field(value, CONDITION_FIELD)?
        .map(text_from_value)
        .transpose()?;
    Ok(KeyboardBindingRule {
        action,
        chord,
        condition,
    })
}

fn rule_from_value(value: &Value) -> Result<KeyboardBindingRule, CoreError> {
    rule_from_flat(value)
}

fn required_field<'a>(value: &'a Value, name: &str) -> Result<&'a Value, CoreError> {
    record_field(value, name).map_err(|error| CoreError::Message(MessageError::Value(error)))
}

fn optional_field<'a>(value: &'a Value, name: &str) -> Result<Option<&'a Value>, CoreError> {
    match record_field(value, name) {
        Ok(field) => Ok(Some(field)),
        Err(error) if error.kind == ErrorKind::MissingField => Ok(None),
        Err(error) => Err(CoreError::Message(MessageError::Value(error))),
    }
}

fn required_text(value: &Value, name: &str) -> Result<String, CoreError> {
    let field = required_field(value, name)?;
    text_from_value(field)
}

fn text_from_value(value: &Value) -> Result<String, CoreError> {
    String::from_value(value.clone())
        .map_err(|error| CoreError::Message(MessageError::Value(error)))
}

fn event_parts(
    command_id: String,
    event_id: String,
    stream: String,
    occurred_at: String,
    stream_position: u64,
    event_type: &str,
    payload: Value,
) -> Event {
    Event {
        event_sequence: 0,
        event_id,
        command_id: Some(command_id),
        stream,
        stream_position,
        event_type: event_type.to_string(),
        occurred_at,
        run_id: None,
        turn_step_id: None,
        payload,
    }
}

fn same_binding(left: &KeyboardBindingRule, right: &KeyboardBindingRule) -> bool {
    left == right
}

fn conditions_conflict(left: Option<&str>, right: Option<&str>) -> bool {
    left.is_none() || right.is_none() || left == right
}

fn canonical_chord(chord: &str, platform: BindingPlatform) -> Option<String> {
    let parts: Vec<&str> = chord.split('+').collect();
    let (key, modifiers) = parts.split_last()?;
    let key = key.trim().to_ascii_lowercase();
    if key.is_empty() {
        return None;
    }
    let mut normalized = Vec::with_capacity(modifiers.len());
    for modifier in modifiers {
        let token = modifier.trim().to_ascii_lowercase();
        if token.is_empty() {
            return None;
        }
        normalized.push(normalize_modifier(&token, platform));
    }
    normalized.sort();
    normalized.dedup();
    if normalized.is_empty() {
        Some(key)
    } else {
        Some(format!("{}+{key}", normalized.join("+")))
    }
}

fn normalize_modifier(token: &str, platform: BindingPlatform) -> String {
    match token {
        "primary" => match platform {
            BindingPlatform::MacOs => "command",
            BindingPlatform::Other => "control",
        }
        .to_string(),
        "cmd" | "command" | "meta" | "super" => "command".to_string(),
        "ctrl" | "control" => "control".to_string(),
        "alt" | "option" => "alt".to_string(),
        other => other.to_string(),
    }
}
