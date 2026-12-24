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
// Spec 05 B213: each path stands one time, in the order of the agent.
fn b213_activity_files_keep_order_and_remove_duplicates() {
    let mut tracker = ToolPathTracker::default();
    record_update(
        &mut tracker,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "c",
                "kind": "edit",
                "locations": [
                    {"path": "a.txt"},
                    {"path": "b.txt"},
                    {"path": "a.txt"},
                ],
            },
        }),
    );
    assert_eq!(
        tracker.activity_files("c"),
        vec!["a.txt".to_owned(), "b.txt".to_owned()]
    );
}

#[test]
// Spec 05 B213 and B194: a path that makes paths unknown and a guard-only path stay out.
fn b213_activity_files_leave_out_unknown_and_guard_paths() {
    let mut tracker = ToolPathTracker::default();
    record_update(
        &mut tracker,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "c",
                "kind": "edit",
                "locations": [{"path": "a.txt"}, {"path": "~/x"}],
                "rawInput": {"newPath": "only-new.txt"},
            },
        }),
    );
    assert_eq!(tracker.activity_files("c"), vec!["a.txt".to_owned()]);

    let mut guard_only = ToolPathTracker::default();
    record_update(
        &mut guard_only,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "c",
                "kind": "edit",
                "rawInput": {"newPath": "only-new.txt"},
            },
        }),
    );
    assert!(guard_only.activity_files("c").is_empty());
}

#[test]
// Spec 05 B213: the paths of each approval request count, and earlier paths come first.
fn b213_activity_files_add_request_paths_and_keep_them() {
    let mut tracker = ToolPathTracker::default();
    record_update(
        &mut tracker,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "c",
                "kind": "edit",
                "locations": [{"path": "first.txt"}],
            },
        }),
    );
    record_permission(
        &mut tracker,
        &json!({
            "sessionId": "s",
            "toolCall": {
                "toolCallId": "c",
                "kind": "edit",
                "locations": [{"path": "second.txt"}],
            },
        }),
    );
    let request = tracker.approval_request("r".to_owned(), "c");
    assert_eq!(request.prompt, "first.txt\nsecond.txt");
    assert_eq!(
        tracker.activity_files("c"),
        vec!["first.txt".to_owned(), "second.txt".to_owned()]
    );
    record_update(
        &mut tracker,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call_update",
                "toolCallId": "c",
                "locations": [{"path": "third.txt"}],
            },
        }),
    );
    assert_eq!(
        tracker.activity_files("c"),
        vec![
            "first.txt".to_owned(),
            "second.txt".to_owned(),
            "third.txt".to_owned(),
        ]
    );
}

#[test]
// Spec 05 B213: at most the first 256 paths stay in the list.
fn b213_activity_files_keep_at_most_256_paths() {
    let locations: Vec<serde_json::Value> = (0..300usize)
        .map(|index| json!({"path": format!("file-{index}.txt")}))
        .collect();
    let mut tracker = ToolPathTracker::default();
    record_update(
        &mut tracker,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "c",
                "kind": "edit",
                "locations": locations,
            },
        }),
    );
    let files = tracker.activity_files("c");
    assert_eq!(files.len(), 256);
    assert_eq!(files.first().map(String::as_str), Some("file-0.txt"));
    assert_eq!(files.last().map(String::as_str), Some("file-255.txt"));
}
