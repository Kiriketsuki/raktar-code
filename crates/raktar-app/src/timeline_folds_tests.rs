use super::group::{GroupMember, active_group_display};
use super::*;
use crate::fold_texts::{
    COUNT_WORDS, count_words, ended_run_label, fold_counts_label, run_duration_seconds,
};
use crate::timeline_rows::timeline_rows;
use crate::tool_row_texts as texts;
use crate::tool_rows::ToolRow;
use serde_json::{Value, json};

pub(super) fn item(
    id: &str,
    run_id: &str,
    ordinal: u64,
    kind: &str,
    status: &str,
    body: Value,
) -> Value {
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

pub(super) fn message(
    id: &str,
    run_id: &str,
    ordinal: u64,
    role: &str,
    status: &str,
    text: &str,
) -> Value {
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

pub(super) fn run(id: &str, ordinal: u64, status: &str) -> Value {
    json!({"run_id": id, "ordinal": ordinal, "status": status})
}

pub(super) fn base(runs: &[Value], items: &[Value]) -> Vec<TimelineRow> {
    timeline_rows(&Value::Null, runs, &[], items, None)
}

pub(super) fn fold_key_of(rows: &[TimelineRow], kind: FoldKind, run_id: &str) -> Option<String> {
    rows.iter().find_map(|row| match row {
        TimelineRow::Fold(fold) if fold.kind == kind && fold.run_id == run_id => {
            Some(fold.item_id.clone())
        }
        _ => None,
    })
}

pub(super) fn tool_row(id: &str, kind: ToolRowKind, status: &str, label: &str) -> ToolRow {
    ToolRow {
        item_id: id.to_string(),
        run_id: Some("r1".to_string()),
        kind,
        icon: kind.icon(),
        label: label.to_string(),
        state_mark: match status {
            "running" => Some(ToolStateMark::Running),
            "failed" => Some(ToolStateMark::Failed),
            "cancelled" | "interrupted" | "stopped" => Some(ToolStateMark::Stopped),
            "declined" => Some(ToolStateMark::Declined),
            _ => None,
        },
        has_detail: false,
        time: None,
        text: None,
        changed_files: Vec::new(),
        item_status: Some(status.to_string()),
        thought: None,
        plan_open: false,
    }
}

pub(super) fn cmd(id: &str, ordinal: u64) -> Value {
    item(
        id,
        "r1",
        ordinal,
        "command",
        "completed",
        json!({"title": id}),
    )
}

pub(super) fn failed_cmd(id: &str, ordinal: u64) -> Value {
    item(id, "r1", ordinal, "command", "failed", json!({"title": id}))
}

pub(super) fn file_read(id: &str, ordinal: u64, title: &str) -> Value {
    item(
        id,
        "r1",
        ordinal,
        "file_read",
        "completed",
        json!({"title": title}),
    )
}

pub(super) fn notice(id: &str, ordinal: u64, text: &str) -> Value {
    item(
        id,
        "r1",
        ordinal,
        "notice",
        "completed",
        json!({"text": text}),
    )
}

pub(super) fn plan(id: &str, ordinal: u64) -> Value {
    item(
        id,
        "r1",
        ordinal,
        "plan",
        "completed",
        json!({"steps": [{"text": "step", "state": "completed"}]}),
    )
}

pub(super) fn ended(id: &str, seconds: u64) -> Value {
    let completed = format!("2026-01-15T17:00:{seconds:02}Z");
    json!({
        "run_id": id, "ordinal": 1, "status": "completed", "user_message_id": "u1",
        "started_at": "2026-01-15T17:00:00Z", "completed_at": completed
    })
}

pub(super) fn active_run(id: &str, ordinal: u64) -> Value {
    json!({
        "run_id": id, "ordinal": ordinal, "status": "running", "user_message_id": "u1",
        "started_at": "2026-01-15T17:00:00Z"
    })
}

pub(super) fn folded(runs: &[Value], items: &[Value], open: &BTreeSet<String>) -> FoldOutcome {
    apply_folds(&base(runs, items), runs, open)
}

pub(super) fn fold_row(rows: &[TimelineRow], kind: FoldKind) -> Option<&FoldRow> {
    rows.iter().find_map(|row| match row {
        TimelineRow::Fold(fold) if fold.kind == kind => Some(fold),
        _ => None,
    })
}

pub(super) fn fold_rows(rows: &[TimelineRow]) -> Vec<&FoldRow> {
    rows.iter()
        .filter_map(|row| match row {
            TimelineRow::Fold(fold) => Some(fold),
            _ => None,
        })
        .collect()
}

pub(super) fn has_id(rows: &[TimelineRow], id: &str) -> bool {
    rows.iter().any(|row| row.item_id() == id)
}

pub(super) fn has_tool_kind(rows: &[TimelineRow], kind: ToolRowKind) -> bool {
    rows.iter()
        .any(|row| matches!(row, TimelineRow::Tool(tool) if tool.kind == kind))
}

pub(super) fn older_page(items: &[Value]) -> Vec<TimelineRow> {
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

pub(super) fn thought_row(id: &str, status: &str, thought: Option<&str>) -> ToolRow {
    let mut row = tool_row(id, ToolRowKind::Reasoning, status, "Reasoning");
    row.thought = thought.map(str::to_string);
    row
}

pub(super) fn tool_members<'a>(tools: &[&'a ToolRow]) -> Vec<GroupMember<'a>> {
    tools.iter().map(|tool| GroupMember::Tool(tool)).collect()
}

pub(super) fn assert_call_case(
    status: &str,
    raw_mark: ToolStateMark,
    label: &str,
    above: Option<&str>,
    mark: Option<ToolStateMark>,
    note_control: bool,
) {
    let mut last = tool_row("c1", ToolRowKind::Command, status, "Run tests");
    last.state_mark = Some(raw_mark);
    assert!(active_group_display(&tool_members(&[&last]), Some("The agent is working")).is_none());
    let earlier = thought_row("t0", "completed", Some("Check the plan."));
    let display = active_group_display(
        &tool_members(&[&earlier, &last]),
        Some("The agent is working"),
    )
    .expect("group display");
    assert_eq!(display.label, label, "{status}");
    assert_eq!(display.above.as_deref(), above, "{status}");
    assert_eq!(display.state_mark, mark, "{status}");
    assert_eq!(display.note_control, note_control, "{status}");
    assert_eq!(display.hides_note, note_control, "{status}");
}

pub(super) fn assert_thought_cases() {
    let earlier = thought_row("t0", "completed", Some("Check the plan."));
    let with_text = thought_row("t1", "completed", Some("Next step."));
    let display = active_group_display(&tool_members(&[&earlier, &with_text]), Some("note"))
        .expect("thought");
    assert_eq!(display.label, "Next step.");
    assert_eq!(display.above, None);
    assert_eq!(display.state_mark, Some(ToolStateMark::Running));
    assert!(!display.note_control);
    let no_text = thought_row("t2", "running", None);
    let display = active_group_display(
        &tool_members(&[&earlier, &no_text]),
        Some("The agent is working"),
    )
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
    let rows = folded(&running, &items, &BTreeSet::new()).rows;
    let key = fold_key_of(&rows, FoldKind::Group, "r1").expect("group key");
    items.push(cmd("c3", 4));
    let grown = folded(&running, &items, &BTreeSet::new()).rows;
    assert_eq!(
        fold_key_of(&grown, FoldKind::Group, "r1"),
        Some(key.clone())
    );
    let loaded_rows = older_page(&items);
    let loaded = apply_folds(&loaded_rows, &running, &BTreeSet::new()).rows;
    assert_eq!(
        fold_key_of(&loaded, FoldKind::Group, "r1"),
        Some(key.clone())
    );
    let ended_runs = vec![ended("r1", 4)];
    let mut ended_items = items;
    ended_items.push(message("a1", "r1", 5, "assistant", "completed", "done"));
    let ended = base(&ended_runs, &ended_items);
    let closed = apply_folds(&ended, &ended_runs, &BTreeSet::new());
    let run_fold = fold_key_of(&closed.rows, FoldKind::Run, "r1").expect("run fold");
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
        ToolStateMark::Declined,
        "Run tests",
        Some("Check the plan."),
        Some(ToolStateMark::Declined),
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
    let first = folded(std::slice::from_ref(&run_a), &items, &BTreeSet::new());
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

fn assistant_ids(rows: &[TimelineRow]) -> Vec<(String, bool)> {
    rows.iter()
        .filter_map(|row| match row {
            TimelineRow::Assistant(message) => {
                Some((message.item_id.clone(), message.empty_response))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn b12_white_space_after_an_answer_leaves_the_answer_as_the_final_message() {
    let runs = vec![ended("r1", 12)];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        message("a1", "r1", 3, "assistant", "completed", "answer"),
        message("a2", "r1", 4, "assistant", "completed", "\n"),
    ];
    let outcome = folded(&runs, &items, &BTreeSet::new());
    assert_eq!(
        assistant_ids(&outcome.rows),
        vec![("a1".to_string(), false)]
    );
}

#[test]
fn b12_white_space_alone_shows_the_empty_note() {
    let runs = vec![ended("r1", 12)];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        message("a1", "r1", 2, "assistant", "completed", "\n"),
    ];
    let rows = base(&runs, &items);
    assert_eq!(assistant_ids(&rows), vec![("a1".to_string(), true)]);
}

#[test]
fn b12_empty_message_shows_no_row_while_a_later_one_still_grows() {
    let runs = vec![active_run("r1", 1)];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        message("a1", "r1", 2, "assistant", "completed", ""),
        message("a2", "r1", 3, "assistant", "running", ""),
    ];
    let rows = base(&runs, &items);
    assert_eq!(assistant_ids(&rows), vec![("a2".to_string(), false)]);
}

#[test]
fn b78_linked_decline_keeps_declined_mark_note_and_count() {
    for status in ["failed", "completed"] {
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
            item("c1", "r1", 3, "command", status, json!({"title": "Run"})),
            item(
                "q1",
                "r1",
                4,
                "approval_request",
                "cancelled",
                json!({
                    "request_id": "q1",
                    "tool_item_id": "c1",
                    "approval_decision": "decline"
                }),
            ),
        ];
        let rows = base(&runs, &items);
        assert!(has_tool_kind(&rows, ToolRowKind::Thinking), "{status}");
        let outcome = apply_folds(&rows, &runs, &BTreeSet::new());
        let fold = fold_row(&outcome.rows, FoldKind::Group).expect("group fold");
        assert_eq!(fold.label, "Run", "{status}");
        assert_eq!(fold.state_mark, Some(ToolStateMark::Declined), "{status}");
        assert!(!fold.activity_note, "{status}");
        assert!(fold.aria_label.contains("1 command"), "{status}");
        assert!(
            fold.aria_label.ends_with(texts::STATE_DECLINED),
            "{status}: {}",
            fold.aria_label
        );
        assert!(
            has_tool_kind(&outcome.rows, ToolRowKind::Thinking),
            "{status}"
        );
    }
}

fn declined_req(id: &str, ordinal: u64, link: Option<&str>) -> Value {
    let mut body = json!({"request_id": id, "kind": "command", "approval_decision": "decline"});
    if let Some(target) = link {
        body["tool_item_id"] = json!(target);
    }
    item(id, "r1", ordinal, "approval_request", "cancelled", body)
}

fn group_of(runs: &[Value], items: &[Value]) -> (String, String) {
    let rows = folded(runs, items, &BTreeSet::new()).rows;
    let fold = fold_row(&rows, FoldKind::Group).expect("group");
    (fold.label.clone(), fold.aria_label.clone())
}

#[test]
fn b19_declined_request_below_final_shows_only_without_call_row() {
    let runs = vec![ended("r1", 12)];
    let orphan = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        message("a1", "r1", 2, "assistant", "completed", "final"),
        declined_req("q1", 3, Some("missing")),
    ];
    assert!(has_id(&folded(&runs, &orphan, &BTreeSet::new()).rows, "q1"));
    let linked = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        message("a1", "r1", 2, "assistant", "completed", "final"),
        item("c1", "r1", 3, "command", "cancelled", json!({"title": "c"})),
        declined_req("q1", 4, Some("c1")),
    ];
    let rows = folded(&runs, &linked, &BTreeSet::new()).rows;
    assert!(has_id(&rows, "c1") && !has_id(&rows, "q1"));
}

#[test]
fn b18_group_aria_uses_last_row_or_active_mark_and_counts_calls_only() {
    let r = vec![active_run("r1", 1)];
    let tail = message("a1", "r1", 3, "assistant", "running", "x");
    let (lbl, aria) = group_of(
        &r,
        &[cmd("c1", 1), declined_req("q1", 2, None), tail.clone()],
    );
    assert_eq!(lbl, "1 command");
    assert!(aria.ends_with(texts::STATE_DECLINED));
    let done = json!({"request_id": "q2", "kind": "command"});
    let q2 = item("q2", "r1", 2, "approval_request", "completed", done);
    let (_, aria) = group_of(&r, &[failed_cmd("c1", 1), q2, tail.clone()]);
    assert!(!aria.contains(texts::STATE_FAILED));
    let c1 = item("c1", "r1", 1, "command", "cancelled", json!({"title": "c"}));
    assert_eq!(
        group_of(&r, &[c1, declined_req("q1", 2, Some("c1")), tail]).0,
        "1 command"
    );
    let run_c = item("c1", "r1", 1, "command", "running", json!({"title": "run"}));
    let dec_c = item("c2", "r1", 2, "command", "declined", json!({"title": "no"}));
    let (_, aria) = group_of(&r, &[run_c, dec_c]);
    assert!(aria.ends_with(texts::STATE_RUNNING), "{aria}");
}
