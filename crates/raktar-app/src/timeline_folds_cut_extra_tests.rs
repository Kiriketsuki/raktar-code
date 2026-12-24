use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};

use serde_json::{Value, json};

use crate::fold_texts::{CUT_WORK_LABEL, cut_work_key};
use crate::timeline_rows::{TimelineRow, timeline_rows};

use super::cut::{ItemAttemptLookup, fold_cut_attempts};
use super::split::ItemTimeLookup;
use super::tests::{base, item, message};
use super::*;

const ITEM_COUNT: u64 = 200;
const LONG_RUN_COUNT: u64 = 20;
const CMDS_PER_RUN: u64 = 10;
const TIME_0: &str = "2026-01-15T17:00:00Z";
const TIME_1: &str = "2026-01-15T17:00:02Z";
const TIME_2: &str = "2026-01-15T17:00:05Z";
const TIME_3: &str = "2026-01-15T17:00:08Z";
const TIME_4: &str = "2026-01-15T17:00:10Z";
const TIME_5: &str = "2026-01-15T17:00:13Z";
const TIME_6: &str = "2026-01-15T17:00:16Z";
const TIME_7: &str = "2026-01-15T17:00:20Z";

fn attempt_cmd(run_id: &str, id: &str, attempt_id: &str, ordinal: u64, status: &str) -> Value {
    let mut value = item(
        id,
        run_id,
        ordinal,
        "command",
        status,
        json!({"title": id, "created_at": TIME_1}),
    );
    value["attempt_id"] = json!(attempt_id);
    value["updated_at"] = json!(TIME_2);
    value
}

fn attempt_assistant(id: &str, attempt_id: &str, ordinal: u64, status: &str, text: &str) -> Value {
    let mut value = item(
        id,
        "r1",
        ordinal,
        "message",
        status,
        json!({"role": "assistant", "maker": "agent", "text": text, "created_at": TIME_6}),
    );
    value["attempt_id"] = json!(attempt_id);
    value["updated_at"] = json!(TIME_7);
    value
}

fn attempt_error(id: &str, attempt_id: &str, ordinal: u64) -> Value {
    let mut value = item(
        id,
        "r1",
        ordinal,
        "error",
        "failed",
        json!({"tag": "turn-failed", "message": "failed", "created_at": TIME_2}),
    );
    value["attempt_id"] = json!(attempt_id);
    value["updated_at"] = json!(TIME_2);
    value
}

fn attempt_record(run_id: &str, id: &str, ordinal: u64, status: &str, reason: &str) -> Value {
    json!({
        "attempt_id": id,
        "run_id": run_id,
        "ordinal": ordinal,
        "status": status,
        "reason": reason,
        "provider_conversation_id": "conv-1"
    })
}

fn single_attempt_run(run_id: &str, ordinal: u64, status: &str, user_id: &str) -> Value {
    let mut run = json!({
        "run_id": run_id,
        "ordinal": ordinal,
        "status": status,
        "user_message_id": user_id,
        "started_at": TIME_0,
        "current_attempt": format!("{run_id}-att1"),
        "attempts": [attempt_record(run_id, &format!("{run_id}-att1"), 1, status, "initial")]
    });
    if status == "completed" {
        run["completed_at"] = json!(TIME_7);
    }
    run
}

fn steered_run(status: &str, second_status: &str, completed_at: Option<&str>) -> Vec<Value> {
    let mut run = json!({
        "run_id": "r1",
        "ordinal": 1,
        "status": status,
        "user_message_id": "u1",
        "started_at": TIME_0,
        "current_attempt": "att2",
        "attempts": [
            attempt_record("r1", "att1", 1, "superseded", "initial"),
            attempt_record("r1", "att2", 2, second_status, "steer_restart")
        ]
    });
    if let Some(done) = completed_at {
        run["completed_at"] = json!(done);
    }
    vec![run]
}

fn row_ids(rows: &[TimelineRow]) -> Vec<&str> {
    rows.iter().map(TimelineRow::item_id).collect()
}

fn assert_fold_states(runs: &[Value], items: &[Value], cases: &[(&[&str], &str)]) {
    let base_rows = base(runs, items);
    for (open, expected) in cases {
        let open_set: BTreeSet<String> = open.iter().map(|key| (*key).to_string()).collect();
        let out = apply_folds_with_items(&base_rows, runs, items, None, &open_set);
        let want: Vec<&str> = expected.split_whitespace().collect();
        assert_eq!(row_ids(&out.rows), want, "open={open:?}");
    }
}

fn has_cut_fold(rows: &[TimelineRow]) -> bool {
    rows.iter()
        .any(|row| matches!(row, TimelineRow::Fold(fold) if fold.kind == FoldKind::CutWork))
}

#[test]
fn c1_no_superseded_attempt_borrows_rows_and_builds_no_attempt_map() {
    let runs = vec![single_attempt_run("r1", 1, "running", "u1")];
    let mut items = vec![message("u1", "r1", 1, "user", "completed", "start")];
    for offset in 0..ITEM_COUNT {
        items.push(attempt_cmd(
            "r1",
            &format!("c{offset}"),
            "r1-att1",
            offset + 2,
            "completed",
        ));
    }
    let rows = base(&runs, &items);
    let scan = scan_runs(&runs);
    let mut attempts = ItemAttemptLookup::new(&items, None, scan.superseded_runs.clone());
    let mut item_times = ItemTimeLookup::new(&items, None);
    let open = BTreeSet::new();
    let cut_out = fold_cut_attempts(
        &rows,
        &scan.cut_runs,
        &scan.cut_superseded,
        &mut attempts,
        &open,
    );
    assert!(matches!(cut_out.rows, Cow::Borrowed(_)));
    assert!(!attempts.is_built());
    assert_eq!(attempts.lookup_count(), 0);
    assert!(!item_times.is_built());
    let group_attempts = (!scan.superseded_runs.is_empty()).then_some(&mut attempts);
    let (grouped, _) = fold_tool_groups(
        &cut_out.rows,
        &scan.infos,
        &scan.superseded_runs,
        group_attempts,
        &open,
        &HashSet::new(),
    );
    assert!(!attempts.is_built());
    assert_eq!(attempts.lookup_count(), 0);
    assert!(
        grouped
            .iter()
            .any(|row| row.item_id() == "fold:group:r1:c0")
    );
}

#[test]
fn c2_migrate_open_group_keys_splits_groups_at_attempt_change() {
    let runs = steered_run("failed", "failed", Some(TIME_7));
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        attempt_cmd("r1", "c0", "att1", 2, "completed"),
        attempt_cmd("r1", "c1", "att1", 3, "completed"),
        attempt_cmd("r1", "c2", "att1", 4, "completed"),
        attempt_cmd("r1", "c3", "att2", 5, "completed"),
        attempt_cmd("r1", "c4", "att2", 6, "completed"),
    ];
    let rows = base(&runs, &items);
    let mut open: BTreeSet<String> = ["fold:run:r1", "fold:group:r1:c1", "fold:group:r1:c3"]
        .into_iter()
        .map(str::to_string)
        .collect();
    migrate_open_group_keys(&rows, &runs, &items, None, &mut open);
    assert!(open.contains("fold:group:r1:c0"));
    assert!(!open.contains("fold:group:r1:c1"));
    assert!(open.contains("fold:group:r1:c3"));
    let out = apply_folds_with_items(&rows, &runs, &items, None, &open);
    assert_eq!(
        row_ids(&out.rows),
        vec![
            "u1",
            "fold:run:r1",
            "fold:group:r1:c0",
            "c0",
            "c1",
            "c2",
            "fold:group:r1:c3",
            "c3",
            "c4"
        ]
    );
}

fn error_attempt_items(include_final: bool) -> Vec<Value> {
    let mut items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        attempt_cmd("r1", "c1", "att1", 2, "completed"),
        attempt_error("e1", "att1", 3),
        attempt_cmd("r1", "c2", "att1", 4, "cancelled"),
        message("u2", "r1", 5, "user", "completed", "steer"),
        attempt_cmd("r1", "c3", "att2", 6, "completed"),
    ];
    if include_final {
        items.push(attempt_assistant("a1", "att2", 7, "completed", "done"));
    }
    items
}

#[test]
fn b80_b19_error_row_in_old_attempt_stays_outside_cut_and_run_folds() {
    let working = steered_run("running", "running", None);
    let working_cases: &[(&[&str], &str)] = &[
        (&[], "u1 run-status:r1 fold:cut:r1:att1 e1 u2 c3"),
        (
            &["fold:cut:r1:att1"],
            "u1 run-status:r1 fold:cut:r1:att1 c1 e1 c2 u2 c3",
        ),
    ];
    assert_fold_states(&working, &error_attempt_items(false), working_cases);
    let done = steered_run("completed", "completed", Some(TIME_7));
    let done_cases: &[(&[&str], &str)] = &[
        (&[], "u1 fold:run:r1 e1 u2 fold:split:r1:u2 a1"),
        (
            &["fold:run:r1"],
            "u1 fold:run:r1 fold:cut:r1:att1 e1 u2 fold:split:r1:u2 a1",
        ),
        (
            &["fold:run:r1", "fold:cut:r1:att1"],
            "u1 fold:run:r1 fold:cut:r1:att1 c1 e1 c2 u2 fold:split:r1:u2 a1",
        ),
    ];
    assert_fold_states(&done, &error_attempt_items(true), done_cases);
    let error_only = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        attempt_error("e1", "att1", 2),
        message("u2", "r1", 3, "user", "completed", "steer"),
        attempt_cmd("r1", "c3", "att2", 4, "completed"),
    ];
    let out = apply_folds_with_items(
        &base(&working, &error_only),
        &working,
        &error_only,
        None,
        &BTreeSet::new(),
    );
    assert!(!has_cut_fold(&out.rows));
    assert_eq!(
        row_ids(&out.rows),
        vec!["u1", "run-status:r1", "e1", "u2", "c3"]
    );
}

#[test]
fn b80_late_row_of_old_attempt_below_user_message_stays_normal_row() {
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        attempt_cmd("r1", "c1", "att1", 2, "completed"),
        message("u2", "r1", 3, "user", "completed", "steer"),
        attempt_cmd("r1", "c_late", "att1", 4, "cancelled"),
        attempt_cmd("r1", "c3", "att2", 5, "completed"),
    ];
    let working = steered_run("running", "running", None);
    assert_fold_states(
        &working,
        &items,
        &[
            (&[], "u1 run-status:r1 fold:cut:r1:att1 u2 c_late c3"),
            (
                &["fold:cut:r1:att1"],
                "u1 run-status:r1 fold:cut:r1:att1 c1 u2 c_late c3",
            ),
        ],
    );
    let done = steered_run("completed", "completed", Some(TIME_7));
    let mut ended = items;
    ended.push(attempt_assistant("a1", "att2", 6, "completed", "done"));
    assert_fold_states(
        &done,
        &ended,
        &[
            (&[], "u1 fold:run:r1 u2 fold:split:r1:u2 a1"),
            (
                &["fold:split:r1:u2"],
                "u1 fold:run:r1 u2 fold:split:r1:u2 c_late c3 a1",
            ),
            (
                &["fold:run:r1", "fold:cut:r1:att1"],
                "u1 fold:run:r1 fold:cut:r1:att1 c1 u2 fold:split:r1:u2 a1",
            ),
            (
                &["fold:run:r1", "fold:cut:r1:att1", "fold:split:r1:u2"],
                "u1 fold:run:r1 fold:cut:r1:att1 c1 u2 fold:split:r1:u2 c_late c3 a1",
            ),
        ],
    );
}

fn waiting_approval_items() -> Vec<Value> {
    let mut req = item(
        "req1",
        "r1",
        3,
        "approval_request",
        "waiting",
        json!({"request_id": "q1", "kind": "command", "detail": "ls"}),
    );
    req["attempt_id"] = json!("att1");
    vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        attempt_cmd("r1", "c1", "att1", 2, "completed"),
        req,
        attempt_cmd("r1", "c2", "att1", 4, "cancelled"),
        message("u2", "r1", 5, "user", "completed", "steer"),
        attempt_cmd("r1", "c3", "att2", 6, "completed"),
    ]
}

#[test]
fn b80_waiting_approval_card_in_old_attempt_stays_visible() {
    let items = waiting_approval_items();
    let pending = vec![json!({"request_id": "q1", "kind": "command", "answer_state": "open"})];
    let working = steered_run("running", "running", None);
    let rows = timeline_rows(&json!({}), &working, &pending, &items, None);
    let shows_card = rows.iter().any(|row| {
        matches!(row, TimelineRow::Approval(card) if card.item_id == "req1" && card.shows_card())
    });
    assert!(shows_card);
    let closed = apply_folds_with_items(&rows, &working, &items, None, &BTreeSet::new());
    assert_eq!(
        row_ids(&closed.rows).join(" "),
        "u1 run-status:r1 fold:cut:r1:att1 req1 u2 c3"
    );
    let open: BTreeSet<String> = ["fold:cut:r1:att1".to_string()].into_iter().collect();
    let opened = apply_folds_with_items(&rows, &working, &items, None, &open);
    assert_eq!(
        row_ids(&opened.rows).join(" "),
        "u1 run-status:r1 fold:cut:r1:att1 c1 req1 c2 u2 c3"
    );
}

fn long_thread_with_one_old_steer() -> (Vec<Value>, Vec<Value>, usize) {
    let mut runs = steered_run("completed", "completed", Some(TIME_7));
    let mut items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        attempt_cmd("r1", "r1-c1", "att1", 2, "completed"),
        attempt_cmd("r1", "r1-c2", "att1", 3, "cancelled"),
        message("u2", "r1", 4, "user", "completed", "steer"),
        attempt_assistant("r1-a1", "att2", 5, "completed", "done"),
    ];
    let r1_count = items.len();
    let mut ordinal = 6_u64;
    for index in 2..=LONG_RUN_COUNT {
        let run_id = format!("r{index}");
        let user_id = format!("{run_id}-u");
        let status = if index == LONG_RUN_COUNT {
            "running"
        } else {
            "completed"
        };
        runs.push(single_attempt_run(&run_id, index, status, &user_id));
        items.push(message(
            &user_id,
            &run_id,
            ordinal,
            "user",
            "completed",
            "go",
        ));
        ordinal += 1;
        for step in 0..CMDS_PER_RUN {
            items.push(attempt_cmd(
                &run_id,
                &format!("{run_id}-c{step}"),
                &format!("{run_id}-att1"),
                ordinal,
                "completed",
            ));
            ordinal += 1;
        }
    }
    (runs, items, r1_count)
}

#[test]
fn p5_long_thread_with_one_old_steer_only_looks_up_that_run_and_skips_time_map() {
    let (runs, items, r1_count) = long_thread_with_one_old_steer();
    let rows = base(&runs, &items);
    let scan = scan_runs(&runs);
    let mut attempts = ItemAttemptLookup::new(&items, None, scan.superseded_runs.clone());
    let mut item_times = ItemTimeLookup::new(&items, None);
    let open = BTreeSet::new();
    let cut_out = fold_cut_attempts(
        &rows,
        &scan.cut_runs,
        &scan.cut_superseded,
        &mut attempts,
        &open,
    );
    let (plans, mut standalone) = ended_plans_with_cut(
        &cut_out.rows,
        &scan.infos,
        &scan.order,
        &cut_out.members,
        &cut_out.member_times,
        &mut item_times,
        &open,
    );
    let (run_rows, run_owners) = fold_ended_runs(&cut_out.rows, &plans);
    standalone.extend(cut_out.standalone);
    let group_attempts = (!scan.superseded_runs.is_empty()).then_some(&mut attempts);
    let _ = fold_tool_groups(
        &run_rows,
        &scan.infos,
        &scan.superseded_runs,
        group_attempts,
        &open,
        &standalone,
    );
    assert_eq!(attempts.indexed_count(), r1_count);
    assert!(
        attempts.lookup_count() <= r1_count,
        "lookups={}",
        attempts.lookup_count()
    );
    assert!(!item_times.is_built());
    let mut outer = HashMap::new();
    outer.insert("k".to_string(), "v".to_string());
    assert_eq!(merge_owners(HashMap::new(), outer.clone()), outer);
    assert!(run_owners.contains_key("fold:cut:r1:att1"));
}

#[test]
fn b12_b80_cut_half_answer_and_empty_new_answer_shows_empty_note_and_clears_copy_source() {
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        attempt_assistant("a0", "att1", 2, "cancelled", "half answer"),
        message("u2", "r1", 3, "user", "completed", "steer"),
        attempt_assistant("a1", "att2", 4, "completed", ""),
    ];
    let done = steered_run("completed", "completed", Some(TIME_7));
    let rows = base(&done, &items);
    let a0 = rows
        .iter()
        .find_map(|r| match r {
            TimelineRow::Assistant(m) if m.item_id == "a0" => Some(m),
            _ => None,
        })
        .expect("a0");
    let a1 = rows
        .iter()
        .find_map(|r| match r {
            TimelineRow::Assistant(m) if m.item_id == "a1" => Some(m),
            _ => None,
        })
        .expect("a1");
    assert!(!a0.copy_source);
    assert!(a1.empty_response);
    let out = apply_folds_with_items(&rows, &done, &items, None, &BTreeSet::new());
    assert_eq!(row_ids(&out.rows), vec!["u1", "fold:run:r1", "u2", "a1"]);

    let failed = steered_run("failed", "failed", Some(TIME_7));
    let failed_rows = base(&failed, &items);
    let failed_a0 = failed_rows
        .iter()
        .find_map(|r| match r {
            TimelineRow::Assistant(m) if m.item_id == "a0" => Some(m),
            _ => None,
        })
        .expect("failed a0");
    assert!(failed_a0.copy_source);
    assert!(!failed_rows.iter().any(|r| r.item_id() == "a1"));
}

#[test]
fn b80_requeued_run_under_04_b35_shows_no_cut_work_row() {
    let mut requeued = steered_run("queued", "pending", None).remove(0);
    requeued["on_hold"] = json!(true);
    requeued["queued_message"] = json!({
        "message_id": "u1", "maker": "user", "text": "start", "created_at": TIME_0
    });
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        attempt_cmd("r1", "c1", "att1", 2, "cancelled"),
    ];
    let running = steered_run("running", "running", None);
    let rows = base(&running, &items);
    assert!(row_ids(&rows).contains(&"c1"));
    let out = apply_folds_with_items(&rows, &[requeued], &items, None, &BTreeSet::new());
    assert!(!has_cut_fold(&out.rows));
    assert!(row_ids(&out.rows).contains(&"c1"));
}

#[test]
fn b80_cut_work_key_and_label_format() {
    assert_eq!(cut_work_key("r1", "att1"), "fold:cut:r1:att1");
    assert!(!CUT_WORK_LABEL.is_empty());
    assert!(CUT_WORK_LABEL.to_ascii_lowercase().contains("message"));
    assert!(CUT_WORK_LABEL.to_ascii_lowercase().contains("cut"));
}
