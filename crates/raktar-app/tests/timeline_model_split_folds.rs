mod support;
use support::timeline_model::*;

use raktar_app::timeline_folds::{FoldKind, FoldRow};

fn user_message(id: &str, run_id: &str, ordinal: u64, text: &str, time: &str) -> Value {
    item(
        id,
        run_id,
        ordinal,
        "message",
        "completed",
        json!({"role": "user", "maker": "user", "text": text, "created_at": time}),
    )
}

fn assistant_message(
    id: &str,
    run_id: &str,
    ordinal: u64,
    status: &str,
    text: &str,
    time: &str,
) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": run_id,
        "ordinal": ordinal,
        "type": "message",
        "status": status,
        "body": {"role": "assistant", "maker": "agent", "text": text, "created_at": time},
        "updated_at": time
    })
}

fn command(id: &str, run_id: &str, ordinal: u64, status: &str, start: &str, end: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": run_id,
        "ordinal": ordinal,
        "type": "command",
        "status": status,
        "body": {"title": id, "created_at": start},
        "updated_at": end
    })
}

fn ended_run(id: &str, ordinal: u64, user: &str, start: &str, end: &str) -> Value {
    json!({
        "run_id": id,
        "ordinal": ordinal,
        "status": "completed",
        "user_message_id": user,
        "started_at": start,
        "completed_at": end
    })
}

fn running_run(id: &str, ordinal: u64, user: &str, start: &str) -> Value {
    json!({
        "run_id": id,
        "ordinal": ordinal,
        "status": "running",
        "user_message_id": user,
        "started_at": start
    })
}

fn split_run_items() -> Vec<Value> {
    vec![
        user_message("u1", "r1", 1, "start", "2026-01-15T17:00:00Z"),
        command(
            "c1",
            "r1",
            2,
            "completed",
            "2026-01-15T17:00:01Z",
            "2026-01-15T17:00:05Z",
        ),
        user_message("u2", "r1", 3, "steer", "2026-01-15T17:00:10Z"),
        command(
            "c2",
            "r1",
            4,
            "completed",
            "2026-01-15T17:00:11Z",
            "2026-01-15T17:00:15Z",
        ),
        command(
            "c3",
            "r1",
            5,
            "completed",
            "2026-01-15T17:00:15Z",
            "2026-01-15T17:00:17Z",
        ),
        assistant_message("a1", "r1", 6, "completed", "done", "2026-01-15T17:00:18Z"),
    ]
}

fn split_run_data(revision: u64) -> ThreadData {
    thread_data(
        revision,
        vec![ended_run(
            "r1",
            1,
            "u1",
            "2026-01-15T17:00:00Z",
            "2026-01-15T17:00:18Z",
        )],
        split_run_items(),
    )
}

fn fold_by_id<'a>(rows: &'a [TimelineRow], id: &str) -> &'a FoldRow {
    rows.iter()
        .find_map(|row| match row {
            TimelineRow::Fold(fold) if fold.item_id == id => Some(fold),
            _ => None,
        })
        .expect("fold row")
}

fn has_row(rows: &[TimelineRow], id: &str) -> bool {
    rows.iter().any(|row| row.item_id() == id)
}

#[test]
fn b79_b25_each_split_fold_keeps_its_open_state_across_threads() {
    let data = split_run_data(1);
    let mut model = model_with(data.clone());
    assert_eq!(
        fold_by_id(model.rows(), "fold:run:r1").label,
        "Run ended after 18s"
    );
    assert_eq!(
        fold_by_id(model.rows(), "fold:split:r1:u2").label,
        "Worked for 8s"
    );
    assert!(!has_row(model.rows(), "c1"));
    assert!(!has_row(model.rows(), "c2"));
    assert!(model.toggle_fold_key("fold:split:r1:u2"));
    assert!(!has_row(model.rows(), "c1"));
    assert!(has_row(model.rows(), "fold:group:r1:c2"));
    assert!(model.toggle_fold_key("fold:group:r1:c2"));
    assert!(has_row(model.rows(), "c2"));
    assert!(has_row(model.rows(), "c3"));
    model.toggle_open_row("c2");
    model.leave_thread("u2", None, 0);
    model.open_thread(Some("t2".to_string()));
    model.open_thread(Some("t1".to_string()));
    assert!(!model.is_fold_open("fold:run:r1"));
    assert!(model.is_fold_open("fold:split:r1:u2"));
    assert!(model.is_fold_open("fold:group:r1:c2"));
    assert!(model.is_row_open("c2"));
    model.apply_thread_data(Some(&data));
    assert!(!has_row(model.rows(), "c1"));
    assert!(has_row(model.rows(), "c2"));
    assert!(has_row(model.rows(), "c3"));
}

#[test]
fn b79_b20_newer_run_closes_only_the_first_fold_row() {
    let data = split_run_data(1);
    let mut model = model_with(data);
    assert!(model.toggle_fold_key("fold:run:r1"));
    assert!(model.toggle_fold_key("fold:split:r1:u2"));
    assert!(model.is_fold_open("fold:run:r1"));
    assert!(model.is_fold_open("fold:split:r1:u2"));
    let mut items = split_run_items();
    items.push(user_message("u3", "r2", 7, "next", "2026-01-15T17:00:25Z"));
    let next = thread_data(
        2,
        vec![
            ended_run(
                "r1",
                1,
                "u1",
                "2026-01-15T17:00:00Z",
                "2026-01-15T17:00:18Z",
            ),
            running_run("r2", 2, "u3", "2026-01-15T17:00:25Z"),
        ],
        items,
    );
    model.apply_thread_data(Some(&next));
    assert!(!model.is_fold_open("fold:run:r1"));
    assert!(model.is_fold_open("fold:split:r1:u2"));
    assert!(!has_row(model.rows(), "c1"));
    assert!(has_row(model.rows(), "fold:group:r1:c2"));
}

#[test]
fn b79_fold_anchor_maps_each_part_and_old_group_key_to_its_own_fold() {
    let model = model_with(split_run_data(1));
    assert_eq!(model.fold_anchor("c1"), Some("fold:run:r1"));
    assert_eq!(model.fold_anchor("run-status:r1"), Some("fold:run:r1"));
    assert_eq!(model.fold_anchor("c2"), Some("fold:split:r1:u2"));
    assert_eq!(model.fold_anchor("c3"), Some("fold:split:r1:u2"));
    assert_eq!(
        model.fold_anchor("fold:group:r1:c2"),
        Some("fold:split:r1:u2")
    );
}

#[test]
fn b79_override_and_full_update_produce_the_same_split_rows_and_times() {
    let base = split_run_data(1);
    let mut short = model_with(base.clone());
    let mut full = model_with(base.clone());
    let updated = assistant_message(
        "a1",
        "r1",
        6,
        "completed",
        "done revised",
        "2026-01-15T17:00:22Z",
    );
    let mut overrides = ItemOverrides::new();
    overrides.insert(Arc::new(ItemOverride {
        item_id: "a1".to_string(),
        item: updated.clone(),
    }));
    let mut short_data = base;
    short_data.revision = 2;
    short_data.item_overrides = Some(Arc::new(overrides));
    short.apply_thread_data(Some(&short_data));
    let mut full_items = split_run_items();
    if let Some(slot) = full_items.last_mut() {
        *slot = updated;
    }
    let full_data = thread_data(
        2,
        vec![ended_run(
            "r1",
            1,
            "u1",
            "2026-01-15T17:00:00Z",
            "2026-01-15T17:00:18Z",
        )],
        full_items,
    );
    full.apply_thread_data(Some(&full_data));
    assert_eq!(short.rows(), full.rows());
    assert_eq!(short.fold_owners(), full.fold_owners());
    assert_eq!(
        fold_by_id(short.rows(), "fold:split:r1:u2").kind,
        FoldKind::RunSplit
    );
}
