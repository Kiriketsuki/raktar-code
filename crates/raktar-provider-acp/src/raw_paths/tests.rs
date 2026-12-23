use super::*;
use crate::approval::{ApprovalToolKind, ChangedPaths, ToolPathTracker};
use serde_json::json;

#[test]
// Spec 05 B193: a request is no update.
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
// Spec 05 B193: a null kind clears the call kind.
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
// Spec 05 B191 and B200: a damaged update.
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
        assert_eq!(request.prompt, "/tmp/inside.txt", "{bad}");
        assert_eq!(request.changed_paths, ChangedPaths::Unknown, "{bad}");
        assert!(request.paths_unknown, "{bad}");
    }
}

#[test]
// Spec 05 B191 and B200: the strict form.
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
// Spec 05 B191 and B200: the strict form.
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
// Spec 05 B191 and B200: the strict form.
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
// Spec 05 B191: a Windows trailing dot or space.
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
// Spec 05 B190: a diff with changes.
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
// Spec 05 B191 and B201.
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

    record_update(
        &mut tracker,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call_update",
                "toolCallId": "c",
                "rawInput": {"path": "/tmp/inside.txt"},
            },
        }),
    );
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
// Spec 05 B188 and B200: a non-text kind.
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
    assert_eq!(request.prompt, "c");
    assert_eq!(
        request.changed_paths,
        ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
    );
    assert!(!request.paths_unknown);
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
