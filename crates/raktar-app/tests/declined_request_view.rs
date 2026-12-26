//! Window and history tests for declined request rows and linked calls.

mod support;

use std::sync::Arc;

use gpui::TestAppContext;
use raktar_app::route_view::ThreadData;
use raktar_app::timeline_folds::FoldKind;
use raktar_app::timeline_history::HistoryPageOutcome;
use raktar_app::timeline_model::{HistoryApplyChange, TimelineModel};
use raktar_app::timeline_rows::TimelineRow;
use raktar_app::tool_rows::{ToolRowKind, ToolStateMark};
use raktar_client::ThreadPhase;
use serde_json::{Value, json};
use support::composer;

const RUN_ID: &str = "r1";
const USER_ITEM_ID: &str = "u1";
const FINAL_ITEM_ID: &str = "a1";
const CALL_ITEM_ID: &str = "c1";
const NOTICE_ITEM_ID: &str = "n1";
const REQUEST_PREFIX: &str = "request:";
const REQ_DECLINED_ID: &str = "req-declined";
const REQ_CANCELLED_ID: &str = "req-cancelled";
const REQ_LINKED_ID: &str = "req-1";
const RUN_FOLD_KEY: &str = "fold:run:r1";
const GROUP_FOLD_KEY: &str = "fold:group:r1:c1";
const GROUP_FOLD_PREFIX: &str = "fold:group:";
const RUN_FOLD_SELECTOR: &str = "timeline-fold-row-fold:run:r1";
const FINAL_ROW_SELECTOR: &str = "timeline-row-a1";
const DONE_ROW_PREFIX: &str = "timeline-approval-done-";
const DONE_STATUS_PREFIX: &str = "timeline-approval-done-status-";
const TOOL_HEADER_PREFIX: &str = "timeline-tool-header-";
const FOLD_HEADER_PREFIX: &str = "timeline-fold-header-";
const STATUS_RUNNING: &str = "running";
const STATUS_COMPLETED: &str = "completed";
const STATUS_CANCELLED: &str = "cancelled";
const DECISION_DECLINE: &str = "decline";
const LABEL_DECLINED: &str = "Declined";
const LABEL_CANCELLED: &str = "Cancelled";
const LABEL_ONE_COMMAND: &str = "1 command";
const LABEL_REQUEST_WORD: &str = "request";
const LABEL_TWO_DIGIT: char = '2';
const STATE_STOPPED: &str = "Stopped";
const STATE_FAILED: &str = "Failed";
const CALL_TITLE: &str = "First check";
const CALL_INPUT: &str = "echo first-check";
const STARTED_AT: &str = "2026-12-24T04:00:00Z";
const ENDED_AT: &str = "2026-12-24T04:00:10Z";
const ITEM_AT: &str = "2026-12-24T04:00:02Z";
const TOKEN_FIVE: &str = "5";
const TOKEN_SIX: &str = "6";
const ORD_USER: u64 = 1;
const ORD_CANCELLED_REQ: u64 = 2;
const ORD_GROUP_CALL: u64 = 2;
const ORD_FINAL_AFTER_REQ: u64 = 3;
const ORD_GROUP_REQ: u64 = 3;
const ORD_DECLINED_AFTER_FINAL: u64 = 4;
const ORD_GROUP_NOTICE: u64 = 4;
const ORD_OLDER_CALL: u64 = 4;
const ORD_OLDER_REQ: u64 = 4;
const ORD_SNAPSHOT_CALL: u64 = 5;
const ORD_SNAPSHOT_FINAL: u64 = 5;
const ORD_SNAPSHOT_REQ: u64 = 6;
const PIXEL_TOLERANCE: f32 = 1.0;

fn run_value(status: &str, ended: bool) -> Value {
    let mut run = json!({
        "run_id": RUN_ID,
        "thread_id": composer::THREAD_ID,
        "ordinal": 1,
        "status": status,
        "user_message_id": USER_ITEM_ID,
        "started_at": STARTED_AT
    });
    if ended && let Some(object) = run.as_object_mut() {
        object.insert("completed_at".to_string(), json!(ENDED_AT));
    }
    run
}

fn timeline_item(ordinal: u64, item_id: &str, item_type: &str, status: &str, body: Value) -> Value {
    json!({
        "item_id": item_id,
        "thread_id": composer::THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": item_type,
        "status": status,
        "body": body,
        "updated_at": ITEM_AT
    })
}

fn message_item(ordinal: u64, item_id: &str, role: &str, text: &str) -> Value {
    let body = json!({
        "role": role,
        "maker": role,
        "text": text,
        "created_at": ITEM_AT
    });
    timeline_item(ordinal, item_id, "message", STATUS_COMPLETED, body)
}

fn command_item(ordinal: u64, item_id: &str, status: &str, title: &str) -> Value {
    let body = json!({
        "title": title,
        "input": CALL_INPUT,
        "created_at": ITEM_AT
    });
    timeline_item(ordinal, item_id, "command", status, body)
}

fn notice_item(ordinal: u64, item_id: &str, text: &str) -> Value {
    timeline_item(
        ordinal,
        item_id,
        "notice",
        STATUS_COMPLETED,
        json!({"text": text}),
    )
}

fn request_item(
    ordinal: u64,
    request_id: &str,
    decision: Option<&str>,
    tool_item_id: Option<&str>,
) -> Value {
    let mut body = json!({
        "request_id": request_id,
        "kind": "command",
        "detail": CALL_INPUT,
        "started_at": ITEM_AT,
        "completed_at": ENDED_AT
    });
    if let Some(object) = body.as_object_mut() {
        if let Some(value) = decision {
            object.insert("approval_decision".to_string(), json!(value));
        }
        if let Some(value) = tool_item_id {
            object.insert("tool_item_id".to_string(), json!(value));
        }
    }
    let item_id = format!("{REQUEST_PREFIX}{request_id}");
    timeline_item(
        ordinal,
        &item_id,
        "approval_request",
        STATUS_CANCELLED,
        body,
    )
}

fn projection(runs: Vec<Value>, items: Vec<Value>, older_token: Option<&str>) -> Value {
    let mut value = json!({
        "thread": {"thread_id": composer::THREAD_ID, "title": "Release plan"},
        "runs": runs,
        "pending_requests": [],
        "items": items
    });
    if let Some(token) = older_token
        && let Some(object) = value.as_object_mut()
    {
        object.insert("has_older_items".to_string(), json!(true));
        object.insert("older_page_token".to_string(), json!(token));
    }
    value
}

fn history_model(runs: Vec<Value>, items: Vec<Value>, older_token: &str) -> TimelineModel {
    let data = ThreadData {
        environment_id: None,
        thread_id: composer::THREAD_ID.to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: None,
        note: None,
        projection: Some(Arc::new(projection(runs, items, Some(older_token)))),
        item_overrides: None,
    };
    let mut model = TimelineModel::new();
    let _ = model.open_thread(Some(composer::THREAD_ID.to_string()));
    let _ = model.apply_thread_data(Some(&data));
    model
}

fn element_aria_label(tree: &str, element_id: &str) -> Option<String> {
    let root: Value = serde_json::from_str(tree).ok()?;
    let nodes = root.get("nodes")?.as_object()?;
    nodes
        .values()
        .find(|node| {
            node.get("element_id")
                .and_then(Value::as_str)
                .map(support::normalize_element_id)
                == Some(element_id)
        })
        .and_then(|node| node.get("aria"))
        .and_then(|aria| aria.get("label"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn done_status_label(tree: &str, request_id: &str) -> Option<String> {
    element_aria_label(tree, &format!("{DONE_STATUS_PREFIX}{request_id}"))
}

fn assert_done_status(tree: &str, request_id: &str, expected: &str, unexpected: &str) {
    let label = done_status_label(tree, request_id);
    assert_eq!(label.as_deref(), Some(expected));
    assert_ne!(label.as_deref(), Some(unexpected));
}

fn assert_declined_below_final(visual: &mut gpui::VisualTestContext) {
    let final_bounds = support::bounds_of(visual, FINAL_ROW_SELECTOR).expect("final message");
    let declined_selector = format!("{DONE_ROW_PREFIX}{REQ_DECLINED_ID}");
    let declined_bounds =
        support::bounds_of(visual, &declined_selector).expect("declined request row");
    let declined_y = declined_bounds.origin.y.as_f32();
    let final_bottom = final_bounds.bottom().as_f32();
    assert!(
        declined_y >= final_bottom - PIXEL_TOLERANCE,
        "declined request row must stay visible below final message: declined_y={declined_y}, final_bottom={final_bottom}"
    );
}

fn tool_state_mark(rows: &[TimelineRow], item_id: &str) -> Option<ToolStateMark> {
    rows.iter().find_map(|row| match row {
        TimelineRow::Tool(tool) if tool.item_id == item_id => tool.state_mark,
        _ => None,
    })
}

fn row_index_by_id(rows: &[TimelineRow], item_id: &str) -> Option<usize> {
    rows.iter().position(|row| row.item_id() == item_id)
}

fn request_row_index(rows: &[TimelineRow], request_id: &str) -> Option<usize> {
    rows.iter().position(|row| match row {
        TimelineRow::Approval(approval) => approval.request_id == request_id,
        _ => false,
    })
}

fn deliver_older_page(model: &mut TimelineModel, expected_token: &str, items: Vec<Value>) {
    let request = model.request_older_history().expect("older page request");
    assert_eq!(request.token, expected_token);
    let outcome = Ok(HistoryPageOutcome {
        items,
        next_cursor: None,
        has_older_items: false,
    });
    let change = model.finish_older_history(
        request.request_id,
        &request.thread_id,
        &request.token,
        outcome,
    );
    assert_eq!(change, HistoryApplyChange::RowsPrepended);
}

#[gpui::test]
fn p2_declined_request_without_call_row_shows_declined_in_window(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = composer::open_window(cx, "declined-req-no-call", |_| {});
    let items = vec![
        message_item(ORD_USER, USER_ITEM_ID, "user", "Start run."),
        request_item(ORD_CANCELLED_REQ, REQ_CANCELLED_ID, None, None),
        message_item(ORD_FINAL_AFTER_REQ, FINAL_ITEM_ID, "assistant", "Done."),
        request_item(
            ORD_DECLINED_AFTER_FINAL,
            REQ_DECLINED_ID,
            Some(DECISION_DECLINE),
            None,
        ),
    ];
    let data = projection(vec![run_value(STATUS_COMPLETED, true)], items, None);
    composer::setup_thread(&mut visual, window, data);

    assert!(support::bounds_of(&mut visual, RUN_FOLD_SELECTOR).is_some());
    assert_declined_below_final(&mut visual);
    let cancelled_selector = format!("{DONE_ROW_PREFIX}{REQ_CANCELLED_ID}");
    assert!(support::bounds_of(&mut visual, &cancelled_selector).is_none());

    let closed_tree = support::a11y_tree(&mut visual);
    assert_done_status(
        &closed_tree,
        REQ_DECLINED_ID,
        LABEL_DECLINED,
        LABEL_CANCELLED,
    );

    composer::with_main_view(&mut visual, window, |view, _window, cx| {
        view.open_timeline_folds(&[RUN_FOLD_KEY.to_string()], cx);
    });
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, &cancelled_selector).is_some());
    let open_tree = support::a11y_tree(&mut visual);
    assert_done_status(
        &open_tree,
        REQ_CANCELLED_ID,
        LABEL_CANCELLED,
        LABEL_DECLINED,
    );
    assert_done_status(&open_tree, REQ_DECLINED_ID, LABEL_DECLINED, LABEL_CANCELLED);
}

#[gpui::test]
fn p2_declined_request_with_call_row_shows_declined_in_open_group_and_counts_once(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = composer::open_window(cx, "declined-req-group", |_| {});
    let items = vec![
        message_item(ORD_USER, USER_ITEM_ID, "user", "Start run."),
        command_item(ORD_GROUP_CALL, CALL_ITEM_ID, STATUS_CANCELLED, CALL_TITLE),
        request_item(
            ORD_GROUP_REQ,
            REQ_LINKED_ID,
            Some(DECISION_DECLINE),
            Some(CALL_ITEM_ID),
        ),
        notice_item(ORD_GROUP_NOTICE, NOTICE_ITEM_ID, "Step finished."),
    ];
    let data = projection(vec![run_value(STATUS_RUNNING, false)], items, None);
    composer::setup_thread(&mut visual, window, data);

    let closed_tree = support::a11y_tree(&mut visual);
    let fold_header_id = format!("{FOLD_HEADER_PREFIX}{GROUP_FOLD_KEY}");
    let fold_label = element_aria_label(&closed_tree, &fold_header_id).expect("group fold header");
    assert!(fold_label.contains(LABEL_ONE_COMMAND), "{fold_label}");
    assert!(!fold_label.contains(LABEL_TWO_DIGIT), "{fold_label}");
    assert!(!fold_label.contains(LABEL_REQUEST_WORD), "{fold_label}");
    assert!(fold_label.contains(LABEL_DECLINED), "{fold_label}");

    composer::with_main_view(&mut visual, window, |view, _window, cx| {
        view.open_timeline_folds(&[GROUP_FOLD_KEY.to_string()], cx);
    });
    support::draw(&mut visual);

    let open_tree = support::a11y_tree(&mut visual);
    let tool_header_id = format!("{TOOL_HEADER_PREFIX}{CALL_ITEM_ID}");
    let tool_label = element_aria_label(&open_tree, &tool_header_id).expect("tool row header");
    assert!(tool_label.contains(LABEL_DECLINED), "{tool_label}");
    assert!(!tool_label.contains(STATE_STOPPED), "{tool_label}");
    assert!(!tool_label.contains(STATE_FAILED), "{tool_label}");
    assert_done_status(&open_tree, REQ_LINKED_ID, LABEL_DECLINED, LABEL_CANCELLED);
}

#[test]
fn p4_older_history_page_flips_call_row_to_declined() {
    let initial = vec![command_item(
        ORD_SNAPSHOT_CALL,
        CALL_ITEM_ID,
        STATUS_CANCELLED,
        CALL_TITLE,
    )];
    let mut model = history_model(vec![run_value(STATUS_RUNNING, false)], initial, TOKEN_FIVE);
    assert_eq!(
        tool_state_mark(model.rows(), CALL_ITEM_ID),
        Some(ToolStateMark::Stopped)
    );

    let older = vec![request_item(
        ORD_OLDER_REQ,
        REQ_LINKED_ID,
        Some(DECISION_DECLINE),
        Some(CALL_ITEM_ID),
    )];
    deliver_older_page(&mut model, TOKEN_FIVE, older);

    let group_fold = model.rows().iter().find_map(|row| match row {
        TimelineRow::Fold(fold) if fold.item_id.starts_with(GROUP_FOLD_PREFIX) => {
            Some((fold.item_id.clone(), fold.state_mark))
        }
        _ => None,
    });
    if let Some((key, mark)) = group_fold {
        assert_eq!(mark, Some(ToolStateMark::Declined));
        let _ = model.open_fold_keys(&[key]);
    }
    assert_eq!(
        tool_state_mark(model.rows(), CALL_ITEM_ID),
        Some(ToolStateMark::Declined)
    );
}

#[test]
fn p4_older_history_page_links_call_row_to_newer_declined_request() {
    let initial = vec![
        message_item(ORD_SNAPSHOT_FINAL, FINAL_ITEM_ID, "assistant", "Done."),
        request_item(
            ORD_SNAPSHOT_REQ,
            REQ_LINKED_ID,
            Some(DECISION_DECLINE),
            Some(CALL_ITEM_ID),
        ),
    ];
    let mut model = history_model(vec![run_value(STATUS_COMPLETED, true)], initial, TOKEN_SIX);

    let final_index = row_index_by_id(model.rows(), FINAL_ITEM_ID).expect("final message row");
    let req_index = request_row_index(model.rows(), REQ_LINKED_ID).expect("declined request row");
    assert!(req_index > final_index);

    let older = vec![command_item(
        ORD_OLDER_CALL,
        CALL_ITEM_ID,
        STATUS_CANCELLED,
        CALL_TITLE,
    )];
    deliver_older_page(&mut model, TOKEN_SIX, older);

    let _ = model.open_fold_keys(&[RUN_FOLD_KEY.to_string()]);
    assert_eq!(
        tool_state_mark(model.rows(), CALL_ITEM_ID),
        Some(ToolStateMark::Declined)
    );
    let final_after = row_index_by_id(model.rows(), FINAL_ITEM_ID).expect("final message row");
    let req_after = request_row_index(model.rows(), REQ_LINKED_ID).expect("declined request row");
    assert!(req_after > final_after);
}

fn active_model(items: Vec<Value>) -> TimelineModel {
    let data = ThreadData {
        environment_id: None,
        thread_id: composer::THREAD_ID.to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: None,
        note: None,
        projection: Some(Arc::new(projection(
            vec![run_value(STATUS_RUNNING, false)],
            items,
            None,
        ))),
        item_overrides: None,
    };
    let mut model = TimelineModel::new();
    let _ = model.open_thread(Some(composer::THREAD_ID.to_string()));
    let _ = model.apply_thread_data(Some(&data));
    model
}

fn request_with_kind(ordinal: u64, request_id: &str, kind: &str, link: Option<&str>) -> Value {
    let mut item = request_item(ordinal, request_id, Some(DECISION_DECLINE), link);
    if let Some(body) = item.get_mut("body").and_then(Value::as_object_mut) {
        body.insert("kind".to_string(), json!(kind));
    }
    item
}

fn group_fold(model: &TimelineModel) -> &raktar_app::timeline_folds::FoldRow {
    model
        .rows()
        .iter()
        .find_map(|row| match row {
            TimelineRow::Fold(fold) if fold.kind == FoldKind::Group => Some(fold),
            _ => None,
        })
        .expect("group fold")
}

fn assert_active_declined_case(
    case_name: &str,
    prior_item: Value,
    req_kind: &str,
    expected_label: &str,
    expected_above: Option<&str>,
) {
    let items = vec![
        message_item(ORD_USER, USER_ITEM_ID, "user", "Start run."),
        prior_item,
        request_with_kind(3, REQ_DECLINED_ID, req_kind, Some("missing-call")),
    ];
    let model = active_model(items);
    let fold = group_fold(&model);
    assert_eq!(fold.label, expected_label, "{case_name}");
    assert_eq!(fold.above.as_deref(), expected_above, "{case_name}");
    assert_eq!(
        fold.state_mark,
        Some(ToolStateMark::Declined),
        "{case_name}"
    );
    assert!(!fold.activity_note, "{case_name}");
    assert!(fold.aria_label.ends_with(LABEL_DECLINED), "{case_name}");
    let has_thinking = model
        .rows()
        .iter()
        .any(|row| matches!(row, TimelineRow::Tool(tool) if tool.kind == ToolRowKind::Thinking));
    assert!(has_thinking, "note must stay visible: {case_name}");
}

#[test]
fn p2_active_group_ending_with_declined_request_without_call_shows_kind_and_keeps_note() {
    let thought = timeline_item(
        2,
        "t1",
        "reasoning",
        STATUS_COMPLETED,
        json!({"text": "Checking the diff."}),
    );
    assert_active_declined_case(
        "completed_command",
        command_item(2, CALL_ITEM_ID, STATUS_COMPLETED, CALL_TITLE),
        "command",
        "Command",
        None,
    );
    assert_active_declined_case(
        "thought_with_text",
        thought,
        "file change",
        "File change",
        Some("Checking the diff."),
    );
    assert_active_declined_case(
        "failed_command",
        command_item(2, CALL_ITEM_ID, "failed", CALL_TITLE),
        "file read",
        "File read",
        None,
    );
    let running_items = vec![
        message_item(ORD_USER, USER_ITEM_ID, "user", "Start run."),
        command_item(2, CALL_ITEM_ID, STATUS_RUNNING, CALL_TITLE),
        request_with_kind(3, REQ_DECLINED_ID, "command", None),
    ];
    let running_model = active_model(running_items);
    let fold = group_fold(&running_model);
    assert_eq!(fold.label, CALL_TITLE);
    assert_eq!(fold.state_mark, Some(ToolStateMark::Running));
}
