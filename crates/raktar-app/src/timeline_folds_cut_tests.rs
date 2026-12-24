use super::tests::*;
use super::*;
use crate::fold_texts::{CUT_WORK_LABEL, cut_work_key};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const TIME_0: &str = "2026-01-15T17:00:00Z";
const TIME_1: &str = "2026-01-15T17:00:02Z";
const TIME_2: &str = "2026-01-15T17:00:05Z";
const TIME_3: &str = "2026-01-15T17:00:08Z";
const TIME_4: &str = "2026-01-15T17:00:10Z";
const TIME_5: &str = "2026-01-15T17:00:13Z";
const TIME_6: &str = "2026-01-15T17:00:16Z";
const TIME_7: &str = "2026-01-15T17:00:20Z";
const TIME_8: &str = "2026-01-15T17:00:25Z";
const TIME_9: &str = "2026-01-15T17:00:30Z";

fn attempt(id: &str, ordinal: u64, status: &str, reason: &str) -> Value {
    json!({
        "attempt_id": id,
        "run_id": "r1",
        "ordinal": ordinal,
        "status": status,
        "reason": reason,
        "provider_conversation_id": "conv-1"
    })
}

fn run_with_attempts(status: &str, completed_at: Option<&str>, attempts: Vec<Value>) -> Value {
    let current = attempts
        .last()
        .and_then(|value| value.get("attempt_id"))
        .and_then(Value::as_str);
    let mut value = json!({
        "run_id": "r1",
        "ordinal": 1,
        "status": status,
        "user_message_id": "u1",
        "started_at": TIME_0,
        "attempts": attempts
    });
    if let Some(done) = completed_at {
        value["completed_at"] = json!(done);
    }
    if let Some(current_id) = current {
        value["current_attempt"] = json!(current_id);
    }
    value
}

fn user_msg(id: &str, run_id: &str, ordinal: u64, text: &str, time: &str) -> Value {
    json!({
        "item_id": id, "run_id": run_id, "ordinal": ordinal,
        "type": "message", "status": "completed",
        "body": {"role": "user", "maker": "user", "text": text, "created_at": time},
        "updated_at": time
    })
}

fn with_attempt(mut value: Value, attempt_id: Option<&str>, updated_at: &str) -> Value {
    value["updated_at"] = json!(updated_at);
    if let Some(att) = attempt_id {
        value["attempt_id"] = json!(att);
    }
    value
}

fn att_cmd(
    id: &str,
    attempt_id: Option<&str>,
    ordinal: u64,
    status: &str,
    created: &str,
    updated: &str,
) -> Value {
    with_attempt(
        item(
            id,
            "r1",
            ordinal,
            "command",
            status,
            json!({"title": id, "created_at": created}),
        ),
        attempt_id,
        updated,
    )
}

fn att_assistant(
    id: &str,
    attempt_id: Option<&str>,
    ordinal: u64,
    status: &str,
    text: &str,
    time: &str,
) -> Value {
    with_attempt(
        item(
            id,
            "r1",
            ordinal,
            "message",
            status,
            json!({"role": "assistant", "maker": "agent", "text": text, "created_at": time}),
        ),
        attempt_id,
        time,
    )
}

fn folded(runs: &[Value], items: &[Value], open: &[&str]) -> FoldOutcome {
    let open_set: BTreeSet<String> = open.iter().map(|key| (*key).to_string()).collect();
    apply_folds_with_items(&base(runs, items), runs, items, None, &open_set)
}

fn row_ids(rows: &[TimelineRow]) -> Vec<&str> {
    rows.iter().map(TimelineRow::item_id).collect()
}

fn assert_states(runs: &[Value], items: &[Value], cases: &[(&[&str], &str)]) {
    for (open, expected) in cases {
        let out = folded(runs, items, open);
        let want: Vec<&str> = expected.split_whitespace().collect();
        assert_eq!(row_ids(&out.rows), want, "open={open:?}");
    }
}

fn fold_by_id<'a>(rows: &'a [TimelineRow], id: &str) -> &'a FoldRow {
    rows.iter()
        .find_map(|row| match row {
            TimelineRow::Fold(fold) if fold.item_id == id => Some(fold),
            _ => None,
        })
        .expect("fold row")
}

fn has_cut_fold(rows: &[TimelineRow]) -> bool {
    rows.iter()
        .any(|row| matches!(row, TimelineRow::Fold(fold) if fold.kind == FoldKind::CutWork))
}

fn two_attempt_run(status: &str, completed_at: Option<&str>, second_status: &str) -> Vec<Value> {
    vec![run_with_attempts(
        status,
        completed_at,
        vec![
            attempt("att1", 1, "superseded", "initial"),
            attempt("att2", 2, second_status, "steer_restart"),
        ],
    )]
}

fn three_attempt_run(status: &str, completed_at: Option<&str>, third_status: &str) -> Vec<Value> {
    vec![run_with_attempts(
        status,
        completed_at,
        vec![
            attempt("att1", 1, "superseded", "initial"),
            attempt("att2", 2, "superseded", "steer_restart"),
            attempt("att3", 3, third_status, "steer_restart"),
        ],
    )]
}

fn single_steer_items(include_final: bool) -> Vec<Value> {
    let mut items = vec![
        user_msg("u1", "r1", 1, "start", TIME_0),
        att_cmd("c1", Some("att1"), 2, "completed", TIME_1, TIME_2),
        att_cmd("c2", Some("att1"), 3, "cancelled", TIME_2, TIME_3),
        user_msg("u2", "r1", 4, "steer", TIME_4),
        att_cmd("c3", Some("att2"), 5, "completed", TIME_5, TIME_6),
    ];
    if include_final {
        items.push(att_assistant(
            "a1",
            Some("att2"),
            6,
            "completed",
            "done",
            TIME_7,
        ));
    }
    items
}

fn two_separated_items(include_final: bool) -> Vec<Value> {
    let mut items = vec![
        user_msg("u1", "r1", 1, "start", TIME_0),
        att_cmd("c1", Some("att1"), 2, "cancelled", TIME_1, TIME_2),
        user_msg("u2", "r1", 3, "steer one", TIME_3),
        att_cmd("c2", Some("att2"), 4, "cancelled", TIME_4, TIME_5),
        user_msg("u3", "r1", 5, "steer two", TIME_6),
        att_cmd("c3", Some("att3"), 6, "completed", TIME_7, TIME_8),
    ];
    if include_final {
        items.push(att_assistant(
            "a1",
            Some("att3"),
            7,
            "completed",
            "done",
            TIME_9,
        ));
    }
    items
}

#[test]
fn b80_cut_work_key_and_label_format() {
    assert_eq!(cut_work_key("r1", "att1"), "fold:cut:r1:att1");
    assert!(!CUT_WORK_LABEL.is_empty());
    assert!(CUT_WORK_LABEL.to_ascii_lowercase().contains("message"));
    assert!(CUT_WORK_LABEL.to_ascii_lowercase().contains("cut"));
}

#[test]
fn b80_one_message_replaces_attempt_while_working() {
    let working = two_attempt_run("running", None, "running");
    let items = single_steer_items(false);
    assert_states(
        &working,
        &items,
        &[
            (&[], "u1 run-status:r1 fold:cut:r1:att1 u2 c3"),
            (
                &["fold:cut:r1:att1"],
                "u1 run-status:r1 fold:cut:r1:att1 c1 c2 u2 c3",
            ),
        ],
    );
    let closed = folded(&working, &items, &[]);
    let cut = fold_by_id(&closed.rows, "fold:cut:r1:att1");
    assert_eq!(cut.kind, FoldKind::CutWork);
    assert_eq!(cut.label, CUT_WORK_LABEL);
    assert_eq!(cut.aria_label, CUT_WORK_LABEL);
    assert_eq!(
        closed.owners.get("c1").map(String::as_str),
        Some("fold:cut:r1:att1")
    );
    assert_eq!(
        closed.owners.get("c2").map(String::as_str),
        Some("fold:cut:r1:att1")
    );
}

#[test]
fn b80_one_message_replaces_attempt_after_run_ends() {
    let done = two_attempt_run("completed", Some(TIME_7), "completed");
    let items = single_steer_items(true);
    assert_states(
        &done,
        &items,
        &[
            (&[], "u1 fold:run:r1 u2 fold:split:r1:u2 a1"),
            (
                &["fold:split:r1:u2"],
                "u1 fold:run:r1 u2 fold:split:r1:u2 c3 a1",
            ),
            (
                &["fold:run:r1"],
                "u1 fold:run:r1 fold:cut:r1:att1 u2 fold:split:r1:u2 a1",
            ),
            (
                &["fold:run:r1", "fold:cut:r1:att1"],
                "u1 fold:run:r1 fold:cut:r1:att1 c1 c2 u2 fold:split:r1:u2 a1",
            ),
        ],
    );
    let closed = folded(&done, &items, &[]);
    assert_eq!(
        closed.owners.get("fold:cut:r1:att1").map(String::as_str),
        Some("fold:run:r1")
    );
    assert_eq!(
        closed.owners.get("c1").map(String::as_str),
        Some("fold:run:r1")
    );
    assert_eq!(
        closed.owners.get("c2").map(String::as_str),
        Some("fold:run:r1")
    );
}

#[test]
fn b80_cut_attempt_folds_partial_assistant_thought_tool_and_request() {
    let items = vec![
        user_msg("u1", "r1", 1, "start", TIME_0),
        with_attempt(
            item(
                "th1",
                "r1",
                2,
                "reasoning",
                "completed",
                json!({"text": "plan it", "created_at": TIME_1}),
            ),
            Some("att1"),
            TIME_1,
        ),
        att_cmd("c1", Some("att1"), 3, "completed", TIME_1, TIME_2),
        with_attempt(
            item(
                "req1",
                "r1",
                4,
                "approval_request",
                "cancelled",
                json!({"request_id": "q1", "kind": "command", "detail": "ls"}),
            ),
            Some("att1"),
            TIME_2,
        ),
        att_assistant("a0", Some("att1"), 5, "cancelled", "partial", TIME_3),
        user_msg("u2", "r1", 6, "steer", TIME_4),
        att_cmd("c2", Some("att2"), 7, "completed", TIME_5, TIME_6),
    ];
    let working = two_attempt_run("running", None, "running");
    assert_states(
        &working,
        &items,
        &[
            (&[], "u1 run-status:r1 fold:cut:r1:att1 u2 c2"),
            (
                &["fold:cut:r1:att1"],
                "u1 run-status:r1 fold:cut:r1:att1 th1 c1 req1 a0 u2 c2",
            ),
        ],
    );
    let done = two_attempt_run("completed", Some(TIME_7), "completed");
    // Cancelled assistant text inside a cut attempt does not pop out as the final message.
    assert_states(
        &done,
        &items,
        &[
            (&[], "u1 fold:run:r1 u2 fold:split:r1:u2"),
            (
                &["fold:run:r1"],
                "u1 fold:run:r1 fold:cut:r1:att1 u2 fold:split:r1:u2",
            ),
        ],
    );
}

#[test]
fn b80_two_messages_with_rows_between() {
    let working = three_attempt_run("running", None, "running");
    let live = two_separated_items(false);
    assert_states(
        &working,
        &live,
        &[
            (
                &[],
                "u1 run-status:r1 fold:cut:r1:att1 u2 fold:cut:r1:att2 u3 c3",
            ),
            (
                &["fold:cut:r1:att1"],
                "u1 run-status:r1 fold:cut:r1:att1 c1 u2 fold:cut:r1:att2 u3 c3",
            ),
            (
                &["fold:cut:r1:att2"],
                "u1 run-status:r1 fold:cut:r1:att1 u2 fold:cut:r1:att2 c2 u3 c3",
            ),
        ],
    );
    let done = three_attempt_run("completed", Some(TIME_9), "completed");
    let ended = two_separated_items(true);
    assert_states(
        &done,
        &ended,
        &[
            (
                &[],
                "u1 fold:run:r1 u2 fold:split:r1:u2 u3 fold:split:r1:u3 a1",
            ),
            (
                &["fold:run:r1"],
                "u1 fold:run:r1 fold:cut:r1:att1 u2 fold:split:r1:u2 u3 fold:split:r1:u3 a1",
            ),
            (
                &["fold:split:r1:u2"],
                "u1 fold:run:r1 u2 fold:split:r1:u2 fold:cut:r1:att2 u3 fold:split:r1:u3 a1",
            ),
            (
                &["fold:split:r1:u2", "fold:cut:r1:att2"],
                "u1 fold:run:r1 u2 fold:split:r1:u2 fold:cut:r1:att2 c2 u3 fold:split:r1:u3 a1",
            ),
            (
                &["fold:split:r1:u3"],
                "u1 fold:run:r1 u2 fold:split:r1:u2 u3 fold:split:r1:u3 c3 a1",
            ),
        ],
    );
    let closed = folded(&done, &ended, &[]);
    assert_eq!(
        fold_by_id(&closed.rows, "fold:split:r1:u2").label,
        "Worked for 5s"
    );
    assert_eq!(
        fold_by_id(&closed.rows, "fold:split:r1:u3").label,
        "Worked for 14s"
    );
}

#[test]
fn b80_two_messages_directly_after_each_other() {
    let live = vec![
        user_msg("u1", "r1", 1, "start", TIME_0),
        att_cmd("c1", Some("att1"), 2, "cancelled", TIME_1, TIME_2),
        user_msg("u2", "r1", 3, "steer one", TIME_3),
        user_msg("u3", "r1", 4, "steer two", TIME_4),
        att_cmd("c2", Some("att3"), 5, "completed", TIME_5, TIME_6),
    ];
    let working = three_attempt_run("running", None, "running");
    assert_states(
        &working,
        &live,
        &[
            (&[], "u1 run-status:r1 fold:cut:r1:att1 u2 u3 c2"),
            (
                &["fold:cut:r1:att1"],
                "u1 run-status:r1 fold:cut:r1:att1 c1 u2 u3 c2",
            ),
        ],
    );
    let done = three_attempt_run("completed", Some(TIME_7), "completed");
    let mut ended = live;
    ended.push(att_assistant(
        "a1",
        Some("att3"),
        6,
        "completed",
        "done",
        TIME_7,
    ));
    assert_states(
        &done,
        &ended,
        &[
            (&[], "u1 fold:run:r1 u2 u3 fold:split:r1:u3 a1"),
            (
                &["fold:run:r1"],
                "u1 fold:run:r1 fold:cut:r1:att1 u2 u3 fold:split:r1:u3 a1",
            ),
            (
                &["fold:run:r1", "fold:cut:r1:att1"],
                "u1 fold:run:r1 fold:cut:r1:att1 c1 u2 u3 fold:split:r1:u3 a1",
            ),
            (
                &["fold:split:r1:u3"],
                "u1 fold:run:r1 u2 u3 fold:split:r1:u3 c2 a1",
            ),
        ],
    );
}

#[test]
fn b80_notice_row_in_old_attempt_stays_outside() {
    let items = vec![
        user_msg("u1", "r1", 1, "start", TIME_0),
        att_cmd("c1", Some("att1"), 2, "completed", TIME_1, TIME_2),
        with_attempt(notice("n1", 3, "Warning note"), Some("att1"), TIME_2),
        att_cmd("c2", Some("att1"), 4, "cancelled", TIME_2, TIME_3),
        user_msg("u2", "r1", 5, "steer", TIME_4),
        att_cmd("c3", Some("att2"), 6, "completed", TIME_5, TIME_6),
    ];
    let working = two_attempt_run("running", None, "running");
    assert_states(
        &working,
        &items,
        &[
            (&[], "u1 run-status:r1 fold:cut:r1:att1 n1 u2 c3"),
            (
                &["fold:cut:r1:att1"],
                "u1 run-status:r1 fold:cut:r1:att1 c1 n1 c2 u2 c3",
            ),
        ],
    );
    let done = two_attempt_run("completed", Some(TIME_7), "completed");
    let mut ended = items;
    ended.push(att_assistant(
        "a1",
        Some("att2"),
        7,
        "completed",
        "done",
        TIME_7,
    ));
    assert_states(
        &done,
        &ended,
        &[
            (&[], "u1 fold:run:r1 n1 u2 fold:split:r1:u2 a1"),
            (
                &["fold:run:r1"],
                "u1 fold:run:r1 fold:cut:r1:att1 n1 u2 fold:split:r1:u2 a1",
            ),
            (
                &["fold:run:r1", "fold:cut:r1:att1"],
                "u1 fold:run:r1 fold:cut:r1:att1 c1 n1 c2 u2 fold:split:r1:u2 a1",
            ),
        ],
    );
}

#[test]
fn b80_notice_only_or_empty_old_attempt_creates_no_cut_fold() {
    let working = two_attempt_run("running", None, "running");
    let notice_only = vec![
        user_msg("u1", "r1", 1, "start", TIME_0),
        with_attempt(notice("n1", 2, "Only notice"), Some("att1"), TIME_2),
        user_msg("u2", "r1", 3, "steer", TIME_4),
        att_cmd("c3", Some("att2"), 4, "completed", TIME_5, TIME_6),
    ];
    let out = folded(&working, &notice_only, &[]);
    assert!(!has_cut_fold(&out.rows));
    assert_eq!(
        row_ids(&out.rows),
        vec!["u1", "run-status:r1", "n1", "u2", "c3"]
    );

    let empty_old = vec![
        user_msg("u1", "r1", 1, "start", TIME_0),
        user_msg("u2", "r1", 2, "steer", TIME_4),
        att_cmd("c1", Some("att2"), 3, "completed", TIME_5, TIME_6),
    ];
    assert_states(&working, &empty_old, &[(&[], "u1 run-status:r1 u2 c1")]);
    assert!(!has_cut_fold(&folded(&working, &empty_old, &[]).rows));
    let done = two_attempt_run("completed", Some(TIME_7), "completed");
    let mut ended = empty_old;
    ended.push(att_assistant(
        "a1",
        Some("att2"),
        4,
        "completed",
        "done",
        TIME_7,
    ));
    assert_states(
        &done,
        &ended,
        &[
            (&[], "u1 fold:run:r1 u2 a1"),
            (&["fold:run:r1"], "u1 fold:run:r1 u2 c1 a1"),
        ],
    );
}

#[test]
fn b80_old_attempt_with_complete_answer_has_no_cut_fold() {
    let working = two_attempt_run("running", None, "running");
    let live = vec![
        user_msg("u1", "r1", 1, "start", TIME_0),
        att_cmd("c1", Some("att1"), 2, "completed", TIME_1, TIME_2),
        att_assistant("a1", Some("att1"), 3, "completed", "Full answer.", TIME_3),
        user_msg("u2", "r1", 4, "steer", TIME_4),
        att_cmd("c2", Some("att2"), 5, "completed", TIME_5, TIME_6),
    ];
    assert_states(&working, &live, &[(&[], "u1 run-status:r1 c1 a1 u2 c2")]);
    assert!(!has_cut_fold(&folded(&working, &live, &[]).rows));

    let done = two_attempt_run("completed", Some(TIME_7), "completed");
    assert_states(
        &done,
        &live,
        &[
            (&[], "u1 fold:run:r1 a1 u2 fold:split:r1:u2"),
            (&["fold:run:r1"], "u1 fold:run:r1 c1 a1 u2 fold:split:r1:u2"),
            (
                &["fold:split:r1:u2"],
                "u1 fold:run:r1 a1 u2 fold:split:r1:u2 c2",
            ),
        ],
    );
    let mut with_second = live;
    with_second.push(att_assistant(
        "a2",
        Some("att2"),
        6,
        "completed",
        "Next.",
        TIME_7,
    ));
    assert_states(
        &done,
        &with_second,
        &[
            (&[], "u1 fold:run:r1 u2 fold:split:r1:u2 a2"),
            (
                &["fold:run:r1"],
                "u1 fold:run:r1 c1 a1 u2 fold:split:r1:u2 a2",
            ),
        ],
    );
    assert!(!has_cut_fold(
        &folded(&done, &with_second, &["fold:run:r1"]).rows
    ));
}

#[test]
fn b80_failed_run_shows_no_cut_work_row() {
    let failed = two_attempt_run("failed", Some(TIME_7), "failed");
    let items = vec![
        user_msg("u1", "r1", 1, "start", TIME_0),
        att_cmd("c1", Some("att1"), 2, "completed", TIME_1, TIME_2),
        att_cmd("c2", Some("att1"), 3, "cancelled", TIME_2, TIME_3),
        user_msg("u2", "r1", 4, "steer", TIME_4),
        att_cmd("c3", Some("att2"), 5, "completed", TIME_5, TIME_6),
        with_attempt(
            item(
                "e1",
                "r1",
                6,
                "error",
                "failed",
                json!({"tag": "turn-failed", "message": "failed", "created_at": TIME_7}),
            ),
            Some("att2"),
            TIME_7,
        ),
    ];
    assert_states(
        &failed,
        &items,
        &[
            (&[], "u1 fold:run:r1 u2 fold:split:r1:u2 e1"),
            (
                &["fold:run:r1"],
                "u1 fold:run:r1 fold:group:r1:c1 u2 fold:split:r1:u2 e1",
            ),
            (
                &["fold:run:r1", "fold:group:r1:c1"],
                "u1 fold:run:r1 fold:group:r1:c1 c1 c2 u2 fold:split:r1:u2 e1",
            ),
            (
                &["fold:split:r1:u2"],
                "u1 fold:run:r1 u2 fold:split:r1:u2 c3 e1",
            ),
        ],
    );
    assert!(!has_cut_fold(&folded(&failed, &items, &[]).rows));
    assert!(!has_cut_fold(
        &folded(&failed, &items, &["fold:run:r1"]).rows
    ));
}

#[test]
fn b80_person_stopped_run_keeps_cut_work_fold_before_and_after_newer_run() {
    let mut stopped = two_attempt_run("interrupted", Some(TIME_7), "interrupted").remove(0);
    stopped["stopped_by"] = json!("person");
    let mut items = vec![
        user_msg("u1", "r1", 1, "start", TIME_0),
        att_cmd("c1", Some("att1"), 2, "completed", TIME_1, TIME_2),
        att_cmd("c2", Some("att1"), 3, "cancelled", TIME_2, TIME_3),
        user_msg("u2", "r1", 4, "steer", TIME_4),
        att_cmd("c3", Some("att2"), 5, "interrupted", TIME_5, TIME_6),
        att_assistant("a1", Some("att2"), 6, "interrupted", "partial", TIME_7),
    ];
    assert_states(
        std::slice::from_ref(&stopped),
        &items,
        &[
            (&[], "u1 fold:cut:r1:att1 u2 c3 a1 run-stop:r1"),
            (
                &["fold:cut:r1:att1"],
                "u1 fold:cut:r1:att1 c1 c2 u2 c3 a1 run-stop:r1",
            ),
        ],
    );
    let newer = json!({
        "run_id": "r2", "ordinal": 2, "status": "running",
        "user_message_id": "u3", "started_at": TIME_8
    });
    items.push(user_msg("u3", "r2", 7, "next", TIME_8));
    let runs = vec![stopped, newer];
    assert_states(
        &runs,
        &items,
        &[
            (
                &[],
                "u1 fold:run:r1 u2 fold:split:r1:u2 a1 run-stop:r1 u3 run-status:r2 run-thinking:r2",
            ),
            (
                &["fold:run:r1"],
                "u1 fold:run:r1 fold:cut:r1:att1 u2 fold:split:r1:u2 a1 run-stop:r1 u3 run-status:r2 run-thinking:r2",
            ),
            (
                &["fold:run:r1", "fold:cut:r1:att1"],
                "u1 fold:run:r1 fold:cut:r1:att1 c1 c2 u2 fold:split:r1:u2 a1 run-stop:r1 u3 run-status:r2 run-thinking:r2",
            ),
        ],
    );
}

#[test]
fn b80_requeued_run_under_04_b35_shows_no_cut_work_row() {
    let mut requeued = two_attempt_run("queued", None, "pending").remove(0);
    requeued["on_hold"] = json!(true);
    requeued["queued_message"] = json!({
        "message_id": "u1", "maker": "user", "text": "start", "created_at": TIME_0
    });
    let items = vec![
        user_msg("u1", "r1", 1, "start", TIME_0),
        att_cmd("c1", Some("att1"), 2, "cancelled", TIME_1, TIME_2),
    ];
    let out = folded(&[requeued], &items, &[]);
    assert!(out.rows.is_empty());
    assert!(!has_cut_fold(&out.rows));
}

#[test]
fn b80_old_data_without_attempt_id_never_folds_as_cut_work() {
    let working = two_attempt_run("running", None, "running");
    let live = vec![
        user_msg("u1", "r1", 1, "start", TIME_0),
        att_cmd("c1", None, 2, "completed", TIME_1, TIME_2),
        att_cmd("c2", None, 3, "cancelled", TIME_2, TIME_3),
        user_msg("u2", "r1", 4, "steer", TIME_4),
        att_cmd("c3", None, 5, "completed", TIME_5, TIME_6),
    ];
    assert_states(
        &working,
        &live,
        &[
            (&[], "u1 run-status:r1 fold:group:r1:c1 u2 c3"),
            (
                &["fold:group:r1:c1"],
                "u1 run-status:r1 fold:group:r1:c1 c1 c2 u2 c3",
            ),
        ],
    );
    assert!(!has_cut_fold(&folded(&working, &live, &[]).rows));

    let done = two_attempt_run("completed", Some(TIME_7), "completed");
    let mut ended = live;
    ended.push(att_assistant("a1", None, 6, "completed", "done", TIME_7));
    assert_states(
        &done,
        &ended,
        &[
            (&[], "u1 fold:run:r1 u2 fold:split:r1:u2 a1"),
            (
                &["fold:run:r1"],
                "u1 fold:run:r1 fold:group:r1:c1 u2 fold:split:r1:u2 a1",
            ),
        ],
    );
    assert!(!has_cut_fold(&folded(&done, &ended, &["fold:run:r1"]).rows));
}

#[test]
fn b80_cut_work_key_stays_stable_while_rows_arrive_and_pages_load() {
    let working = two_attempt_run("running", None, "running");
    let first_items = vec![
        att_cmd("c2", Some("att1"), 3, "cancelled", TIME_2, TIME_3),
        user_msg("u2", "r1", 4, "steer", TIME_4),
    ];
    let first = folded(&working, &first_items, &[]);
    let key = fold_by_id(&first.rows, "fold:cut:r1:att1").item_id.clone();

    let grown_items = vec![
        user_msg("u1", "r1", 1, "start", TIME_0),
        att_cmd("c1", Some("att1"), 2, "completed", TIME_1, TIME_2),
        att_cmd("c2", Some("att1"), 3, "cancelled", TIME_2, TIME_3),
        user_msg("u2", "r1", 4, "steer", TIME_4),
        att_cmd("c3", Some("att2"), 5, "running", TIME_5, TIME_6),
    ];
    let grown = folded(&working, &grown_items, &[key.as_str()]);
    assert_eq!(fold_by_id(&grown.rows, &key).item_id, "fold:cut:r1:att1");
    assert_eq!(
        row_ids(&grown.rows),
        vec![
            "u1",
            "run-status:r1",
            "fold:cut:r1:att1",
            "c1",
            "c2",
            "u2",
            "c3"
        ]
    );
}
