//! Read raw JSON of session updates and permission requests for changed paths.
//!
//! Rules: spec 05 B190, B191, B193 and B194.

use agent_client_protocol::v1::schema::{ContentBlock, ToolKind};
use serde_json::Value;

use crate::approval::{
    ReasonField, ToolCallData, ToolPathTracker, reason_from_call_fields, reason_from_params,
};

pub(crate) fn record_update(tracker: &mut ToolPathTracker, params: &Value) {
    record_update_with(tracker, params, true);
}

pub(crate) fn record_update_between_turns(tracker: &mut ToolPathTracker, params: &Value) {
    record_update_with(tracker, params, false);
}

fn record_update_with(tracker: &mut ToolPathTracker, params: &Value, mark_unnamed: bool) {
    let Some(update) = params.get("update").and_then(Value::as_object) else {
        mark_whole_update_unknown(tracker, params, mark_unnamed);
        return;
    };
    match update.get("sessionUpdate") {
        Some(Value::String(kind)) if kind == "tool_call" || kind == "tool_call_update" => {
            record_tool_update(tracker, update, mark_unnamed);
        }
        Some(Value::String(kind)) if kind == "tool_call_content_chunk" => {
            mark_whole_update_unknown(tracker, params, mark_unnamed);
        }
        Some(Value::String(_)) => {}
        _ => mark_whole_update_unknown(tracker, params, mark_unnamed),
    }
}

pub(crate) fn record_bad_session_update(
    tracker: &mut ToolPathTracker,
    params: &Value,
    mark_unnamed: bool,
) {
    let kind = params
        .get("update")
        .and_then(Value::as_object)
        .and_then(|update| update.get("sessionUpdate"));
    match kind {
        Some(Value::String(text))
            if text != "tool_call"
                && text != "tool_call_update"
                && text != "tool_call_content_chunk" => {}
        _ => mark_whole_update_unknown(tracker, params, mark_unnamed),
    }
}

pub(crate) fn record_permission(tracker: &mut ToolPathTracker, params: &Value) {
    let request_reason = reason_from_params(params);
    let Some(tool_call) = params.get("toolCall") else {
        tracker.clear_pending_request();
        return;
    };
    let Some(fields) = tool_call.as_object() else {
        let mut overlay = ToolCallData::default();
        overlay.mark_unreadable();
        overlay.record_request_reason(request_reason);
        tracker.set_pending_request(Some(overlay), true);
        return;
    };
    let mut overlay = ToolCallData::default();
    let damaged = parse_call_fields(&mut overlay, fields, ParseMode::Request);
    overlay.record_request_reason(request_reason);
    tracker.set_pending_request(Some(overlay), damaged);
}

fn mark_whole_update_unknown(tracker: &mut ToolPathTracker, params: &Value, mark_unnamed: bool) {
    let id = params
        .get("update")
        .and_then(Value::as_object)
        .and_then(|update| update.get("toolCallId"))
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty());
    match id {
        Some(id) => tracker.mark_call_unknown(id),
        None if mark_unnamed => tracker.mark_all_unknown(),
        None => {}
    }
}

fn record_tool_update(
    tracker: &mut ToolPathTracker,
    fields: &serde_json::Map<String, Value>,
    mark_unnamed: bool,
) {
    let Some(id) = fields
        .get("toolCallId")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
    else {
        if mark_unnamed {
            tracker.mark_all_unknown();
        }
        return;
    };
    let mut overlay = ToolCallData::default();
    let damaged = parse_call_fields(&mut overlay, fields, ParseMode::Update);
    if damaged {
        tracker.call_mut(id).apply_damaged(&overlay);
        tracker.add_mark(id);
    } else {
        tracker.call_mut(id).apply_valid(overlay);
        tracker.record_call_activity_files(id);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParseMode {
    Update,
    Request,
}

fn parse_call_fields(
    call: &mut ToolCallData,
    fields: &serde_json::Map<String, Value>,
    mode: ParseMode,
) -> bool {
    let mut damaged = parse_title(call, fields, mode) | parse_kind(call, fields, mode);
    parse_reason(call, fields, mode);
    damaged |= text_field_damaged(fields, "status") | text_field_damaged(fields, "name");
    damaged |= fields
        .get("_meta")
        .is_some_and(|meta| !meta.is_null() && !meta.is_object());
    if let Some(input) = fields.get("rawInput")
        && !input.is_null()
    {
        call.record_input(input);
    }
    if let Some(locations) = fields.get("locations")
        && !locations.is_null()
    {
        damaged |= parse_locations(call, locations);
    }
    if let Some(content) = fields.get("content")
        && !content.is_null()
    {
        damaged |= parse_content(call, content);
    }
    damaged
}

fn parse_title(
    call: &mut ToolCallData,
    fields: &serde_json::Map<String, Value>,
    mode: ParseMode,
) -> bool {
    match fields.get("title") {
        Some(Value::Null) if mode == ParseMode::Update => {
            call.clear_title();
            false
        }
        Some(Value::Null) => false,
        Some(Value::String(text)) => {
            if is_blank(text) {
                if mode == ParseMode::Request {
                    call.clear_title();
                }
            } else {
                call.record_title(text);
            }
            false
        }
        Some(_) => true,
        None => false,
    }
}

fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

fn parse_reason(call: &mut ToolCallData, fields: &serde_json::Map<String, Value>, mode: ParseMode) {
    match reason_from_call_fields(fields) {
        ReasonField::Text(text) => call.record_reason(text),
        ReasonField::Blank if mode == ParseMode::Request => call.clear_reason(),
        ReasonField::Null if mode == ParseMode::Update => call.clear_reason(),
        ReasonField::Blank | ReasonField::Null | ReasonField::Absent => {}
    }
}

fn parse_kind(
    call: &mut ToolCallData,
    fields: &serde_json::Map<String, Value>,
    mode: ParseMode,
) -> bool {
    match fields.get("kind") {
        Some(Value::Null) if mode == ParseMode::Update => {
            call.clear_kind();
            false
        }
        Some(Value::Null) => false,
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                call.record_kind(tool_kind_from_raw(trimmed));
            }
            false
        }
        Some(_) => {
            call.record_unknown_kind_damaged();
            true
        }
        None => false,
    }
}

fn text_field_damaged(fields: &serde_json::Map<String, Value>, name: &str) -> bool {
    fields
        .get(name)
        .is_some_and(|value| !value.is_null() && !value.is_string())
}

fn tool_kind_from_raw(text: &str) -> ToolKind {
    serde_json::from_value::<ToolKind>(Value::String(text.to_owned())).unwrap_or(ToolKind::Other)
}

fn parse_locations(call: &mut ToolCallData, value: &Value) -> bool {
    let Some(items) = value.as_array() else {
        return true;
    };
    let mut damaged = false;
    for item in items {
        let Some(location) = item.as_object() else {
            damaged = true;
            continue;
        };
        if let Some(meta) = location.get("_meta")
            && !meta.is_null()
            && !meta.is_object()
        {
            damaged = true;
        }
        if let Some(line) = location.get("line")
            && !line.is_null()
            && line.as_u64().is_none()
        {
            damaged = true;
        }
        match location.get("path") {
            Some(Value::String(path)) => call.record_changed_path(path),
            _ => damaged = true,
        }
    }
    damaged
}

fn parse_content(call: &mut ToolCallData, value: &Value) -> bool {
    let Some(items) = value.as_array() else {
        return true;
    };
    let mut damaged = false;
    for item in items {
        damaged |= parse_content_entry(call, item);
    }
    damaged
}

fn parse_content_entry(call: &mut ToolCallData, item: &Value) -> bool {
    let Some(object) = item.as_object() else {
        return true;
    };
    if let Some(meta) = object.get("_meta")
        && !meta.is_null()
        && !meta.is_object()
    {
        return true;
    }
    match object.get("type") {
        None => true,
        Some(Value::Null) => true,
        Some(Value::String(kind)) => match kind.as_str() {
            "content" => content_entry_damaged(object),
            "diff" => parse_diff(call, object),
            // Spec 05 B198: our client offers no terminal calls and no subagents.
            // A terminal entry can change more than its locations say, so paths count as unknown.
            // Resources and resource links are Content blocks and pass.
            "terminal" => {
                if object.get("terminalId").is_some_and(Value::is_string) {
                    call.mark_unreadable();
                    false
                } else {
                    true
                }
            }
            "session" => {
                if object.get("sessionId").is_some_and(Value::is_string) {
                    call.mark_unreadable();
                    false
                } else {
                    true
                }
            }
            _ => {
                call.mark_unreadable();
                false
            }
        },
        Some(_) => true,
    }
}

fn parse_diff(call: &mut ToolCallData, object: &serde_json::Map<String, Value>) -> bool {
    let mut damaged = false;
    if let Some(meta) = object.get("_meta")
        && !meta.is_null()
        && !meta.is_object()
    {
        damaged = true;
    }
    if let Some(old_text) = object.get("oldText")
        && !old_text.is_null()
        && !old_text.is_string()
    {
        damaged = true;
    }
    let changes_list = parse_diff_changes(call, object);
    match object.get("path") {
        Some(Value::String(path)) => call.record_changed_path(path),
        _ if !changes_list => damaged = true,
        _ => {}
    }
    if !changes_list && !object.get("newText").is_some_and(Value::is_string) {
        damaged = true;
    }
    damaged
}

fn parse_diff_changes(call: &mut ToolCallData, object: &serde_json::Map<String, Value>) -> bool {
    match object.get("changes") {
        None | Some(Value::Null) => false,
        Some(Value::Array(_)) => {
            call.mark_unreadable();
            true
        }
        Some(_) => {
            call.mark_unreadable();
            false
        }
    }
}

fn content_entry_damaged(object: &serde_json::Map<String, Value>) -> bool {
    match object.get("content") {
        None => true,
        Some(Value::Null) => true,
        Some(Value::Object(inner)) => content_block_damaged(inner),
        Some(_) => true,
    }
}

fn content_block_damaged(inner: &serde_json::Map<String, Value>) -> bool {
    let Some(Value::String(block_type)) = inner.get("type") else {
        return true;
    };
    if !is_known_block_type(block_type) {
        return false;
    }
    if serde_json::from_value::<ContentBlock>(Value::Object(inner.clone())).is_err() {
        return true;
    }
    let mut damaged =
        !meta_record(inner.get("_meta")) || annotations_damaged(inner.get("annotations"));
    damaged |= match block_type.as_str() {
        "image" => !optional_string(inner.get("uri")),
        "resource_link" => resource_link_block_damaged(inner),
        "resource" => resource_block_damaged(inner),
        _ => false,
    };
    damaged
}

fn is_known_block_type(block_type: &str) -> bool {
    matches!(
        block_type,
        "text" | "image" | "audio" | "resource_link" | "resource"
    )
}

fn resource_link_block_damaged(inner: &serde_json::Map<String, Value>) -> bool {
    let mut damaged = !optional_string(inner.get("description"))
        || !optional_string(inner.get("mimeType"))
        || !optional_string(inner.get("title"));
    if let Some(size) = inner.get("size")
        && !size.is_null()
        && size.as_i64().is_none()
    {
        damaged = true;
    }
    damaged
}

fn resource_block_damaged(inner: &serde_json::Map<String, Value>) -> bool {
    let Some(resource) = inner.get("resource").and_then(Value::as_object) else {
        return false;
    };
    !optional_string(resource.get("mimeType")) || !meta_record(resource.get("_meta"))
}

fn meta_record(value: Option<&Value>) -> bool {
    value.is_none_or(|meta| meta.is_null() || meta.is_object())
}

fn optional_string(value: Option<&Value>) -> bool {
    value.is_none_or(|text| text.is_null() || text.is_string())
}

fn annotations_damaged(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Object(map)) => {
            let bad_meta = !meta_record(map.get("_meta"));
            let bad_audience = map.get("audience").is_some_and(|audience| {
                if audience.is_null() {
                    false
                } else if let Some(items) = audience.as_array() {
                    items
                        .iter()
                        .any(|item| !matches!(item.as_str(), Some("user" | "assistant")))
                } else {
                    true
                }
            });
            let bad_modified = !optional_string(map.get("lastModified"));
            let bad_priority = map
                .get("priority")
                .is_some_and(|priority| !priority.is_null() && priority.as_f64().is_none());
            bad_meta || bad_audience || bad_modified || bad_priority
        }
        Some(_) => true,
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod card_tests;

#[cfg(test)]
mod request_tests;

#[cfg(test)]
mod content_tests;
