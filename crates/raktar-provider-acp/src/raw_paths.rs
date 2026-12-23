//! Read raw JSON of session updates and permission requests for changed paths.
//!
//! Rules: spec 05 B190, B191, B193 and B194.

use agent_client_protocol::v1::schema::{SessionNotification, ToolCallContent, ToolKind};
use serde_json::Value;

use crate::approval::{ToolCallData, ToolPathTracker};

pub(crate) fn record_update(tracker: &mut ToolPathTracker, params: &Value) {
    if serde_json::from_value::<SessionNotification>(params.clone()).is_err() {
        mark_whole_update_unknown(tracker, params);
        return;
    }
    let Some(update) = params.get("update").and_then(Value::as_object) else {
        mark_whole_update_unknown(tracker, params);
        return;
    };
    match update.get("sessionUpdate").and_then(Value::as_str) {
        Some("tool_call") | Some("tool_call_update") => record_tool_call_fields(tracker, update),
        _ => {}
    }
}

pub(crate) fn record_permission(tracker: &mut ToolPathTracker, params: &Value) {
    let Some(tool_call) = params.get("toolCall") else {
        tracker.set_pending_request(None);
        return;
    };
    let Some(fields) = tool_call.as_object() else {
        let mut overlay = ToolCallData::default();
        overlay.mark_unreadable();
        tracker.set_pending_request(Some(overlay));
        return;
    };
    let mut overlay = ToolCallData::default();
    record_call_fields(&mut overlay, fields);
    tracker.set_pending_request(Some(overlay));
}

fn mark_whole_update_unknown(tracker: &mut ToolPathTracker, params: &Value) {
    let id = params
        .get("update")
        .and_then(Value::as_object)
        .and_then(|update| update.get("toolCallId"))
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty());
    match id {
        Some(id) => tracker.mark_call_unknown(id),
        None => tracker.mark_all_unknown(),
    }
}

fn record_tool_call_fields(tracker: &mut ToolPathTracker, fields: &serde_json::Map<String, Value>) {
    let Some(id) = fields
        .get("toolCallId")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
    else {
        tracker.mark_all_unknown();
        return;
    };
    let call = tracker.call_mut(id);
    record_call_fields(call, fields);
}

fn record_call_fields(call: &mut ToolCallData, fields: &serde_json::Map<String, Value>) {
    if let Some(title) = fields.get("title").and_then(Value::as_str) {
        call.record_title(title);
    }
    if let Some(kind) = fields.get("kind")
        && !kind.is_null()
    {
        call.record_kind(tool_kind_from_raw(kind));
    }
    if let Some(input) = fields.get("rawInput")
        && !input.is_null()
    {
        call.record_input(input);
    }
    if let Some(locations) = fields.get("locations")
        && !locations.is_null()
    {
        record_locations(call, locations);
    }
    if let Some(content) = fields.get("content")
        && !content.is_null()
    {
        record_content(call, content);
    }
}

fn tool_kind_from_raw(value: &Value) -> ToolKind {
    let Some(text) = value.as_str() else {
        return ToolKind::Other;
    };
    serde_json::from_value::<ToolKind>(Value::String(text.to_owned())).unwrap_or(ToolKind::Other)
}

fn record_locations(call: &mut ToolCallData, value: &Value) {
    let Some(items) = value.as_array() else {
        call.mark_unreadable();
        return;
    };
    for item in items {
        let Some(location) = item.as_object() else {
            call.mark_unreadable();
            continue;
        };
        match location.get("path").and_then(Value::as_str) {
            Some(path) => call.record_changed_path(path),
            None => call.mark_unreadable(),
        }
    }
}

fn record_content(call: &mut ToolCallData, value: &Value) {
    let Some(items) = value.as_array() else {
        call.mark_unreadable();
        return;
    };
    for item in items {
        match serde_json::from_value::<ToolCallContent>(item.clone()) {
            Ok(ToolCallContent::Content(_)) => {}
            Ok(ToolCallContent::Diff(diff)) => {
                let Some(path) = diff.path.to_str() else {
                    call.mark_unreadable();
                    continue;
                };
                call.record_changed_path(path);
            }
            Ok(_) | Err(_) => call.mark_unreadable(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approval::{ApprovalToolKind, ChangedPaths, ToolPathTracker};
    use serde_json::json;

    #[test]
    // Spec 05 B193 and the differential run A1.
    fn a1_request_does_not_change_the_stored_call() {
        let mut tracker = ToolPathTracker::default();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "c",
                    "title": "Run",
                    "kind": "execute",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "toolCall": {
                    "toolCallId": "c",
                    "kind": "read",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        let first = tracker.approval_request("r1".to_owned(), "c");
        assert_eq!(first.tool_kind, ApprovalToolKind::Read);
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let second = tracker.approval_request("r2".to_owned(), "c");
        assert_eq!(second.tool_kind, ApprovalToolKind::Execute);
    }

    #[test]
    // Spec 05 B191 and the differential run A2.
    fn a2_damaged_update_gives_only_the_mark() {
        let mut tracker = ToolPathTracker::default();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "c",
                    "title": "Edit original",
                    "kind": "edit",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c",
                    "title": "Damaged title",
                    "kind": "read",
                    "rawInput": {"path": ["/tmp/inside.txt"]},
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let request = tracker.approval_request("r1".to_owned(), "c");
        assert_eq!(request.tool_kind, ApprovalToolKind::Edit);
        assert_eq!(request.prompt, "Edit original");
        assert_eq!(request.changed_paths, ChangedPaths::Unknown);
        assert!(request.paths_unknown);
    }
}
