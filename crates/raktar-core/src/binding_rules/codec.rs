use super::{BINDING_RULE_KIND, BindingRule as Rule, BindingRuleError as Error};
use raktar_messages::{
    ErrorKind, FromValue, MessageError, ReadModelChange, VALUE_VERSION, Value, read, record_field,
    write,
};

const ACTION_FIELD: &str = "action";
const CHORD_FIELD: &str = "chord";
const CONDITION_FIELD: &str = "condition";
const BINDING_FIELD: &str = "binding";
const DEFAULT_BINDING_FIELD: &str = "default_binding";
const REPLACED_BINDING_FIELD: &str = "replaced_binding";
const ADDED_DEFAULTS_FIELD: &str = "added_defaults";
const ROW_KEY_WIDTH: usize = 3;

pub(crate) struct EventChange {
    pub(crate) rule: Rule,
    pub(crate) replaced: Option<Rule>,
    pub(crate) added_defaults: Vec<Rule>,
}

pub(crate) fn saved_event_payload(
    rule: &Rule,
    replaced: Option<&Rule>,
    added_defaults: &[Rule],
) -> Value {
    payload_with_rule(BINDING_FIELD, rule, replaced, added_defaults)
}

pub(crate) fn reset_event_payload(
    default_binding: &Rule,
    replaced: &Rule,
    added_defaults: &[Rule],
) -> Value {
    payload_with_rule(
        DEFAULT_BINDING_FIELD,
        default_binding,
        Some(replaced),
        added_defaults,
    )
}

fn payload_with_rule(
    field: &str,
    rule: &Rule,
    replaced: Option<&Rule>,
    added_defaults: &[Rule],
) -> Value {
    let mut fields = vec![(field.to_string(), rule_to_value(rule))];
    if let Some(replaced) = replaced {
        fields.push((REPLACED_BINDING_FIELD.to_string(), rule_to_value(replaced)));
    }
    let defaults = added_defaults.iter().map(rule_to_value).collect();
    fields.push((ADDED_DEFAULTS_FIELD.to_string(), Value::List(defaults)));
    Value::Record(fields)
}

pub(crate) fn parse_saved_payload(payload: &Value) -> Result<EventChange, Error> {
    let rule = parse_rule_field(payload, BINDING_FIELD)?;
    let replaced = optional_field(payload, REPLACED_BINDING_FIELD)?
        .map(rule_from_value)
        .transpose()?;
    let added_defaults = parse_rule_list(payload, ADDED_DEFAULTS_FIELD)?;
    Ok(EventChange {
        rule,
        replaced,
        added_defaults,
    })
}

pub(crate) fn parse_reset_payload(payload: &Value) -> Result<EventChange, Error> {
    let rule = parse_rule_field(payload, DEFAULT_BINDING_FIELD)?;
    let replaced = Some(rule_from_value(required_field(
        payload,
        REPLACED_BINDING_FIELD,
    )?)?);
    let added_defaults = parse_rule_list(payload, ADDED_DEFAULTS_FIELD)?;
    Ok(EventChange {
        rule,
        replaced,
        added_defaults,
    })
}

fn parse_rule_field(payload: &Value, name: &str) -> Result<Rule, Error> {
    rule_from_value(required_field(payload, name)?)
}

fn parse_rule_list(payload: &Value, name: &str) -> Result<Vec<Rule>, Error> {
    let field = required_field(payload, name)?;
    let Value::List(items) = field else {
        return Err(Error::MalformedEventPayload);
    };
    items.iter().map(rule_from_value).collect()
}

fn rule_to_value(rule: &Rule) -> Value {
    let mut fields = vec![
        (ACTION_FIELD.to_string(), Value::Text(rule.action.clone())),
        (CHORD_FIELD.to_string(), Value::Text(rule.chord.clone())),
    ];
    if let Some(condition) = &rule.condition {
        fields.push((CONDITION_FIELD.to_string(), Value::Text(condition.clone())));
    }
    Value::Record(fields)
}

fn rule_from_value(value: &Value) -> Result<Rule, Error> {
    let action = required_text(value, ACTION_FIELD)?;
    let chord = required_text(value, CHORD_FIELD)?;
    let condition = optional_field(value, CONDITION_FIELD)?
        .map(text_from_value)
        .transpose()?;
    Ok(Rule {
        action,
        chord,
        condition,
    })
}

fn required_field<'a>(value: &'a Value, name: &str) -> Result<&'a Value, Error> {
    record_field(value, name).map_err(|error| Error::Message(MessageError::Value(error)))
}

fn optional_field<'a>(value: &'a Value, name: &str) -> Result<Option<&'a Value>, Error> {
    match record_field(value, name) {
        Ok(field) => Ok(Some(field)),
        Err(error) if error.kind == ErrorKind::MissingField => Ok(None),
        Err(error) => Err(Error::Message(MessageError::Value(error))),
    }
}

fn required_text(value: &Value, name: &str) -> Result<String, Error> {
    text_from_value(required_field(value, name)?)
}

fn text_from_value(value: &Value) -> Result<String, Error> {
    String::from_value(value.clone()).map_err(|error| Error::Message(MessageError::Value(error)))
}

pub fn decode_saved_binding_rule(record_text: &str) -> Result<Rule, Error> {
    let decoded = read(record_text).map_err(|error| Error::Message(MessageError::Read(error)))?;
    if decoded.value_version != VALUE_VERSION {
        return Err(Error::Message(MessageError::UnsupportedValueVersion {
            found: decoded.value_version,
            expected: VALUE_VERSION,
        }));
    }
    rule_from_value(&decoded.value)
}

fn rule_record_text(rule: &Rule) -> Result<String, Error> {
    write(&rule_to_value(rule), VALUE_VERSION)
        .map_err(|error| Error::Message(MessageError::Write(error)))
}

fn row_key(index: usize) -> String {
    format!("{index:0width$}", width = ROW_KEY_WIDTH)
}

fn saved_rows(saved: &[Rule]) -> Result<Vec<(String, String)>, Error> {
    let mut rows = Vec::with_capacity(saved.len());
    for (index, rule) in saved.iter().enumerate() {
        rows.push((row_key(index), rule_record_text(rule)?));
    }
    Ok(rows)
}

pub(crate) fn binding_read_model_changes(
    old: &[Rule],
    new: &[Rule],
) -> Result<Vec<ReadModelChange>, Error> {
    let old_rows = saved_rows(old)?;
    let new_rows = saved_rows(new)?;
    let mut changes = Vec::new();
    for (old_key, _) in &old_rows {
        if !new_rows.iter().any(|(new_key, _)| new_key == old_key) {
            changes.push(ReadModelChange::Delete {
                kind: BINDING_RULE_KIND.to_string(),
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
                kind: BINDING_RULE_KIND.to_string(),
                key: new_key.clone(),
                record_text: new_text.clone(),
                thread_id: None,
                place: None,
            });
        }
    }
    Ok(changes)
}
