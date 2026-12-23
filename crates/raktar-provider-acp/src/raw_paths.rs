//! Read raw JSON of session updates and permission requests for changed paths.
//!
//! Rules: spec 05 B190, B191, B193 and B194.

use agent_client_protocol::v1::schema::{ContentBlock, ToolKind};
use serde_json::Value;

use crate::approval::{ToolCallData, ToolPathTracker};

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
    if let Some(title) = fields.get("title") {
        match title {
            Value::Null => {
                if mode == ParseMode::Update {
                    call.clear_title();
                }
            }
            Value::String(text) => call.record_title(text),
            _ => damaged = true,
        }
    }
    match fields.get("kind") {
        Some(Value::Null) if mode == ParseMode::Update => call.clear_kind(),
        Some(Value::Null) => {}
        Some(kind) if kind.is_string() => call.record_kind(tool_kind_from_raw(kind)),
        Some(_) => {
            damaged = true;
            call.record_unknown_kind_damaged();
        }
        None => {}
    }
    if let Some(status) = fields.get("status")
        && !status.is_null()
        && !status.is_string()
    {
        damaged = true;
    }
    if let Some(name) = fields.get("name")
        && !name.is_null()
        && !name.is_string()
    {
        damaged = true;
    }
    if let Some(meta) = fields.get("_meta")
        && !meta.is_null()
        && !meta.is_object()
    {
        damaged = true;
    }
    if let Some(input) = fields.get("rawInput")
        && !input.is_null()
    {
        let _ = call.record_input(input);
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

fn tool_kind_from_raw(value: &Value) -> ToolKind {
    let Some(text) = value.as_str() else {
        return ToolKind::Other;
    };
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
    match object.get("path") {
        Some(Value::String(path)) => call.record_changed_path(path),
        _ => damaged = true,
    }
    if !object.get("newText").is_some_and(Value::is_string) {
        damaged = true;
    }
    if let Some(changes) = object.get("changes")
        && !changes.is_null()
    {
        call.mark_unreadable();
    }
    damaged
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
    if !matches!(
        block_type.as_str(),
        "text" | "image" | "audio" | "resource_link" | "resource"
    ) {
        return false;
    }
    if serde_json::from_value::<ContentBlock>(Value::Object(inner.clone())).is_err() {
        return true;
    }
    let mut damaged = false;
    if !meta_record(inner.get("_meta")) {
        damaged = true;
    }
    if annotations_damaged(inner.get("annotations")) {
        damaged = true;
    }
    match block_type.as_str() {
        "image" => {
            if !optional_string(inner.get("uri")) {
                damaged = true;
            }
        }
        "resource_link" => {
            if !optional_string(inner.get("description"))
                || !optional_string(inner.get("mimeType"))
                || !optional_string(inner.get("title"))
            {
                damaged = true;
            }
            if let Some(size) = inner.get("size")
                && !size.is_null()
                && size.as_i64().is_none()
            {
                damaged = true;
            }
        }
        "resource" => {
            if let Some(resource) = inner.get("resource").and_then(Value::as_object)
                && (!optional_string(resource.get("mimeType"))
                    || !meta_record(resource.get("_meta")))
            {
                damaged = true;
            }
        }
        _ => {}
    }
    damaged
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
                    "rawInput": {"path": "/tmp/other.txt"},
                    "locations": [{"line": 4}],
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

    #[cfg(windows)]
    #[test]
    // Spec 05 B191 and the differential run A5.
    fn a5_windows_trailing_dot_or_space_part_marks_paths_unknown() {
        let mut tracker = tracker_with_edit_call();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c",
                    "locations": [{"path": "out.\\x"}, {"path": "out \\x"}],
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.changed_paths, ChangedPaths::Unknown);
        assert!(request.paths_unknown);
        assert!(request.readable_paths.contains(&"out.\\x".to_owned()));
        assert!(request.readable_paths.contains(&"out \\x".to_owned()));

        let mut dot_tracker = ToolPathTracker::default();
        record_update(
            &mut dot_tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "c",
                    "title": "Edit",
                    "kind": "edit",
                    "locations": [{"path": "./x"}],
                },
            }),
        );
        record_permission(
            &mut dot_tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let dot_request = dot_tracker.approval_request("r".to_owned(), "c");
        assert_eq!(
            dot_request.changed_paths,
            ChangedPaths::Known(vec!["./x".to_owned()])
        );
        assert!(!dot_request.paths_unknown);
    }

    #[test]
    // Spec 05 B191 and the differential run A6.
    fn a6_diff_with_changes_list_damages_the_update() {
        let mut tracker = tracker_with_edit_call();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c",
                    "kind": "read",
                    "content": [{
                        "type": "diff",
                        "path": "/tmp/inside.txt",
                        "newText": "new",
                        "changes": [{"path": "/tmp/outside.txt"}],
                    }],
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.tool_kind, ApprovalToolKind::Read);
        assert_eq!(request.changed_paths, ChangedPaths::Unknown);
        assert!(request.paths_unknown);
        assert!(
            request
                .readable_paths
                .contains(&"/tmp/inside.txt".to_owned())
        );
    }

    #[test]
    // Spec 05 B191 and the differential run B.
    fn b_unreadable_update_without_call_marks_only_known_calls() {
        let mut empty = ToolPathTracker::default();
        record_update(&mut empty, &json!({"sessionId": "s", "update": {}}));
        record_update(
            &mut empty,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "a",
                    "title": "Edit",
                    "kind": "edit",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        record_permission(
            &mut empty,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "a"}}),
        );
        let later = empty.approval_request("r".to_owned(), "a");
        assert_eq!(
            later.changed_paths,
            ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
        );
        assert!(!later.paths_unknown);

        let mut known = tracker_with_edit_call();
        record_update(&mut known, &json!({"sessionId": "s", "update": {}}));
        record_update(
            &mut known,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "b",
                    "title": "Edit",
                    "kind": "edit",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        record_permission(
            &mut known,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "b"}}),
        );
        let newer = known.approval_request("r".to_owned(), "b");
        assert_eq!(
            newer.changed_paths,
            ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
        );
        assert!(!newer.paths_unknown);
    }

    #[test]
    // Spec 05 B191, B201 and the comparison run at 98ba0a7.
    fn b_input_stays_after_call_status_end() {
        let mut tracker = ToolPathTracker::default();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "c",
                    "kind": "edit",
                    "rawInput": {"path": "/tmp/inside.txt", "secret": "dropped"},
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
                    "status": "completed",
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.tool_kind, ApprovalToolKind::Edit);
        assert!(request.prompt.contains("dropped"));
        assert_eq!(
            request.changed_paths,
            ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
        );
        assert!(!request.paths_unknown);

        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c",
                    "rawInput": {"path": "/tmp/inside.txt", "secret": "kept"},
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let later = tracker.approval_request("r2".to_owned(), "c");
        assert!(later.prompt.contains("kept"));
    }

    #[test]
    // Spec 05 B191 and the differential run A4 exact readable forms.
    fn a4_exact_readable_forms_keep_kind_and_mark_paths() {
        let cases = [
            (
                json!({
                    "title": "List title",
                    "kind": "read",
                    "rawInput": {"path": ["/tmp/inside.txt"]},
                }),
                "List title",
            ),
            (
                json!({
                    "title": "Unknown content",
                    "kind": "read",
                    "content": [{"type": "future_content"}],
                }),
                "Unknown content",
            ),
            (
                json!({
                    "title": "Terminal",
                    "kind": "read",
                    "content": [{"type": "terminal", "terminalId": "t"}],
                }),
                "Terminal",
            ),
            (
                json!({
                    "title": "Session",
                    "kind": "read",
                    "content": [{"type": "session", "sessionId": "other"}],
                }),
                "Session",
            ),
            (
                json!({
                    "title": "Changes",
                    "kind": "read",
                    "content": [{
                        "type": "diff",
                        "path": "/tmp/inside.txt",
                        "newText": "new",
                        "changes": [{"path": "/tmp/outside.txt"}],
                    }],
                }),
                "Changes",
            ),
        ];
        for (fields, title) in cases {
            let mut tracker = tracker_with_edit_call();
            let mut update = serde_json::Map::new();
            update.insert("sessionUpdate".to_owned(), json!("tool_call_update"));
            update.insert("toolCallId".to_owned(), json!("c"));
            if let Some(fields) = fields.as_object() {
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
            assert_eq!(request.tool_kind, ApprovalToolKind::Read, "{title}");
            assert_eq!(request.prompt, title, "{title}");
            assert_eq!(request.changed_paths, ChangedPaths::Unknown, "{title}");
            assert!(request.paths_unknown, "{title}");
        }
    }

    #[test]
    // Spec 05 B191 and the differential run A4 exact nothing forms.
    fn a4_exact_nothing_forms_keep_state() {
        let mut tracker = tracker_with_edit_call();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c",
                    "title": null,
                    "status": null,
                    "name": null,
                    "locations": null,
                    "content": null,
                    "_meta": null,
                    "rawInput": null,
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let null_request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(null_request.tool_kind, ApprovalToolKind::Edit);
        assert_eq!(null_request.prompt, "c");
        assert_eq!(
            null_request.changed_paths,
            ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
        );
        assert!(!null_request.paths_unknown);

        let mut tracker = tracker_with_edit_call();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c",
                    "kind": "read",
                    "content": [{
                        "type": "diff",
                        "path": "/tmp/inside.txt",
                        "newText": "new",
                        "oldText": null,
                    }],
                    "locations": [{"path": "/tmp/inside.txt", "line": null}],
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let diff_request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(diff_request.tool_kind, ApprovalToolKind::Read);
        assert_eq!(
            diff_request.changed_paths,
            ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
        );
        assert!(!diff_request.paths_unknown);

        let mut tracker = tracker_with_edit_call();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c",
                    "kind": "read",
                    "content": [{
                        "type": "content",
                        "content": {"type": "future_block"},
                    }],
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let block_request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(block_request.tool_kind, ApprovalToolKind::Read);
        assert_eq!(
            block_request.changed_paths,
            ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
        );
        assert!(!block_request.paths_unknown);
    }

    #[test]
    // Spec 05 B191 and the differential run A4 exact non-text kind.
    fn a4_exact_non_text_kind_damages_and_marks_other() {
        let mut tracker = tracker_with_edit_call();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c",
                    "kind": 42,
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.tool_kind, ApprovalToolKind::Other);
        assert_eq!(request.changed_paths, ChangedPaths::Unknown);
        assert!(request.paths_unknown);
    }

    #[test]
    // Spec 05 B200 and the comparison run on 8ec260d.
    fn comparison_content_chunk_update_marks_the_named_call() {
        let mut tracker = tracker_with_edit_call();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_content_chunk",
                    "toolCallId": "c",
                    "kind": "read",
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.tool_kind, ApprovalToolKind::Edit);
        assert_eq!(request.prompt, "Edit original");
        assert_eq!(request.changed_paths, ChangedPaths::Unknown);
        assert!(request.paths_unknown);
    }

    #[test]
    // Spec 05 B200: a damaged message gives only the mark.
    fn b200_damaged_update_paths_do_not_count() {
        let mut tracker = tracker_with_edit_call();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c",
                    "locations": [
                        {"path": "/tmp/damaged.txt"},
                        {"line": 4},
                    ],
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.changed_paths, ChangedPaths::Unknown);
        assert!(request.paths_unknown);
        assert!(
            !request
                .readable_paths
                .contains(&"/tmp/damaged.txt".to_owned())
        );
    }

    #[test]
    // Spec 05 B200: the rest of a damaged request counts.
    fn b200_damaged_request_keeps_its_fields() {
        let mut tracker = tracker_with_edit_call();
        record_permission(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "toolCall": {
                    "toolCallId": "c",
                    "title": "Request title",
                    "kind": "read",
                    "locations": [
                        {"path": "/tmp/inside.txt"},
                        {"line": 4},
                    ],
                },
            }),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.tool_kind, ApprovalToolKind::Read);
        assert_eq!(request.prompt, "Request title");
        assert_eq!(request.changed_paths, ChangedPaths::Unknown);
        assert!(request.paths_unknown);
    }

    #[test]
    // Spec 05 B200: a damaged first message gives only the mark.
    fn b200_damaged_first_message_gives_only_the_mark() {
        let mut tracker = ToolPathTracker::default();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "c",
                    "title": 5,
                    "kind": "read",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.tool_kind, ApprovalToolKind::Other);
        assert_eq!(request.changed_paths, ChangedPaths::Unknown);
        assert!(request.paths_unknown);
        assert!(
            !request
                .readable_paths
                .contains(&"/tmp/inside.txt".to_owned())
        );
    }

    #[test]
    // Spec 05 B193: a null title in an update clears the earlier title.
    fn b193_null_title_in_update_clears_the_title() {
        let mut tracker = tracker_with_edit_call();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c",
                    "title": null,
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.prompt, "c");
        assert_eq!(
            request.changed_paths,
            ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
        );
        assert!(!request.paths_unknown);
    }

    #[test]
    // Spec 05 B200 and the third comparison run.
    fn third_inside_content_block_forms_are_damage() {
        let cases = [
            json!([{"type": null}]),
            json!([{"type": "content", "content": null}]),
            json!([{"type": "content", "content": {}}]),
            json!([{"type": "content", "content": {"type": 5}}]),
            json!([{
                "type": "content",
                "content": {"type": "resource", "resource": {"uri": "file:///x"}},
            }]),
            json!([{
                "type": "content",
                "content": {"type": "text", "text": "ok"},
                "_meta": 5,
            }]),
            json!([{
                "type": "content",
                "content": {"type": "text", "text": "ok", "_meta": 5},
            }]),
            json!([{
                "type": "content",
                "content": {"type": "text", "text": "ok", "annotations": 5},
            }]),
            json!([{
                "type": "content",
                "content": {
                    "type": "text",
                    "text": "ok",
                    "annotations": {"audience": 5},
                },
            }]),
            json!([{
                "type": "content",
                "content": {
                    "type": "resource_link",
                    "name": "n",
                    "uri": "file:///x",
                    "size": "big",
                },
            }]),
        ];
        for content in cases {
            let mut tracker = tracker_with_edit_call();
            record_update(
                &mut tracker,
                &json!({
                    "sessionId": "s",
                    "update": {
                        "sessionUpdate": "tool_call_update",
                        "toolCallId": "c",
                        "kind": "read",
                        "content": content,
                    },
                }),
            );
            record_permission(
                &mut tracker,
                &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
            );
            let request = tracker.approval_request("r".to_owned(), "c");
            assert_eq!(request.tool_kind, ApprovalToolKind::Edit, "{content}");
            assert_eq!(request.prompt, "Edit original", "{content}");
            assert_eq!(request.changed_paths, ChangedPaths::Unknown, "{content}");
            assert!(request.paths_unknown, "{content}");
        }
    }

    #[test]
    // Spec 05 B190 and the third comparison run.
    fn third_changes_non_list_marks_paths_unknown() {
        for changes in [json!(7), json!("x"), json!({"a": 1})] {
            let mut tracker = tracker_with_edit_call();
            record_update(
                &mut tracker,
                &json!({
                    "sessionId": "s",
                    "update": {
                        "sessionUpdate": "tool_call_update",
                        "toolCallId": "c",
                        "kind": "read",
                        "content": [{
                            "type": "diff",
                            "path": "/tmp/inside.txt",
                            "newText": "new",
                            "changes": changes,
                        }],
                    },
                }),
            );
            record_permission(
                &mut tracker,
                &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
            );
            let request = tracker.approval_request("r".to_owned(), "c");
            assert_eq!(request.tool_kind, ApprovalToolKind::Read, "{changes}");
            assert_eq!(request.changed_paths, ChangedPaths::Unknown, "{changes}");
            assert!(request.paths_unknown, "{changes}");
            assert!(
                request
                    .readable_paths
                    .contains(&"/tmp/inside.txt".to_owned()),
                "{changes}"
            );
        }
    }

    #[test]
    // Spec 05 B188 and the third comparison run.
    fn third_kind_with_white_space_stays_other() {
        let mut tracker = ToolPathTracker::default();
        record_update(
            &mut tracker,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "c",
                    "title": "T",
                    "kind": " read ",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        record_permission(
            &mut tracker,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.tool_kind, ApprovalToolKind::Other);
    }
}
