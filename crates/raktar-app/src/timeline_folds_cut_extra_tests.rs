use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};

use serde_json::{Value, json};

use super::cut::{ItemAttemptLookup, fold_cut_attempts, runs_have_multiple_attempts};
use super::split::ItemTimeLookup;
use super::tests::{base, item, message};
use super::*;

const ITEM_COUNT: u64 = 200;
const TIME_0: &str = "2026-01-15T17:00:00Z";
const TIME_1: &str = "2026-01-15T17:00:02Z";

fn attempt_cmd(id: &str, attempt_id: &str, ordinal: u64) -> Value {
    let mut value = item(
        id,
        "r1",
        ordinal,
        "command",
        "completed",
        json!({"title": id, "created_at": TIME_1}),
    );
    value["attempt_id"] = json!(attempt_id);
    value
}

fn single_attempt_run() -> Vec<Value> {
    vec![json!({
        "run_id": "r1",
        "ordinal": 1,
        "status": "running",
        "user_message_id": "u1",
        "started_at": TIME_0,
        "current_attempt": "att1",
        "attempts": [{
            "attempt_id": "att1",
            "run_id": "r1",
            "ordinal": 1,
            "status": "running",
            "reason": "initial",
            "provider_conversation_id": "conv-1"
        }]
    })]
}

fn failed_two_attempt_run() -> Vec<Value> {
    vec![json!({
        "run_id": "r1",
        "ordinal": 1,
        "status": "failed",
        "user_message_id": "u1",
        "started_at": TIME_0,
        "completed_at": TIME_1,
        "current_attempt": "att2",
        "attempts": [
            {
                "attempt_id": "att1",
                "run_id": "r1",
                "ordinal": 1,
                "status": "superseded",
                "reason": "initial",
                "provider_conversation_id": "conv-1"
            },
            {
                "attempt_id": "att2",
                "run_id": "r1",
                "ordinal": 2,
                "status": "failed",
                "reason": "steer_restart",
                "provider_conversation_id": "conv-1"
            }
        ]
    })]
}

#[test]
fn c1_no_superseded_attempt_borrows_rows_and_builds_no_attempt_map() {
    let runs = single_attempt_run();
    let mut items = vec![message("u1", "r1", 1, "user", "completed", "start")];
    for offset in 0..ITEM_COUNT {
        items.push(attempt_cmd(&format!("c{offset}"), "att1", offset + 2));
    }
    let rows = base(&runs, &items);
    let (infos, _) = run_infos(&runs);
    let mut attempts = ItemAttemptLookup::new(&items, None);
    let mut item_times = ItemTimeLookup::new(&items, None);
    let open = BTreeSet::new();
    let cut_out = fold_cut_attempts(&rows, &runs, &mut attempts, &mut item_times, &open);
    assert!(matches!(cut_out.rows, Cow::Borrowed(_)));
    assert!(!attempts.is_built());
    assert!(!runs_have_multiple_attempts(&runs));

    let group_attempts = runs_have_multiple_attempts(&runs).then_some(&mut attempts);
    let (grouped, _) = fold_tool_groups(
        &cut_out.rows,
        &infos,
        group_attempts,
        &open,
        &HashSet::new(),
    );
    assert!(!attempts.is_built());
    assert!(
        grouped
            .iter()
            .any(|row| row.item_id() == "fold:group:r1:c0")
    );
}

#[test]
fn c2_migrate_open_group_keys_splits_groups_at_attempt_change() {
    let runs = failed_two_attempt_run();
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        attempt_cmd("c0", "att1", 2),
        attempt_cmd("c1", "att1", 3),
        attempt_cmd("c2", "att1", 4),
        attempt_cmd("c3", "att2", 5),
        attempt_cmd("c4", "att2", 6),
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
    let ids: Vec<&str> = out.rows.iter().map(TimelineRow::item_id).collect();
    assert_eq!(
        ids,
        vec![
            "u1",
            "fold:run:r1",
            "fold:group:r1:c0",
            "c0",
            "c1",
            "c2",
            "fold:group:r1:c3",
            "c3",
            "c4",
        ]
    );
}
