use serde_json::{Value, json};

use super::{
    QueuedMessageRow, RemoveFocusPlan, focus_candidates_after_remove,
    queued_messages_from_projection,
};
use crate::timeline_rows::{EarlyMessage, TimelineRow, timeline_rows};

const SECRET_TEXT: &str = "private-user-prompt-42";

fn queued_run(
    run_id: &str,
    ordinal: u64,
    message_id: &str,
    text: &str,
    created_at: &str,
    on_hold: bool,
) -> Value {
    json!({
        "run_id": run_id,
        "ordinal": ordinal,
        "status": "queued",
        "on_hold": on_hold,
        "queued_message": {
            "message_id": message_id,
            "maker": "user",
            "text": text,
            "created_at": created_at
        }
    })
}

fn user_item(item_id: &str, run_id: &str, ordinal: u64, text: &str) -> Value {
    json!({
        "item_id": item_id,
        "run_id": run_id,
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "user",
            "maker": "user",
            "text": text,
            "created_at": "2026-12-24T10:00:00Z"
        }
    })
}

#[test]
fn b23_queue_order_follows_server_run_ordinal_not_message_time_or_id() {
    let projection = json!({
        "runs": [
            queued_run("run-b", 5, "msg-a", "Second in queue", "2026-12-24T09:00:00Z", false),
            queued_run("run-a", 2, "msg-z", "First in queue", "2026-12-24T11:00:00Z", false),
            queued_run("run-c", 9, "msg-m", "Third in queue", "2026-12-24T08:00:00Z", true),
        ]
    });
    let rows = queued_messages_from_projection(Some(&projection));
    let ids: Vec<&str> = rows.iter().map(|row| row.run_id.as_str()).collect();
    assert_eq!(ids, vec!["run-a", "run-b", "run-c"]);
    assert_eq!(rows[0].text, "First in queue");
    assert_eq!(rows[1].text, "Second in queue");
    assert_eq!(rows[2].text, "Third in queue");
}

#[test]
fn b48_only_queued_runs_appear_and_hold_shows_no_mark() {
    let mut stale_starting = queued_run(
        "run-start",
        1,
        "m1",
        "Started",
        "2026-12-24T10:00:00Z",
        false,
    );
    stale_starting["status"] = json!("starting");
    let mut cancelled = queued_run(
        "run-cancel",
        2,
        "m2",
        "Removed",
        "2026-12-24T10:01:00Z",
        false,
    );
    cancelled["status"] = json!("cancelled");
    let held = queued_run(
        "run-held",
        3,
        "m3",
        "Held text",
        "2026-12-24T10:02:00Z",
        true,
    );
    let projection = json!({
        "runs": [stale_starting, cancelled, held]
    });
    let rows = queued_messages_from_projection(Some(&projection));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].run_id, "run-held");
    assert!(rows[0].on_hold);
}

#[test]
fn b117_non_queued_run_with_stale_queued_message_keeps_early_row_visible() {
    let early = EarlyMessage {
        message_id: "m-stale".to_string(),
        text: "Still sending".to_string(),
        created_at: None,
    };
    let mut stale_running = queued_run(
        "r-stale",
        1,
        "m-stale",
        "Old queued text",
        "2026-12-24T10:00:00Z",
        false,
    );
    stale_running["status"] = json!("running");
    let rows = timeline_rows(
        &json!({}),
        std::slice::from_ref(&stale_running),
        &[],
        &[],
        Some(&early),
    );
    let queue = queued_messages_from_projection(Some(&json!({"runs": [stale_running]})));
    assert!(queue.is_empty());
    assert!(rows.iter().any(|row| row.item_id() == "m-stale"));
}

#[test]
fn b117_early_message_never_shows_twice_or_zero_times_when_queued_or_started() {
    let early = EarlyMessage {
        message_id: "m2".to_string(),
        text: "Queued next".to_string(),
        created_at: None,
    };
    let running = json!({"run_id": "r1", "ordinal": 1, "status": "running"});
    let items_before = vec![user_item("m1", "r1", 1, "First")];

    // Before the server commits the queued run: shown once as early row, zero in queue.
    let before_rows = timeline_rows(
        &json!({}),
        std::slice::from_ref(&running),
        &[],
        &items_before,
        Some(&early),
    );
    let before_queue = queued_messages_from_projection(Some(&json!({"runs": [running.clone()]})));
    assert_eq!(
        count_message_occurrences(&before_rows, &before_queue, "m2"),
        1
    );
    assert!(before_queue.is_empty());

    // Once queued on the server: hidden as early row, shown once in queue.
    let queued = queued_run("r2", 2, "m2", "Queued next", "2026-12-24T10:01:00Z", false);
    let queued_runs = vec![running.clone(), queued];
    let queued_rows = timeline_rows(&json!({}), &queued_runs, &[], &items_before, Some(&early));
    let queue_list = queued_messages_from_projection(Some(&json!({"runs": queued_runs})));
    assert_eq!(
        count_message_occurrences(&queued_rows, &queue_list, "m2"),
        1
    );
    assert_eq!(queue_list.len(), 1);
    assert!(!queued_rows.iter().any(|row| row.item_id() == "m2"));

    // Once the queued run starts: gone from queue, shown once in timeline.
    let started_run = json!({"run_id": "r2", "ordinal": 3, "status": "starting"});
    let completed_r1 = json!({"run_id": "r1", "ordinal": 1, "status": "completed"});
    let started_runs = vec![completed_r1, started_run];
    let mut items_after = items_before;
    items_after.push(user_item("m2", "r2", 2, "Queued next"));
    let started_rows = timeline_rows(&json!({}), &started_runs, &[], &items_after, Some(&early));
    let started_queue = queued_messages_from_projection(Some(&json!({"runs": started_runs})));
    assert_eq!(
        count_message_occurrences(&started_rows, &started_queue, "m2"),
        1
    );
    assert!(started_queue.is_empty());
}

#[test]
fn agent_queued_message_keeps_text_and_maker() {
    let projection = json!({
        "runs": [{
            "run_id": "r-agent",
            "ordinal": 4,
            "status": "queued",
            "queued_message": {
                "message_id": "m-agent",
                "maker": "agent",
                "text": "Agent follow-up",
                "created_at": "2026-12-24T10:05:00Z"
            }
        }]
    });
    let rows = queued_messages_from_projection(Some(&projection));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].maker, "agent");
    assert_eq!(rows[0].text, "Agent follow-up");
}

#[test]
fn debug_output_never_contains_person_text() {
    let row = QueuedMessageRow {
        run_id: "r1".to_string(),
        ordinal: 1,
        message_id: "m1".to_string(),
        maker: "user".to_string(),
        text: SECRET_TEXT.to_string(),
        created_at: None,
        on_hold: false,
    };
    let text = format!("{row:?}");
    assert!(!text.contains(SECRET_TEXT));
    assert!(text.contains("[redacted]"));
}

#[test]
fn keyboard_remove_focus_orders_next_then_previous_candidates() {
    let old = vec!["r1".to_string(), "r2".to_string(), "r3".to_string()];
    assert_eq!(
        focus_candidates_after_remove(&old, "r2", &["r1".to_string(), "r3".to_string()]),
        RemoveFocusPlan {
            candidates: vec!["r3".to_string(), "r1".to_string()],
        }
    );
    assert_eq!(
        focus_candidates_after_remove(&old, "r3", &["r1".to_string(), "r2".to_string()]),
        RemoveFocusPlan {
            candidates: vec!["r2".to_string(), "r1".to_string()],
        }
    );
    assert_eq!(
        focus_candidates_after_remove(&["r1".to_string()], "r1", &[]),
        RemoveFocusPlan {
            candidates: Vec::new(),
        }
    );
    // When both r2 and r3 vanished together, falls back to r1.
    assert_eq!(
        focus_candidates_after_remove(&old, "r2", &["r1".to_string()]),
        RemoveFocusPlan {
            candidates: vec!["r1".to_string()],
        }
    );
}

fn count_message_occurrences(
    rows: &[TimelineRow],
    queue: &[QueuedMessageRow],
    message_id: &str,
) -> usize {
    let in_timeline = rows
        .iter()
        .filter(|row| row.item_id() == message_id)
        .count();
    let in_queue = queue
        .iter()
        .filter(|row| row.message_id == message_id)
        .count();
    in_timeline + in_queue
}
