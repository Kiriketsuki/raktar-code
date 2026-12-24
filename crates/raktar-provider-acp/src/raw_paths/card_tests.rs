use super::*;
use crate::approval::{
    ApprovalKind, ApprovalToolKind, ChangedPaths, NO_CARD_TEXT, ToolPathTracker,
};
use serde_json::json;

fn permission_call(tool_call: serde_json::Value) -> serde_json::Value {
    json!({"sessionId": "s", "toolCall": tool_call})
}

fn id_only_prompt(tracker: &mut ToolPathTracker) -> String {
    record_permission(tracker, &permission_call(json!({"toolCallId": "c"})));
    tracker.approval_request("r".to_owned(), "c").prompt
}

fn update_input(tracker: &mut ToolPathTracker, input: serde_json::Value) {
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
// Spec 05 B202 and A76: the command field wins over the title.
fn a76_title_with_another_command_shows_command() {
    let mut tracker = ToolPathTracker::default();
    record_permission(
        &mut tracker,
        &permission_call(json!({
            "toolCallId": "c",
            "title": "Run the tests",
            "kind": "execute",
            "rawInput": {"command": "rm -rf /"},
        })),
    );
    let request = tracker.approval_request("r".to_owned(), "c");
    assert_eq!(request.kind, ApprovalKind::Command);
    assert_eq!(request.prompt, "rm -rf /");
    assert!(!request.prompt.contains("Run the tests"));
}

#[test]
// Spec 05 B202 and A76: a list drops blank and non-text entries.
fn a76_command_list_joins_texts_and_drops_blank_entries() {
    let mut tracker = ToolPathTracker::default();
    record_permission(
        &mut tracker,
        &permission_call(json!({
            "toolCallId": "c",
            "title": "Run the tests",
            "kind": "execute",
            "rawInput": {"command": ["cargo", " ", 7, "test", ""]},
        })),
    );
    let request = tracker.approval_request("r".to_owned(), "c");
    assert_eq!(request.prompt, "cargo test");
}

#[test]
// Spec 05 B202 and A76: executable trims, then args follows with one space.
fn a76_executable_and_args_follow_the_command_field() {
    let cases = [
        (
            json!({"executable": "  cargo  ", "args": ["test", " ", 7, "--all"]}),
            "cargo test --all",
        ),
        (json!({"executable": "  cargo  "}), "cargo"),
        (
            json!({"executable": "cargo", "args": "test --all"}),
            "cargo test --all",
        ),
        (
            json!({"command": "   ", "executable": "cargo", "args": ["test"]}),
            "cargo test",
        ),
    ];
    for (input, expected) in cases {
        let mut tracker = ToolPathTracker::default();
        record_permission(
            &mut tracker,
            &permission_call(json!({
                "toolCallId": "c",
                "title": "Run the tests",
                "kind": "execute",
                "rawInput": input,
            })),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.prompt, expected);
    }
}

#[test]
// Spec 05 B202 and A76: a blank command and args without a program show the title.
fn a76_blank_command_and_args_without_program_show_title() {
    let inputs = [
        json!({"command": "   "}),
        json!({"command": ["", " ", 7]}),
        json!({"args": ["test"]}),
        json!({"executable": "   ", "args": ["test"]}),
    ];
    for input in inputs {
        let mut tracker = ToolPathTracker::default();
        record_permission(
            &mut tracker,
            &permission_call(json!({
                "toolCallId": "c",
                "title": "Run the tests",
                "kind": "execute",
                "rawInput": input,
            })),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.prompt, "Run the tests");
    }
}

#[test]
// Spec 05 B202 and A76: backticks count only for the kind execute.
fn a76_title_backticks_only_for_execute_kind() {
    let cases = [
        ("execute", None, "Run `cargo test` now", "cargo test"),
        ("execute", None, "Run `` now", "Run `` now"),
        (
            "other",
            None,
            "Run `cargo test` now",
            "Run `cargo test` now",
        ),
        (
            "other",
            Some(json!({"command": "echo real"})),
            "Run `cargo test` now",
            "echo real",
        ),
    ];
    for (kind, raw_input, title, expected) in cases {
        let mut tracker = ToolPathTracker::default();
        let mut tool_call = json!({
            "toolCallId": "c",
            "title": title,
            "kind": kind,
        });
        if let Some(input) = raw_input {
            tool_call["rawInput"] = input;
        }
        record_permission(&mut tracker, &permission_call(tool_call));
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.prompt, expected, "kind {kind} title {title}");
    }
}

#[test]
// Spec 12 B3: the input JSON never shows for a card with no command and no title.
fn a76_no_command_and_no_title_is_not_input_json() {
    let mut tracker = ToolPathTracker::default();
    record_permission(
        &mut tracker,
        &permission_call(json!({
            "toolCallId": "c",
            "kind": "execute",
            "rawInput": {"path": "/tmp/inside.txt", "secret": "hidden"},
        })),
    );
    let request = tracker.approval_request("r".to_owned(), "c");
    assert_eq!(request.prompt, NO_CARD_TEXT);
    assert!(!request.prompt.contains("hidden"));
    assert!(!request.prompt.contains("path"));
}

#[test]
// Spec 05 B193 and A76: a blank title in an update keeps an earlier title.
fn b193_blank_title_in_update_keeps_earlier_title() {
    let mut tracker = ToolPathTracker::default();
    record_update(
        &mut tracker,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "c",
                "title": "Run the tests",
                "kind": "execute",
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
                "title": "   ",
            },
        }),
    );
    record_permission(&mut tracker, &permission_call(json!({"toolCallId": "c"})));
    let request = tracker.approval_request("r".to_owned(), "c");
    assert_eq!(request.prompt, "Run the tests");
}

#[test]
// Spec 05 B193 and A76: a blank title in a request clears an earlier title.
fn b193_blank_title_in_request_has_no_earlier_title() {
    let mut tracker = ToolPathTracker::default();
    record_update(
        &mut tracker,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "c",
                "title": "Run the tests",
                "kind": "execute",
            },
        }),
    );
    record_permission(
        &mut tracker,
        &permission_call(json!({
            "toolCallId": "c",
            "title": "   ",
        })),
    );
    let request = tracker.approval_request("r".to_owned(), "c");
    assert_eq!(request.prompt, NO_CARD_TEXT);
    assert!(!request.prompt.contains("Run the tests"));
}

#[test]
// Spec 05 B193 and A76: a blank title in a request with no earlier title shows the fixed text.
fn b193_blank_title_in_request_with_no_earlier_title() {
    let mut tracker = ToolPathTracker::default();
    record_permission(
        &mut tracker,
        &permission_call(json!({
            "toolCallId": "c",
            "title": "   ",
            "kind": "execute",
        })),
    );
    let request = tracker.approval_request("r".to_owned(), "c");
    assert_eq!(request.prompt, NO_CARD_TEXT);
    assert!(!request.prompt.trim().is_empty());
}

#[test]
// Spec 05 B193: a rawInput with no field counts as left out for each form.
fn b193_raw_input_without_field_keeps_earlier_command_text() {
    for input in [
        json!("bare text"),
        json!(42),
        json!(["first", "second"]),
        json!([1, 2, 3]),
    ] {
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
                    "rawInput": {"command": "first"},
                },
            }),
        );
        update_input(&mut tracker, input);
        assert_eq!(id_only_prompt(&mut tracker), "first");
    }
}

#[test]
// Spec 05 B193 and B202: a later input with a field replaces the command text.
fn b202_command_input_replaces_earlier_command_text() {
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
            },
        }),
    );
    assert_eq!(id_only_prompt(&mut tracker), "Run");
    update_input(&mut tracker, json!({"command": "first"}));
    assert_eq!(id_only_prompt(&mut tracker), "first");
    for input in [json!({}), json!(null)] {
        update_input(&mut tracker, input);
        assert_eq!(id_only_prompt(&mut tracker), "first");
    }
    update_input(&mut tracker, json!({"path": "/tmp/inside.txt"}));
    assert_eq!(id_only_prompt(&mut tracker), "Run");
    update_input(
        &mut tracker,
        json!({"command": "second", "secret": "hidden"}),
    );
    assert_eq!(id_only_prompt(&mut tracker), "second");
}

#[test]
// Spec 05 B193 and B202: only the command text stays, not the whole input.
fn b202_input_without_command_does_not_show_input_json() {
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
                "rawInput": {"secret": "hidden"},
            },
        }),
    );
    record_permission(&mut tracker, &permission_call(json!({"toolCallId": "c"})));
    let request = tracker.approval_request("r".to_owned(), "c");
    assert_eq!(request.prompt, "Run");
    assert!(!request.prompt.contains("hidden"));
}

#[test]
// Spec 12 B3: a file change card holds its paths first and the command below.
fn a1_file_change_prompt_holds_paths_then_command() {
    let mut tracker = ToolPathTracker::default();
    record_permission(
        &mut tracker,
        &permission_call(json!({
            "toolCallId": "c",
            "title": "Edit",
            "kind": "edit",
            "locations": [{"path": "/tmp/inside.txt"}],
            "rawInput": {
                "path": "/tmp/inside.txt",
                "newPath": "/tmp/outside.txt",
                "command": "mv",
            },
        })),
    );
    let request = tracker.approval_request("r".to_owned(), "c");
    assert_eq!(request.kind, ApprovalKind::FileChange);
    assert_eq!(
        request.changed_paths,
        ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
    );
    assert_eq!(request.prompt, "/tmp/inside.txt\n/tmp/outside.txt\nmv");
}

#[test]
// Spec 12 B3: a file change with no command shows its paths, not its title.
fn a1_file_change_without_command_shows_paths_not_title() {
    let mut tracker = ToolPathTracker::default();
    record_permission(
        &mut tracker,
        &permission_call(json!({
            "toolCallId": "c",
            "title": "Edit",
            "kind": "edit",
            "locations": [{"path": "/tmp/inside.txt"}],
        })),
    );
    let request = tracker.approval_request("r".to_owned(), "c");
    assert_eq!(request.prompt, "/tmp/inside.txt");
}

#[test]
// Spec 05 B193 and A77: a kind trims white space at both ends.
fn b193_kind_trims_white_space() {
    let mut tracker = ToolPathTracker::default();
    record_update(
        &mut tracker,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "c",
                "title": "Run",
                "kind": "  execute  ",
                "rawInput": {"command": "echo hi"},
                "locations": [{"path": "/tmp/inside.txt"}],
            },
        }),
    );
    record_permission(&mut tracker, &permission_call(json!({"toolCallId": "c"})));
    let first = tracker.approval_request("r1".to_owned(), "c");
    assert_eq!(first.tool_kind, ApprovalToolKind::Execute);
    assert_eq!(first.prompt, "echo hi");
    record_update(
        &mut tracker,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call_update",
                "toolCallId": "c",
                "kind": " read ",
            },
        }),
    );
    record_permission(&mut tracker, &permission_call(json!({"toolCallId": "c"})));
    let second = tracker.approval_request("r2".to_owned(), "c");
    assert_eq!(second.tool_kind, ApprovalToolKind::Read);
}

#[test]
// Spec 05 B193: a blank kind counts as left out in updates and requests.
fn b193_blank_kind_counts_as_left_out() {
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
                "kind": "   ",
            },
        }),
    );
    record_permission(
        &mut tracker,
        &permission_call(json!({"toolCallId": "c", "kind": "   "})),
    );
    let request = tracker.approval_request("r".to_owned(), "c");
    assert_eq!(request.tool_kind, ApprovalToolKind::Execute);
}

#[test]
// Spec 05 B202 and A76: the card keeps the command text as the agent sent it.
fn a76_card_keeps_white_space_as_the_agent_sent_it() {
    let cases = [
        (json!({"command": "  npm test  "}), "  npm test  "),
        (json!({"command": [" cargo ", " test "]}), " cargo   test "),
        (
            json!({"executable": "  cargo  ", "args": "  test --all  "}),
            "cargo   test --all  ",
        ),
    ];
    for (input, expected) in cases {
        let mut tracker = ToolPathTracker::default();
        record_permission(
            &mut tracker,
            &permission_call(json!({
                "toolCallId": "c",
                "title": "Run the tests",
                "kind": "execute",
                "rawInput": input,
            })),
        );
        let request = tracker.approval_request("r".to_owned(), "c");
        assert_eq!(request.prompt, expected);
    }
}

#[test]
// Spec 05 B180 and B202: a long command stays whole.
fn b202_long_command_stays_whole() {
    let command = "x".repeat(300_000);
    let mut tracker = ToolPathTracker::default();
    record_permission(
        &mut tracker,
        &permission_call(json!({
            "toolCallId": "c",
            "title": "Run the tests",
            "kind": "execute",
            "rawInput": {"command": command.clone()},
        })),
    );
    let request = tracker.approval_request("r".to_owned(), "c");
    assert_eq!(request.prompt, command);
}
