use super::*;
use crate::fold_texts::{
    COUNT_WORDS, count_words, ended_run_label, fold_counts_label, run_duration_seconds,
};
use crate::timeline_rows::timeline_rows;
use crate::tool_rows::ToolRow;
use serde_json::{Value, json};

fn item(id: &str, run_id: &str, ordinal: u64, kind: &str, status: &str, body: Value) -> Value {
    json!({
        "item_id": id,
        "run_id": run_id,
        "ordinal": ordinal,
        "type": kind,
        "status": status,
        "body": body,
        "updated_at": "2026-12-24T04:00:00Z"
    })
}

fn message(id: &str, run_id: &str, ordinal: u64, role: &str, status: &str, text: &str) -> Value {
    item(
        id,
        run_id,
        ordinal,
        "message",
        status,
        json!({"role": role, "maker": "agent", "text": text,
            "created_at": "2026-12-24T04:00:00Z"}),
    )
}

fn run(id: &str, ordinal: u64, status: &str) -> Value {
    json!({"run_id": id, "ordinal": ordinal, "status": status})
}

fn base(runs: &[Value], items: &[Value]) -> Vec<TimelineRow> {
    timeline_rows(&Value::Null, runs, &[], items, None)
}

fn fold_key_of(rows: &[TimelineRow], kind: FoldKind, run_id: &str) -> Option<String> {
    rows.iter().find_map(|row| match row {
        TimelineRow::Fold(fold) if fold.kind == kind && fold.run_id == run_id => {
            Some(fold.item_id.clone())
        }
        _ => None,
    })
}

fn tool_row(id: &str, kind: ToolRowKind, status: &str, label: &str) -> ToolRow {
    ToolRow {
        item_id: id.to_string(),
        run_id: Some("r1".to_string()),
        kind,
        icon: kind.icon(),
        label: label.to_string(),
        state_mark: match status {
            "running" => Some(ToolStateMark::Running),
            "failed" => Some(ToolStateMark::Failed),
            "cancelled" | "interrupted" | "stopped" | "declined" => Some(ToolStateMark::Stopped),
            _ => None,
        },
        has_detail: false,
        time: None,
        text: None,
        changed_files: Vec::new(),
        item_status: Some(status.to_string()),
        thought: None,
    }
}

#[test]
fn b18_count_table_has_one_and_many_and_unknown_is_a_tool_call() {
    for row in &COUNT_WORDS {
        assert_eq!(count_words(row.wire, 1), row.one);
        assert_eq!(count_words(row.wire, 2), row.many);
        assert_eq!(
            fold_counts_label(&[row.wire, row.wire]),
            format!("2 {}", row.many)
        );
    }
    assert_eq!(count_words("mystery", 1), "tool call");
    assert_eq!(count_words("mystery", 2), "tool calls");
    assert_eq!(
        fold_counts_label(&["command", "file_read", "file_read", "mystery"]),
        "1 command, 2 file reads, 1 tool call"
    );
    assert_eq!(fold_counts_label(&["reasoning"]), "1 thought");
}

#[test]
fn b19_ended_run_label_uses_duration_and_never_a_negative() {
    let run = json!({
        "started_at": "2026-01-15T17:00:00Z",
        "completed_at": "2026-01-15T17:00:12Z"
    });
    assert_eq!(run_duration_seconds(&run), Some(12));
    let reversed = json!({
        "started_at": "2026-01-15T17:00:12Z",
        "completed_at": "2026-01-15T17:00:00Z"
    });
    assert_eq!(run_duration_seconds(&reversed), None);
    let missing = json!({"started_at": "2026-01-15T17:00:00Z"});
    assert_eq!(run_duration_seconds(&missing), None);
    assert_eq!(
        ended_run_label("completed", None, Some(12)),
        "Run ended after 12s"
    );
    assert_eq!(ended_run_label("completed", None, None), "Run ended");
    assert_eq!(
        ended_run_label("interrupted", Some("person"), Some(5)),
        "Stopped by a person after 5s"
    );
    assert_eq!(
        ended_run_label("interrupted", Some("agent"), None),
        "The run was interrupted"
    );
    assert_eq!(
        ended_run_label("failed", None, Some(3)),
        "Run failed after 3s"
    );
    assert_eq!(
        ended_run_label("cancelled", None, Some(3)),
        "Run cancelled after 3s"
    );
}

#[test]
fn b18_consecutive_tool_rows_fold_with_counts_and_open_by_key() {
    let runs = vec![run("r1", 1, "running")];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        item(
            "c1",
            "r1",
            2,
            "command",
            "completed",
            json!({"title": "one"}),
        ),
        item(
            "c2",
            "r1",
            3,
            "command",
            "completed",
            json!({"title": "two"}),
        ),
        item(
            "f1",
            "r1",
            4,
            "file_read",
            "completed",
            json!({"title": "a.rs"}),
        ),
        message("a1", "r1", 5, "assistant", "running", "answer"),
    ];
    let rows = base(&runs, &items);
    let outcome = apply_folds(&rows, &runs, &BTreeSet::new());
    let fold = outcome
        .rows
        .iter()
        .find_map(|row| match row {
            TimelineRow::Fold(fold) if fold.kind == FoldKind::Group => Some(fold),
            _ => None,
        })
        .expect("group fold");
    assert_eq!(fold.label, "2 commands, 1 file read");
    assert_eq!(fold.aria_label, "2 commands, 1 file read");
    assert!(
        !outcome
            .rows
            .iter()
            .any(|row| matches!(row, TimelineRow::Tool(tool)
        if matches!(tool.item_id.as_str(), "c1" | "c2" | "f1")))
    );
    assert_eq!(
        outcome.owners.get("c1").map(String::as_str),
        Some(fold.item_id.as_str())
    );
    let mut open = BTreeSet::new();
    open.insert(fold.item_id.clone());
    let opened = apply_folds(&rows, &runs, &open);
    assert!(
        opened
            .rows
            .iter()
            .any(|row| matches!(row, TimelineRow::Fold(f) if f.item_id == fold.item_id))
    );
    for id in ["c1", "c2", "f1"] {
        assert!(opened.rows.iter().any(|row| row.item_id() == id));
    }
    assert!(opened.owners.is_empty());
}

#[test]
fn b18_lone_tool_row_and_row_boundaries_break_a_group() {
    let runs = vec![run("r1", 1, "running")];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        item(
            "c1",
            "r1",
            2,
            "command",
            "completed",
            json!({"title": "one"}),
        ),
        item(
            "n1",
            "r1",
            3,
            "notice",
            "completed",
            json!({"text": "note"}),
        ),
        item(
            "c2",
            "r1",
            4,
            "command",
            "completed",
            json!({"title": "two"}),
        ),
        item(
            "c3",
            "r1",
            5,
            "command",
            "completed",
            json!({"title": "three"}),
        ),
        message("a1", "r1", 6, "assistant", "running", "answer"),
    ];
    let rows = base(&runs, &items);
    let outcome = apply_folds(&rows, &runs, &BTreeSet::new());
    let folds: Vec<&FoldRow> = outcome
        .rows
        .iter()
        .filter_map(|row| match row {
            TimelineRow::Fold(fold) => Some(fold),
            _ => None,
        })
        .collect();
    assert_eq!(folds.len(), 1);
    assert_eq!(folds[0].label, "2 commands");
    assert!(outcome.rows.iter().any(|row| row.item_id() == "c1"));
    assert!(outcome.rows.iter().any(|row| row.item_id() == "n1"));
}

#[test]
fn b19_ended_run_fold_keeps_final_message_failed_call_and_own_rows() {
    let runs = vec![json!({
        "run_id": "r1", "ordinal": 1, "status": "completed", "user_message_id": "u1",
        "started_at": "2026-01-15T17:00:00Z", "completed_at": "2026-01-15T17:00:12Z"
    })];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        message("a0", "r1", 2, "assistant", "completed", "old"),
        item(
            "p1",
            "r1",
            3,
            "plan",
            "completed",
            json!({"steps": [{"text": "step", "state": "completed"}]}),
        ),
        item(
            "c1",
            "r1",
            4,
            "command",
            "completed",
            json!({"title": "ok"}),
        ),
        item("c2", "r1", 5, "command", "failed", json!({"title": "bad"})),
        item(
            "n1",
            "r1",
            6,
            "notice",
            "completed",
            json!({"text": "restart"}),
        ),
        message("a1", "r1", 7, "assistant", "completed", "final"),
    ];
    let rows = base(&runs, &items);
    let outcome = apply_folds(&rows, &runs, &BTreeSet::new());
    let fold = outcome
        .rows
        .iter()
        .find_map(|row| match row {
            TimelineRow::Fold(fold) if fold.kind == FoldKind::Run => Some(fold),
            _ => None,
        })
        .expect("run fold");
    assert_eq!(fold.label, "Run ended after 12s");
    let ids: Vec<&str> = outcome.rows.iter().map(|row| row.item_id()).collect();
    assert!(
        ids.windows(2)
            .any(|pair| pair == ["u1", fold.item_id.as_str()])
    );
    assert!(!ids.contains(&"a0"));
    assert!(!ids.contains(&"p1"));
    assert!(!ids.contains(&"c1"));
    assert!(ids.contains(&"c2"));
    assert!(ids.contains(&"n1"));
    assert!(ids.contains(&"a1"));
    let mut open = BTreeSet::new();
    open.insert(fold.item_id.clone());
    let opened = apply_folds(&rows, &runs, &open);
    assert!(opened.rows.iter().any(|row| row.item_id() == "a0"));
    assert!(opened.rows.iter().any(|row| row.item_id() == "p1"));
}

#[test]
fn b19_interrupted_row_and_unanswered_approval_never_fold() {
    let runs = vec![json!({
        "run_id": "r1", "ordinal": 1, "status": "interrupted", "user_message_id": "u1",
        "stopped_by": "person",
        "started_at": "2026-01-15T17:00:00Z", "completed_at": "2026-01-15T17:00:05Z"
    })];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        item(
            "c1",
            "r1",
            2,
            "command",
            "completed",
            json!({"title": "ok"}),
        ),
        item(
            "req1",
            "r1",
            3,
            "approval_request",
            "waiting",
            json!({"request_id": "r1", "kind": "command", "detail": "cmd"}),
        ),
        message("a1", "r1", 4, "assistant", "completed", "final"),
    ];
    let pending = vec![json!({"request_id": "r1", "kind": "command"})];
    let base = timeline_rows(&Value::Null, &runs, &pending, &items, None);
    let outcome = apply_folds(&base, &runs, &BTreeSet::new());
    let fold = outcome
        .rows
        .iter()
        .find_map(|row| match row {
            TimelineRow::Fold(fold) if fold.kind == FoldKind::Run => Some(fold),
            _ => None,
        })
        .expect("run fold");
    assert_eq!(fold.label, "Stopped by a person after 5s");
    assert!(
        outcome
            .rows
            .iter()
            .any(|row| matches!(row, TimelineRow::Approval(card) if card.item_id == "req1"))
    );
    assert!(outcome.rows.iter().any(
        |row| matches!(row, TimelineRow::Tool(tool) if tool.kind == ToolRowKind::InterruptedRun)
    ));
    assert!(!outcome.rows.iter().any(|row| row.item_id() == "c1"));
}

#[test]
fn b19_run_without_final_message_does_not_make_a_run_fold() {
    let runs = vec![run("r1", 1, "completed")];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        item(
            "c1",
            "r1",
            2,
            "command",
            "completed",
            json!({"title": "ok"}),
        ),
        item(
            "c2",
            "r1",
            3,
            "command",
            "completed",
            json!({"title": "two"}),
        ),
    ];
    let rows = base(&runs, &items);
    let outcome = apply_folds(&rows, &runs, &BTreeSet::new());
    assert!(
        !outcome
            .rows
            .iter()
            .any(|row| matches!(row, TimelineRow::Fold(fold) if fold.kind == FoldKind::Run))
    );
    assert!(
        outcome
            .rows
            .iter()
            .any(|row| matches!(row, TimelineRow::Fold(fold) if fold.kind == FoldKind::Group))
    );
}

#[test]
fn b18_b19_key_stays_when_group_grows_page_loads_and_run_ends() {
    let running = vec![run("r1", 1, "running")];
    let mut items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        item(
            "c1",
            "r1",
            2,
            "command",
            "completed",
            json!({"title": "one"}),
        ),
        item(
            "c2",
            "r1",
            3,
            "command",
            "completed",
            json!({"title": "two"}),
        ),
    ];
    let rows = base(&running, &items);
    let key = fold_key_of(&rows, FoldKind::Group, "r1").expect("group key");
    items.push(item(
        "c3",
        "r1",
        4,
        "command",
        "completed",
        json!({"title": "three"}),
    ));
    let grown = base(&running, &items);
    assert_eq!(
        fold_key_of(&grown, FoldKind::Group, "r1"),
        Some(key.clone())
    );
    let older = vec![
        message("u0", "r0", 0, "user", "completed", "older"),
        item(
            "c0",
            "r0",
            1,
            "command",
            "completed",
            json!({"title": "old"}),
        ),
    ];
    let mut all_items = older;
    all_items.extend(items.clone());
    let runs = vec![run("r0", 0, "completed"), run("r1", 1, "running")];
    let loaded = base(&runs, &all_items);
    assert_eq!(
        fold_key_of(&loaded, FoldKind::Group, "r1"),
        Some(key.clone())
    );
    let ended_runs = vec![json!({
        "run_id": "r1", "ordinal": 1, "status": "completed", "user_message_id": "u1",
        "started_at": "2026-01-15T17:00:00Z", "completed_at": "2026-01-15T17:00:04Z"
    })];
    let mut ended_items = items;
    ended_items.push(message("a1", "r1", 5, "assistant", "completed", "done"));
    let ended = base(&ended_runs, &ended_items);
    let run_fold = fold_key_of(&ended, FoldKind::Run, "r1").expect("run fold");
    let mut open = BTreeSet::new();
    open.insert(key.clone());
    open.insert(run_fold);
    let opened = apply_folds(&ended, &ended_runs, &open);
    assert_eq!(fold_key_of(&opened.rows, FoldKind::Group, "r1"), Some(key));
}

#[test]
fn b78_active_group_display_table() {
    let thought = |text: Option<&str>| {
        let mut row = tool_row("t0", ToolRowKind::Reasoning, "completed", "Reasoning");
        row.thought = text.map(str::to_string);
        row
    };
    let cases = [
        (
            "running",
            ToolStateMark::Running,
            "Run tests",
            "Check the plan.",
            Some(ToolStateMark::Running),
            false,
        ),
        (
            "completed",
            ToolStateMark::Running,
            "Run tests",
            "Check the plan.",
            Some(ToolStateMark::Running),
            false,
        ),
        (
            "declined",
            ToolStateMark::Stopped,
            "Run tests",
            "Check the plan.",
            Some(ToolStateMark::Stopped),
            false,
        ),
        (
            "stopped",
            ToolStateMark::Stopped,
            "Run tests",
            "Check the plan.",
            Some(ToolStateMark::Stopped),
            false,
        ),
        (
            "failed",
            ToolStateMark::Failed,
            "The agent is working",
            "",
            None,
            true,
        ),
    ];
    for (status, raw_mark, label, above, mark, note_control) in cases {
        let mut last = tool_row("c1", ToolRowKind::Command, status, "Run tests");
        last.state_mark = Some(raw_mark);
        let single = active_group_display(&[&last], Some("The agent is working"));
        assert!(single.is_none(), "single {status}");
        let earlier = thought(Some("Check the plan."));
        let display = active_group_display(&[&earlier, &last], Some("The agent is working"))
            .expect("group display");
        assert_eq!(display.label, label, "{status}");
        assert_eq!(
            display.above.as_deref(),
            Some(above).filter(|text| !text.is_empty()),
            "{status}"
        );
        assert_eq!(display.state_mark, mark, "{status}");
        assert_eq!(display.note_control, note_control, "{status}");
        assert_eq!(display.hides_note, note_control, "{status}");
    }
    let earlier = thought(Some("Check the plan."));
    let with_text = thought(Some("Next step."));
    let display = active_group_display(&[&earlier, &with_text], Some("note")).expect("thought");
    assert_eq!(display.label, "Next step.");
    assert_eq!(display.above, None);
    assert_eq!(display.state_mark, Some(ToolStateMark::Running));
    assert!(!display.note_control);
    let no_text = tool_row("t2", ToolRowKind::Reasoning, "running", "Reasoning");
    let display = active_group_display(&[&earlier, &no_text], Some("The agent is working"))
        .expect("empty thought");
    assert_eq!(display.label, "Reasoning");
    assert_eq!(display.above, None);
    assert_eq!(display.state_mark, Some(ToolStateMark::Running));
    assert!(!display.note_control);
    assert!(!display.hides_note);
}

#[test]
fn b78_failed_call_makes_the_note_the_fold_control() {
    let runs = vec![json!({
        "run_id": "r1", "ordinal": 1, "status": "running", "user_message_id": "u1",
        "started_at": "2026-01-15T17:00:00Z"
    })];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        item(
            "t1",
            "r1",
            2,
            "reasoning",
            "completed",
            json!({"text": "First sentence."}),
        ),
        item("c1", "r1", 3, "command", "failed", json!({"title": "bad"})),
    ];
    let rows = base(&runs, &items);
    assert!(
        rows.iter().any(
            |row| matches!(row, TimelineRow::Tool(tool) if tool.kind == ToolRowKind::Thinking)
        )
    );
    let outcome = apply_folds(&rows, &runs, &BTreeSet::new());
    let fold = outcome
        .rows
        .iter()
        .find_map(|row| match row {
            TimelineRow::Fold(fold) if fold.kind == FoldKind::Group => Some(fold),
            _ => None,
        })
        .expect("note fold");
    assert_eq!(fold.label, texts::THINKING_WORKING);
    assert!(fold.activity_note);
    assert!(
        !outcome.rows.iter().any(
            |row| matches!(row, TimelineRow::Tool(tool) if tool.kind == ToolRowKind::Thinking)
        )
    );
    assert_eq!(
        outcome.owners.get("c1").map(String::as_str),
        Some(fold.item_id.as_str())
    );
    let mut open = BTreeSet::new();
    open.insert(fold.item_id.clone());
    let opened = apply_folds(&rows, &runs, &open);
    assert!(opened.rows.iter().any(|row| row.item_id() == "c1"));
    assert!(opened.rows.iter().any(|row| row.item_id() == "t1"));
    assert!(
        !opened.rows.iter().any(
            |row| matches!(row, TimelineRow::Tool(tool) if tool.kind == ToolRowKind::Thinking)
        )
    );
}

#[test]
fn b78_lone_failed_call_keeps_a_plain_note_without_control() {
    let runs = vec![json!({
        "run_id": "r1", "ordinal": 1, "status": "running", "user_message_id": "u1",
        "started_at": "2026-01-15T17:00:00Z"
    })];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        item("c1", "r1", 2, "command", "failed", json!({"title": "bad"})),
    ];
    let rows = base(&runs, &items);
    let outcome = apply_folds(&rows, &runs, &BTreeSet::new());
    assert!(
        !outcome
            .rows
            .iter()
            .any(|row| matches!(row, TimelineRow::Fold(_)))
    );
    assert!(
        outcome
            .rows
            .iter()
            .any(|row| matches!(row, TimelineRow::Tool(tool)
        if tool.kind == ToolRowKind::Thinking && !tool.has_detail))
    );
}
