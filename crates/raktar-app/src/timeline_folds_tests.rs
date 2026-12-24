use super::*;
use crate::fold_texts::{
    COUNT_WORDS, count_words, ended_run_label, fold_counts_label, run_duration_seconds,
};
use crate::timeline_rows::timeline_rows;
use crate::tool_row_texts as texts;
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

fn cmd(id: &str, ordinal: u64) -> Value {
    item(
        id,
        "r1",
        ordinal,
        "command",
        "completed",
        json!({"title": id}),
    )
}

fn failed_cmd(id: &str, ordinal: u64) -> Value {
    item(id, "r1", ordinal, "command", "failed", json!({"title": id}))
}

fn file_read(id: &str, ordinal: u64, title: &str) -> Value {
    item(
        id,
        "r1",
        ordinal,
        "file_read",
        "completed",
        json!({"title": title}),
    )
}

fn notice(id: &str, ordinal: u64, text: &str) -> Value {
    item(
        id,
        "r1",
        ordinal,
        "notice",
        "completed",
        json!({"text": text}),
    )
}

fn plan(id: &str, ordinal: u64) -> Value {
    item(
        id,
        "r1",
        ordinal,
        "plan",
        "completed",
        json!({"steps": [{"text": "step", "state": "completed"}]}),
    )
}

fn ended(id: &str, seconds: u64) -> Value {
    let completed = format!("2026-01-15T17:00:{seconds:02}Z");
    json!({
        "run_id": id, "ordinal": 1, "status": "completed", "user_message_id": "u1",
        "started_at": "2026-01-15T17:00:00Z", "completed_at": completed
    })
}

fn active_run(id: &str, ordinal: u64) -> Value {
    json!({
        "run_id": id, "ordinal": ordinal, "status": "running", "user_message_id": "u1",
        "started_at": "2026-01-15T17:00:00Z"
    })
}

fn folded(runs: &[Value], items: &[Value], open: &BTreeSet<String>) -> FoldOutcome {
    apply_folds(&base(runs, items), runs, open)
}

fn fold_row(rows: &[TimelineRow], kind: FoldKind) -> Option<&FoldRow> {
    rows.iter().find_map(|row| match row {
        TimelineRow::Fold(fold) if fold.kind == kind => Some(fold),
        _ => None,
    })
}

fn fold_rows(rows: &[TimelineRow]) -> Vec<&FoldRow> {
    rows.iter()
        .filter_map(|row| match row {
            TimelineRow::Fold(fold) => Some(fold),
            _ => None,
        })
        .collect()
}

fn has_id(rows: &[TimelineRow], id: &str) -> bool {
    rows.iter().any(|row| row.item_id() == id)
}

fn has_tool_kind(rows: &[TimelineRow], kind: ToolRowKind) -> bool {
    rows.iter()
        .any(|row| matches!(row, TimelineRow::Tool(tool) if tool.kind == kind))
}

fn older_page(items: &[Value]) -> Vec<TimelineRow> {
    let mut all = vec![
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
    all.extend(items.iter().cloned());
    base(&[run("r0", 0, "completed"), run("r1", 1, "running")], &all)
}

fn thought_row(id: &str, status: &str, thought: Option<&str>) -> ToolRow {
    let mut row = tool_row(id, ToolRowKind::Reasoning, status, "Reasoning");
    row.thought = thought.map(str::to_string);
    row
}

fn assert_call_case(
    status: &str,
    raw_mark: ToolStateMark,
    label: &str,
    above: Option<&str>,
    mark: Option<ToolStateMark>,
    note_control: bool,
) {
    let mut last = tool_row("c1", ToolRowKind::Command, status, "Run tests");
    last.state_mark = Some(raw_mark);
    assert!(active_group_display(&[&last], Some("The agent is working")).is_none());
    let earlier = thought_row("t0", "completed", Some("Check the plan."));
    let display = active_group_display(&[&earlier, &last], Some("The agent is working"))
        .expect("group display");
    assert_eq!(display.label, label, "{status}");
    assert_eq!(display.above.as_deref(), above, "{status}");
    assert_eq!(display.state_mark, mark, "{status}");
    assert_eq!(display.note_control, note_control, "{status}");
    assert_eq!(display.hides_note, note_control, "{status}");
}

fn assert_thought_cases() {
    let earlier = thought_row("t0", "completed", Some("Check the plan."));
    let with_text = thought_row("t1", "completed", Some("Next step."));
    let display = active_group_display(&[&earlier, &with_text], Some("note")).expect("thought");
    assert_eq!(display.label, "Next step.");
    assert_eq!(display.above, None);
    assert_eq!(display.state_mark, Some(ToolStateMark::Running));
    assert!(!display.note_control);
    let no_text = thought_row("t2", "running", None);
    let display = active_group_display(&[&earlier, &no_text], Some("The agent is working"))
        .expect("empty thought");
    assert_eq!(display.label, "Reasoning");
    assert_eq!(display.above, None);
    assert_eq!(display.state_mark, Some(ToolStateMark::Running));
    assert!(!display.note_control);
    assert!(!display.hides_note);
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
        cmd("c1", 2),
        cmd("c2", 3),
        file_read("f1", 4, "a.rs"),
        message("a1", "r1", 5, "assistant", "running", "answer"),
    ];
    let outcome = folded(&runs, &items, &BTreeSet::new());
    let fold = fold_row(&outcome.rows, FoldKind::Group).expect("group fold");
    assert_eq!(fold.label, "2 commands, 1 file read");
    assert_eq!(fold.aria_label, "2 commands, 1 file read");
    for id in ["c1", "c2", "f1"] {
        assert!(!has_id(&outcome.rows, id));
    }
    assert_eq!(
        outcome.owners.get("c1").map(String::as_str),
        Some(fold.item_id.as_str())
    );
    let opened = folded(&runs, &items, &BTreeSet::from([fold.item_id.clone()]));
    assert!(fold_row(&opened.rows, FoldKind::Group).is_some());
    for id in ["c1", "c2", "f1"] {
        assert!(has_id(&opened.rows, id));
    }
    assert!(opened.owners.is_empty());
}

#[test]
fn b18_lone_tool_row_and_row_boundaries_break_a_group() {
    let runs = vec![run("r1", 1, "running")];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        notice("n1", 3, "note"),
        cmd("c2", 4),
        cmd("c3", 5),
        message("a1", "r1", 6, "assistant", "running", "answer"),
    ];
    let outcome = folded(&runs, &items, &BTreeSet::new());
    let folds = fold_rows(&outcome.rows);
    assert_eq!(folds.len(), 1);
    assert_eq!(folds[0].label, "2 commands");
    assert!(has_id(&outcome.rows, "c1"));
    assert!(has_id(&outcome.rows, "n1"));
}

#[test]
fn b19_ended_run_fold_keeps_final_message_failed_call_and_own_rows() {
    let runs = vec![ended("r1", 12)];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        message("a0", "r1", 2, "assistant", "completed", "old"),
        plan("p1", 3),
        cmd("c1", 4),
        failed_cmd("c2", 5),
        notice("n1", 6, "restart"),
        message("a1", "r1", 7, "assistant", "completed", "final"),
    ];
    let outcome = folded(&runs, &items, &BTreeSet::new());
    let fold = fold_row(&outcome.rows, FoldKind::Run).expect("run fold");
    assert_eq!(fold.label, "Run ended after 12s");
    let ids: Vec<&str> = outcome.rows.iter().map(|row| row.item_id()).collect();
    assert!(
        ids.windows(2)
            .any(|pair| pair == ["u1", fold.item_id.as_str()])
    );
    for hidden in ["a0", "p1", "c1", "c2"] {
        assert!(!ids.contains(&hidden));
    }
    for shown in ["n1", "a1"] {
        assert!(ids.contains(&shown));
    }
    let opened = folded(&runs, &items, &BTreeSet::from([fold.item_id.clone()]));
    assert!(has_id(&opened.rows, "a0"));
    assert!(has_id(&opened.rows, "p1"));
}

#[test]
fn b19_interrupted_row_and_unanswered_approval_never_fold() {
    let runs = vec![
        json!({
            "run_id": "r1", "ordinal": 1, "status": "interrupted", "user_message_id": "u1",
            "stopped_by": "person",
            "started_at": "2026-01-15T17:00:00Z", "completed_at": "2026-01-15T17:00:05Z"
        }),
        json!({"run_id": "r2", "ordinal": 2, "status": "completed", "user_message_id": "u2"}),
    ];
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
        message("u2", "r2", 5, "user", "completed", "next"),
    ];
    let pending = vec![json!({"request_id": "r1", "kind": "command"})];
    let base = timeline_rows(&Value::Null, &runs, &pending, &items, None);
    let outcome = apply_folds(&base, &runs, &BTreeSet::new());
    let fold = fold_row(&outcome.rows, FoldKind::Run).expect("run fold");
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
fn b19_run_without_a_message_of_the_agent_folds_its_tool_rows() {
    let runs = vec![run("r1", 1, "completed")];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        cmd("c2", 3),
    ];
    let outcome = folded(&runs, &items, &BTreeSet::new());
    let fold = fold_row(&outcome.rows, FoldKind::Run).expect("run fold");
    assert_eq!(fold.label, "Run ended");
    assert!(!has_id(&outcome.rows, "c1"));
    assert!(!has_id(&outcome.rows, "c2"));
}

#[test]
fn b18_b19_key_stays_when_group_grows_page_loads_and_run_ends() {
    let running = vec![run("r1", 1, "running")];
    let mut items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        cmd("c2", 3),
    ];
    let rows = base(&running, &items);
    let key = fold_key_of(&rows, FoldKind::Group, "r1").expect("group key");
    items.push(cmd("c3", 4));
    let grown = base(&running, &items);
    assert_eq!(
        fold_key_of(&grown, FoldKind::Group, "r1"),
        Some(key.clone())
    );
    let loaded = older_page(&items);
    assert_eq!(
        fold_key_of(&loaded, FoldKind::Group, "r1"),
        Some(key.clone())
    );
    let ended_runs = vec![ended("r1", 4)];
    let mut ended_items = items;
    ended_items.push(message("a1", "r1", 5, "assistant", "completed", "done"));
    let ended = base(&ended_runs, &ended_items);
    let run_fold = fold_key_of(&ended, FoldKind::Run, "r1").expect("run fold");
    let open = BTreeSet::from([key.clone(), run_fold]);
    let opened = apply_folds(&ended, &ended_runs, &open);
    assert_eq!(fold_key_of(&opened.rows, FoldKind::Group, "r1"), Some(key));
}

#[test]
fn b78_active_group_display_table() {
    assert_call_case(
        "running",
        ToolStateMark::Running,
        "Run tests",
        Some("Check the plan."),
        Some(ToolStateMark::Running),
        false,
    );
    assert_call_case(
        "completed",
        ToolStateMark::Running,
        "Run tests",
        Some("Check the plan."),
        Some(ToolStateMark::Running),
        false,
    );
    assert_call_case(
        "declined",
        ToolStateMark::Stopped,
        "Run tests",
        Some("Check the plan."),
        Some(ToolStateMark::Stopped),
        false,
    );
    assert_call_case(
        "stopped",
        ToolStateMark::Stopped,
        "Run tests",
        Some("Check the plan."),
        Some(ToolStateMark::Stopped),
        false,
    );
    assert_call_case(
        "failed",
        ToolStateMark::Failed,
        "The agent is working",
        None,
        None,
        true,
    );
    assert_thought_cases();
}

#[test]
fn b78_failed_call_makes_the_note_the_fold_control() {
    let runs = vec![active_run("r1", 1)];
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
        failed_cmd("c1", 3),
    ];
    let rows = base(&runs, &items);
    assert!(has_tool_kind(&rows, ToolRowKind::Thinking));
    let outcome = folded(&runs, &items, &BTreeSet::new());
    let fold = fold_row(&outcome.rows, FoldKind::Group).expect("note fold");
    assert_eq!(fold.label, texts::THINKING_WORKING);
    assert!(fold.activity_note);
    assert!(!has_tool_kind(&outcome.rows, ToolRowKind::Thinking));
    assert_eq!(
        outcome.owners.get("c1").map(String::as_str),
        Some(fold.item_id.as_str())
    );
    let opened = folded(&runs, &items, &BTreeSet::from([fold.item_id.clone()]));
    assert!(has_id(&opened.rows, "c1"));
    assert!(has_id(&opened.rows, "t1"));
    assert!(!has_tool_kind(&opened.rows, ToolRowKind::Thinking));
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

#[test]
fn l4_keys_ignore_the_run_attempt_because_items_have_none() {
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        cmd("c2", 3),
        message("a1", "r1", 4, "assistant", "completed", "done"),
    ];
    let run_a = json!({
        "run_id": "r1", "ordinal": 1, "status": "completed", "user_message_id": "u1",
        "current_attempt": "attempt-a",
        "started_at": "2026-01-15T17:00:00Z", "completed_at": "2026-01-15T17:00:04Z"
    });
    let run_b = json!({
        "run_id": "r1", "ordinal": 1, "status": "completed", "user_message_id": "u1",
        "current_attempt": "attempt-b",
        "started_at": "2026-01-15T17:00:00Z", "completed_at": "2026-01-15T17:00:04Z"
    });
    let first = folded(&[run_a.clone()], &items, &BTreeSet::new());
    let second = folded(&[run_b], &items, &BTreeSet::new());
    let run_a_key = fold_row(&first.rows, FoldKind::Run)
        .expect("run fold")
        .item_id
        .clone();
    let run_b_key = fold_row(&second.rows, FoldKind::Run)
        .expect("run fold")
        .item_id
        .clone();
    assert_eq!(run_a_key, run_b_key);
    let opened = folded(&[run_a], &items, &BTreeSet::from([run_a_key]));
    let group = fold_row(&opened.rows, FoldKind::Group)
        .expect("group fold")
        .item_id
        .clone();
    assert_eq!(group, "fold:group:r1:c1");
    assert!(!group.contains("attempt-a"));
}

fn stopped_run(id: &str) -> Value {
    json!({
        "run_id": id, "ordinal": 1, "status": "interrupted", "user_message_id": "u1",
        "stopped_by": "person",
        "started_at": "2026-01-15T17:00:00Z", "completed_at": "2026-01-15T17:00:05Z"
    })
}

fn s2_items() -> Vec<Value> {
    vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        message("a1", "r1", 2, "assistant", "completed", "final"),
        failed_cmd("c1", 3),
        cmd("c2", 4),
        item("c3", "r1", 5, "command", "declined", json!({"title": "c3"})),
        notice("n1", 6, "one"),
        item(
            "c4",
            "r1",
            7,
            "command",
            "cancelled",
            json!({"title": "c4"}),
        ),
        notice("n2", 8, "two"),
        item(
            "c5",
            "r1",
            9,
            "reasoning",
            "completed",
            json!({"text": "thought"}),
        ),
    ]
}

fn s3_items() -> Vec<Value> {
    vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        failed_cmd("c1", 2),
        item(
            "e1",
            "r1",
            3,
            "error",
            "failed",
            json!({"tag": "x", "message": "bad"}),
        ),
        cmd("c2", 4),
        message("a1", "r1", 5, "assistant", "completed", "final"),
    ]
}

fn assert_run_case(items: &[Value], closed: &[&str], open: &[&str]) {
    let runs = vec![ended("r1", 12)];
    let closed_rows = folded(&runs, items, &BTreeSet::new());
    let closed_ids: Vec<&str> = closed_rows.rows.iter().map(|row| row.item_id()).collect();
    assert_eq!(closed_ids, closed, "closed");
    let open_out = folded(&runs, items, &BTreeSet::from(["fold:run:r1".to_string()]));
    let open_ids: Vec<&str> = open_out.rows.iter().map(|row| row.item_id()).collect();
    assert_eq!(open_ids, open, "open");
}

fn s1_items() -> Vec<Value> {
    vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        message("a1", "r1", 2, "assistant", "completed", "final"),
        cmd("c1", 3),
    ]
}

fn s4_items() -> Vec<Value> {
    vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        message("a1", "r1", 3, "assistant", "completed", "final"),
    ]
}

fn s5_items() -> Vec<Value> {
    vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        item(
            "e1",
            "r1",
            3,
            "error",
            "failed",
            json!({"tag": "x", "message": "bad"}),
        ),
        notice("n1", 4, "note"),
    ]
}
#[test]
fn l5_run_key_is_the_run_and_an_older_page_keeps_the_group_open() {
    let ended_r1 = ended("r1", 12);
    let page = vec![
        cmd("c1", 2),
        message("a1", "r1", 3, "assistant", "completed", "done"),
    ];
    let first = folded(&[ended_r1.clone()], &page, &BTreeSet::new());
    let key = fold_row(&first.rows, FoldKind::Run)
        .expect("run fold")
        .item_id
        .clone();
    assert_eq!(key, "fold:run:r1");
    let mut older = vec![message("u1", "r1", 1, "user", "completed", "start")];
    older.extend(page);
    let opened = folded(&[ended_r1.clone()], &older, &BTreeSet::from([key.clone()]));
    let fold = fold_row(&opened.rows, FoldKind::Run).expect("run fold");
    assert_eq!(fold.item_id, key);
    assert!(has_id(&opened.rows, "c1"));
    let running = vec![run("r1", 1, "running")];
    let current = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c2", 3),
        cmd("c3", 4),
    ];
    let old_key = fold_key_of(&base(&running, &current), FoldKind::Group, "r1").expect("group key");
    let older_items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        cmd("c2", 3),
        cmd("c3", 4),
    ];
    let older_rows = base(&running, &older_items);
    let group_open = apply_folds(&older_rows, &running, &BTreeSet::from([old_key.clone()]));
    let fold = fold_row(&group_open.rows, FoldKind::Group).expect("group fold");
    assert_eq!(fold.item_id, "fold:group:r1:c1");
    assert!(has_id(&group_open.rows, "c1"));
}

#[test]
fn specs_s1_s5_ended_run_fold_table() {
    assert_run_case(
        &s1_items(),
        &["u1", "fold:run:r1", "a1"],
        &["u1", "fold:run:r1", "a1", "c1"],
    );
    let s2_closed = ["u1", "fold:run:r1", "a1", "c1", "c3", "n1", "n2"];
    let s2_open = [
        "u1",
        "fold:run:r1",
        "a1",
        "c1",
        "c2",
        "c3",
        "n1",
        "c4",
        "n2",
        "c5",
    ];
    assert_run_case(&s2_items(), &s2_closed, &s2_open);
    let s3_closed = ["u1", "fold:run:r1", "e1", "a1"];
    let s3_open = ["u1", "fold:run:r1", "c1", "e1", "c2", "a1"];
    assert_run_case(&s3_items(), &s3_closed, &s3_open);
    let runs = vec![stopped_run("r1")];
    let outcome = folded(&runs, &s4_items(), &BTreeSet::new());
    let ids: Vec<&str> = outcome.rows.iter().map(|row| row.item_id()).collect();
    assert_eq!(ids, vec!["u1", "c1", "a1", "run-stop:r1"]);
    assert_run_case(
        &s5_items(),
        &["u1", "fold:run:r1", "e1", "n1"],
        &["u1", "fold:run:r1", "c1", "e1", "n1"],
    );
    let none = vec![message("u1", "r1", 1, "user", "completed", "start")];
    assert_run_case(&none, &["u1"], &["u1"]);
}

#[test]
fn s6_steer_keeps_the_person_message_and_one_fold_row() {
    let runs = vec![ended("r1", 12)];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        message("u2", "r1", 3, "user", "completed", "steer"),
        cmd("c2", 4),
        message("a1", "r1", 5, "assistant", "completed", "final"),
    ];
    let outcome = folded(&runs, &items, &BTreeSet::new());
    let folds = fold_rows(&outcome.rows);
    assert_eq!(
        folds
            .iter()
            .filter(|fold| fold.kind == FoldKind::Run)
            .count(),
        1
    );
    let ids: Vec<&str> = outcome.rows.iter().map(|row| row.item_id()).collect();
    assert_eq!(ids, vec!["u1", "fold:run:r1", "u2", "a1"]);
    let opened = folded(&runs, &items, &BTreeSet::from(["fold:run:r1".to_string()]));
    let ids: Vec<&str> = opened.rows.iter().map(|row| row.item_id()).collect();
    assert_eq!(ids, vec!["u1", "fold:run:r1", "c1", "u2", "c2", "a1"]);
}

#[test]
fn l7_failed_call_without_a_note_shows_the_counts() {
    let thought = thought_row("t0", "completed", Some("Check the plan."));
    let failed = tool_row("c1", ToolRowKind::Command, "failed", "bad");
    assert!(active_group_display(&[&thought, &failed], None).is_none());
    let (fold, hides_note) = build_group_fold(
        "fold:group:r1:t0",
        "r1",
        "1 command",
        &[&thought, &failed],
        true,
        None,
    );
    assert_eq!(fold.label, "1 command");
    assert!(!fold.activity_note);
    assert_eq!(fold.state_mark, None);
    assert!(!hides_note);
}

#[test]
fn l7_approval_wait_group_shows_counts_not_the_note() {
    let runs = vec![active_run("r1", 1)];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        item(
            "req1",
            "r1",
            2,
            "approval_request",
            "waiting",
            json!({"request_id": "req1", "kind": "command", "detail": "cmd"}),
        ),
        item(
            "t1",
            "r1",
            3,
            "reasoning",
            "completed",
            json!({"text": "Check."}),
        ),
        failed_cmd("c1", 4),
    ];
    let pending = vec![json!({"request_id": "req1", "kind": "command"})];
    let rows = timeline_rows(&Value::Null, &runs, &pending, &items, None);
    assert!(!has_tool_kind(&rows, ToolRowKind::Thinking));
    let outcome = apply_folds(&rows, &runs, &BTreeSet::new());
    let fold = fold_row(&outcome.rows, FoldKind::Group).expect("group fold");
    assert_eq!(fold.label, "1 command");
    assert!(!fold.activity_note);
}

#[test]
fn t3_counts_leave_out_requests_and_thoughts() {
    let runs = vec![run("r1", 1, "running")];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        request("req1", 3, "completed"),
        item(
            "t1",
            "r1",
            4,
            "reasoning",
            "completed",
            json!({"text": "a"}),
        ),
        cmd("c2", 5),
        message("a1", "r1", 6, "assistant", "running", "answer"),
    ];
    let outcome = folded(&runs, &items, &BTreeSet::new());
    let fold = fold_row(&outcome.rows, FoldKind::Group).expect("group fold");
    assert_eq!(fold.label, "2 commands");
}

#[test]
fn t3_counts_name_thoughts_and_requests_when_they_are_alone() {
    let runs = vec![run("r1", 1, "running")];
    let thoughts = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        item(
            "t1",
            "r1",
            2,
            "reasoning",
            "completed",
            json!({"text": "a"}),
        ),
        item(
            "t2",
            "r1",
            3,
            "reasoning",
            "completed",
            json!({"text": "b"}),
        ),
        message("a1", "r1", 4, "assistant", "running", "answer"),
    ];
    let outcome = folded(&runs, &thoughts, &BTreeSet::new());
    let fold = fold_row(&outcome.rows, FoldKind::Group).expect("thought group");
    assert_eq!(fold.label, "2 thoughts");
    let requests = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        request("req1", 2, "completed"),
        request("req2", 3, "completed"),
        message("a1", "r1", 4, "assistant", "running", "answer"),
    ];
    let outcome = folded(&runs, &requests, &BTreeSet::new());
    let fold = fold_row(&outcome.rows, FoldKind::Group).expect("request group");
    assert_eq!(fold.label, "2 requests");
}

#[test]
fn t4_empty_last_message_after_a_text_shows_no_row() {
    let runs = vec![ended("r1", 12)];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        message("a1", "r1", 3, "assistant", "completed", "text"),
        message("a2", "r1", 4, "assistant", "completed", ""),
    ];
    let rows = base(&runs, &items);
    assert!(!rows.iter().any(|row| row.item_id() == "a2"));
    let outcome = folded(&runs, &items, &BTreeSet::new());
    assert!(!has_id(&outcome.rows, "a2"));
    assert!(has_id(&outcome.rows, "a1"));
    let only = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        message("a2", "r1", 2, "assistant", "completed", ""),
    ];
    let rows = base(&runs, &only);
    assert!(rows.iter().any(|row| matches!(
        row,
        TimelineRow::Assistant(message) if message.item_id == "a2" && message.empty_response
    )));
}

#[test]
fn l11_ended_run_plans_follow_the_order_of_the_runs() {
    let runs = vec![
        json!({"run_id": "r1", "ordinal": 1, "status": "completed", "user_message_id": "u1",
            "started_at": "2026-01-15T17:00:00Z", "completed_at": "2026-01-15T17:00:02Z"}),
        json!({"run_id": "r2", "ordinal": 2, "status": "completed", "user_message_id": "u2",
            "started_at": "2026-01-15T17:00:03Z", "completed_at": "2026-01-15T17:00:06Z"}),
    ];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "one"),
        cmd("c1", 2),
        message("u2", "r2", 3, "user", "completed", "two"),
        item(
            "c2",
            "r2",
            4,
            "command",
            "completed",
            json!({"title": "c2"}),
        ),
    ];
    let rows = base(&runs, &items);
    let (infos, order) = run_infos(&runs);
    let (plans, _) = ended_plans(&rows, &infos, &order, &BTreeSet::new());
    let plan_runs: Vec<&str> = plans.iter().map(|plan| plan.row.run_id.as_str()).collect();
    assert_eq!(plan_runs, vec!["r1", "r2"]);
}

#[test]
fn t1_error_item_between_calls_stands_alone_and_splits_the_group() {
    let runs = vec![run("r1", 1, "running")];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        item(
            "e1",
            "r1",
            3,
            "error",
            "failed",
            json!({"tag": "x", "message": "bad"}),
        ),
        cmd("c2", 4),
        message("a1", "r1", 5, "assistant", "running", "answer"),
    ];
    let outcome = folded(&runs, &items, &BTreeSet::new());
    assert!(
        fold_rows(&outcome.rows)
            .iter()
            .all(|fold| fold.kind != FoldKind::Group)
    );
    assert!(has_id(&outcome.rows, "c1"));
    assert!(has_id(&outcome.rows, "c2"));
    assert!(has_id(&outcome.rows, "e1"));
    assert!(COUNT_WORDS.iter().all(|row| row.wire != "error"));
}

fn request(id: &str, ordinal: u64, status: &str) -> Value {
    item(
        id,
        "r1",
        ordinal,
        "approval_request",
        status,
        json!({"request_id": id, "kind": "command", "detail": "cmd"}),
    )
}

#[test]
fn t2_ask_first_three_calls_and_answered_requests_form_one_group() {
    let runs = vec![run("r1", 1, "running")];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        request("req1", 2, "completed"),
        cmd("c1", 3),
        request("req2", 4, "completed"),
        cmd("c2", 5),
        request("req3", 6, "completed"),
        cmd("c3", 7),
        message("a1", "r1", 8, "assistant", "running", "answer"),
    ];
    let outcome = folded(&runs, &items, &BTreeSet::new());
    let groups: Vec<_> = fold_rows(&outcome.rows)
        .into_iter()
        .filter(|fold| fold.kind == FoldKind::Group)
        .collect();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].item_id, "fold:group:r1:req1");
    assert_eq!(groups[0].label, "3 commands");
    let opened = folded(&runs, &items, &BTreeSet::from([groups[0].item_id.clone()]));
    for id in ["req1", "c1", "req2", "c2", "req3", "c3"] {
        assert!(has_id(&opened.rows, id));
    }
}

#[test]
fn t2_a_waiting_request_in_the_middle_splits_the_group() {
    let runs = vec![run("r1", 1, "running")];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        request("req1", 2, "completed"),
        cmd("c1", 3),
        request("req2", 4, "waiting"),
        cmd("c2", 5),
        request("req3", 6, "completed"),
        cmd("c3", 7),
        message("a1", "r1", 8, "assistant", "running", "answer"),
    ];
    let outcome = folded(&runs, &items, &BTreeSet::new());
    let groups: Vec<_> = fold_rows(&outcome.rows)
        .into_iter()
        .filter(|fold| fold.kind == FoldKind::Group)
        .collect();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].label, "1 command");
    assert_eq!(groups[1].label, "2 commands");
    assert!(has_id(&outcome.rows, "req2"));
    assert!(!has_id(&outcome.rows, "req1"));
    assert!(!has_id(&outcome.rows, "c2"));
}
