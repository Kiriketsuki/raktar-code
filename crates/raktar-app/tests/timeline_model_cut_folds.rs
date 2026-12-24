mod support;
use support::timeline_model::*;

use raktar_app::fold_texts::CUT_WORK_LABEL;
use raktar_app::timeline_folds::{FoldKind, FoldRow};

const TIME_0: &str = "2026-01-15T17:00:00Z";
const TIME_1: &str = "2026-01-15T17:00:02Z";
const TIME_2: &str = "2026-01-15T17:00:05Z";
const TIME_3: &str = "2026-01-15T17:00:08Z";
const TIME_4: &str = "2026-01-15T17:00:10Z";
const TIME_5: &str = "2026-01-15T17:00:13Z";
const TIME_6: &str = "2026-01-15T17:00:16Z";
const TIME_7: &str = "2026-01-15T17:00:20Z";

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

fn run_value(status: &str, completed_at: Option<&str>, attempts: Vec<Value>) -> Value {
    let current = attempts
        .last()
        .and_then(|value| value.get("attempt_id"))
        .and_then(Value::as_str);
    let mut run = json!({
        "run_id": "r1",
        "ordinal": 1,
        "status": status,
        "user_message_id": "u1",
        "started_at": TIME_0,
        "attempts": attempts
    });
    if let Some(done) = completed_at {
        run["completed_at"] = json!(done);
    }
    if let Some(current_id) = current {
        run["current_attempt"] = json!(current_id);
    }
    run
}

fn user_msg(id: &str, ordinal: u64, text: &str, time: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {"role": "user", "maker": "user", "text": text, "created_at": time},
        "updated_at": time
    })
}

fn cmd(id: &str, attempt_id: &str, ordinal: u64, status: &str, start: &str, end: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": "r1",
        "attempt_id": attempt_id,
        "ordinal": ordinal,
        "type": "command",
        "status": status,
        "body": {"title": id, "created_at": start},
        "updated_at": end
    })
}

fn assistant(id: &str, attempt_id: &str, ordinal: u64, text: &str, time: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": "r1",
        "attempt_id": attempt_id,
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {"role": "assistant", "maker": "agent", "text": text, "created_at": time},
        "updated_at": time
    })
}

fn error_item(id: &str, attempt_id: &str, ordinal: u64, time: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": "r1",
        "attempt_id": attempt_id,
        "ordinal": ordinal,
        "type": "error",
        "status": "failed",
        "body": {"tag": "turn-failed", "message": "failed", "created_at": time},
        "updated_at": time
    })
}

fn steered_run(status: &str, completed_at: Option<&str>, second_status: &str) -> Vec<Value> {
    vec![run_value(
        status,
        completed_at,
        vec![
            attempt("att1", 1, "superseded", "initial"),
            attempt("att2", 2, second_status, "steer_restart"),
        ],
    )]
}

fn double_steered_run() -> Vec<Value> {
    vec![run_value(
        "completed",
        Some(TIME_7),
        vec![
            attempt("att1", 1, "superseded", "initial"),
            attempt("att2", 2, "superseded", "steer_restart"),
            attempt("att3", 3, "completed", "steer_restart"),
        ],
    )]
}

fn steered_items(with_c3: bool, with_final: bool) -> Vec<Value> {
    let mut items = vec![
        user_msg("u1", 1, "start", TIME_0),
        cmd("c1", "att1", 2, "completed", TIME_1, TIME_2),
        cmd("c2", "att1", 3, "cancelled", TIME_2, TIME_3),
        user_msg("u2", 4, "steer", TIME_4),
    ];
    if with_c3 {
        let status = if with_final { "completed" } else { "running" };
        items.push(cmd("c3", "att2", 5, status, TIME_5, TIME_6));
    }
    if with_final {
        items.push(assistant("a1", "att2", 6, "done", TIME_7));
    }
    items
}

fn assert_row_ids(rows: &[TimelineRow], expected: &str) {
    let actual: Vec<&str> = rows.iter().map(TimelineRow::item_id).collect();
    let want: Vec<&str> = expected.split_whitespace().collect();
    assert_eq!(actual, want);
}

fn fold_by_id<'a>(rows: &'a [TimelineRow], id: &str) -> &'a FoldRow {
    rows.iter()
        .find_map(|row| match row {
            TimelineRow::Fold(fold) if fold.item_id == id => Some(fold),
            _ => None,
        })
        .expect("fold row")
}

#[test]
fn b80_b25_cut_work_fold_keeps_open_state_across_threads_and_live_rows() {
    let first = thread_data(
        1,
        steered_run("running", None, "running"),
        steered_items(false, false),
    );
    let mut model = model_with(first);
    assert_row_ids(
        model.rows(),
        "u1 run-status:r1 fold:cut:r1:att1 u2 run-thinking:r1",
    );
    assert!(model.toggle_fold_key("fold:cut:r1:att1"));
    assert!(model.is_fold_open("fold:cut:r1:att1"));

    let grown = thread_data(
        2,
        steered_run("running", None, "running"),
        steered_items(true, false),
    );
    model.apply_thread_data(Some(&grown));
    assert!(model.is_fold_open("fold:cut:r1:att1"));
    assert_row_ids(
        model.rows(),
        "u1 run-status:r1 fold:cut:r1:att1 c1 c2 u2 c3",
    );

    model.leave_thread("u2", None, 0);
    model.open_thread(Some("t2".to_string()));
    model.open_thread(Some("t1".to_string()));
    assert!(model.is_fold_open("fold:cut:r1:att1"));
    model.apply_thread_data(Some(&grown));
    assert_row_ids(
        model.rows(),
        "u1 run-status:r1 fold:cut:r1:att1 c1 c2 u2 c3",
    );
}

#[test]
fn b80_fold_anchor_maps_rows_and_group_key_to_cut_fold_then_run_fold() {
    let before = thread_data(
        1,
        vec![run_value(
            "running",
            None,
            vec![attempt("att1", 1, "running", "initial")],
        )],
        vec![
            user_msg("u1", 1, "start", TIME_0),
            cmd("c1", "att1", 2, "completed", TIME_1, TIME_2),
            cmd("c2", "att1", 3, "running", TIME_2, TIME_3),
        ],
    );
    let mut model = model_with(before);
    assert_row_ids(model.rows(), "u1 run-status:r1 fold:group:r1:c1");

    let steered = thread_data(
        2,
        steered_run("running", None, "running"),
        steered_items(true, false),
    );
    model.apply_thread_data(Some(&steered));
    assert_eq!(model.fold_anchor("c1"), Some("fold:cut:r1:att1"));
    assert_eq!(model.fold_anchor("c2"), Some("fold:cut:r1:att1"));
    assert_eq!(
        model.fold_anchor("fold:group:r1:c1"),
        Some("fold:cut:r1:att1")
    );

    let ended = thread_data(
        3,
        steered_run("completed", Some(TIME_7), "completed"),
        steered_items(true, true),
    );
    model.apply_thread_data(Some(&ended));
    assert_eq!(model.fold_anchor("c1"), Some("fold:run:r1"));
    assert_eq!(model.fold_anchor("c2"), Some("fold:run:r1"));
    assert_eq!(model.fold_anchor("fold:cut:r1:att1"), Some("fold:run:r1"));
    assert_eq!(model.fold_anchor("c3"), Some("fold:split:r1:u2"));
}

#[test]
fn b79_b80_a26_model_checks_single_steer_while_working_and_after_completion() {
    let steered = thread_data(
        1,
        steered_run("running", None, "running"),
        steered_items(false, false),
    );
    let mut model = model_with(steered);
    let cut = fold_by_id(model.rows(), "fold:cut:r1:att1");
    assert_eq!(cut.kind, FoldKind::CutWork);
    assert_eq!(cut.label, CUT_WORK_LABEL);

    let done = thread_data(
        2,
        steered_run("completed", Some(TIME_7), "completed"),
        steered_items(true, true),
    );
    model.apply_thread_data(Some(&done));
    assert_row_ids(model.rows(), "u1 fold:run:r1 u2 fold:split:r1:u2 a1");
    assert_eq!(
        fold_by_id(model.rows(), "fold:run:r1").label,
        "Run ended after 20s"
    );
    assert_eq!(
        fold_by_id(model.rows(), "fold:split:r1:u2").label,
        "Worked for 10s"
    );

    assert!(model.toggle_fold_key("fold:split:r1:u2"));
    assert_row_ids(model.rows(), "u1 fold:run:r1 u2 fold:split:r1:u2 c3 a1");
    assert!(model.toggle_fold_key("fold:run:r1"));
    assert_row_ids(
        model.rows(),
        "u1 fold:run:r1 fold:cut:r1:att1 u2 fold:split:r1:u2 c3 a1",
    );
    assert!(model.toggle_fold_key("fold:cut:r1:att1"));
    assert_row_ids(
        model.rows(),
        "u1 fold:run:r1 fold:cut:r1:att1 c1 c2 u2 fold:split:r1:u2 c3 a1",
    );
}

#[test]
fn b80_a26_model_checks_adjacent_messages_and_failed_run() {
    let adjacent = thread_data(
        1,
        double_steered_run(),
        vec![
            user_msg("u1", 1, "start", TIME_0),
            cmd("c1", "att1", 2, "cancelled", TIME_1, TIME_2),
            user_msg("u2", 3, "steer one", TIME_3),
            user_msg("u3", 4, "steer two", TIME_4),
            cmd("c2", "att3", 5, "completed", TIME_5, TIME_6),
            assistant("a1", "att3", 6, "done", TIME_7),
        ],
    );
    let mut model = model_with(adjacent);
    assert_row_ids(model.rows(), "u1 fold:run:r1 u2 u3 fold:split:r1:u3 a1");
    assert!(model.toggle_fold_key("fold:run:r1"));
    assert_row_ids(
        model.rows(),
        "u1 fold:run:r1 fold:cut:r1:att1 u2 u3 fold:split:r1:u3 a1",
    );

    let failed = thread_data(
        2,
        steered_run("failed", Some(TIME_7), "failed"),
        vec![
            user_msg("u1", 1, "start", TIME_0),
            cmd("c1", "att1", 2, "completed", TIME_1, TIME_2),
            cmd("c2", "att1", 3, "cancelled", TIME_2, TIME_3),
            user_msg("u2", 4, "steer", TIME_4),
            cmd("c3", "att2", 5, "completed", TIME_5, TIME_6),
            error_item("e1", "att2", 6, TIME_7),
        ],
    );
    let mut failed_model = model_with(failed);
    assert_row_ids(failed_model.rows(), "u1 fold:run:r1 u2 fold:split:r1:u2 e1");
    assert!(failed_model.toggle_fold_key("fold:run:r1"));
    assert_row_ids(
        failed_model.rows(),
        "u1 fold:run:r1 fold:group:r1:c1 u2 fold:split:r1:u2 e1",
    );
}
