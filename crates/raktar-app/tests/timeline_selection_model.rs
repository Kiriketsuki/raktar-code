//! Pure TimelineModel selection tests for spec 11 B62, A14 and row 11-A14-07.

use std::sync::Arc;

use raktar_app::route_view::{ItemOverride, ItemOverrides, ThreadData};
use raktar_app::timeline_history::HistoryPageOutcome;
use raktar_app::timeline_model::{APPROVAL_REASON_BLOCK_INDEX, TimelineModel};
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
        environment_id: None,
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

#[test]
fn b62_a14_11_a14_07_model_reconciles_closed_tool_answered_approval_and_shrunk_stream() {
    let mut model = TimelineModel::new();
    model.open_thread(Some("t1".to_string()));
    let runs = vec![json!({ "run_id": "r1", "ordinal": 1, "status": "running" })];
    let pending = vec![json!({
        "request_id": "req-1",
        "kind": "command",
        "answer_state": "live"
    })];
    let approval_with_reason = json!({
        "item_id": "app-1",
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": 2,
        "type": "approval_request",
        "status": "waiting",
        "body": {
            "request_id": "req-1",
            "kind": "command",
            "detail": "cargo test",
            "reason": "Run unit checks"
        },
        "updated_at": "2026-12-25T07:00:03Z"
    });
    let items = vec![
        tool_item("tool-1", 1, "cargo check"),
        approval_with_reason,
        msg_item(
            "a1",
            "assistant",
            3,
            "running",
            "Hello world\n\nSecond block",
        ),
    ];
    let data = build_thread_data(1, runs.clone(), pending, items.clone(), false, None);
    assert!(model.apply_thread_data(Some(&data)));

    // Case 1: closing an open tool row clears selection in its vanished detail block.
    model.toggle_open_row("tool-1");
    model.refresh_tool_details();
    let tool_blocks = model.row_selectable_blocks(
        model
            .rows()
            .iter()
            .find(|r| r.item_id() == "tool-1")
            .expect("tool row"),
    );
    let (detail_idx, detail_text) = tool_blocks.last().expect("tool detail block").clone();
    assert!(detail_idx > 0);
    assert!(model.begin_selection("tool-1", detail_idx, 0, &detail_text, 1, false));
    assert!(model.extend_selection("tool-1", detail_idx, detail_text.len(), &detail_text));
    model.finish_selection();
    assert!(model.has_selection());
    model.toggle_open_row("tool-1");
    assert!(
        !model.has_selection(),
        "closing tool row must clear detail selection"
    );
    assert_eq!(model.selected_text(), None);
    model.toggle_open_row("tool-1");
    assert!(
        !model.has_selection(),
        "reopening tool row must not resurrect stale selection"
    );

    // Case 2: answering an approval card drops its reason block and clears selection.
    assert!(model.begin_selection(
        "app-1",
        APPROVAL_REASON_BLOCK_INDEX,
        0,
        "Run unit checks",
        1,
        false
    ));
    assert!(model.extend_selection("app-1", APPROVAL_REASON_BLOCK_INDEX, 8, "Run unit checks"));
    model.finish_selection();
    assert!(model.has_selection());
    let answered = json!({
        "item_id": "app-1",
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": 2,
        "type": "approval_request",
        "status": "completed",
        "body": {
            "request_id": "req-1",
            "kind": "command",
            "detail": "cargo test",
            "reason": "Run unit checks"
        },
        "updated_at": "2026-12-25T07:00:04Z"
    });
    let data_answered = build_thread_data(
        2,
        runs.clone(),
        vec![],
        vec![items[0].clone(), answered, items[2].clone()],
        false,
        None,
    );
    assert!(model.apply_thread_data(Some(&data_answered)));
    assert!(
        !model.has_selection(),
        "ended approval card must clear reason selection"
    );
    assert_eq!(model.selected_text(), None);

    // Case 3a: streaming override shrinks block 0 past both endpoints and clears selection.
    assert!(model.begin_selection("a1", 0, 6, "Hello world", 1, false));
    assert!(model.extend_selection("a1", 0, 11, "Hello world"));
    model.finish_selection();
    let mut shrink_overrides = ItemOverrides::new();
    shrink_overrides.insert(Arc::new(ItemOverride {
        item_id: "a1".to_string(),
        item: msg_item("a1", "assistant", 3, "running", "Hi"),
    }));
    let mut data_shrunk = data_answered.clone();
    data_shrunk.revision = 3;
    data_shrunk.item_overrides = Some(Arc::new(shrink_overrides));
    assert!(model.apply_thread_data(Some(&data_shrunk)));
    assert!(
        !model.has_selection(),
        "shrinking past both endpoints must clear selection"
    );
    assert_eq!(model.selected_text(), None);

    // Case 3b: streaming override shrinks tail only and clamps head to valid UTF-8 boundary.
    let mut restore_overrides = ItemOverrides::new();
    restore_overrides.insert(Arc::new(ItemOverride {
        item_id: "a1".to_string(),
        item: msg_item(
            "a1",
            "assistant",
            3,
            "running",
            "Hello world\n\nSecond block",
        ),
    }));
    let mut data_restored = data_answered.clone();
    data_restored.revision = 4;
    data_restored.item_overrides = Some(Arc::new(restore_overrides));
    assert!(model.apply_thread_data(Some(&data_restored)));
    assert!(model.begin_selection("a1", 0, 0, "Hello world", 1, false));
    assert!(model.extend_selection("a1", 0, 11, "Hello world"));
    model.finish_selection();
    let mut clamp_overrides = ItemOverrides::new();
    clamp_overrides.insert(Arc::new(ItemOverride {
        item_id: "a1".to_string(),
        item: msg_item("a1", "assistant", 3, "running", "Hello\n\nSecond block"),
    }));
    let mut data_clamped = data_answered.clone();
    data_clamped.revision = 5;
    data_clamped.item_overrides = Some(Arc::new(clamp_overrides));
    assert!(model.apply_thread_data(Some(&data_clamped)));
    assert_eq!(model.selected_text().as_deref(), Some("Hello"));

    // Case 3c: streaming override merges blocks so block 1 vanishes and selection clears.
    assert!(model.begin_selection("a1", 1, 0, "Second block", 1, false));
    assert!(model.extend_selection("a1", 1, 6, "Second block"));
    model.finish_selection();
    let mut merge_overrides = ItemOverrides::new();
    merge_overrides.insert(Arc::new(ItemOverride {
        item_id: "a1".to_string(),
        item: msg_item(
            "a1",
            "assistant",
            3,
            "running",
            "```text\nMerged single block\n```",
        ),
    }));
    let mut data_merged = data_answered;
    data_merged.revision = 6;
    data_merged.item_overrides = Some(Arc::new(merge_overrides));
    assert!(model.apply_thread_data(Some(&data_merged)));
    assert!(
        !model.has_selection(),
        "vanished block must clear selection"
    );
    assert_eq!(model.selected_text(), None);
}

#[test]
fn b62_a14_11_a14_07_model_reconciles_open_tool_detail_only_and_open_reasoning_stream_and_utf8_shift()
 {
    let mut model = TimelineModel::new();
    model.open_thread(Some("t1".to_string()));
    let runs = vec![json!({ "run_id": "r1", "ordinal": 1, "status": "running" })];
    let tool_full = json!({
        "item_id": "tool-1",
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": 1,
        "type": "command",
        "status": "completed",
        "body": {
            "title": "Run checks",
            "input": "cargo test",
            "output": "long command output text"
        },
        "updated_at": "2026-12-25T07:00:02Z"
    });
    let reasoning_full = json!({
        "item_id": "rs-1",
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": 3,
        "type": "reasoning",
        "status": "running",
        "body": { "text": "First sentence.\n\nSecond paragraph to shrink" },
        "updated_at": "2026-12-25T07:00:03Z"
    });
    let items = vec![
        tool_full,
        msg_item("u1", "user", 2, "completed", "Separator"),
        reasoning_full,
        msg_item("a1", "assistant", 4, "running", "abcd1234"),
        msg_item("a2", "assistant", 5, "running", "Next block"),
    ];
    let data = build_thread_data(1, runs.clone(), vec![], items.clone(), false, None);
    assert!(model.apply_thread_data(Some(&data)));

    // B1: open tool row detail-only update (ToolRow stays equal) shrinks output via snapshot.
    model.toggle_open_row("tool-1");
    model.refresh_tool_details();
    let tool_blocks = model.row_selectable_blocks(
        model
            .rows()
            .iter()
            .find(|r| r.item_id() == "tool-1")
            .expect("tool row"),
    );
    let (out_idx, out_text) = tool_blocks.last().expect("tool output block").clone();
    assert_eq!(out_text, "long command output text");
    assert!(model.begin_selection("tool-1", out_idx, 10, &out_text, 1, false));
    assert!(model.extend_selection("tool-1", out_idx, out_text.len(), &out_text));
    assert!(model.has_selection());
    assert!(model.is_selecting());

    let tool_shrunk = json!({
        "item_id": "tool-1",
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": 1,
        "type": "command",
        "status": "completed",
        "body": {
            "title": "Run checks",
            "input": "cargo test",
            "output": "ok"
        },
        "updated_at": "2026-12-25T07:00:02Z"
    });
    let data_shrunk_tool = build_thread_data(
        2,
        runs.clone(),
        vec![],
        vec![
            tool_shrunk,
            items[1].clone(),
            items[2].clone(),
            items[3].clone(),
            items[4].clone(),
        ],
        false,
        None,
    );
    assert!(
        !model.apply_thread_data(Some(&data_shrunk_tool)),
        "detail-only output shrink must keep ToolRow equal"
    );
    assert!(
        !model.has_selection(),
        "detail-only snapshot shrink must clamp and clear selection"
    );
    assert_eq!(model.selected_text(), None);

    // B1 via ItemOverride dropping output section completely on open Command row.
    let tool_restored = build_thread_data(3, runs.clone(), vec![], items.clone(), false, None);
    let _ = model.apply_thread_data(Some(&tool_restored));
    assert!(model.begin_selection("tool-1", out_idx, 0, &out_text, 1, false));
    assert!(model.extend_selection("tool-1", out_idx, out_text.len(), &out_text));
    let mut tool_drop_overrides = ItemOverrides::new();
    tool_drop_overrides.insert(Arc::new(ItemOverride {
        item_id: "tool-1".to_string(),
        item: json!({
            "item_id": "tool-1",
            "thread_id": "t1",
            "run_id": "r1",
            "ordinal": 1,
            "type": "command",
            "status": "completed",
            "body": {
                "title": "Run checks",
                "input": "cargo test"
            },
            "updated_at": "2026-12-25T07:00:02Z"
        }),
    }));
    let mut data_override_drop = tool_restored.clone();
    data_override_drop.revision = 4;
    data_override_drop.item_overrides = Some(Arc::new(tool_drop_overrides.clone()));
    assert!(
        !model.apply_thread_data(Some(&data_override_drop)),
        "detail-only override drop with input kept must keep ToolRow equal"
    );
    assert!(
        !model.has_selection() && !model.is_selecting(),
        "detail-only override dropping output block must clear selection and stop drag"
    );

    // B2: streaming override on open Reasoning row edits paragraph 2 while paragraph 1 stays same.
    model.toggle_open_row("rs-1");
    model.refresh_tool_details();
    let rs_blocks = model.row_selectable_blocks(
        model
            .rows()
            .iter()
            .find(|r| r.item_id() == "rs-1")
            .expect("reasoning row"),
    );
    let (p2_idx, p2_text) = rs_blocks.last().expect("reasoning paragraph 2").clone();
    assert_eq!(p2_text, "Second paragraph to shrink");
    assert!(model.begin_selection("rs-1", p2_idx, 0, &p2_text, 1, false));
    assert!(model.extend_selection("rs-1", p2_idx, p2_text.len(), &p2_text));
    model.finish_selection();
    let mut rs_shrink = tool_drop_overrides.clone();
    rs_shrink.insert(Arc::new(ItemOverride {
        item_id: "rs-1".to_string(),
        item: json!({
            "item_id": "rs-1",
            "thread_id": "t1",
            "run_id": "r1",
            "ordinal": 3,
            "type": "reasoning",
            "status": "running",
            "body": { "text": "First sentence.\n\nShort" },
            "updated_at": "2026-12-25T07:00:03Z"
        }),
    }));
    let mut data_rs_shrink = data_override_drop.clone();
    data_rs_shrink.revision = 5;
    data_rs_shrink.item_overrides = Some(Arc::new(rs_shrink));
    assert!(
        model.apply_thread_data(Some(&data_rs_shrink)),
        "open reasoning paragraph 2 change must report row change"
    );
    assert_eq!(model.selected_text().as_deref(), Some("Short"));

    // Now drop paragraph 2 completely while paragraph 1 stays unchanged.
    let mut rs_drop_p2 = tool_drop_overrides;
    rs_drop_p2.insert(Arc::new(ItemOverride {
        item_id: "rs-1".to_string(),
        item: json!({
            "item_id": "rs-1",
            "thread_id": "t1",
            "run_id": "r1",
            "ordinal": 3,
            "type": "reasoning",
            "status": "running",
            "body": { "text": "First sentence." },
            "updated_at": "2026-12-25T07:00:03Z"
        }),
    }));
    let mut data_rs_drop = data_override_drop.clone();
    data_rs_drop.revision = 6;
    data_rs_drop.item_overrides = Some(Arc::new(rs_drop_p2.clone()));
    assert!(model.apply_thread_data(Some(&data_rs_drop)));
    assert!(
        !model.has_selection(),
        "vanished reasoning paragraph 2 must clear selection"
    );

    // B3: anchor byte 3 on "abcd1234" clamped inside multi-byte UTF-8 "a€b", then Shift+click.
    assert!(model.begin_selection("a1", 0, 3, "abcd1234", 1, false));
    assert!(model.extend_selection("a1", 0, 8, "abcd1234"));
    model.finish_selection();
    let mut utf8_override = rs_drop_p2;
    utf8_override.insert(Arc::new(ItemOverride {
        item_id: "a1".to_string(),
        item: msg_item("a1", "assistant", 4, "running", "a€b"),
    }));
    let mut data_utf8 = data_override_drop;
    data_utf8.revision = 7;
    data_utf8.item_overrides = Some(Arc::new(utf8_override));
    assert!(model.apply_thread_data(Some(&data_utf8)));
    assert_eq!(model.selected_text().as_deref(), Some("€b"));
    assert!(model.begin_selection("a2", 0, 4, "Next block", 1, true));
    model.finish_selection();
    assert_eq!(
        model.selected_text().as_deref(),
        Some(&format!("€b{BLOCK_SEPARATOR}Next")[..])
    );
}
