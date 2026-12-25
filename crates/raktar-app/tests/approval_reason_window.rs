mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use raktar_app::approval_card::{
    APPROVAL_ANSWER_LIVE, APPROVAL_ROW_STATUS_WAITING, ApprovalCard, ApprovalCardInputs,
    ApprovalRow, PendingApprovalRequest,
};
use raktar_app::approval_text::ApprovalText;
use raktar_app::approval_texts::{APPROVAL_REASON_LABEL, hidden_units_text};
use raktar_app::route_view::ThreadData;
use raktar_app::settings_model::SettingsPageId;
use raktar_app::timeline_rows::{TimelineRow, timeline_rows};
use raktar_client::ThreadPhase;
use serde_json::{Value, json};
use support::composer::{
    ENVIRONMENT_ID, THREAD_ID, composer_focused, open_window, setup_thread, with_main_view,
};

const PIXEL_TOLERANCE: f32 = 1.0;
const DRAW_PASSES: usize = 3;
const RUN_ID: &str = "run-1";
const REQUEST_ID: &str = "r1";
const ITEM_ID: &str = "request:r1";
const KIND_COMMAND: &str = "command";
const STATUS_WAITING: &str = "waiting";
const STATUS_COMPLETED: &str = "completed";
const SAMPLE_DETAIL: &str = "cargo test";
const SAMPLE_TIME: &str = "2026-12-23T18:00:00Z";
const ROLE_LABEL: &str = "Label";
const ROLE_LINK: &str = "Link";
const REVISION_TWO: u64 = 2;
const REVISION_THREE: u64 = 3;
const REVISION_FOUR: u64 = 4;
const ORDINAL_FIRST: u64 = 1;
const SPEC_MAX_UTF16_UNITS: usize = 100_000;
const SPEC_END_UTF16_UNITS: usize = 4_000;
const SPEC_REASON_BOX_MAX_HEIGHT: f32 = 160.0;
const ONE_MIB_BYTES: usize = 1_048_576;
const ONE_MIB_TIMEOUT: Duration = Duration::from_secs(5);
const PENDING_REASON_TEXT: &str = "Reason from pending request";
const PLAIN_MARKDOWN_REASON: &str = "See [docs](https://example.test) and **bold** text";
const ORDERED_INVISIBLE_REASON: &str = "keep \u{202E}alpha beta\u{200B} end";
const ENDED_REASON_TEXT: &str = "Should not show on ended row";
const SECRET_REASON: &str = "secret-agent-reason-659";
const SECRET_DETAIL: &str = "secret-agent-detail-659";
const ONE_MIB_PREFIX: &str = "R-PREFIX-\u{202E}hi\u{200B}-";
const ONE_MIB_MIDDLE: &str = "R-MIDDLE-HIDDEN";
const ONE_MIB_TAIL_START: &str = "R-TAIL-START-\u{202E}\u{200B}-";
const ONE_MIB_TAIL_END: &str = "-R-TAIL-END";
const NAME_RLO: &str = "U+202E";
const NAME_ZWSP: &str = "U+200B";

const SELECTOR_CARD: &str = "timeline-approval-card-r1";
const SELECTOR_DETAIL: &str = "timeline-approval-text-r1";
const SELECTOR_DETAIL_HINT: &str = "timeline-approval-hint-r1";
const SELECTOR_REASON_LABEL: &str = "timeline-approval-reason-label-r1";
const SELECTOR_REASON_BOX: &str = "timeline-approval-reason-r1";
const SELECTOR_REASON_HINT: &str = "timeline-approval-reason-hint-r1";
const SELECTOR_APPROVE: &str = "timeline-approval-approve-r1";
const SELECTOR_DECLINE: &str = "timeline-approval-decline-r1";
const SELECTOR_DONE: &str = "timeline-approval-done-r1";
const TAB_LIMIT: usize = 40;
const LATE_FOCUS_REASON: &str = "Late reason added during overlay";
const CHANGED_FOCUS_REASON: &str = "Changed reason during overlay";

fn draw_frames(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
}

fn pending_entry(reason: Option<&str>) -> Value {
    let mut entry = json!({
        "request_id": REQUEST_ID,
        "kind": KIND_COMMAND,
        "state": "pending",
        "answer_state": APPROVAL_ANSWER_LIVE,
        "created_at": SAMPLE_TIME,
    });
    if let (Some(text), Some(map)) = (reason, entry.as_object_mut()) {
        map.insert("reason".to_string(), json!(text));
    }
    entry
}

fn approval_item(detail: &str, reason: Option<&str>, status: &str) -> Value {
    let mut body = json!({
        "request_id": REQUEST_ID,
        "kind": KIND_COMMAND,
        "detail": detail,
        "paths_unknown": false,
        "started_at": SAMPLE_TIME,
    });
    if let (Some(text), Some(map)) = (reason, body.as_object_mut()) {
        map.insert("reason".to_string(), json!(text));
    }
    json!({
        "item_id": ITEM_ID,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ORDINAL_FIRST,
        "type": "approval_request",
        "status": status,
        "body": body,
        "updated_at": SAMPLE_TIME,
    })
}

fn make_projection(pending: Vec<Value>, item: Value) -> Value {
    json!({
        "thread": {"thread_id": THREAD_ID, "title": "Release plan"},
        "runs": [],
        "pending_requests": pending,
        "items": [item],
    })
}

fn push_revision(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    revision: u64,
    body: Value,
) {
    let data = ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Release plan".to_string()),
        note: None,
        projection: Some(Arc::new(body)),
        item_overrides: None,
    };
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(data), cx);
    });
    draw_frames(visual);
}

fn parse_a11y(visual: &mut VisualTestContext) -> (String, Value) {
    let raw = support::a11y_tree(visual);
    let parsed = serde_json::from_str::<Value>(&raw).expect("parse a11y tree json");
    (raw, parsed)
}

fn nodes_iter(root: &Value) -> impl Iterator<Item = &Value> {
    root.get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|map| map.values())
}

fn aria_field<'a>(node: &'a Value, key: &str) -> Option<&'a str> {
    node.get("aria")
        .and_then(|aria| aria.get(key))
        .and_then(Value::as_str)
}

fn any_string_contains_char(value: &Value, needle: char) -> bool {
    match value {
        Value::String(text) => text.contains(needle),
        Value::Array(items) => items
            .iter()
            .any(|item| any_string_contains_char(item, needle)),
        Value::Object(map) => map
            .values()
            .any(|item| any_string_contains_char(item, needle)),
        _ => false,
    }
}

fn any_string_contains_str(value: &Value, needle: &str) -> bool {
    match value {
        Value::String(text) => text.contains(needle),
        Value::Array(items) => items
            .iter()
            .any(|item| any_string_contains_str(item, needle)),
        Value::Object(map) => map
            .values()
            .any(|item| any_string_contains_str(item, needle)),
        _ => false,
    }
}

fn assert_order_in_text(text: &str, parts: &[&str]) {
    let mut previous: Option<usize> = None;
    for part in parts {
        let index = text
            .find(part)
            .unwrap_or_else(|| panic!("missing {part:?} in {text:?}"));
        if let Some(prev) = previous {
            assert!(
                index > prev,
                "part {part:?} at byte {index} did not follow {prev} in {text:?}"
            );
        }
        previous = Some(index);
    }
}

fn assert_no_reason_elements(visual: &mut VisualTestContext, stage: &str) {
    assert!(
        visual.debug_bounds(SELECTOR_REASON_LABEL).is_none(),
        "reason label should be absent for {stage}"
    );
    assert!(
        visual.debug_bounds(SELECTOR_REASON_BOX).is_none(),
        "reason box should be absent for {stage}"
    );
    assert!(
        visual.debug_bounds(SELECTOR_REASON_HINT).is_none(),
        "reason hint should be absent for {stage}"
    );
}

fn card_height(visual: &mut VisualTestContext) -> f32 {
    visual
        .debug_bounds(SELECTOR_CARD)
        .expect("approval card bounds")
        .size
        .height
        .as_f32()
}

fn assert_vertical_below(visual: &mut VisualTestContext, upper: &'static str, lower: &'static str) {
    let upper_bounds = visual
        .debug_bounds(upper)
        .unwrap_or_else(|| panic!("missing bounds {upper}"));
    let lower_bounds = visual
        .debug_bounds(lower)
        .unwrap_or_else(|| panic!("missing bounds {lower}"));
    let upper_bottom = upper_bounds.bottom().as_f32();
    let lower_top = lower_bounds.origin.y.as_f32();
    assert!(
        upper_bottom <= lower_top + PIXEL_TOLERANCE,
        "{upper} bottom {upper_bottom} exceeded {lower} top {lower_top} (tolerance {PIXEL_TOLERANCE})"
    );
}

fn build_one_mib_reason() -> (String, usize) {
    let tail_prefix_units = ONE_MIB_TAIL_START.encode_utf16().count();
    let tail_end_units = ONE_MIB_TAIL_END.encode_utf16().count();
    let tail_fill_units = SPEC_END_UTF16_UNITS - tail_prefix_units - tail_end_units;
    let tail_bytes = ONE_MIB_TAIL_START.len() + tail_fill_units + ONE_MIB_TAIL_END.len();
    let body_budget = ONE_MIB_BYTES - tail_bytes;
    let mut text = String::with_capacity(ONE_MIB_BYTES);
    text.push_str(ONE_MIB_PREFIX);
    let middle_at = body_budget / 2;
    while text.len() < middle_at {
        text.push('a');
    }
    text.push_str(ONE_MIB_MIDDLE);
    while text.len() < body_budget {
        text.push('b');
    }
    text.push_str(ONE_MIB_TAIL_START);
    for _ in 0..tail_fill_units {
        text.push('c');
    }
    text.push_str(ONE_MIB_TAIL_END);
    assert_eq!(
        text.len(),
        ONE_MIB_BYTES,
        "reason byte length must be 1 MiB"
    );
    let hidden = text.encode_utf16().count() - SPEC_MAX_UTF16_UNITS;
    (text, hidden)
}

fn assert_action_in_viewport(
    visual: &mut VisualTestContext,
    selector: &'static str,
    viewport_height: f32,
) {
    let bounds = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing action bounds {selector}"));
    let top = bounds.origin.y.as_f32();
    let bottom = bounds.bottom().as_f32();
    assert!(
        top >= -PIXEL_TOLERANCE && bottom <= viewport_height + PIXEL_TOLERANCE,
        "{selector} vertical span [{top}, {bottom}] outside viewport height {viewport_height}"
    );
}

#[gpui::test]
fn b1_b4_b19_b21_missing_and_blank_reason_show_no_label_box_or_gap(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "reason-missing-blank", |_| {});
    let missing = make_projection(
        vec![pending_entry(None)],
        approval_item(SAMPLE_DETAIL, None, STATUS_WAITING),
    );
    setup_thread(&mut visual, window, missing);
    assert_no_reason_elements(&mut visual, "missing key");
    let missing_height = card_height(&mut visual);
    let empty = make_projection(
        vec![pending_entry(None)],
        approval_item(SAMPLE_DETAIL, Some(""), STATUS_WAITING),
    );
    push_revision(&mut visual, window, REVISION_TWO, empty);
    assert_no_reason_elements(&mut visual, "empty string");
    let empty_height = card_height(&mut visual);
    assert!(
        (empty_height - missing_height).abs() <= PIXEL_TOLERANCE,
        "empty reason height {empty_height} differed from missing height {missing_height}"
    );
    let blank = make_projection(
        vec![pending_entry(None)],
        approval_item(SAMPLE_DETAIL, Some("   \t\n  "), STATUS_WAITING),
    );
    push_revision(&mut visual, window, REVISION_THREE, blank);
    assert_no_reason_elements(&mut visual, "whitespace string");
    let blank_height = card_height(&mut visual);
    assert!(
        (blank_height - missing_height).abs() <= PIXEL_TOLERANCE,
        "blank reason height {blank_height} differed from missing height {missing_height}"
    );
    let from_pending = make_projection(
        vec![pending_entry(Some(PENDING_REASON_TEXT))],
        approval_item(SAMPLE_DETAIL, None, STATUS_WAITING),
    );
    push_revision(&mut visual, window, REVISION_FOUR, from_pending);
    assert!(visual.debug_bounds(SELECTOR_REASON_BOX).is_some());
    assert!(visual.debug_bounds(SELECTOR_REASON_LABEL).is_some());
    let (_raw, root) = parse_a11y(&mut visual);
    assert!(any_string_contains_str(&root, PENDING_REASON_TEXT));
    assert!(any_string_contains_str(&root, APPROVAL_REASON_LABEL));
}

#[gpui::test]
fn b4_reason_apart_from_detail_and_plain_text_no_links(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "reason-plain-text", |_| {});
    let body = make_projection(
        vec![pending_entry(None)],
        approval_item(SAMPLE_DETAIL, Some(PLAIN_MARKDOWN_REASON), STATUS_WAITING),
    );
    setup_thread(&mut visual, window, body);
    assert_vertical_below(&mut visual, SELECTOR_DETAIL, SELECTOR_REASON_LABEL);
    assert_vertical_below(&mut visual, SELECTOR_REASON_LABEL, SELECTOR_REASON_BOX);
    assert_vertical_below(&mut visual, SELECTOR_REASON_BOX, SELECTOR_APPROVE);
    let (_raw, root) = parse_a11y(&mut visual);
    assert!(
        nodes_iter(&root).all(|node| aria_field(node, "role") != Some(ROLE_LINK)),
        "reason markdown must not produce link nodes"
    );
    let matched = nodes_iter(&root).find(|node| {
        aria_field(node, "role") == Some(ROLE_LABEL)
            && aria_field(node, "label") == Some(PLAIN_MARKDOWN_REASON)
            && aria_field(node, "value") == Some(PLAIN_MARKDOWN_REASON)
    });
    assert!(
        matched.is_some(),
        "expected plain Label node with matching label and value for markdown reason"
    );
}

#[gpui::test]
fn b31_b34_a18_screen_reader_reads_reason_once_with_named_chars_in_order(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "reason-sr-once", |_| {});
    let body = make_projection(
        vec![pending_entry(None)],
        approval_item(
            SAMPLE_DETAIL,
            Some(ORDERED_INVISIBLE_REASON),
            STATUS_WAITING,
        ),
    );
    setup_thread(&mut visual, window, body);
    let (raw, root) = parse_a11y(&mut visual);
    let matches: Vec<&Value> = nodes_iter(&root)
        .filter(|node| {
            aria_field(node, "label").is_some_and(|text| text.contains("alpha beta"))
                || aria_field(node, "value").is_some_and(|text| text.contains("alpha beta"))
        })
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected exactly one accessible node for reason, found {}: {matches:?}",
        matches.len()
    );
    let node = matches[0];
    assert_eq!(aria_field(node, "role"), Some(ROLE_LABEL));
    let label = aria_field(node, "label").expect("reason aria label");
    let value = aria_field(node, "value").expect("reason aria value");
    assert_eq!(label, value, "reason aria label and value must match");
    assert_order_in_text(value, &["keep ", NAME_RLO, "alpha beta", NAME_ZWSP, " end"]);
    assert!(
        !any_string_contains_char(&root, '\u{202E}') && !raw.contains('\u{202E}'),
        "raw U+202E leaked into accessibility tree"
    );
    assert!(
        !any_string_contains_char(&root, '\u{200B}') && !raw.contains('\u{200B}'),
        "raw U+200B leaked into accessibility tree"
    );
}

#[gpui::test]
fn b19_b21_b29_b30_a10_one_mib_reason_keeps_height_actions_visible_and_fast(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_window(cx, "reason-one-mib", |_| {});
    let (reason, hidden_units) = build_one_mib_reason();
    let body = make_projection(
        vec![pending_entry(None)],
        approval_item(SAMPLE_DETAIL, Some(&reason), STATUS_WAITING),
    );
    let started = Instant::now();
    setup_thread(&mut visual, window, body);
    let elapsed = started.elapsed();
    assert!(
        elapsed < ONE_MIB_TIMEOUT,
        "1 MiB reason render took {elapsed:?}, limit {ONE_MIB_TIMEOUT:?}"
    );
    let box_height = visual
        .debug_bounds(SELECTOR_REASON_BOX)
        .expect("reason box bounds")
        .size
        .height
        .as_f32();
    assert!(
        box_height <= SPEC_REASON_BOX_MAX_HEIGHT + PIXEL_TOLERANCE,
        "1 MiB reason box height {box_height} exceeded {}",
        SPEC_REASON_BOX_MAX_HEIGHT + PIXEL_TOLERANCE
    );
    assert!(visual.debug_bounds(SELECTOR_REASON_HINT).is_some());
    let viewport_height = visual.update(|win, _| win.viewport_size().height.as_f32());
    assert_action_in_viewport(&mut visual, SELECTOR_APPROVE, viewport_height);
    assert_action_in_viewport(&mut visual, SELECTOR_DECLINE, viewport_height);
    let (raw, root) = parse_a11y(&mut visual);
    let value = nodes_iter(&root)
        .filter_map(|node| aria_field(node, "value"))
        .find(|text| text.contains("R-PREFIX-"))
        .expect("accessible value for 1 MiB reason");
    let cut_note = hidden_units_text(hidden_units);
    assert!(value.contains(NAME_RLO) && value.contains(NAME_ZWSP));
    assert!(value.contains(&cut_note), "missing cut note {cut_note:?}");
    assert!(value.contains(ONE_MIB_TAIL_END));
    assert!(
        !value.contains(ONE_MIB_MIDDLE),
        "dropped middle marker leaked"
    );
    assert!(!raw.contains('\u{202E}') && !raw.contains('\u{200B}'));
}

fn focused_element_id(visual: &mut VisualTestContext) -> Option<String> {
    let (_raw, root) = parse_a11y(visual);
    let focus_key = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(focus_key)?
        .get("element_id")?
        .as_str()
        .map(|raw| support::normalize_element_id(raw).to_string())
}

fn tab_until_selector(visual: &mut VisualTestContext, selector: &str) {
    for _ in 0..TAB_LIMIT {
        if focused_element_id(visual).as_deref() == Some(selector) {
            return;
        }
        support::press(visual, "tab");
        draw_frames(visual);
    }
    panic!("Tab did not reach {selector} within {TAB_LIMIT} presses");
}

fn assert_box_within_cap(visual: &mut VisualTestContext, selector: &'static str) {
    let height = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing bounds {selector}"))
        .size
        .height
        .as_f32();
    assert!(
        height <= SPEC_REASON_BOX_MAX_HEIGHT + PIXEL_TOLERANCE,
        "{selector} height {height} exceeded {}",
        SPEC_REASON_BOX_MAX_HEIGHT + PIXEL_TOLERANCE
    );
}

#[gpui::test]
fn b19_b29_dual_one_mib_detail_and_reason_keep_heights_and_actions_in_view(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_window(cx, "reason-dual-one-mib", |_| {});
    let detail = "d".repeat(ONE_MIB_BYTES);
    let (reason, _hidden) = build_one_mib_reason();
    let body = make_projection(
        vec![pending_entry(None)],
        approval_item(&detail, Some(&reason), STATUS_WAITING),
    );
    let started = Instant::now();
    setup_thread(&mut visual, window, body);
    let elapsed = started.elapsed();
    assert!(
        elapsed < ONE_MIB_TIMEOUT,
        "dual 1 MiB render took {elapsed:?}, limit {ONE_MIB_TIMEOUT:?}"
    );
    assert_box_within_cap(&mut visual, SELECTOR_DETAIL);
    assert_box_within_cap(&mut visual, SELECTOR_REASON_BOX);
    assert!(visual.debug_bounds(SELECTOR_DETAIL_HINT).is_some());
    assert!(visual.debug_bounds(SELECTOR_REASON_HINT).is_some());
    let viewport_height = visual.update(|win, _| win.viewport_size().height.as_f32());
    assert_action_in_viewport(&mut visual, SELECTOR_APPROVE, viewport_height);
    assert_action_in_viewport(&mut visual, SELECTOR_DECLINE, viewport_height);
}

fn assert_overlay_close_moves_to_composer(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    revision: u64,
    next_reason: &str,
) {
    tab_until_selector(visual, SELECTOR_APPROVE);
    with_main_view(visual, window, |view, win, cx| {
        view.open_settings(Some(SettingsPageId::BasicPreferences), win, cx);
    });
    draw_frames(visual);
    let updated = make_projection(
        vec![pending_entry(Some(next_reason))],
        approval_item(SAMPLE_DETAIL, Some(next_reason), STATUS_WAITING),
    );
    push_revision(visual, window, revision, updated);
    support::press(visual, "escape");
    draw_frames(visual);
    assert!(
        composer_focused(visual, window),
        "focus must move to composer when reason changes to {next_reason:?}"
    );
    assert_ne!(
        focused_element_id(visual).as_deref(),
        Some(SELECTOR_APPROVE),
        "focus must not return to Approve after reason change"
    );
}

#[gpui::test]
fn b4_changed_or_late_reason_moves_focus_return_from_approve_to_composer(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "reason-focus-return", |_| {});
    let initial = make_projection(
        vec![pending_entry(None)],
        approval_item(SAMPLE_DETAIL, None, STATUS_WAITING),
    );
    setup_thread(&mut visual, window, initial);
    assert_overlay_close_moves_to_composer(&mut visual, window, REVISION_TWO, LATE_FOCUS_REASON);
    assert_overlay_close_moves_to_composer(
        &mut visual,
        window,
        REVISION_THREE,
        CHANGED_FOCUS_REASON,
    );
}

#[gpui::test]
fn b11_b18_answered_row_omits_reason(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "reason-ended-row", |_| {});
    let body = make_projection(
        Vec::new(),
        approval_item(SAMPLE_DETAIL, Some(ENDED_REASON_TEXT), STATUS_COMPLETED),
    );
    setup_thread(&mut visual, window, body);
    assert!(visual.debug_bounds(SELECTOR_DONE).is_some());
    assert!(visual.debug_bounds(SELECTOR_REASON_BOX).is_none());
    assert!(visual.debug_bounds(SELECTOR_REASON_LABEL).is_none());
    let (_raw, root) = parse_a11y(&mut visual);
    assert!(
        !any_string_contains_str(&root, ENDED_REASON_TEXT),
        "ended approval row must omit reason text"
    );
}

fn sample_secret_row() -> (PendingApprovalRequest, ApprovalRow) {
    let record = PendingApprovalRequest {
        request_id: REQUEST_ID.to_string(),
        kind: KIND_COMMAND.to_string(),
        answer_state: APPROVAL_ANSWER_LIVE.to_string(),
        reason: Some(SECRET_REASON.to_string()),
    };
    let row = ApprovalRow {
        item_id: ITEM_ID.to_string(),
        run_id: Some(RUN_ID.to_string()),
        request_id: REQUEST_ID.to_string(),
        kind: KIND_COMMAND.to_string(),
        detail: SECRET_DETAIL.to_string(),
        paths_unknown: false,
        reason: Some(SECRET_REASON.to_string()),
        status: APPROVAL_ROW_STATUS_WAITING.to_string(),
        approval_decision: None,
        tool_item_id: None,
        pending: Some(record.clone()),
    };
    (record, row)
}

fn row_reason_for(pending_reason: Option<&str>, body_reason: Option<Value>) -> Option<String> {
    let mut item = approval_item(SAMPLE_DETAIL, None, STATUS_WAITING);
    if let (Some(value), Some(body)) = (
        body_reason,
        item.get_mut("body").and_then(Value::as_object_mut),
    ) {
        body.insert("reason".to_string(), value);
    }
    let thread = json!({"thread_id": THREAD_ID, "title": "Release plan"});
    let rows = timeline_rows(
        &thread,
        &[],
        &[pending_entry(pending_reason)],
        &[item],
        None,
    );
    rows.into_iter()
        .find_map(|row| match row {
            TimelineRow::Approval(approval) => Some(approval.reason),
            _ => None,
        })
        .expect("approval row")
}

#[test]
fn b1_b4_row_body_owns_reason_and_record_only_fills_missing_key() {
    assert_eq!(
        row_reason_for(Some("Old record reason"), Some(Value::Null)),
        None,
        "explicit null on row body must clear reason"
    );
    assert_eq!(
        row_reason_for(Some("Old record reason"), Some(json!("   \t\n "))),
        None,
        "blank text on row body must clear reason"
    );
    assert_eq!(
        row_reason_for(Some("Old record reason"), Some(json!("New row reason"))),
        Some("New row reason".to_string()),
        "row body change must replace old record reason"
    );
    assert_eq!(
        row_reason_for(Some("Only record reason"), None),
        Some("Only record reason".to_string()),
        "pending record fills reason when row body omits key"
    );
    assert_eq!(
        row_reason_for(Some("Record loses"), Some(json!("Row wins"))),
        Some("Row wins".to_string()),
        "row body wins when body and pending record differ"
    );
}

#[test]
fn b4_no_reason_in_debug_form() {
    let (record, row) = sample_secret_row();
    let inputs = ApprovalCardInputs {
        row: &row,
        record: &record,
        has_state_operate: true,
        connection_ready: true,
        answer_unavailable: false,
        running_answer: None,
        failed_answer: None,
    };
    let card = ApprovalCard::build(inputs.clone());
    let parsed = ApprovalText::parse(SECRET_REASON);
    let timeline_row = TimelineRow::Approval(row.clone());
    let forms = [
        ("PendingApprovalRequest", format!("{record:?}")),
        ("ApprovalRow", format!("{row:?}")),
        ("ApprovalCardInputs", format!("{inputs:?}")),
        ("ApprovalCard", format!("{card:?}")),
        ("ApprovalText", format!("{parsed:?}")),
        ("TimelineRow::Approval", format!("{timeline_row:?}")),
    ];
    for (name, debug_text) in forms {
        assert!(
            !debug_text.contains(SECRET_REASON),
            "{name} debug output leaked reason"
        );
        assert!(
            !debug_text.contains(SECRET_DETAIL),
            "{name} debug output leaked detail"
        );
    }
}
