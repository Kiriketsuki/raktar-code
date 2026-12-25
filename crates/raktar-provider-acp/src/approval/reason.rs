//! Agent reason extraction for approval requests (spec 12 B4, B19 and B21).

use serde_json::{Map, Value};

const REASON_FIELD: &str = "reason";
const DESCRIPTION_FIELD: &str = "description";
const JUSTIFICATION_FIELD: &str = "justification";
const REQUEST_REASON_FIELDS: [&str; 2] = [REASON_FIELD, DESCRIPTION_FIELD];
const INPUT_REASON_FIELDS: [&str; 3] = [REASON_FIELD, DESCRIPTION_FIELD, JUSTIFICATION_FIELD];

/// Parsed reason field from a tool call object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReasonField {
    Text(String),
    Blank,
    Null,
    Absent,
}

/// Extract a non-blank reason from top-level permission request params.
pub(crate) fn reason_from_params(params: &Value) -> Option<String> {
    let fields = params.as_object()?;
    first_non_blank(fields, &REQUEST_REASON_FIELDS)
}

/// Extract a non-blank reason from a tool call raw input object.
pub(crate) fn reason_from_input(input: &Value) -> Option<String> {
    let fields = input.as_object()?;
    first_non_blank(fields, &INPUT_REASON_FIELDS)
}

/// Inspect reason fields on a tool call object without marking damage.
pub(crate) fn reason_from_call_fields(fields: &Map<String, Value>) -> ReasonField {
    if let Some(text) = first_non_blank(fields, &REQUEST_REASON_FIELDS) {
        return ReasonField::Text(text);
    }
    let mut saw_null = false;
    for name in REQUEST_REASON_FIELDS {
        match fields.get(name) {
            Some(Value::String(_)) => return ReasonField::Blank,
            Some(Value::Null) => saw_null = true,
            _ => {}
        }
    }
    if saw_null {
        ReasonField::Null
    } else {
        ReasonField::Absent
    }
}

fn first_non_blank(fields: &Map<String, Value>, names: &[&str]) -> Option<String> {
    for name in names {
        if let Some(Value::String(text)) = fields.get(*name)
            && !text.trim().is_empty()
        {
            return Some(text.clone());
        }
    }
    None
}
