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
        Some("tool_call") | Some("tool_call_update") => record_tool_update(tracker, update),
        _ => {}
    }
}

pub(crate) fn record_permission(tracker: &mut ToolPathTracker, params: &Value) {
    let Some(tool_call) = params.get("toolCall") else {
        tracker.clear_pending_request();
        return;
    };
    let Some(fields) = tool_call.as_object() else {
        let mut overlay = ToolCallData::default();
        overlay.mark_unreadable();
        tracker.set_pending_request(Some(overlay), true);
        return;
    };
    let mut overlay = ToolCallData::default();
    let damaged = parse_call_fields(&mut overlay, fields, ParseMode::Request);
    tracker.set_pending_request(Some(overlay), damaged);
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

fn record_tool_update(tracker: &mut ToolPathTracker, fields: &serde_json::Map<String, Value>) {
    let Some(id) = fields
        .get("toolCallId")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
    else {
        tracker.mark_all_unknown();
        return;
    };
    let mut overlay = ToolCallData::default();
    let damaged = parse_call_fields(&mut overlay, fields, ParseMode::Update);
    let call = tracker.call_mut(id);
    if damaged {
        call.apply_damaged(&overlay);
    } else {
        call.apply_valid(overlay);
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
    let mut damaged = false;
    if let Some(title) = fields.get("title").and_then(Value::as_str) {
        call.record_title(title);
    }
    if let Some(kind) = fields.get("kind") {
        if kind.is_null() {
            if mode == ParseMode::Update {
                call.clear_kind();
            }
        } else {
            call.record_kind(tool_kind_from_raw(kind));
        }
    }
    if let Some(input) = fields.get("rawInput")
        && !input.is_null()
    {
        damaged |= call.record_input(input);
    }
    if let Some(locations) = fields.get("locations")
        && !locations.is_null()
    {
        damaged |= record_locations(call, locations);
    }
    if let Some(content) = fields.get("content")
        && !content.is_null()
    {
        damaged |= record_content(call, content);
    }
    damaged
}

fn tool_kind_from_raw(value: &Value) -> ToolKind {
    let Some(text) = value.as_str() else {
        return ToolKind::Other;
    };
    serde_json::from_value::<ToolKind>(Value::String(text.to_owned())).unwrap_or(ToolKind::Other)
}

fn record_locations(call: &mut ToolCallData, value: &Value) -> bool {
    let Some(items) = value.as_array() else {
        return true;
    };
    let mut damaged = false;
    for item in items {
        let Some(location) = item.as_object() else {
            damaged = true;
            continue;
        };
        match location.get("path").and_then(Value::as_str) {
            Some(path) => call.record_changed_path(path),
            None => damaged = true,
        }
    }
    damaged
}

fn record_content(call: &mut ToolCallData, value: &Value) -> bool {
    let Some(items) = value.as_array() else {
        return true;
    };
    let mut damaged = false;
    for item in items {
        match serde_json::from_value::<ToolCallContent>(item.clone()) {
            Ok(ToolCallContent::Content(_)) => {}
            Ok(ToolCallContent::Diff(diff)) => {
                let Some(path) = diff.path.to_str() else {
                    damaged = true;
                    continue;
                };
                call.record_changed_path(path);
            }
            Ok(_) | Err(_) => damaged = true,
        }
    }
    damaged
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

    #[test]
    // Spec 05 B193 and the differential run A3.
    fn a3_kind_null_in_update_clears_and_in_request_leaves_out() {
        let mut tracker = ToolPathTracker::default();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "c",
                    "title": "Edit",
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
                    "kind": null,
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let cleared = tracker.approval_request("r1".to_owned(), "c");
        assert_eq!(cleared.tool_kind, ApprovalToolKind::Other);

        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c",
                    "kind": "edit",
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "toolCall": {"toolCallId": "c", "kind": null},
            }),
        );
        let request_null = tracker.approval_request("r2".to_owned(), "c");
        assert_eq!(request_null.tool_kind, ApprovalToolKind::Edit);
    }

    fn tracker_with_edit_call() -> ToolPathTracker {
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
        tracker
    }

    #[test]
    // Spec 05 B191 and the differential run A2 and A4.
    fn a4_strict_bad_fields_damage_the_update() {
        let bad_fields = [
            json!({"title": 5}),
            json!({"status": 7}),
            json!({"name": 8}),
            json!({"content": [{
                "type": "diff",
                "path": "/tmp/inside.txt",
                "newText": "new",
                "oldText": 9,
            }]}),
            json!({"locations": [{"path": "/tmp/inside.txt", "line": -1}]}),
            json!({"_meta": []}),
        ];
        for bad in bad_fields {
            let mut tracker = tracker_with_edit_call();
            let mut update = serde_json::Map::new();
            update.insert("sessionUpdate".to_owned(), json!("tool_call_update"));
            update.insert("toolCallId".to_owned(), json!("c"));
            update.insert("title".to_owned(), json!("Bad title"));
            update.insert("kind".to_owned(), json!("read"));
            if let Some(fields) = bad.as_object() {
                for (key, value) in fields {
                    update.insert(key.clone(), value.clone());
                }
            }
            record_update(
                &mut tracker,
                &json!({"sessionId": "s", "update": Value::Object(update)}),
            );
            record_permission(
                &mut tracker,
                &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
            );
            let request = tracker.approval_request("r".to_owned(), "c");
            assert_eq!(request.tool_kind, ApprovalToolKind::Edit, "{bad}");
            assert_eq!(request.prompt, "Edit original", "{bad}");
            assert_eq!(request.changed_paths, ChangedPaths::Unknown, "{bad}");
            assert!(request.paths_unknown, "{bad}");
        }
    }

    #[test]
    // Spec 05 B191 and the differential run A4.
    fn a4_unknown_status_text_is_no_damage() {
        let mut tracker = tracker_with_edit_call();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c",
                    "kind": "read",
                    "status": "mystery",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.tool_kind, ApprovalToolKind::Read);
        assert_eq!(
            request.changed_paths,
            ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
        );
        assert!(!request.paths_unknown);
    }

    #[test]
    // Spec 05 B191 and the differential run A4.
    fn a4_first_message_without_title_is_readable() {
        let mut tracker = ToolPathTracker::default();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "c",
                    "kind": "edit",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.tool_kind, ApprovalToolKind::Edit);
        assert_eq!(
            request.changed_paths,
            ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
        );
        assert!(!request.paths_unknown);
    }

    #[test]
    // Spec 05 B191 and the differential run A4.
    fn a4_strict_bad_request_line_marks_paths_unknown() {
        let mut tracker = tracker_with_edit_call();
        record_permission(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "toolCall": {
                    "toolCallId": "c",
                    "kind": "edit",
                    "locations": [{"path": "/tmp/inside.txt", "line": -1}],
                },
            }),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.tool_kind, ApprovalToolKind::Edit);
        assert_eq!(request.changed_paths, ChangedPaths::Unknown);
        assert!(request.paths_unknown);
    }
}
