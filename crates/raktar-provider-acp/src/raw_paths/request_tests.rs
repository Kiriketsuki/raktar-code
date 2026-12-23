use super::*;
use crate::approval::{ApprovalToolKind, ChangedPaths, ToolPathTracker};
use serde_json::json;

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

fn update_edit_input(tracker: &mut ToolPathTracker, input: serde_json::Value) {
    record_update(
        tracker,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call_update",
                "toolCallId": "c",
                "rawInput": input,
            },
        }),
    );
}

#[test]
// Spec 05 B191: a damaged update.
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
    assert_eq!(request.prompt, "/tmp/inside.txt");
    assert_eq!(request.changed_paths, ChangedPaths::Unknown);
    assert!(request.paths_unknown);
}

#[test]
// Spec 05 B193, B201 and B202.
fn b_command_text_stays_after_call_status_end() {
    let mut tracker = ToolPathTracker::default();
    record_update(
        &mut tracker,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "c",
                "kind": "edit",
                "rawInput": {"path": "/tmp/inside.txt", "command": "echo first"},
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
    assert_eq!(request.prompt, "/tmp/inside.txt\necho first");
    assert_eq!(
        request.changed_paths,
        ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
    );
    assert!(!request.paths_unknown);

    update_edit_input(&mut tracker, json!({"path": "/tmp/inside.txt"}));
    record_permission(
        &mut tracker,
        &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
    );
    let later = tracker.approval_request("r2".to_owned(), "c");
    assert_eq!(later.prompt, "/tmp/inside.txt");
}

#[test]
// Spec 05 B191 and B200: readable forms.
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
// Spec 05 B191 and B200: nothing forms.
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
    assert_eq!(null_request.prompt, "/tmp/inside.txt");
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
// Spec 05 B200 and B201.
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
    assert_eq!(request.prompt, "/tmp/inside.txt");
    assert_eq!(request.changed_paths, ChangedPaths::Unknown);
    assert!(request.paths_unknown);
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
// Spec 05 B193: a null title in an update clears the earlier title.
fn b193_null_title_in_update_clears_the_title() {
    let mut tracker = ToolPathTracker::default();
    record_update(
        &mut tracker,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "c",
                "title": "Old title",
                "kind": "read",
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
                "title": null,
            },
        }),
    );
    record_permission(
        &mut tracker,
        &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
    );
    let request = tracker.approval_request("r".to_owned(), "c");
    assert_eq!(request.prompt, crate::approval::NO_CARD_TEXT);
    assert_eq!(
        request.changed_paths,
        ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
    );
    assert!(!request.paths_unknown);
}
