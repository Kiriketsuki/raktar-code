//! Unit tests for run status, thinking and interrupted run rows.

use super::*;
use serde_json::json;

fn run(id: &str, ordinal: u64, status: &str, started: &str) -> Value {
    json!({
        "run_id": id,
        "ordinal": ordinal,
        "status": status,
        "started_at": started,
        "requested_at": started
    })
}

fn thinking_item(kind: &str, status: &str, body: Value) -> Value {
    json!({
        "item_id": "i1",
        "run_id": "r1",
        "ordinal": 1,
        "type": kind,
        "status": status,
        "body": body
    })
}

#[test]
fn b21_status_row_takes_elapsed_time_as_a_value() {
    let active = run("r1", 1, "running", "2026-01-15T17:00:00Z");
    let row = status_row(&active, 1_768_496_412).expect("status row");
    assert_eq!(row.label, "Working for 12s");
    let missing = json!({"run_id": "r2", "ordinal": 2, "status": "running"});
    assert_eq!(
        status_label_for(run_started_seconds(&missing), 100),
        "Working for 0s"
    );
    assert_eq!(active_work_run(&[run("r1", 1, "completed", "t")]), None);
}

#[test]
fn b21_h1_h2_h3_h4_h6_thinking_row_table() {
    let starting = run("r1", 1, "starting", "2026-01-15T17:00:00Z");
    let working = run("r1", 1, "running", "t");
    let ended = run("r1", 1, "completed", "t");
    let now = 1_768_496_402;
    let t = texts::THINKING_WORKING;
    let s = texts::THINKING_START;
    let cases = vec![
        ("start of turn", &starting, None, false, Some(s)),
        ("turn working", &working, None, false, Some(t)),
        ("turn ended", &ended, None, false, None),
        (
            "pending approval",
            &working,
            Some(thinking_item("command", "running", json!({"title": "cmd"}))),
            true,
            None,
        ),
        (
            "running thought with no text",
            &working,
            Some(thinking_item("reasoning", "running", json!({"text": ""}))),
            false,
            Some(t),
        ),
        (
            "running thought with text",
            &working,
            Some(thinking_item(
                "reasoning",
                "running",
                json!({"text": "think"}),
            )),
            false,
            None,
        ),
        (
            "completed thought",
            &working,
            Some(thinking_item(
                "reasoning",
                "completed",
                json!({"text": "think"}),
            )),
            false,
            None,
        ),
        (
            "failed thought",
            &working,
            Some(thinking_item(
                "reasoning",
                "failed",
                json!({"text": "think"}),
            )),
            false,
            Some(t),
        ),
        (
            "running call",
            &working,
            Some(thinking_item("command", "running", json!({"title": "cmd"}))),
            false,
            None,
        ),
        (
            "completed call",
            &working,
            Some(thinking_item(
                "command",
                "completed",
                json!({"title": "cmd"}),
            )),
            false,
            None,
        ),
        (
            "failed call",
            &working,
            Some(thinking_item("command", "failed", json!({"title": "cmd"}))),
            false,
            Some(t),
        ),
        (
            "stopped call",
            &working,
            Some(thinking_item(
                "command",
                "interrupted",
                json!({"title": "cmd"}),
            )),
            false,
            Some(t),
        ),
        (
            "declined call",
            &working,
            Some(thinking_item(
                "approval_request",
                "cancelled",
                json!({"request_id": "req-1"}),
            )),
            false,
            Some(t),
        ),
        (
            "streaming answer",
            &working,
            Some(thinking_item(
                "message",
                "running",
                json!({"role": "assistant", "text": "part"}),
            )),
            false,
            None,
        ),
        (
            "finished answer",
            &working,
            Some(thinking_item(
                "message",
                "completed",
                json!({"role": "assistant", "text": "part"}),
            )),
            false,
            Some(t),
        ),
        (
            "waiting approval item",
            &working,
            Some(thinking_item(
                "approval_request",
                "waiting",
                json!({"request_id": "req-1"}),
            )),
            false,
            None,
        ),
    ];
    for (name, run_value, last, waiting, expected) in cases {
        let row = thinking_row_for(run_value, last.as_ref(), waiting, now);
        assert_eq!(
            row.as_ref().map(|row| row.label.as_str()),
            expected,
            "{name}"
        );
        if let Some(row) = row {
            assert_eq!(row.kind, ToolRowKind::Thinking, "{name}");
        }
    }
}

#[test]
fn b21_h7_start_label_waits_one_second() {
    let base = 1_768_496_400;
    let starting = run("r1", 1, "starting", "2026-01-15T17:00:00Z");
    let running = run("r1", 1, "running", "2026-01-15T17:00:00Z");
    let label =
        |run: &Value, now: i64| thinking_row_for(run, None, false, now).map(|row| row.label);
    assert_eq!(
        label(&starting, base).as_deref(),
        Some(texts::THINKING_WORKING)
    );
    assert_eq!(
        label(&running, base).as_deref(),
        Some(texts::THINKING_WORKING)
    );
    assert_eq!(
        label(&starting, base + 1).as_deref(),
        Some(texts::THINKING_START)
    );
    assert_eq!(
        label(&starting, base + 3).as_deref(),
        Some(texts::THINKING_START)
    );
}

#[test]
fn h5_status_place_stays_after_the_starting_message() {
    let run_with_id = json!({"run_id": "r1", "ordinal": 1, "status": "running",
        "user_message_id": "u1"});
    let items = [
        json!({"item_id": "u1", "run_id": "r1", "ordinal": 1, "type": "message",
            "status": "completed", "body": {"role": "user", "text": "start"}}),
        json!({"item_id": "u2", "run_id": "r1", "ordinal": 2, "type": "message",
            "status": "completed", "body": {"role": "user", "text": "steer"}}),
    ];
    let refs: Vec<&Value> = items.iter().collect();
    assert_eq!(
        status_place_for(&run_with_id, &refs),
        StatusPlace::AfterItem("u1".to_string())
    );
    let run_without_id = json!({"run_id": "r1", "ordinal": 1, "status": "running"});
    assert_eq!(
        status_place_for(&run_without_id, &refs),
        StatusPlace::AfterItem("u1".to_string())
    );
    let no_user = [json!({"item_id": "c1", "run_id": "r1", "ordinal": 1,
        "type": "command", "status": "running", "body": {"title": "cmd"}})];
    let no_user_refs: Vec<&Value> = no_user.iter().collect();
    assert_eq!(
        status_place_for(&run_without_id, &no_user_refs),
        StatusPlace::BeforeItem("c1".to_string())
    );
    assert_eq!(status_place_for(&run_without_id, &[]), StatusPlace::AtEnd);
}

#[test]
fn b64_interrupted_run_row_names_the_person_stop() {
    let stopped =
        json!({"run_id": "r1", "ordinal": 1, "status": "interrupted", "stopped_by": "person"});
    let row = interrupted_run_row(&stopped).expect("interrupted row");
    assert_eq!(row.kind, ToolRowKind::InterruptedRun);
    assert_eq!(row.label, texts::STOPPED_BY_PERSON);
    assert_eq!(row.item_id, "run-stop:r1");
    assert_eq!(interrupted_runs(&[stopped]).len(), 1);
}

#[test]
fn b76_b78_append_thinking_row_allows_declined_completed_or_declined_call() {
    let working = run("r1", 1, "running", "t");
    let cases = [
        ("completed", HashSet::from(["i1".to_string()])),
        ("declined", HashSet::new()),
    ];
    for (status, declined) in cases {
        let item = thinking_item("command", status, json!({"title": "cmd"}));
        let refs = [&item];
        let mut rows = Vec::new();
        append_thinking_row(
            &mut rows,
            std::slice::from_ref(&working),
            &refs,
            &HashSet::new(),
            &declined,
        );
        assert_eq!(rows.len(), 1, "{status}");
        assert!(
            matches!(&rows[0], Tool(tool) if tool.kind == ToolRowKind::Thinking),
            "{status}"
        );
    }
}
