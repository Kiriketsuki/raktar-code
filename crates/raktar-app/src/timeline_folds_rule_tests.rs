use super::group::active_group_display;
use super::tests::*;
use super::*;
use crate::fold_texts::COUNT_WORDS;
use crate::timeline_rows::timeline_rows;
use crate::tool_row_texts as texts;
use crate::tool_rows::{ToolRowKind, ToolStateMark};
use serde_json::{Value, json};
use std::collections::BTreeSet;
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
    let first = folded(std::slice::from_ref(&ended_r1), &page, &BTreeSet::new());
    let key = fold_row(&first.rows, FoldKind::Run)
        .expect("run fold")
        .item_id
        .clone();
    assert_eq!(key, "fold:run:r1");
    let mut older = vec![message("u1", "r1", 1, "user", "completed", "start")];
    older.extend(page);
    let opened = folded(
        std::slice::from_ref(&ended_r1),
        &older,
        &BTreeSet::from([key.clone()]),
    );
    let fold = fold_row(&opened.rows, FoldKind::Run).expect("run fold");
    assert_eq!(fold.item_id, key);
    assert!(has_id(&opened.rows, "c1"));
    let running = vec![run("r1", 1, "running")];
    let current = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c2", 3),
        cmd("c3", 4),
    ];
    let current_rows = folded(&running, &current, &BTreeSet::new()).rows;
    let old_key = fold_key_of(&current_rows, FoldKind::Group, "r1").expect("group key");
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
fn s6_steer_keeps_the_person_message_and_splits_the_fold() {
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
            .filter(|fold| matches!(fold.kind, FoldKind::Run | FoldKind::RunSplit))
            .count(),
        2
    );
    let ids: Vec<&str> = outcome.rows.iter().map(|row| row.item_id()).collect();
    assert_eq!(
        ids,
        vec!["u1", "fold:run:r1", "u2", "fold:split:r1:u2", "a1"]
    );
    let opened = folded(
        &runs,
        &items,
        &BTreeSet::from(["fold:run:r1".to_string(), "fold:split:r1:u2".to_string()]),
    );
    let ids: Vec<&str> = opened.rows.iter().map(|row| row.item_id()).collect();
    assert_eq!(
        ids,
        vec![
            "u1",
            "fold:run:r1",
            "c1",
            "u2",
            "fold:split:r1:u2",
            "c2",
            "a1"
        ]
    );
}

#[test]
fn l7_failed_call_without_a_note_shows_the_counts() {
    let thought = thought_row("t0", "completed", Some("Check the plan."));
    let failed = tool_row("c1", ToolRowKind::Command, "failed", "bad");
    assert!(active_group_display(&tool_members(&[&thought, &failed]), None).is_none());
    let (fold, hides_note) = build_group_fold(
        "fold:group:r1:t0",
        "r1",
        "1 command",
        &tool_members(&[&thought, &failed]),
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
fn counts_leave_out_requests_and_thoughts() {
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
fn counts_name_thoughts_and_requests_when_they_are_alone() {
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
fn empty_last_message_after_a_text_shows_no_row() {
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
    let mut lookup = split::ItemTimeLookup::new(&[], None);
    let (plans, _) = ended_plans(&rows, &infos, &order, &mut lookup, &BTreeSet::new());
    let plan_runs: Vec<&str> = plans.iter().map(|plan| plan.row.run_id.as_str()).collect();
    assert_eq!(plan_runs, vec!["r1", "r2"]);
}

#[test]
fn error_item_between_calls_stands_alone_and_splits_the_group() {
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
fn ask_first_three_calls_and_answered_requests_form_one_group() {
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
fn waiting_request_in_the_middle_splits_the_group() {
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

#[test]
fn ask_first_group_shows_the_tool_not_the_counts() {
    let u1 = message("u1", "r1", 1, "user", "completed", "start");
    assert_ask_first_single_tool(&u1);
    assert_ask_first_two_requests(&u1);
}

fn assert_ask_first_single_tool(u1: &Value) {
    assert_group_case(
        vec![
            u1.clone(),
            request("req1", 2, "completed"),
            ask_command("running", 3),
        ],
        "Run tests",
        Some(ToolStateMark::Running),
        false,
    );
    assert_group_case(
        vec![
            u1.clone(),
            request("req1", 2, "completed"),
            ask_command("completed", 3),
        ],
        "Run tests",
        Some(ToolStateMark::Running),
        false,
    );
    assert_group_case(
        vec![
            u1.clone(),
            request("req1", 2, "completed"),
            ask_command("failed", 3),
        ],
        texts::THINKING_WORKING,
        None,
        true,
    );
    assert_group_case(
        vec![
            u1.clone(),
            ask_command("completed", 2),
            request("req1", 3, "completed"),
        ],
        "Run tests",
        Some(ToolStateMark::Running),
        false,
    );
}

fn assert_ask_first_two_requests(u1: &Value) {
    assert_group_case(
        vec![
            u1.clone(),
            request("req1", 2, "completed"),
            request("req2", 3, "completed"),
            ask_command("running", 4),
        ],
        "Run tests",
        Some(ToolStateMark::Running),
        false,
    );
    assert_group_case(
        vec![
            u1.clone(),
            request("req1", 2, "completed"),
            ask_command("completed", 3),
            request("req2", 4, "completed"),
        ],
        "Run tests",
        Some(ToolStateMark::Running),
        false,
    );
}

fn ask_command(status: &str, ordinal: u64) -> Value {
    item(
        "c1",
        "r1",
        ordinal,
        "command",
        status,
        json!({"title": "Run tests"}),
    )
}

fn assert_group_case(items: Vec<Value>, label: &str, mark: Option<ToolStateMark>, note: bool) {
    let runs = vec![run("r1", 1, "running")];
    let outcome = folded(&runs, &items, &BTreeSet::new());
    let fold = fold_row(&outcome.rows, FoldKind::Group).expect("group fold");
    assert_eq!(fold.label, label);
    assert_eq!(fold.state_mark, mark);
    assert_eq!(fold.activity_note, note);
}

fn open_plan(id: &str, ordinal: u64, status: &str) -> Value {
    item(
        id,
        "r1",
        ordinal,
        "plan",
        status,
        json!({"steps": [{"text": "a", "state": "completed"}, {"text": "b", "state": "pending"}]}),
    )
}

fn r1_items() -> Vec<Value> {
    vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        failed_cmd("fa", 2),
        item("da", "r1", 3, "command", "declined", json!({"title": "da"})),
        open_plan("pa", 4, "running"),
        request("ra", 5, "failed"),
        item(
            "ea",
            "r1",
            6,
            "error",
            "failed",
            json!({"tag": "x", "message": "bad"}),
        ),
        message("a1", "r1", 7, "assistant", "completed", "final"),
        failed_cmd("fb", 8),
        item("db", "r1", 9, "command", "declined", json!({"title": "db"})),
        cmd("cb", 10),
        item(
            "cc",
            "r1",
            11,
            "command",
            "cancelled",
            json!({"title": "cc"}),
        ),
        open_plan("pb", 12, "running"),
        open_plan("pc", 13, "completed"),
        request("rb", 14, "failed"),
    ]
}

#[test]
fn r1_rows_above_and_below_the_final_message_table() {
    let closed = ["u1", "fold:run:r1", "ea", "a1", "fb", "db", "pb", "rb"];
    let open = [
        "u1",
        "fold:run:r1",
        "fold:group:r1:fa",
        "pa",
        "ra",
        "ea",
        "a1",
        "fb",
        "db",
        "fold:group:r1:cb",
        "pb",
        "pc",
        "rb",
    ];
    assert_run_case(&r1_items(), &closed, &open);
}

fn r2_items() -> Vec<Value> {
    vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        failed_cmd("fa", 2),
        cmd("cb", 3),
        message("a1", "r1", 4, "assistant", "completed", "final"),
        failed_cmd("fb", 5),
        item("db", "r1", 6, "command", "declined", json!({"title": "db"})),
        cmd("cc", 7),
        cmd("cd", 8),
    ]
}

#[test]
fn r2_presented_stopped_run_keeps_failed_rows_alone_then_folds() {
    let runs = vec![stopped_run("r1")];
    let outcome = folded(&runs, &r2_items(), &BTreeSet::new());
    let ids: Vec<&str> = outcome.rows.iter().map(|row| row.item_id()).collect();
    let presented = [
        "u1",
        "fold:group:r1:fa",
        "a1",
        "fb",
        "db",
        "fold:group:r1:cc",
        "run-stop:r1",
    ];
    assert_eq!(ids, presented);
    let newer = json!({"run_id": "r2", "ordinal": 2, "status": "completed", "user_message_id": "u2",
        "started_at": "2026-01-15T17:00:06Z", "completed_at": "2026-01-15T17:00:08Z"});
    let runs = vec![stopped_run("r1"), newer];
    let mut items = r2_items();
    items.push(message("u2", "r2", 9, "user", "completed", "next"));
    let outcome = folded(&runs, &items, &BTreeSet::new());
    let ids: Vec<&str> = outcome.rows.iter().map(|row| row.item_id()).collect();
    let folded_ids = ["u1", "fold:run:r1", "a1", "fb", "db", "run-stop:r1", "u2"];
    assert_eq!(ids, folded_ids);
}

#[test]
fn r3_run_cancelled_at_a_restart_folds_at_once() {
    let runs = vec![json!({
        "run_id": "r1", "ordinal": 1, "status": "cancelled", "user_message_id": "u1",
        "started_at": "2026-01-15T17:00:00Z", "completed_at": "2026-01-15T17:00:05Z"
    })];
    let outcome = folded(&runs, &s4_items(), &BTreeSet::new());
    let ids: Vec<&str> = outcome.rows.iter().map(|row| row.item_id()).collect();
    assert_eq!(ids, vec!["u1", "fold:run:r1", "a1"]);
}

#[test]
fn r4_requests_count_and_thoughts_do_not_with_no_tool_call() {
    let runs = vec![run("r1", 1, "running")];
    let thought = |id: &str, ordinal| {
        item(
            id,
            "r1",
            ordinal,
            "reasoning",
            "completed",
            json!({"text": "a"}),
        )
    };
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        thought("t1", 2),
        request("req1", 3, "completed"),
        thought("t2", 4),
        request("req2", 5, "completed"),
        message("a1", "r1", 6, "assistant", "running", "answer"),
    ];
    let outcome = folded(&runs, &items, &BTreeSet::new());
    let fold = fold_row(&outcome.rows, FoldKind::Group).expect("group fold");
    assert_eq!(fold.label, "2 requests");
}

fn group_name(tail: Vec<Value>) -> String {
    let runs = vec![active_run("r1", 1)];
    let mut items = vec![message("u1", "r1", 1, "user", "completed", "start")];
    items.extend(tail);
    let outcome = folded(&runs, &items, &BTreeSet::new());
    fold_row(&outcome.rows, FoldKind::Group)
        .expect("group fold")
        .aria_label
        .clone()
}

fn declined_cmd(id: &str, ordinal: u64) -> Value {
    item(
        id,
        "r1",
        ordinal,
        "command",
        "declined",
        json!({"title": id}),
    )
}

#[test]
fn b18_group_name_tells_a_failed_last_call() {
    let name = group_name(vec![cmd("c1", 2), failed_cmd("c2", 3)]);
    assert!(name.ends_with(texts::STATE_FAILED), "{name}");
}

#[test]
fn b18_b19_linked_decline_stays_below_final_and_names_declined() {
    for status in ["failed", "completed", "cancelled"] {
        let req_body = json!({"request_id": "q1", "tool_item_id": "c1",
            "approval_decision": "decline"});
        let req = item("q1", "r1", 4, "approval_request", "cancelled", req_body);
        let cmd_row = item("c1", "r1", 3, "command", status, json!({"title": "c1"}));
        let items = vec![
            message("u1", "r1", 1, "user", "completed", "start"),
            message("a1", "r1", 2, "assistant", "completed", "final"),
            cmd_row.clone(),
            req.clone(),
        ];
        let out = folded(&[ended("r1", 12)], &items, &BTreeSet::new());
        assert!(has_id(&out.rows, "c1"), "{status}");
        let name = group_name(vec![cmd_row, req]);
        assert!(name.contains("1 command"), "{status}: {name}");
        assert!(name.ends_with(texts::STATE_DECLINED), "{status}: {name}");
        assert!(!name.contains(texts::STATE_FAILED), "{status}: {name}");
    }
}

#[test]
fn b18_group_name_tells_a_declined_last_call() {
    let name = group_name(vec![cmd("c1", 2), declined_cmd("c2", 3)]);
    assert!(name.ends_with(texts::STATE_DECLINED), "{name}");
}

#[test]
fn b18_group_name_adds_nothing_for_a_failed_call_in_the_middle() {
    let name = group_name(vec![failed_cmd("c1", 2), cmd("c2", 3)]);
    assert!(!name.contains(texts::STATE_FAILED), "{name}");
}

#[test]
fn b18_group_name_of_the_active_note_tells_a_failed_last_call() {
    let thought = item(
        "t1",
        "r1",
        2,
        "reasoning",
        "completed",
        json!({"text": "First sentence."}),
    );
    let name = group_name(vec![thought, failed_cmd("c1", 3)]);
    assert!(name.starts_with(texts::THINKING_WORKING), "{name}");
    assert!(name.ends_with(texts::STATE_FAILED), "{name}");
}
