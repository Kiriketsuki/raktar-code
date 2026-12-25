use super::*;
use crate::item_kinds::KNOWN_ITEM_TYPES;
use crate::timeline_rows::TimelineRow;
use crate::tool_row_detail::{
    DetailSection, MAX_DETAIL_BYTES, build_detail, detail_height, limit_utf8, plain_text,
};
use crate::tool_row_texts as texts;
use serde_json::json;
use std::collections::BTreeSet;

fn tool_item(id: &str, kind: &str, status: &str, body: Value) -> Value {
    json!({
        "item_id": id,
        "run_id": "r1",
        "ordinal": 1,
        "type": kind,
        "status": status,
        "body": body,
        "updated_at": "t"
    })
}

#[test]
fn b7_known_types_and_from_wire_share_one_table() {
    assert_eq!(KNOWN_ITEM_TYPES.len(), 15);
    for kind in KNOWN_ITEM_TYPES {
        assert_eq!(KnownItemType::from_wire(kind.as_str()), Some(kind));
    }
    assert_eq!(KnownItemType::from_wire("mystery_item"), None);
}

#[test]
fn b15_b16_b17_b22_b66_tool_rows_have_label_mark_detail_and_pictures() {
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "Run\nchecks", "input": "cargo\u{1B}test", "output": "ok", "created_at": "t"}),
    );
    let row = tool_row_from_item(&item, KnownItemType::Command, false, false).expect("row");
    assert_eq!(row.label, "Run checks");
    assert!(row.has_detail);
    assert_eq!(row.state_mark, None);
    let detail = plain_text(&build_detail(&item, row.kind).expect("detail"));
    assert!(detail.contains('\u{241B}') || detail.contains("cargo"));
    assert!(detail.contains("ok"));

    let failed = tool_item("c2", "command", "failed", json!({"title": ""}));
    let row = tool_row_from_item(&failed, KnownItemType::Command, false, false).expect("row");
    assert_eq!(row.label, texts::KIND_COMMAND);
    assert_eq!(row.state_mark, Some(ToolStateMark::Failed));

    let running = tool_item("c3", "command", "running", json!({"title": "wait"}));
    let row = tool_row_from_item(&running, KnownItemType::Command, true, false).expect("row");
    assert_eq!(row.state_mark, Some(ToolStateMark::Waiting));
}

#[test]
fn b66_a18_g3_command_title_shows_control_pictures_and_other_kinds_use_spaces() {
    let title = "echo\u{001B}test\nnext\ttab\u{007F}";
    let command = tool_item("c1", "command", "completed", json!({"title": title}));
    let row = tool_row_from_item(&command, KnownItemType::Command, false, false).expect("row");
    assert_eq!(row.label, "echo\u{241B}test next tab\u{2421}");
    let other = tool_item("c2", "other_tool", "completed", json!({"title": title}));
    let row = tool_row_from_item(&other, KnownItemType::OtherTool, false, false).expect("row");
    assert_eq!(row.label, "echo test next tab");
}

#[test]
fn g7_long_title_and_step_labels_cut_at_the_named_limit() {
    let command = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "x".repeat(LABEL_MAX_CHARS + 50)}),
    );
    let row = tool_row_from_item(&command, KnownItemType::Command, false, false).expect("row");
    assert_eq!(row.label.chars().count(), LABEL_MAX_CHARS);
    assert!(row.label.ends_with('…'));
    let plan = tool_item(
        "p1",
        "plan",
        "running",
        json!({"steps": [{"text": "y".repeat(1000), "state": "pending"}]}),
    );
    let row = tool_row_from_item(&plan, KnownItemType::Plan, false, false).expect("row");
    assert_eq!(row.label.chars().count(), LABEL_MAX_CHARS);
    assert!(row.label.ends_with('…'));
}

#[test]
fn b63_b19_empty_steps_plan_row_shows_zero_of_zero_and_cannot_open() {
    let running = tool_item("p-run", "plan", "running", json!({"steps": []}));
    let row = tool_row_from_item(&running, KnownItemType::Plan, false, false).expect("row");
    assert_eq!(row.label, "Plan: 0 of 0 steps done");
    assert!(!row.has_detail);
    assert!(row.plan_open);
    for status in ["completed", "cancelled", "pending"] {
        let ended = tool_item("p-done", "plan", status, json!({"steps": []}));
        let row = tool_row_from_item(&ended, KnownItemType::Plan, false, false).expect("row");
        assert_eq!(row.label, "Plan: 0 of 0 steps done");
        assert!(!row.has_detail);
        assert!(!row.plan_open);
    }
}

#[test]
fn b14_b22_b67_reasoning_error_and_notice_rows() {
    let reasoning = tool_item("r1", "reasoning", "running", json!({"text": "**think**"}));
    let row = tool_row_from_item(&reasoning, KnownItemType::Reasoning, false, false).expect("row");
    assert_eq!(row.kind, ToolRowKind::Reasoning);
    assert!(row.has_detail);
    assert_eq!(
        build_detail(&reasoning, row.kind).map(|detail| plain_text(&detail)),
        Some("**think**".to_string())
    );

    let error = tool_item(
        "e1",
        "error",
        "failed",
        json!({"tag": "transport-closed", "message": "gone"}),
    );
    let row = tool_row_from_item(&error, KnownItemType::Error, false, false).expect("row");
    assert_eq!(row.label, "Connection closed");
    assert_eq!(row.text.as_deref(), Some("gone"));
    let unknown = tool_item(
        "e2",
        "error",
        "failed",
        json!({"tag": "x", "message": "bad"}),
    );
    let row = tool_row_from_item(&unknown, KnownItemType::Error, false, false).expect("row");
    assert_eq!(row.label, texts::ERROR_GENERAL_LABEL);

    let notice = tool_item("n1", "notice", "completed", json!({"text": "Restarted"}));
    let row = tool_row_from_item(&notice, KnownItemType::Notice, false, false).expect("row");
    assert_eq!(row.kind, ToolRowKind::Notice);
    assert!(!row.has_detail);
    assert_eq!(row.text.as_deref(), Some("Restarted"));
}

#[test]
fn b178_b180_detail_cut_keeps_the_start_and_counts_the_marker() {
    let big = "a".repeat(MAX_DETAIL_BYTES + 1);
    let limited = limit_utf8(&big, MAX_DETAIL_BYTES);
    assert_eq!(limited.len(), MAX_DETAIL_BYTES);
    assert!(limited.starts_with("aaaa"));
    assert!(limited.ends_with(texts::CUT_MARKER));
    let boundary =
        "a".repeat(MAX_DETAIL_BYTES - texts::CUT_MARKER.len() - 1) + "é" + &"b".repeat(6);
    let limited = limit_utf8(&boundary, MAX_DETAIL_BYTES);
    assert!(limited.len() <= MAX_DETAIL_BYTES);
    assert!(limited.ends_with(texts::CUT_MARKER));
}

#[test]
fn b17_open_row_detail_is_lazy_and_a_live_update_keeps_it_open() {
    let output = "x".repeat(10);
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "output": output}),
    );
    let rows = vec![TimelineRow::Tool(
        tool_row_from_item(&item, KnownItemType::Command, false, false).expect("row"),
    )];
    crate::timeline_rows::reset_copied_text_bytes();
    let mut open = BTreeSet::new();
    let mut cache = ToolDetailCache::new();
    sync_tool_details(
        &mut open,
        &mut cache,
        &rows,
        std::slice::from_ref(&item),
        None,
        1,
        true,
    );
    assert!(cache.detail("c1").is_none());
    assert_eq!(crate::timeline_rows::copied_text_bytes(), 0);
    open.insert("c1".to_string());
    sync_tool_details(
        &mut open,
        &mut cache,
        &rows,
        std::slice::from_ref(&item),
        None,
        1,
        true,
    );
    assert!(cache.detail("c1").is_some());
    assert!(crate::timeline_rows::copied_text_bytes() > 0);
    assert!(open.contains("c1"));
    let gone = tool_item("c1", "command", "completed", json!({"title": "cmd"}));
    let rows = vec![TimelineRow::Tool(
        tool_row_from_item(&gone, KnownItemType::Command, false, false).expect("row"),
    )];
    sync_tool_details(
        &mut open,
        &mut cache,
        &rows,
        std::slice::from_ref(&gone),
        None,
        2,
        true,
    );
    assert!(!open.contains("c1"));
    assert!(cache.detail("c1").is_none());
}

#[test]
fn b17_changed_files_stay_separate_and_skip_plain_detail_duplication() {
    let item = tool_item(
        "f1",
        "file_change",
        "completed",
        json!({"title": "Edit", "changed_files": ["src/a.rs", "src/\u{1b}b.rs"]}),
    );
    let row = tool_row_from_item(&item, KnownItemType::FileChange, false, false).expect("row");
    assert_eq!(row.changed_files, vec!["src/a.rs", "src/\u{1b}b.rs"]);
    assert!(row.has_detail);
    assert!(build_detail(&item, ToolRowKind::FileChange).is_none());
}

#[test]
fn b17_older_file_change_without_list_has_no_paths_or_detail() {
    let item = tool_item("f1", "file_change", "completed", json!({"title": "Edit"}));
    let row = tool_row_from_item(&item, KnownItemType::FileChange, false, false).expect("row");
    assert!(row.changed_files.is_empty());
    assert!(!row.has_detail);
    assert!(build_detail(&item, ToolRowKind::FileChange).is_none());
}

#[test]
fn b17_long_changed_files_row_stays_open_without_copying_text() {
    let paths: Vec<String> = (0..4_000)
        .map(|index| format!("src/segment-{index:04}-{}.rs", "segment".repeat(8)))
        .collect();
    let item = tool_item(
        "f1",
        "file_change",
        "completed",
        json!({"title": "Edit", "changed_files": paths}),
    );
    let row = tool_row_from_item(&item, KnownItemType::FileChange, false, false).expect("row");
    assert_eq!(row.changed_files.len(), 4_000);
    let rows = vec![TimelineRow::Tool(row)];
    crate::timeline_rows::reset_copied_text_bytes();
    let mut open = BTreeSet::new();
    let mut cache = ToolDetailCache::new();
    sync_tool_details(
        &mut open,
        &mut cache,
        &rows,
        std::slice::from_ref(&item),
        None,
        1,
        true,
    );
    assert_eq!(crate::timeline_rows::copied_text_bytes(), 0);
    assert!(cache.detail("f1").is_none());
    open.insert("f1".to_string());
    sync_tool_details(
        &mut open,
        &mut cache,
        &rows,
        std::slice::from_ref(&item),
        None,
        1,
        true,
    );
    assert!(open.contains("f1"));
    assert!(cache.detail("f1").is_none());
    assert_eq!(crate::timeline_rows::copied_text_bytes(), 0);
}

#[test]
fn tool_row_debug_omits_paths_and_agent_text() {
    let secret_path = "src/secret_dir/private_key.rs";
    let item = tool_item(
        "f1",
        "file_change",
        "completed",
        json!({"title": "private title text", "changed_files": [secret_path]}),
    );
    let row = tool_row_from_item(&item, KnownItemType::FileChange, false, false).expect("row");
    let debug = format!("{row:?}");
    assert!(!debug.contains(secret_path));
    assert!(!debug.contains("private title text"));
    assert!(debug.contains("changed_files_count: 1"));
}

#[test]
fn b65_open_diff_labels_name_last_commit_and_never_say_step() {
    let label = texts::OPEN_DIFF_CONTROL_LABEL;
    let aria = texts::open_diff_aria_label("src/file.rs");
    assert!(label.to_lowercase().contains("last commit"));
    assert!(!label.to_lowercase().contains("step"));
    assert!(aria.to_lowercase().contains("last commit"));
    assert!(aria.contains("src/file.rs"));
    assert!(!aria.to_lowercase().contains("step"));
}

#[test]
fn b213_non_file_change_rows_ignore_changed_files_and_empty_paths() {
    let command = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "ls", "changed_files": ["src/a.rs"]}),
    );
    let row = tool_row_from_item(&command, KnownItemType::Command, false, false).expect("row");
    assert!(row.changed_files.is_empty());
    assert!(!row.has_detail);

    let empty_entry = tool_item(
        "f2",
        "file_change",
        "completed",
        json!({"title": "Edit", "changed_files": [""]}),
    );
    let row =
        tool_row_from_item(&empty_entry, KnownItemType::FileChange, false, false).expect("row");
    assert!(row.changed_files.is_empty());
    assert!(!row.has_detail);
}

fn texts_of(sections: &[DetailSection], code: bool) -> Vec<&str> {
    sections
        .iter()
        .filter(|section| section.code == code)
        .map(|section| section.text.as_ref())
        .collect()
}

#[test]
fn owner_tool_detail_uses_code_font_for_command_output_and_changed_text() {
    let command = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "input": "cargo test", "output": "test result: ok"}),
    );
    let detail = build_detail(&command, ToolRowKind::Command).expect("detail");
    let labels: Vec<Option<&str>> = detail.iter().map(|part| part.label.as_deref()).collect();
    assert_eq!(labels, vec![Some("Input:"), Some("Output:")]);
    assert_eq!(
        texts_of(&detail, true),
        vec!["cargo test", "test result: ok"]
    );
    let file = tool_item(
        "f1",
        "file_change",
        "completed",
        json!({"title": "Edit", "input": "- old\n+ new", "changed_files": ["src/a.rs"]}),
    );
    let detail = build_detail(&file, ToolRowKind::FileChange).expect("detail");
    assert_eq!(texts_of(&detail, true), vec!["- old\n+ new"]);
    assert!(texts_of(&detail, false).is_empty());
}

#[test]
fn b17_output_with_blank_lines_is_one_code_part() {
    let output = "one\n\ntwo\n\nthree";
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "output": output}),
    );
    let detail = build_detail(&item, ToolRowKind::Command).expect("detail");
    assert_eq!(detail.len(), 1);
    assert_eq!(texts_of(&detail, true), vec![output]);
}

#[test]
fn b17_a_label_inside_of_an_output_starts_no_new_part() {
    let output = "done\n\nInput:\nfake";
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "output": output}),
    );
    let detail = build_detail(&item, ToolRowKind::Command).expect("detail");
    assert_eq!(detail.len(), 1);
    assert_eq!(texts_of(&detail, true), vec![output]);
}

#[test]
fn b17_detail_height_counts_the_texts_fonts_and_gaps_of_the_parts() {
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "input": "ls", "output": "a\n\nb"}),
    );
    let detail = build_detail(&item, ToolRowKind::Command).expect("detail");
    let mut measured = Vec::new();
    let height = detail_height(&detail, 5.0, |text, code| {
        measured.push((text.to_string(), code));
        10.0
    });
    let expected = [
        ("Input:", false),
        ("ls", true),
        ("Output:", false),
        ("a\n\nb", true),
    ];
    assert_eq!(
        measured,
        expected.map(|(text, code)| (text.to_string(), code))
    );
    assert_eq!(height, 45.0);
}

fn tool_item_at(id: &str, ordinal: u64, kind: &str, status: &str, body: Value) -> Value {
    json!({
        "item_id": id,
        "run_id": "r1",
        "ordinal": ordinal,
        "type": kind,
        "status": status,
        "body": body,
        "updated_at": "t"
    })
}

fn request_item(id: &str, ordinal: u64, status: &str, body: Value) -> Value {
    tool_item_at(id, ordinal, "approval_request", status, body)
}

fn waits_of(items: &[Value], pending: &[Value]) -> ApprovalWaits {
    let refs: Vec<&Value> = items.iter().collect();
    approval_waits(&refs, pending)
}

#[test]
fn b16_declined_request_marks_only_its_named_tool_row() {
    let items = vec![
        tool_item_at("c1", 1, "command", "cancelled", json!({"title": "one"})),
        tool_item_at("c2", 2, "command", "cancelled", json!({"title": "two"})),
        request_item(
            "q1",
            3,
            "cancelled",
            json!({
                "request_id": "req-1",
                "tool_item_id": "c1",
                "approval_decision": "decline"
            }),
        ),
    ];
    let waits = waits_of(&items, &[]);
    let first = tool_row_from_item(
        &items[0],
        KnownItemType::Command,
        waits.tool_rows.contains("c1"),
        waits.declined_tool_rows.contains("c1"),
    )
    .expect("first row");
    let second = tool_row_from_item(
        &items[1],
        KnownItemType::Command,
        waits.tool_rows.contains("c2"),
        waits.declined_tool_rows.contains("c2"),
    )
    .expect("second row");
    assert_eq!(first.state_mark, Some(ToolStateMark::Declined));
    assert_eq!(first.state_mark.map(ToolStateMark::word), Some("Declined"));
    assert_eq!(second.state_mark, Some(ToolStateMark::Stopped));
}

#[test]
fn b16_declined_row_keeps_its_mark_across_later_tool_statuses() {
    for status in ["interrupted", "failed", "completed", "cancelled", "running"] {
        let item = tool_item_at("c1", 1, "command", status, json!({"title": "one"}));
        let row = tool_row_from_item(&item, KnownItemType::Command, false, true).expect("row");
        assert_eq!(row.state_mark, Some(ToolStateMark::Declined), "{status}");
    }
}

#[test]
fn b16_newer_approve_or_wait_overrides_an_older_decline() {
    let approved_items = vec![
        tool_item_at("c1", 1, "command", "completed", json!({"title": "one"})),
        request_item(
            "q1",
            2,
            "cancelled",
            json!({
                "request_id": "req-1",
                "tool_item_id": "c1",
                "approval_decision": "decline"
            }),
        ),
        request_item(
            "q2",
            3,
            "completed",
            json!({
                "request_id": "req-2",
                "tool_item_id": "c1",
                "approval_decision": "approve"
            }),
        ),
    ];
    let waits = waits_of(&approved_items, &[]);
    assert!(!waits.declined_tool_rows.contains("c1"));

    let waiting_items = vec![
        tool_item_at("c1", 1, "command", "running", json!({"title": "one"})),
        request_item(
            "q1",
            2,
            "cancelled",
            json!({
                "request_id": "req-1",
                "tool_item_id": "c1",
                "approval_decision": "decline"
            }),
        ),
        request_item(
            "q2",
            3,
            "waiting",
            json!({"request_id": "req-2", "tool_item_id": "c1"}),
        ),
    ];
    let pending = vec![json!({"request_id": "req-2"})];
    let waits = waits_of(&waiting_items, &pending);
    let row = tool_row_from_item(
        &waiting_items[0],
        KnownItemType::Command,
        waits.tool_rows.contains("c1"),
        waits.declined_tool_rows.contains("c1"),
    )
    .expect("row");
    assert_eq!(row.state_mark, Some(ToolStateMark::Waiting));
}

#[test]
fn b16_ended_request_without_decision_leaves_row_stopped() {
    for status in ["interrupted", "cancelled"] {
        let items = vec![
            tool_item_at("c1", 1, "command", status, json!({"title": "one"})),
            request_item(
                "q1",
                2,
                status,
                json!({"request_id": "req-1", "tool_item_id": "c1"}),
            ),
        ];
        let waits = waits_of(&items, &[]);
        assert!(!waits.declined_tool_rows.contains("c1"));
        let row = tool_row_from_item(&items[0], KnownItemType::Command, false, false).expect("row");
        assert_eq!(row.state_mark, Some(ToolStateMark::Stopped), "{status}");
    }
}

#[test]
fn b16_older_request_without_link_or_decision_keeps_existing_behavior() {
    let items = vec![
        tool_item_at("c1", 1, "command", "cancelled", json!({"title": "one"})),
        request_item("q1", 2, "cancelled", json!({"request_id": "req-1"})),
    ];
    let waits = waits_of(&items, &[]);
    assert!(waits.declined_tool_rows.is_empty());
    assert!(waits.tool_rows.is_empty());
    let row = tool_row_from_item(&items[0], KnownItemType::Command, false, false).expect("row");
    assert_eq!(row.state_mark, Some(ToolStateMark::Stopped));
}

#[test]
fn b16_waiting_request_with_link_marks_only_that_running_row() {
    let items = vec![
        tool_item_at("c1", 1, "command", "running", json!({"title": "one"})),
        tool_item_at("c2", 2, "command", "running", json!({"title": "two"})),
        request_item(
            "q1",
            3,
            "waiting",
            json!({"request_id": "req-1", "tool_item_id": "c1"}),
        ),
    ];
    let pending = vec![json!({"request_id": "req-1"})];
    let waits = waits_of(&items, &pending);
    assert!(waits.runs.contains("r1"));
    assert!(waits.tool_rows.contains("c1"));
    assert!(!waits.tool_rows.contains("c2"));
    let first = tool_row_from_item(&items[0], KnownItemType::Command, true, false).expect("first");
    let second =
        tool_row_from_item(&items[1], KnownItemType::Command, false, false).expect("second");
    assert_eq!(first.state_mark, Some(ToolStateMark::Waiting));
    assert_eq!(second.state_mark, Some(ToolStateMark::Running));
}

#[test]
fn b16_waiting_request_without_link_falls_back_to_newest_running_row() {
    let pending = vec![json!({"request_id": "req-1"})];
    for body in [
        json!({"request_id": "req-1"}),
        json!({"request_id": "req-1", "tool_item_id": ""}),
    ] {
        let items = vec![
            tool_item_at("c1", 1, "command", "running", json!({"title": "one"})),
            tool_item_at("c2", 2, "command", "running", json!({"title": "two"})),
            request_item("q1", 3, "waiting", body),
        ];
        let waits = waits_of(&items, &pending);
        assert!(waits.runs.contains("r1"));
        assert!(waits.tool_rows.contains("c2"));
        assert!(!waits.tool_rows.contains("c1"));
    }
}

#[test]
fn b16_waiting_request_naming_missing_call_marks_no_unrelated_row() {
    let items = vec![
        tool_item_at("c1", 1, "command", "running", json!({"title": "one"})),
        request_item(
            "q1",
            2,
            "waiting",
            json!({"request_id": "req-1", "tool_item_id": "missing"}),
        ),
    ];
    let waits = waits_of(&items, &[json!({"request_id": "req-1"})]);
    assert!(waits.runs.contains("r1"));
    assert!(waits.tool_rows.contains("missing"));
    assert!(!waits.tool_rows.contains("c1"));
}

#[test]
fn b16_unnamed_waiting_guess_skips_declined_and_named_rows() {
    let items = vec![
        tool_item_at("c1", 1, "command", "running", json!({"title": "one"})),
        tool_item_at("c2", 2, "command", "running", json!({"title": "two"})),
        tool_item_at("c3", 3, "command", "running", json!({"title": "three"})),
        request_item(
            "q1",
            4,
            "cancelled",
            json!({
                "request_id": "req-1",
                "tool_item_id": "c3",
                "approval_decision": "decline"
            }),
        ),
        request_item(
            "q2",
            5,
            "waiting",
            json!({"request_id": "req-2", "tool_item_id": "c2"}),
        ),
        request_item("q3", 6, "waiting", json!({"request_id": "req-3"})),
    ];
    let pending = vec![
        json!({"request_id": "req-2"}),
        json!({"request_id": "req-3"}),
    ];
    let waits = waits_of(&items, &pending);
    assert!(waits.declined_tool_rows.contains("c3"));
    assert!(waits.tool_rows.contains("c2"));
    assert!(waits.tool_rows.contains("c1"));
    assert!(!waits.tool_rows.contains("c3"));
}

#[test]
fn b16_latest_answer_time_beats_ordinal_for_one_call() {
    let cases = [("approve", "decline", false), ("decline", "approve", true)];
    for (later_decision, earlier_decision, expect_declined) in cases {
        let items = vec![
            tool_item_at("c1", 1, "command", "completed", json!({"title": "one"})),
            request_item(
                "q1",
                2,
                "completed",
                json!({
                    "request_id": "req-1",
                    "tool_item_id": "c1",
                    "approval_decision": later_decision,
                    "completed_at": "2026-01-15T17:00:10Z"
                }),
            ),
            request_item(
                "q2",
                3,
                "completed",
                json!({
                    "request_id": "req-2",
                    "tool_item_id": "c1",
                    "approval_decision": earlier_decision,
                    "completed_at": "2026-01-15T17:00:05Z"
                }),
            ),
        ];
        let waits = waits_of(&items, &[]);
        assert_eq!(
            waits.declined_tool_rows.contains("c1"),
            expect_declined,
            "{later_decision} over {earlier_decision}"
        );
    }
}

fn request_with_times(
    id: &str,
    ordinal: u64,
    decision: &str,
    completed_at: Option<&str>,
    updated_at: Option<&str>,
) -> Value {
    let mut body = json!({
        "request_id": id,
        "tool_item_id": "c1",
        "approval_decision": decision
    });
    if let Some(ts) = completed_at {
        body["completed_at"] = json!(ts);
    }
    let mut item = request_item(id, ordinal, "completed", body);
    if let Some(ts) = updated_at {
        item["updated_at"] = json!(ts);
    }
    item
}

#[test]
fn b16_equal_or_missing_answer_time_uses_higher_ordinal() {
    let time_cases = [
        (Some("2026-01-15T17:00:05Z"), None),
        (None, Some("2026-01-15T17:00:05Z")),
        (None, None),
    ];
    let decision_cases = [("approve", "decline", false), ("decline", "approve", true)];
    for (completed_at, updated_at) in time_cases {
        for (higher_decision, lower_decision, expect_declined) in decision_cases {
            let items = vec![
                request_with_times("q2", 5, higher_decision, completed_at, updated_at),
                request_with_times("q1", 2, lower_decision, completed_at, updated_at),
            ];
            assert_eq!(
                waits_of(&items, &[]).declined_tool_rows.contains("c1"),
                expect_declined,
                "{higher_decision} over {lower_decision}"
            );
        }
    }
}

#[test]
fn b16_updated_at_orders_answers_when_completed_at_is_missing_or_invalid() {
    let cases = [("approve", "decline", false), ("decline", "approve", true)];
    for bad_completed in [None, Some("not-a-timestamp")] {
        for (later_decision, earlier_decision, expect_declined) in cases {
            let items = vec![
                request_with_times(
                    "q1",
                    2,
                    later_decision,
                    bad_completed,
                    Some("2026-01-15T17:00:10Z"),
                ),
                request_with_times(
                    "q2",
                    3,
                    earlier_decision,
                    bad_completed.is_some().then_some("2026-01-15T17:00:05Z"),
                    Some("2026-01-15T17:00:05Z"),
                ),
            ];
            assert_eq!(
                waits_of(&items, &[]).declined_tool_rows.contains("c1"),
                expect_declined,
                "{later_decision} over {earlier_decision} ({bad_completed:?})"
            );
        }
    }
}
