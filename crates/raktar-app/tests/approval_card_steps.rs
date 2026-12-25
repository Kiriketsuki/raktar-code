mod support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerError, ApprovalAnswerPort};
use raktar_app::approval_texts::{
    APPROVAL_CONNECTION_NOT_READY_REASON, APPROVAL_STALE_NOTICE, APPROVAL_STATUS_COMPLETED,
    answer_error_text, approve_action_label, decline_action_label, hidden_units_text,
};
use raktar_app::route_view::ThreadData;
use raktar_app::shared_texts::DISABLED_DESCRIPTION;
use raktar_app::texts::{
    TIMELINE_STATUS_CANCELLED, TIMELINE_STATUS_FAILED, TIMELINE_STATUS_INTERRUPTED,
};
use raktar_client::{ApprovalDecision, ThreadPhase};
use serde_json::{Value, json};
use support::composer::{
    ENVIRONMENT_ID, THREAD_ID, connected_snapshot, open_window, reconnecting_snapshot,
    setup_thread, with_main_view,
};

type RecordedCalls = Rc<RefCell<Vec<ApprovalAnswerCall>>>;

const PIXEL_TOLERANCE: f32 = 1.0;
const DRAW_PASSES: usize = 3;
const RUN_ID: &str = "run-1";
const KIND_COMMAND: &str = "command";
const KIND_FILE_CHANGE: &str = "file change";
const ANSWER_LIVE: &str = "live";
const ANSWER_UNAVAILABLE: &str = "unavailable";
const ROLE_BUTTON: &str = "Button";
const SPEC_MAX_UTF16_UNITS: usize = 100_000;
const SPEC_END_UTF16_UNITS: usize = 4_000;
const SPEC_DETAIL_BOX_MAX_HEIGHT: f32 = 160.0;
const OVER_LIMIT_EXTRA: usize = 50;
const LONG_DETAIL_UNITS: usize = SPEC_MAX_UTF16_UNITS + OVER_LIMIT_EXTRA;
const LONG_PREFIX: &str = "PREFIX-START-";
const LONG_MIDDLE: &str = "MIDDLE-DROPPED-MARK";
const LONG_TAIL_START: &str = "TAIL-START-";
const LONG_TAIL_END: &str = "-TAIL-END";
const SECOND_REVISION: u64 = 2;
const ORDINAL_FIRST: u64 = 1;
const ORDINAL_SECOND: u64 = 2;
const ORDINAL_THIRD: u64 = 3;
const END_ROW_DETAIL: &str = "cargo check-end-text";
const REFUSED_REASON: &str = "invalid-request";
const SAMPLE_TIME: &str = "2026-12-23T18:00:00Z";
const REASON_LEFT_TO_RIGHT: &str = "allow \u{202E}first second\u{200B} now";
const CARRIAGE_RETURN_DETAIL: &str = "before\rafter\r\nend";
const CARRIAGE_RETURN_EXPECTED: &str = "before\\rafter\\r\nend";
const END_CASES: [(&str, ApprovalDecision, &str); 4] = [
    (
        "completed",
        ApprovalDecision::Approve,
        APPROVAL_STATUS_COMPLETED,
    ),
    (
        "cancelled",
        ApprovalDecision::Decline,
        TIMELINE_STATUS_CANCELLED,
    ),
    (
        "interrupted",
        ApprovalDecision::Approve,
        TIMELINE_STATUS_INTERRUPTED,
    ),
    ("failed", ApprovalDecision::Decline, TIMELINE_STATUS_FAILED),
];

struct RecordingPort {
    calls: RecordedCalls,
}

impl RecordingPort {
    fn new() -> (Self, RecordedCalls) {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let port = Self {
            calls: Rc::clone(&calls),
        };
        (port, calls)
    }
}

impl ApprovalAnswerPort for RecordingPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.calls.borrow_mut().push(call);
        Ok(())
    }
}

fn draw_frames(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
}

fn install_port(visual: &mut VisualTestContext, window: AnyWindowHandle) -> RecordedCalls {
    let (port, calls) = RecordingPort::new();
    with_main_view(visual, window, |view, _window, cx| {
        view.set_timeline_answer_port(Box::new(port), cx);
    });
    calls
}

fn pending_entry(request_id: &str, kind: &str, answer_state: &str) -> Value {
    json!({
        "request_id": request_id,
        "kind": kind,
        "state": "pending",
        "answer_state": answer_state,
        "created_at": SAMPLE_TIME,
    })
}

fn approval_item(
    request_id: &str,
    kind: &str,
    detail: &str,
    reason: Option<&str>,
    status: &str,
    ordinal: u64,
) -> Value {
    json!({
        "item_id": format!("request:{request_id}"),
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": "approval_request",
        "status": status,
        "body": {
            "request_id": request_id,
            "kind": kind,
            "detail": detail,
            "reason": reason,
            "paths_unknown": false,
            "started_at": SAMPLE_TIME,
        },
        "updated_at": SAMPLE_TIME,
    })
}

fn message_item(id: &str, role: &str, text: &str, ordinal: u64) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {
            "role": role,
            "maker": role,
            "text": text,
            "created_at": SAMPLE_TIME,
        },
        "updated_at": SAMPLE_TIME,
    })
}

fn projection(pending: Vec<Value>, items: Vec<Value>) -> Value {
    json!({
        "thread": {"thread_id": THREAD_ID, "title": "Release plan"},
        "runs": [],
        "pending_requests": pending,
        "items": items,
    })
}

fn thread_data_rev(revision: u64, body: Value) -> ThreadData {
    ThreadData {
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
    }
}

fn push_thread_rev(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    revision: u64,
    body: Value,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data_rev(revision, body)), cx);
    });
    draw_frames(visual);
}

fn click_selector(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing click target {selector}"));
    visual.simulate_click(bounds.center(), Modifiers::default());
    draw_frames(visual);
}

fn recorded_calls(calls: &RecordedCalls) -> Vec<ApprovalAnswerCall> {
    calls.borrow().clone()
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

fn find_value_containing<'a>(root: &'a Value, needle: &str) -> &'a str {
    nodes_iter(root)
        .filter_map(|node| aria_field(node, "value"))
        .find(|value| value.contains(needle))
        .unwrap_or_else(|| panic!("no a11y value contains {needle:?}"))
}

fn has_exact_label(root: &Value, expected: &str) -> bool {
    nodes_iter(root).any(|node| aria_field(node, "label") == Some(expected))
}

fn has_exact_value(root: &Value, expected: &str) -> bool {
    nodes_iter(root).any(|node| aria_field(node, "value") == Some(expected))
}

fn assert_button_disabled(root: &Value, label: &str, expected: bool) {
    let node = nodes_iter(root)
        .find(|node| {
            aria_field(node, "role") == Some(ROLE_BUTTON)
                && aria_field(node, "label") == Some(label)
        })
        .unwrap_or_else(|| panic!("missing button node for label {label:?}"));
    let disabled = aria_field(node, "description") == Some(DISABLED_DESCRIPTION);
    assert_eq!(
        disabled,
        expected,
        "button {label:?} disabled state mismatch: description={:?}",
        aria_field(node, "description")
    );
}

fn any_string_contains(value: &Value, needle: char) -> bool {
    match value {
        Value::String(text) => text.contains(needle),
        Value::Array(items) => items.iter().any(|item| any_string_contains(item, needle)),
        Value::Object(map) => map.values().any(|item| any_string_contains(item, needle)),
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

fn build_detail_with_units(total_units: usize, cut_marker: Option<&str>) -> (String, String) {
    let start_len = SPEC_MAX_UTF16_UNITS - SPEC_END_UTF16_UNITS;
    let extra = total_units.saturating_sub(SPEC_MAX_UTF16_UNITS);
    let mut text = String::with_capacity(total_units);
    text.push_str(LONG_PREFIX);
    while text.len() < start_len {
        text.push('a');
    }
    if let Some(marker) = cut_marker {
        text.push_str(marker);
    }
    while text.len() < start_len + extra {
        text.push('b');
    }
    let tail_start = text.len();
    text.push_str(LONG_TAIL_START);
    let fill_end = total_units - LONG_TAIL_END.len();
    while text.len() < fill_end {
        text.push('c');
    }
    text.push_str(LONG_TAIL_END);
    assert_eq!(text.encode_utf16().count(), total_units);
    let tail = text[tail_start..].to_string();
    assert_eq!(tail.encode_utf16().count(), SPEC_END_UTF16_UNITS);
    (text, tail)
}

fn build_long_detail() -> (String, String) {
    build_detail_with_units(LONG_DETAIL_UNITS, Some(LONG_MIDDLE))
}

fn single_command_projection(detail: &str, reason: Option<&str>, answer_state: &str) -> Value {
    projection(
        vec![pending_entry("r1", KIND_COMMAND, answer_state)],
        vec![approval_item(
            "r1",
            KIND_COMMAND,
            detail,
            reason,
            "waiting",
            ORDINAL_FIRST,
        )],
    )
}

fn two_requests_projection() -> Value {
    projection(
        vec![
            pending_entry("r1", KIND_COMMAND, ANSWER_LIVE),
            pending_entry("r2", KIND_FILE_CHANGE, ANSWER_LIVE),
        ],
        vec![
            approval_item(
                "r1",
                KIND_COMMAND,
                "cargo test",
                None,
                "waiting",
                ORDINAL_FIRST,
            ),
            approval_item(
                "r2",
                KIND_FILE_CHANGE,
                "/work/notes.txt",
                None,
                "waiting",
                ORDINAL_SECOND,
            ),
        ],
    )
}

fn between_messages_projection(pending: Vec<Value>, approval_status: &str, detail: &str) -> Value {
    let items = vec![
        message_item("u1", "user", "first question", ORDINAL_FIRST),
        approval_item(
            "r1",
            KIND_COMMAND,
            detail,
            None,
            approval_status,
            ORDINAL_SECOND,
        ),
        message_item("a1", "assistant", "later answer", ORDINAL_THIRD),
    ];
    projection(pending, items)
}

fn assert_vertical_order(
    visual: &mut VisualTestContext,
    top_sel: &'static str,
    mid_sel: &'static str,
    bot_sel: &'static str,
) {
    let top = visual
        .debug_bounds(top_sel)
        .unwrap_or_else(|| panic!("missing bounds {top_sel}"));
    let mid = visual
        .debug_bounds(mid_sel)
        .unwrap_or_else(|| panic!("missing bounds {mid_sel}"));
    let bot = visual
        .debug_bounds(bot_sel)
        .unwrap_or_else(|| panic!("missing bounds {bot_sel}"));
    let top_bottom = top.bottom().as_f32();
    let mid_top = mid.origin.y.as_f32();
    let mid_bottom = mid.bottom().as_f32();
    let bot_top = bot.origin.y.as_f32();
    assert!(
        top_bottom <= mid_top + PIXEL_TOLERANCE,
        "{top_sel} bottom {top_bottom} exceeded {mid_sel} top {mid_top}"
    );
    assert!(
        mid_bottom <= bot_top + PIXEL_TOLERANCE,
        "{mid_sel} bottom {mid_bottom} exceeded {bot_sel} top {bot_top}"
    );
}

fn send_decision_for_r1(
    visual: &mut VisualTestContext,
    calls: &RecordedCalls,
    decision: ApprovalDecision,
) {
    let action_selector = match decision {
        ApprovalDecision::Approve => "timeline-approval-approve-r1",
        ApprovalDecision::Decline => "timeline-approval-decline-r1",
    };
    click_selector(visual, action_selector);
    let sent = recorded_calls(calls);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].input.request_id, "r1");
    assert_eq!(sent[0].input.decision, decision);
}

fn assert_ended_row_visible(
    visual: &mut VisualTestContext,
    status: &str,
    expected_status_word: &str,
) {
    assert!(
        visual.debug_bounds("timeline-approval-card-r1").is_none(),
        "pending card stayed visible for status {status}"
    );
    let done_row = visual
        .debug_bounds("timeline-approval-done-r1")
        .expect("done row");
    assert!(
        visual
            .debug_bounds("timeline-approval-done-text-r1")
            .is_some(),
        "done text missing for status {status}"
    );
    let status_bounds = visual
        .debug_bounds("timeline-approval-done-status-r1")
        .expect("done status label bounds");
    assert!(
        status_bounds.origin.y.as_f32() >= done_row.origin.y.as_f32() - PIXEL_TOLERANCE
            && status_bounds.bottom().as_f32() <= done_row.bottom().as_f32() + PIXEL_TOLERANCE,
        "done status label outside row for {status}"
    );
    assert_vertical_order(
        visual,
        "timeline-row-u1",
        "timeline-approval-done-r1",
        "timeline-row-a1",
    );
    let (_raw, root) = parse_a11y(visual);
    assert!(
        has_exact_value(&root, END_ROW_DETAIL),
        "done row text missing in a11y tree for status {status}"
    );
    assert!(
        has_exact_label(&root, expected_status_word),
        "done status word {expected_status_word:?} missing in a11y tree for status {status}"
    );
}

fn assert_end_status_keeps_place(
    cx: &mut TestAppContext,
    status: &str,
    decision: ApprovalDecision,
    expected_status_word: &str,
) {
    let name = format!("end-kind-{status}");
    let (_dir, window, mut visual) = open_window(cx, &name, |_| {});
    let waiting = between_messages_projection(
        vec![pending_entry("r1", KIND_COMMAND, ANSWER_LIVE)],
        "waiting",
        END_ROW_DETAIL,
    );
    setup_thread(&mut visual, window, waiting);
    let calls = install_port(&mut visual, window);
    assert!(visual.debug_bounds("timeline-approval-card-r1").is_some());
    assert_vertical_order(
        &mut visual,
        "timeline-row-u1",
        "timeline-approval-card-r1",
        "timeline-row-a1",
    );
    send_decision_for_r1(&mut visual, &calls, decision);
    let ended = between_messages_projection(Vec::new(), status, END_ROW_DETAIL);
    push_thread_rev(&mut visual, window, SECOND_REVISION, ended);
    assert_ended_row_visible(&mut visual, status, expected_status_word);
    visual.update(|win, _| win.remove_window());
    drop(visual);
    cx.run_until_parked();
}

// Answer a question. Show invisible character names in the reason in order. 12 A1, A18, B4, B34.
#[gpui::test]
fn reason_names_invisible_chars_in_order(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "reason-names", |_| {});
    let body = single_command_projection("cargo test", Some(REASON_LEFT_TO_RIGHT), ANSWER_LIVE);
    setup_thread(&mut visual, window, body);
    assert!(visual.debug_bounds("timeline-approval-reason-r1").is_some());
    let (_raw, root) = parse_a11y(&mut visual);
    let label = find_value_containing(&root, "first second");
    assert!(label.contains("U+202E"), "missing U+202E in {label:?}");
    assert!(label.contains("U+200B"), "missing U+200B in {label:?}");
    assert!(
        !label.contains('\u{202E}') && !label.contains('\u{200B}'),
        "raw hidden char leaked into reason label {label:?}"
    );
    assert!(!any_string_contains(&root, '\u{202E}'));
    assert!(!any_string_contains(&root, '\u{200B}'));
    assert_order_in_text(
        label,
        &["allow ", "U+202E", "first second", "U+200B", " now"],
    );
}

// Answer a question. Hide actions and show stale notice for unavailable requests. 12 A5, B17.
#[gpui::test]
fn unavailable_request_shows_stale_notice_and_hides_actions(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "stale-initial", |_| {});
    let body = single_command_projection("cargo test", None, ANSWER_UNAVAILABLE);
    setup_thread(&mut visual, window, body);
    assert!(visual.debug_bounds("timeline-approval-card-r1").is_some());
    assert!(visual.debug_bounds("timeline-approval-stale-r1").is_some());
    assert!(
        visual
            .debug_bounds("timeline-approval-approve-r1")
            .is_none()
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-decline-r1")
            .is_none()
    );
    let (_raw, root) = parse_a11y(&mut visual);
    assert!(has_exact_label(&root, APPROVAL_STALE_NOTICE));
}

// Answer a question. Switch live card to stale notice on unavailable error. 12 A5, B17, E3.
#[gpui::test]
fn request_unavailable_error_switches_live_card_to_stale(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "stale-after-error", |_| {});
    setup_thread(
        &mut visual,
        window,
        single_command_projection("cargo test", None, ANSWER_LIVE),
    );
    let calls = install_port(&mut visual, window);
    assert!(visual.debug_bounds("timeline-approval-stale-r1").is_none());
    assert!(
        visual
            .debug_bounds("timeline-approval-approve-r1")
            .is_some()
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-decline-r1")
            .is_some()
    );
    click_selector(&mut visual, "timeline-approval-approve-r1");
    let first = recorded_calls(&calls);
    assert_eq!(first.len(), 1);
    let command_id = first[0].command_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(
            &command_id,
            Err(ApprovalAnswerError::RequestUnavailable),
            cx,
        );
    });
    draw_frames(&mut visual);
    assert!(visual.debug_bounds("timeline-approval-stale-r1").is_some());
    assert!(visual.debug_bounds("timeline-approval-error-r1").is_none());
    assert!(
        visual
            .debug_bounds("timeline-approval-approve-r1")
            .is_none()
    );
    assert!(
        visual
            .debug_bounds("timeline-approval-decline-r1")
            .is_none()
    );
    let (_raw, root) = parse_a11y(&mut visual);
    assert!(has_exact_label(&root, APPROVAL_STALE_NOTICE));
}

// Answer a question. Keep ended row text, place and status word after Approve or Decline. 12 A3, A4, A6, B7, B11, B13, B14, B15, B16, B18.
#[gpui::test]
fn ended_request_keeps_text_and_place_for_all_four_end_kinds(cx: &mut TestAppContext) {
    for (status, decision, expected_word) in END_CASES {
        assert_end_status_keeps_place(cx, status, decision, expected_word);
    }
}

// Answer a question. Show independent cards and actions for two requests. 12 A12, B6, B7, B12, B23, B24, B25.
#[gpui::test]
fn two_waiting_requests_have_independent_cards_and_actions(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "two-cards", |_| {});
    setup_thread(&mut visual, window, two_requests_projection());
    let calls = install_port(&mut visual, window);
    assert!(visual.debug_bounds("timeline-approval-card-r1").is_some());
    assert!(visual.debug_bounds("timeline-approval-card-r2").is_some());
    let approve_cmd = approve_action_label(KIND_COMMAND);
    let decline_cmd = decline_action_label(KIND_COMMAND);
    let approve_file = approve_action_label(KIND_FILE_CHANGE);
    let decline_file = decline_action_label(KIND_FILE_CHANGE);
    let (_raw, before) = parse_a11y(&mut visual);
    assert_button_disabled(&before, &approve_cmd, false);
    assert_button_disabled(&before, &decline_cmd, false);
    assert_button_disabled(&before, &approve_file, false);
    assert_button_disabled(&before, &decline_file, false);
    click_selector(&mut visual, "timeline-approval-approve-r1");
    let first = recorded_calls(&calls);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].input.request_id, "r1");
    assert_eq!(first[0].input.decision, ApprovalDecision::Approve);
    let (_raw, after_first) = parse_a11y(&mut visual);
    assert_button_disabled(&after_first, &approve_cmd, true);
    assert_button_disabled(&after_first, &decline_cmd, true);
    assert_button_disabled(&after_first, &approve_file, false);
    assert_button_disabled(&after_first, &decline_file, false);
    click_selector(&mut visual, "timeline-approval-decline-r1");
    assert_eq!(recorded_calls(&calls).len(), 1);
    click_selector(&mut visual, "timeline-approval-decline-r2");
    let second = recorded_calls(&calls);
    assert_eq!(second.len(), 2);
    assert_eq!(second[1].input.request_id, "r2");
    assert_eq!(second[1].input.decision, ApprovalDecision::Decline);
    let (_raw, after_second) = parse_a11y(&mut visual);
    assert_button_disabled(&after_second, &approve_file, true);
    assert_button_disabled(&after_second, &decline_file, true);
}

// Answer a question. Cut detail over limit and keep start and tail. 12 A16, B29, B30, B31.
#[gpui::test]
fn long_detail_over_limit_cuts_middle_and_keeps_tail(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "long-detail", |_| {});
    let (detail, tail) = build_long_detail();
    setup_thread(
        &mut visual,
        window,
        single_command_projection(&detail, None, ANSWER_LIVE),
    );
    let bounds = visual
        .debug_bounds("timeline-approval-text-r1")
        .expect("detail text box");
    let height = bounds.size.height.as_f32();
    assert!(
        (height - SPEC_DETAIL_BOX_MAX_HEIGHT).abs() <= PIXEL_TOLERANCE,
        "detail box height {height} differed from spec limit {SPEC_DETAIL_BOX_MAX_HEIGHT}"
    );
    assert!(visual.debug_bounds("timeline-approval-hint-r1").is_some());
    let (_raw, root) = parse_a11y(&mut visual);
    let label = find_value_containing(&root, LONG_PREFIX);
    let cut_note = hidden_units_text(OVER_LIMIT_EXTRA);
    assert!(label.contains(&cut_note), "missing cut note {cut_note:?}");
    assert!(label.contains(&tail), "missing full tail in detail label");
    assert!(!label.contains(LONG_MIDDLE), "dropped middle text leaked");
    assert_order_in_text(label, &[LONG_PREFIX, &cut_note, &tail]);
}

// Answer a question. Show 100,000 units uncut and cut 100,001 by one while keeping the last 4,000. 12 A16, B29, B30.
#[gpui::test]
fn detail_border_keeps_100000_uncut_and_cuts_100001_by_one(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "detail-border", |_| {});
    let (at_limit, at_tail) = build_detail_with_units(SPEC_MAX_UTF16_UNITS, None);
    setup_thread(
        &mut visual,
        window,
        single_command_projection(&at_limit, None, ANSWER_LIVE),
    );
    let (_raw, at_root) = parse_a11y(&mut visual);
    let at_label = find_value_containing(&at_root, LONG_PREFIX);
    assert_eq!(at_label.len(), SPEC_MAX_UTF16_UNITS);
    assert!(at_label.ends_with(&at_tail));
    assert!(!at_label.contains(&hidden_units_text(1)));

    let (one_over, over_tail) = build_detail_with_units(SPEC_MAX_UTF16_UNITS + 1, Some("Z"));
    push_thread_rev(
        &mut visual,
        window,
        SECOND_REVISION,
        single_command_projection(&one_over, None, ANSWER_LIVE),
    );
    let (_raw, over_root) = parse_a11y(&mut visual);
    let over_label = find_value_containing(&over_root, LONG_PREFIX);
    let cut_one = hidden_units_text(1);
    assert!(
        over_label.contains(&cut_one),
        "missing cut note {cut_one:?}"
    );
    assert!(over_label.ends_with(&over_tail), "missing last 4,000 units");
    assert!(!over_label.contains('Z'), "dropped single unit leaked");
    assert_order_in_text(over_label, &[LONG_PREFIX, &cut_one, &over_tail]);
}

// Answer a question. Show carriage return by name with no raw character. 12 A16, B31, B34.
#[gpui::test]
fn detail_with_carriage_return_shows_name_only(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "carriage-return", |_| {});
    let body = single_command_projection(CARRIAGE_RETURN_DETAIL, None, ANSWER_LIVE);
    setup_thread(&mut visual, window, body);
    let (raw, root) = parse_a11y(&mut visual);
    let label = find_value_containing(&root, "before");
    assert_eq!(label, CARRIAGE_RETURN_EXPECTED);
    assert!(!label.contains('\r'), "raw carriage return in label");
    assert!(!any_string_contains(&root, '\r'));
    assert!(!raw.contains('\r'));
}

// Answer a question. Keep actions enabled after a refused answer for retry. 12 A9, B6, B35, E11.
#[gpui::test]
fn refused_answer_shows_error_and_allows_retry(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "refused-answer", |_| {});
    setup_thread(
        &mut visual,
        window,
        single_command_projection("cargo test", None, ANSWER_LIVE),
    );
    let calls = install_port(&mut visual, window);
    let approve_label = approve_action_label(KIND_COMMAND);
    let decline_label = decline_action_label(KIND_COMMAND);
    click_selector(&mut visual, "timeline-approval-approve-r1");
    let first = recorded_calls(&calls);
    assert_eq!(first.len(), 1);
    let first_id = first[0].command_id.clone();
    let (_raw, during_send) = parse_a11y(&mut visual);
    assert_button_disabled(&during_send, &approve_label, true);
    assert_button_disabled(&during_send, &decline_label, true);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_answer(
            &first_id,
            Err(ApprovalAnswerError::Message(REFUSED_REASON.to_string())),
            cx,
        );
    });
    draw_frames(&mut visual);
    assert!(visual.debug_bounds("timeline-approval-error-r1").is_some());
    let (_raw, after_fail) = parse_a11y(&mut visual);
    assert!(has_exact_label(
        &after_fail,
        &answer_error_text(REFUSED_REASON)
    ));
    assert_button_disabled(&after_fail, &approve_label, false);
    assert_button_disabled(&after_fail, &decline_label, false);
    click_selector(&mut visual, "timeline-approval-approve-r1");
    let second = recorded_calls(&calls);
    assert_eq!(second.len(), 2);
    assert_ne!(second[1].command_id, first_id);
    assert!(visual.debug_bounds("timeline-approval-error-r1").is_none());
}

// Answer a question. Block send while reconnecting and send after reconnect. 12 A19, B6, B35, E10.
#[gpui::test]
fn reconnecting_keeps_actions_blocks_send_and_recovers(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "reconnecting-answer", |_| {});
    setup_thread(
        &mut visual,
        window,
        single_command_projection("cargo test", None, ANSWER_LIVE),
    );
    let calls = install_port(&mut visual, window);
    let approve_label = approve_action_label(KIND_COMMAND);
    let decline_label = decline_action_label(KIND_COMMAND);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(reconnecting_snapshot(), Duration::ZERO, cx);
    });
    draw_frames(&mut visual);
    let (_raw, down) = parse_a11y(&mut visual);
    assert_button_disabled(&down, &approve_label, false);
    assert_button_disabled(&down, &decline_label, false);
    click_selector(&mut visual, "timeline-approval-approve-r1");
    assert_eq!(recorded_calls(&calls).len(), 0);
    assert!(visual.debug_bounds("timeline-approval-error-r1").is_some());
    let (_raw, after_click) = parse_a11y(&mut visual);
    assert!(has_exact_label(
        &after_click,
        &answer_error_text(APPROVAL_CONNECTION_NOT_READY_REASON)
    ));
    assert_button_disabled(&after_click, &approve_label, false);
    assert_button_disabled(&after_click, &decline_label, false);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
    });
    draw_frames(&mut visual);
    click_selector(&mut visual, "timeline-approval-approve-r1");
    let sent = recorded_calls(&calls);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].input.request_id, "r1");
    assert_eq!(sent[0].input.decision, ApprovalDecision::Approve);
    assert!(visual.debug_bounds("timeline-approval-error-r1").is_none());
}
