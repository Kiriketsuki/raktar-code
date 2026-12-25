//! Pure TimelineModel selection tests for spec 11 B62, A14 and row 11-A14-07.

use std::sync::Arc;

use raktar_app::route_view::ThreadData;
use raktar_app::timeline_history::HistoryPageOutcome;
use raktar_app::timeline_model::TimelineModel;
use raktar_app::timeline_selection::BLOCK_SEPARATOR;
use raktar_client::ThreadPhase;
use serde_json::{Value, json};

fn msg_item(id: &str, role: &str, ordinal: u64, status: &str, text: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "message",
        "status": status,
        "body": {
            "role": role,
            "maker": if role == "user" { "user" } else { "agent" },
            "text": text,
            "created_at": "2026-12-25T07:00:00Z"
        },
        "updated_at": "2026-12-25T07:00:01Z"
    })
}

fn tool_item(id: &str, ordinal: u64, title: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "command",
        "status": "completed",
        "body": {
            "title": title,
            "command": title,
            "output": "ok"
        },
        "updated_at": "2026-12-25T07:00:02Z"
    })
}

fn approval_item(id: &str, req_id: &str, ordinal: u64, detail: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "approval_request",
        "status": "waiting",
        "body": {
            "request_id": req_id,
            "kind": "command",
            "detail": detail
        },
        "updated_at": "2026-12-25T07:00:03Z"
    })
}

fn build_thread_data(
    revision: u64,
    runs: Vec<Value>,
    pending: Vec<Value>,
    items: Vec<Value>,
    has_older: bool,
    older_token: Option<&str>,
) -> ThreadData {
    ThreadData {
        thread_id: "t1".to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Selection thread".to_string()),
        note: None,
        projection: Some(Arc::new(json!({
            "thread": { "thread_id": "t1", "title": "Selection thread" },
            "runs": runs,
            "pending_requests": pending,
            "items": items,
            "has_older_items": has_older,
            "older_page_token": older_token
        }))),
        item_overrides: None,
    }
}

#[test]
fn b62_a14_11_a14_07_model_selects_across_blocks_messages_tools_and_approvals() {
    let mut model = TimelineModel::new();
    model.open_thread(Some("t1".to_string()));
    let runs = vec![json!({ "run_id": "r1", "ordinal": 1, "status": "running" })];
    let pending = vec![json!({
        "request_id": "req-1",
        "kind": "command",
        "answer_state": "live"
    })];
    let items = vec![
        msg_item("u1", "user", 1, "completed", "User first\n\nUser second"),
        msg_item(
            "a1",
            "assistant",
            2,
            "completed",
            "# Heading\n\nAgent body\n\n```rust\nlet x = 1;\n```",
        ),
        tool_item("tool-1", 3, "cargo check"),
        approval_item("app-1", "req-1", 4, "rm -rf target"),
        msg_item("a2", "assistant", 5, "completed", "Final answer"),
    ];
    let data = build_thread_data(1, runs, pending, items, false, None);
    assert!(model.apply_thread_data(Some(&data)));

    assert!(model.begin_selection("u1", 0, 5, "User first", 1, false));
    assert!(model.extend_selection("a2", 0, 5, "Final answer"));
    let copied = model.selected_text().expect("copied text across rows");
    let expected = [
        "first",
        "User second",
        "Working for 0s",
        "Heading",
        "Agent body",
        "let x = 1;",
        "cargo check",
        "Command",
        "rm -rf target",
        "Final",
    ]
    .join(BLOCK_SEPARATOR);
    assert_eq!(copied, expected);
}

#[test]
fn b62_a14_11_a14_07_model_selection_survives_growth_below_and_older_history_above() {
    let mut model = TimelineModel::new();
    model.open_thread(Some("t1".to_string()));
    let runs = vec![json!({ "run_id": "r1", "ordinal": 1, "status": "running" })];
    let items = vec![
        msg_item("m10", "user", 10, "completed", "Keep this café 🚀 text"),
        msg_item("m11", "assistant", 11, "running", "Streaming"),
    ];
    let data = build_thread_data(1, runs.clone(), vec![], items, true, Some("tok-1"));
    assert!(model.apply_thread_data(Some(&data)));

    let text = "Keep this café 🚀 text";
    let start = "Keep ".len();
    let end = "Keep this café 🚀".len();
    assert!(model.begin_selection("m10", 0, start, text, 1, false));
    assert!(model.extend_selection("m10", 0, end, text));
    assert_eq!(model.selected_text().as_deref(), Some("this café 🚀"));

    // Growth below in m11 plus a new message m12 keeps selection on m10 intact.
    let grown_items = vec![
        msg_item("m10", "user", 10, "completed", "Keep this café 🚀 text"),
        msg_item(
            "m11",
            "assistant",
            11,
            "running",
            "Streaming much more content below",
        ),
        msg_item("m12", "assistant", 12, "completed", "Extra message below"),
    ];
    let data2 = build_thread_data(2, runs, vec![], grown_items, true, Some("tok-1"));
    assert!(model.apply_thread_data(Some(&data2)));
    assert_eq!(model.selected_text().as_deref(), Some("this café 🚀"));

    // Prepending older history above shifts row indices but keeps anchor/head by row id.
    let req = model
        .request_older_history()
        .expect("older history request");
    let page = HistoryPageOutcome {
        items: vec![
            msg_item("m1", "user", 1, "completed", "Older message 1"),
            msg_item("m2", "assistant", 2, "completed", "Older message 2"),
        ],
        next_cursor: None,
        has_older_items: false,
    };
    let _ = model.finish_older_history(req.request_id, &req.thread_id, &req.token, Ok(page));
    assert_eq!(model.selected_text().as_deref(), Some("this café 🚀"));
    assert_eq!(
        model.selection_range_for_block("m10", 0, text),
        Some(start..end)
    );
}
