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

#[test]
// Spec 05 B200: content block forms.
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
        assert_eq!(request.prompt, "/tmp/inside.txt", "{content}");
        assert_eq!(request.changed_paths, ChangedPaths::Unknown, "{content}");
        assert!(request.paths_unknown, "{content}");
    }
}

#[test]
// Spec 05 B190: changes field forms.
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
// Spec 05 B190 and B200: a version two changes list with no path or new text is readable.
fn b190_changes_list_without_path_or_new_text_is_no_damage() {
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
                    "changes": [],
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
}

#[test]
// Spec 05 B193 and A77: white space around a kind is trimmed.
fn b193_kind_with_white_space_is_trimmed() {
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
    assert_eq!(request.tool_kind, ApprovalToolKind::Read);
}
