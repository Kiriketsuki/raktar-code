use super::tests::*;
use super::*;
use crate::fold_texts::{
    duration_between_seconds, parse_timestamp_seconds, split_run_key, split_run_label,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn timed_user(id: &str, run_id: &str, ordinal: u64, text: &str, time: &str) -> Value {
    json!({
        "item_id": id, "run_id": run_id, "ordinal": ordinal,
        "type": "message", "status": "completed",
        "body": {"role": "user", "maker": "user", "text": text, "created_at": time},
        "updated_at": time
    })
}

fn timed_assistant(
    id: &str,
    run_id: &str,
    ordinal: u64,
    status: &str,
    text: &str,
    time: &str,
) -> Value {
    json!({
        "item_id": id, "run_id": run_id, "ordinal": ordinal,
        "type": "message", "status": status,
        "body": {"role": "assistant", "maker": "agent", "text": text, "created_at": time},
        "updated_at": time
    })
}

fn timed_cmd(
    id: &str,
    run_id: &str,
    ordinal: u64,
    status: &str,
    created_at: &str,
    updated_at: &str,
) -> Value {
    json!({
        "item_id": id, "run_id": run_id, "ordinal": ordinal,
        "type": "command", "status": status,
        "body": {"title": id, "created_at": created_at},
        "updated_at": updated_at
    })
}

fn ended_with_times(
    id: &str,
    ordinal: u64,
    status: &str,
    stopped_by: Option<&str>,
    started_at: &str,
    completed_at: &str,
) -> Value {
    let mut value = json!({
        "run_id": id, "ordinal": ordinal, "status": status, "user_message_id": "u1",
        "started_at": started_at, "completed_at": completed_at
    });
    if let Some(who) = stopped_by {
        value["stopped_by"] = json!(who);
    }
    value
}

fn folded_with_items(runs: &[Value], items: &[Value], open: &BTreeSet<String>) -> FoldOutcome {
    apply_folds_with_items(&base(runs, items), runs, items, None, open)
}

fn row_ids(rows: &[TimelineRow]) -> Vec<&str> {
    rows.iter().map(TimelineRow::item_id).collect()
}

fn fold_by_id<'a>(rows: &'a [TimelineRow], id: &str) -> &'a FoldRow {
    rows.iter()
        .find_map(|row| match row {
            TimelineRow::Fold(fold) if fold.item_id == id => Some(fold),
            _ => None,
        })
        .expect("fold row")
}

fn open_set(keys: &[&str]) -> BTreeSet<String> {
    keys.iter().map(|key| (*key).to_string()).collect()
}

fn assert_split_states(runs: &[Value], items: &[Value], cases: &[(&[&str], &[&str])]) {
    for (open, expected) in cases {
        let out = folded_with_items(runs, items, &open_set(open));
        assert_eq!(row_ids(&out.rows), *expected, "open={open:?}");
    }
}

fn one_steer_items() -> Vec<Value> {
    vec![
        timed_user("u1", "r1", 1, "start", "2026-01-15T17:00:00Z"),
        timed_cmd(
            "c1",
            "r1",
            2,
            "completed",
            "2026-01-15T17:00:01Z",
            "2026-01-15T17:00:05Z",
        ),
        timed_user("u2", "r1", 3, "steer", "2026-01-15T17:00:12Z"),
        timed_cmd(
            "c2",
            "r1",
            4,
            "completed",
            "2026-01-15T17:00:13Z",
            "2026-01-15T17:00:17Z",
        ),
        timed_assistant("a1", "r1", 5, "completed", "final", "2026-01-15T17:00:20Z"),
    ]
}

fn two_adjacent_steer_items() -> Vec<Value> {
    vec![
        timed_user("u1", "r1", 1, "start", "2026-01-15T17:00:00Z"),
        timed_cmd(
            "c1",
            "r1",
            2,
            "completed",
            "2026-01-15T17:00:01Z",
            "2026-01-15T17:00:04Z",
        ),
        timed_user("u2", "r1", 3, "steer one", "2026-01-15T17:00:06Z"),
        timed_user("u3", "r1", 4, "steer two", "2026-01-15T17:00:10Z"),
        timed_cmd(
            "c2",
            "r1",
            5,
            "completed",
            "2026-01-15T17:00:12Z",
            "2026-01-15T17:00:16Z",
        ),
        timed_assistant("a1", "r1", 6, "completed", "final", "2026-01-15T17:00:20Z"),
    ]
}

fn two_separated_steer_items() -> Vec<Value> {
    vec![
        timed_user("u1", "r1", 1, "start", "2026-01-15T17:00:00Z"),
        timed_cmd(
            "c1",
            "r1",
            2,
            "completed",
            "2026-01-15T17:00:01Z",
            "2026-01-15T17:00:04Z",
        ),
        timed_user("u2", "r1", 3, "steer one", "2026-01-15T17:00:05Z"),
        timed_cmd(
            "c2",
            "r1",
            4,
            "completed",
            "2026-01-15T17:00:06Z",
            "2026-01-15T17:00:11Z",
        ),
        timed_user("u3", "r1", 5, "steer two", "2026-01-15T17:00:20Z"),
        timed_cmd(
            "c3",
            "r1",
            6,
            "completed",
            "2026-01-15T17:00:21Z",
            "2026-01-15T17:00:25Z",
        ),
        timed_assistant("a1", "r1", 7, "completed", "final", "2026-01-15T17:00:27Z"),
    ]
}

fn stopped_steer_items() -> Vec<Value> {
    vec![
        timed_user("u1", "r1", 1, "start", "2026-01-15T17:00:00Z"),
        timed_cmd(
            "c1",
            "r1",
            2,
            "completed",
            "2026-01-15T17:00:02Z",
            "2026-01-15T17:00:05Z",
        ),
        timed_user("u2", "r1", 3, "steer", "2026-01-15T17:00:10Z"),
        timed_cmd(
            "c2",
            "r1",
            4,
            "interrupted",
            "2026-01-15T17:00:11Z",
            "2026-01-15T17:00:15Z",
        ),
        timed_assistant(
            "a1",
            "r1",
            5,
            "interrupted",
            "partial",
            "2026-01-15T17:00:15Z",
        ),
    ]
}

#[test]
fn b79_split_run_key_and_label_format() {
    assert_eq!(split_run_key("r1", "u2"), "fold:split:r1:u2");
    assert_eq!(split_run_label(Some(0)), "Worked for 0s");
    assert_eq!(split_run_label(Some(8)), "Worked for 8s");
    assert_eq!(split_run_label(Some(65)), "Worked for 1m 5s");
    assert_eq!(split_run_label(None), "Worked");
    let start = parse_timestamp_seconds("2026-01-15T17:00:10Z");
    let end = parse_timestamp_seconds("2026-01-15T17:00:18Z");
    assert_eq!(duration_between_seconds(start, end), Some(8));
    assert_eq!(duration_between_seconds(end, start), None);
    assert_eq!(duration_between_seconds(None, end), None);
}

#[test]
fn b79_one_message_into_the_run_splits_and_opens_independently() {
    let runs = vec![ended_with_times(
        "r1",
        1,
        "completed",
        None,
        "2026-01-15T17:00:00Z",
        "2026-01-15T17:00:20Z",
    )];
    let items = one_steer_items();
    assert_split_states(
        &runs,
        &items,
        &[
            (&[], &["u1", "fold:run:r1", "u2", "fold:split:r1:u2", "a1"]),
            (
                &["fold:run:r1"],
                &["u1", "fold:run:r1", "c1", "u2", "fold:split:r1:u2", "a1"],
            ),
            (
                &["fold:split:r1:u2"],
                &["u1", "fold:run:r1", "u2", "fold:split:r1:u2", "c2", "a1"],
            ),
            (
                &["fold:run:r1", "fold:split:r1:u2"],
                &[
                    "u1",
                    "fold:run:r1",
                    "c1",
                    "u2",
                    "fold:split:r1:u2",
                    "c2",
                    "a1",
                ],
            ),
        ],
    );
    let closed = folded_with_items(&runs, &items, &BTreeSet::new());
    let first = fold_by_id(&closed.rows, "fold:run:r1");
    let second = fold_by_id(&closed.rows, "fold:split:r1:u2");
    assert_eq!(first.kind, FoldKind::Run);
    assert_eq!(first.label, "Run ended after 20s");
    assert_eq!(first.aria_label, "Run ended after 20s");
    assert_eq!(second.kind, FoldKind::RunSplit);
    assert_eq!(second.label, "Worked for 8s");
    assert_eq!(second.aria_label, "Worked for 8s");
    assert_eq!(
        closed.owners.get("c1").map(String::as_str),
        Some("fold:run:r1")
    );
    assert_eq!(
        closed.owners.get("c2").map(String::as_str),
        Some("fold:split:r1:u2")
    );
    assert_eq!(
        closed.owners.get("run-status:r1").map(String::as_str),
        Some("fold:run:r1")
    );
}

#[test]
fn b79_two_messages_next_to_each_other_split_once_below_the_last_one() {
    let runs = vec![ended_with_times(
        "r1",
        1,
        "completed",
        None,
        "2026-01-15T17:00:00Z",
        "2026-01-15T17:00:20Z",
    )];
    let items = two_adjacent_steer_items();
    assert_split_states(
        &runs,
        &items,
        &[
            (
                &[],
                &["u1", "fold:run:r1", "u2", "u3", "fold:split:r1:u3", "a1"],
            ),
            (
                &["fold:run:r1"],
                &[
                    "u1",
                    "fold:run:r1",
                    "c1",
                    "u2",
                    "u3",
                    "fold:split:r1:u3",
                    "a1",
                ],
            ),
            (
                &["fold:split:r1:u3"],
                &[
                    "u1",
                    "fold:run:r1",
                    "u2",
                    "u3",
                    "fold:split:r1:u3",
                    "c2",
                    "a1",
                ],
            ),
        ],
    );
    let closed = folded_with_items(&runs, &items, &BTreeSet::new());
    assert_eq!(
        fold_by_id(&closed.rows, "fold:split:r1:u3").label,
        "Worked for 10s"
    );
}

#[test]
fn b79_two_messages_with_rows_between_split_twice_with_part_times() {
    let runs = vec![ended_with_times(
        "r1",
        1,
        "completed",
        None,
        "2026-01-15T17:00:00Z",
        "2026-01-15T17:00:30Z",
    )];
    let items = two_separated_steer_items();
    assert_split_states(
        &runs,
        &items,
        &[
            (
                &[],
                &[
                    "u1",
                    "fold:run:r1",
                    "u2",
                    "fold:split:r1:u2",
                    "u3",
                    "fold:split:r1:u3",
                    "a1",
                ],
            ),
            (
                &["fold:run:r1"],
                &[
                    "u1",
                    "fold:run:r1",
                    "c1",
                    "u2",
                    "fold:split:r1:u2",
                    "u3",
                    "fold:split:r1:u3",
                    "a1",
                ],
            ),
            (
                &["fold:split:r1:u2"],
                &[
                    "u1",
                    "fold:run:r1",
                    "u2",
                    "fold:split:r1:u2",
                    "c2",
                    "u3",
                    "fold:split:r1:u3",
                    "a1",
                ],
            ),
            (
                &["fold:split:r1:u3"],
                &[
                    "u1",
                    "fold:run:r1",
                    "u2",
                    "fold:split:r1:u2",
                    "u3",
                    "fold:split:r1:u3",
                    "c3",
                    "a1",
                ],
            ),
        ],
    );
    let closed = folded_with_items(&runs, &items, &BTreeSet::new());
    assert_eq!(
        fold_by_id(&closed.rows, "fold:run:r1").label,
        "Run ended after 30s"
    );
    // The middle part ends at c2 (11 - 5 = 6s), not at the run stop.
    assert_eq!(
        fold_by_id(&closed.rows, "fold:split:r1:u2").label,
        "Worked for 6s"
    );
    // The last part counts the run stop too (30 - 20 = 10s).
    assert_eq!(
        fold_by_id(&closed.rows, "fold:split:r1:u3").label,
        "Worked for 10s"
    );
}

#[test]
fn b79_message_before_first_agent_row_does_not_split() {
    let runs = vec![ended("r1", 12)];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        message("u2", "r1", 2, "user", "completed", "early"),
        cmd("c1", 3),
        message("a1", "r1", 4, "assistant", "completed", "final"),
    ];
    assert_split_states(
        &runs,
        &items,
        &[
            (&[], &["u1", "fold:run:r1", "u2", "a1"]),
            (&["fold:run:r1"], &["u1", "fold:run:r1", "u2", "c1", "a1"]),
        ],
    );
}

#[test]
fn b79_first_fold_shows_when_only_rows_below_the_message_fold() {
    let runs = vec![ended_with_times(
        "r1",
        1,
        "completed",
        None,
        "2026-01-15T17:00:00Z",
        "2026-01-15T17:00:15Z",
    )];
    let items = vec![
        timed_user("u1", "r1", 1, "start", "2026-01-15T17:00:00Z"),
        timed_assistant(
            "a1",
            "r1",
            2,
            "completed",
            "only answer",
            "2026-01-15T17:00:04Z",
        ),
        timed_user("u2", "r1", 3, "follow up", "2026-01-15T17:00:10Z"),
        timed_cmd(
            "c1",
            "r1",
            4,
            "completed",
            "2026-01-15T17:00:11Z",
            "2026-01-15T17:00:14Z",
        ),
    ];
    assert_split_states(
        &runs,
        &items,
        &[
            (&[], &["u1", "fold:run:r1", "a1", "u2", "fold:split:r1:u2"]),
            (
                &["fold:run:r1"],
                &["u1", "fold:run:r1", "a1", "u2", "fold:split:r1:u2"],
            ),
            (
                &["fold:split:r1:u2"],
                &["u1", "fold:run:r1", "a1", "u2", "fold:split:r1:u2", "c1"],
            ),
        ],
    );
    let closed = folded_with_items(&runs, &items, &BTreeSet::new());
    assert_eq!(
        fold_by_id(&closed.rows, "fold:run:r1").label,
        "Run ended after 15s"
    );
    assert_eq!(
        fold_by_id(&closed.rows, "fold:split:r1:u2").label,
        "Worked for 5s"
    );
}

#[test]
fn b79_failed_run_splits_and_keeps_error_row_visible() {
    let runs = vec![ended_with_times(
        "r1",
        1,
        "failed",
        None,
        "2026-01-15T17:00:00Z",
        "2026-01-15T17:00:14Z",
    )];
    let items = vec![
        timed_user("u1", "r1", 1, "start", "2026-01-15T17:00:00Z"),
        timed_cmd(
            "c1",
            "r1",
            2,
            "completed",
            "2026-01-15T17:00:01Z",
            "2026-01-15T17:00:04Z",
        ),
        timed_user("u2", "r1", 3, "steer", "2026-01-15T17:00:06Z"),
        timed_cmd(
            "c2",
            "r1",
            4,
            "completed",
            "2026-01-15T17:00:07Z",
            "2026-01-15T17:00:10Z",
        ),
        json!({
            "item_id": "e1",
            "run_id": "r1",
            "ordinal": 5,
            "type": "error",
            "status": "failed",
            "body": {"tag": "x", "message": "bad", "created_at": "2026-01-15T17:00:14Z"},
            "updated_at": "2026-01-15T17:00:14Z"
        }),
    ];
    assert_split_states(
        &runs,
        &items,
        &[
            (&[], &["u1", "fold:run:r1", "u2", "fold:split:r1:u2", "e1"]),
            (
                &["fold:run:r1"],
                &["u1", "fold:run:r1", "c1", "u2", "fold:split:r1:u2", "e1"],
            ),
            (
                &["fold:split:r1:u2"],
                &["u1", "fold:run:r1", "u2", "fold:split:r1:u2", "c2", "e1"],
            ),
        ],
    );
    let closed = folded_with_items(&runs, &items, &BTreeSet::new());
    assert_eq!(
        fold_by_id(&closed.rows, "fold:run:r1").label,
        "Run failed after 14s"
    );
    assert_eq!(
        fold_by_id(&closed.rows, "fold:split:r1:u2").label,
        "Worked for 8s"
    );
}

#[test]
fn b79_b20_person_stopped_run_waits_then_splits_with_stop_time() {
    let stopped = ended_with_times(
        "r1",
        1,
        "interrupted",
        Some("person"),
        "2026-01-15T17:00:00Z",
        "2026-01-15T17:00:18Z",
    );
    let mut items = stopped_steer_items();
    let presented = folded_with_items(std::slice::from_ref(&stopped), &items, &BTreeSet::new());
    assert_eq!(
        row_ids(&presented.rows),
        vec!["u1", "c1", "u2", "c2", "a1", "run-stop:r1"]
    );
    let newer = json!({
        "run_id": "r2", "ordinal": 2, "status": "running",
        "user_message_id": "u3", "started_at": "2026-01-15T17:00:20Z"
    });
    items.push(timed_user("u3", "r2", 6, "next", "2026-01-15T17:00:20Z"));
    let runs = vec![stopped, newer];
    assert_split_states(
        &runs,
        &items,
        &[
            (
                &[],
                &[
                    "u1",
                    "fold:run:r1",
                    "u2",
                    "fold:split:r1:u2",
                    "a1",
                    "run-stop:r1",
                    "u3",
                    "run-status:r2",
                    "run-thinking:r2",
                ],
            ),
            (
                &["fold:split:r1:u2"],
                &[
                    "u1",
                    "fold:run:r1",
                    "u2",
                    "fold:split:r1:u2",
                    "c2",
                    "a1",
                    "run-stop:r1",
                    "u3",
                    "run-status:r2",
                    "run-thinking:r2",
                ],
            ),
        ],
    );
    let closed = folded_with_items(&runs, &items, &BTreeSet::new());
    assert_eq!(
        fold_by_id(&closed.rows, "fold:run:r1").label,
        "Stopped by a person after 18s"
    );
    assert_eq!(
        fold_by_id(&closed.rows, "fold:split:r1:u2").label,
        "Worked for 8s"
    );
}

#[test]
fn b79_run_with_no_final_message_splits_both_parts() {
    let runs = vec![ended("r1", 12)];
    let items = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        message("u2", "r1", 3, "user", "completed", "steer"),
        cmd("c2", 4),
    ];
    assert_split_states(
        &runs,
        &items,
        &[
            (&[], &["u1", "fold:run:r1", "u2", "fold:split:r1:u2"]),
            (
                &["fold:run:r1"],
                &["u1", "fold:run:r1", "c1", "u2", "fold:split:r1:u2"],
            ),
            (
                &["fold:split:r1:u2"],
                &["u1", "fold:run:r1", "u2", "fold:split:r1:u2", "c2"],
            ),
            (
                &["fold:run:r1", "fold:split:r1:u2"],
                &["u1", "fold:run:r1", "c1", "u2", "fold:split:r1:u2", "c2"],
            ),
        ],
    );
}

#[test]
fn b79_declined_call_after_message_follows_b19_visibility() {
    let runs = vec![ended("r1", 12)];
    let below_final = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        message("u2", "r1", 3, "user", "completed", "steer"),
        cmd("c2", 4),
        message("a1", "r1", 5, "assistant", "completed", "final"),
        item("d1", "r1", 6, "command", "declined", json!({"title": "d1"})),
    ];
    assert_split_states(
        &runs,
        &below_final,
        &[
            (
                &[],
                &["u1", "fold:run:r1", "u2", "fold:split:r1:u2", "a1", "d1"],
            ),
            (
                &["fold:split:r1:u2"],
                &[
                    "u1",
                    "fold:run:r1",
                    "u2",
                    "fold:split:r1:u2",
                    "c2",
                    "a1",
                    "d1",
                ],
            ),
        ],
    );
    let only_declined_below_final = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        message("u2", "r1", 3, "user", "completed", "steer"),
        message("a1", "r1", 4, "assistant", "completed", "final"),
        item("d1", "r1", 5, "command", "declined", json!({"title": "d1"})),
    ];
    assert_split_states(
        &runs,
        &only_declined_below_final,
        &[(&[], &["u1", "fold:run:r1", "u2", "a1", "d1"])],
    );
    let above_final = vec![
        message("u1", "r1", 1, "user", "completed", "start"),
        cmd("c1", 2),
        message("u2", "r1", 3, "user", "completed", "steer"),
        item("d1", "r1", 4, "command", "declined", json!({"title": "d1"})),
        message("a1", "r1", 5, "assistant", "completed", "final"),
    ];
    assert_split_states(
        &runs,
        &above_final,
        &[
            (&[], &["u1", "fold:run:r1", "u2", "fold:split:r1:u2", "a1"]),
            (
                &["fold:split:r1:u2"],
                &["u1", "fold:run:r1", "u2", "fold:split:r1:u2", "d1", "a1"],
            ),
        ],
    );
}

#[test]
fn b79_split_key_stays_stable_when_older_page_loads_or_rows_arrive() {
    let runs = vec![ended("r1", 20)];
    let page = vec![
        cmd("c1", 2),
        message("u2", "r1", 3, "user", "completed", "steer"),
        cmd("c2", 4),
    ];
    let first = folded_with_items(&runs, &page, &BTreeSet::new());
    let key = fold_by_id(&first.rows, "fold:split:r1:u2").item_id.clone();
    let mut full = vec![message("u1", "r1", 1, "user", "completed", "start")];
    full.extend(page);
    full.push(cmd("c3", 5));
    full.push(message("a1", "r1", 6, "assistant", "completed", "done"));
    let opened = folded_with_items(&runs, &full, &open_set(&[key.as_str()]));
    let fold = fold_by_id(&opened.rows, &key);
    assert_eq!(fold.item_id, "fold:split:r1:u2");
    assert!(has_id(&opened.rows, "fold:group:r1:c2"));
    assert!(!has_id(&opened.rows, "c1"));
}
