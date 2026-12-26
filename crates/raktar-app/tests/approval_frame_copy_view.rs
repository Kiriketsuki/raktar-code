//! GPUI window tests for zero-copy approval frames and changed-card focus guards.
//! Spec 12 B28, B29, B30, B31, B34 and spec 08 B73.

mod support;

use std::sync::Arc;

use gpui::{AnyWindowHandle, Modifiers, MouseButton, TestAppContext, VisualTestContext, point};
use raktar_app::approval_card::APPROVAL_ANSWER_LIVE;
use raktar_app::route_view::ThreadData;
use raktar_app::settings_model::SettingsPageId;
use raktar_client::ThreadPhase;
use serde_json::{Value, json};
use support::composer::{
    ENVIRONMENT_ID, THREAD_ID, composer_focused, open_window, setup_thread, with_main_view,
};

const SETTLE_FRAME_LIMIT: usize = 20;
const TAB_LIMIT: usize = 40;
const ONE_MIB_BYTES: usize = 1_048_576;
const DEEP_CHANGE_OFFSET: usize = 500_000;
const SINGLE_FIELD_COPY_CEILING: usize = ONE_MIB_BYTES * 3;
const RUN_ID: &str = "run-1";
const REQUEST_ID: &str = "r1";
const ITEM_ID: &str = "request:r1";
const KIND_COMMAND: &str = "command";
const STATUS_WAITING: &str = "waiting";
const SAMPLE_TIME: &str = "2026-12-25T18:00:00Z";
const THREAD_TITLE: &str = "Release plan";
const SELECTOR_CARD: &str = "timeline-approval-card-r1";
const SELECTOR_APPROVE: &str = "timeline-approval-approve-r1";
const SELECTOR_DECLINE: &str = "timeline-approval-decline-r1";
const REVISION_TWO: u64 = 2;
const REVISION_THREE: u64 = 3;
const REVISION_FOUR: u64 = 4;
const REVISION_FIVE: u64 = 5;

fn settle(visual: &mut VisualTestContext) {
    support::draw(visual);
    for _ in 0..SETTLE_FRAME_LIMIT {
        visual.run_until_parked();
        let next = visual.update(|window, cx| window.simulate_next_frame(cx));
        if next == 0 {
            break;
        }
        support::draw(visual);
    }
    visual.run_until_parked();
}

fn draw_one_frame(visual: &mut VisualTestContext) {
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    visual.run_until_parked();
}

fn approval_projection(detail: &str, reason: Option<&str>) -> Value {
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
    let pending = json!({
        "request_id": REQUEST_ID,
        "kind": KIND_COMMAND,
        "state": "pending",
        "answer_state": APPROVAL_ANSWER_LIVE,
        "created_at": SAMPLE_TIME,
    });
    let item = json!({
        "item_id": ITEM_ID,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": 1,
        "type": "approval_request",
        "status": STATUS_WAITING,
        "body": body,
        "updated_at": SAMPLE_TIME,
    });
    json!({
        "thread": {"thread_id": THREAD_ID, "title": THREAD_TITLE},
        "runs": [],
        "pending_requests": [pending],
        "items": [item],
    })
}

fn make_thread_data(revision: u64, projection: Value) -> ThreadData {
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some(THREAD_TITLE.to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn push_revision_one_frame(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    revision: u64,
    projection: Value,
) {
    let data = make_thread_data(revision, projection);
    let before = with_main_view(visual, window, |view, _window, cx| {
        let count = view.timeline_render_count(cx);
        view.apply_thread_data(Some(data), cx);
        count
    });
    draw_one_frame(visual);
    let after = with_main_view(visual, window, |view, _window, cx| {
        view.timeline_render_count(cx)
    });
    assert!(after > before, "expected revision frame to render timeline");
}

fn copied_bytes(visual: &mut VisualTestContext, window: AnyWindowHandle) -> (usize, usize) {
    with_main_view(visual, window, |view, _window, cx| {
        let work = view.timeline_frame_work(cx);
        (
            work.approval_text_bytes_copied,
            work.total_approval_text_bytes_copied,
        )
    })
}

fn flip_one_byte_deep(source: &str) -> String {
    let mut bytes = source.as_bytes().to_vec();
    let current = bytes.get(DEEP_CHANGE_OFFSET).copied().unwrap_or(b'a');
    let next = if current == b'x' { b'y' } else { b'x' };
    if let Some(slot) = bytes.get_mut(DEEP_CHANGE_OFFSET) {
        *slot = next;
    }
    String::from_utf8(bytes).expect("valid utf8 after single ascii byte flip")
}

fn move_over_and_draw(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    selector: &'static str,
) {
    let bounds = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing bounds for {selector}"));
    let target = point(bounds.center().x, bounds.center().y);
    let before = with_main_view(visual, window, |view, _window, cx| {
        let count = view.timeline_render_count(cx);
        view.notify_timeline_frame(cx);
        count
    });
    visual.simulate_mouse_move(target, None::<MouseButton>, Modifiers::default());
    draw_one_frame(visual);
    let after = with_main_view(visual, window, |view, _window, cx| {
        view.timeline_render_count(cx)
    });
    assert!(
        after > before,
        "expected pointer move frame to render timeline"
    );
}

fn focused_element_id(visual: &mut VisualTestContext) -> Option<String> {
    let raw = support::a11y_tree(visual);
    let root = serde_json::from_str::<Value>(&raw).ok()?;
    let focus_key = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(focus_key)?
        .get("element_id")?
        .as_str()
        .map(|id| support::normalize_element_id(id).to_string())
}

fn tab_until_selector(visual: &mut VisualTestContext, selector: &str) {
    for _ in 0..TAB_LIMIT {
        if focused_element_id(visual).as_deref() == Some(selector) {
            return;
        }
        support::press(visual, "tab");
        settle(visual);
    }
    panic!("Tab did not reach {selector} within {TAB_LIMIT} presses");
}

fn open_overlay(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, win, cx| {
        view.open_settings(Some(SettingsPageId::BasicPreferences), win, cx);
    });
    settle(visual);
}

fn close_overlay(visual: &mut VisualTestContext) {
    support::press(visual, "escape");
    settle(visual);
}

fn assert_focus_blocked_after_change(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    revision: u64,
    projection: Value,
    label: &str,
) {
    tab_until_selector(visual, SELECTOR_APPROVE);
    open_overlay(visual, window);
    push_revision_one_frame(visual, window, revision, projection);
    settle(visual);
    close_overlay(visual);
    assert!(
        composer_focused(visual, window),
        "focus must move to composer after {label}"
    );
    assert_ne!(
        focused_element_id(visual).as_deref(),
        Some(SELECTOR_APPROVE),
        "focus must not return to Approve after {label}"
    );
}

#[gpui::test]
fn b29_b30_b31_b34_steady_state_frames_copy_zero_approval_bytes(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "frame-copy-zero", |_| {});
    let detail = "d".repeat(ONE_MIB_BYTES);
    let reason = "r".repeat(ONE_MIB_BYTES);
    setup_thread(
        &mut visual,
        window,
        approval_projection(&detail, Some(&reason)),
    );
    settle(&mut visual);

    let (_, total_before) = copied_bytes(&mut visual, window);
    for selector in [SELECTOR_CARD, SELECTOR_APPROVE, SELECTOR_DECLINE] {
        move_over_and_draw(&mut visual, window, selector);
        let (frame_copied, total_after) = copied_bytes(&mut visual, window);
        assert_eq!(
            frame_copied, 0,
            "pointer move over {selector} must copy zero approval bytes"
        );
        assert_eq!(
            total_after, total_before,
            "pointer move over {selector} must add zero cumulative approval bytes"
        );
    }
}

fn assert_single_field_copy_then_zero(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    revision: u64,
    projection: Value,
    hover_selector: &'static str,
    label: &str,
) {
    let (_, before) = copied_bytes(visual, window);
    push_revision_one_frame(visual, window, revision, projection);
    let (_, after) = copied_bytes(visual, window);
    let copied = after.saturating_sub(before);
    assert!(
        copied > 0 && copied < SINGLE_FIELD_COPY_CEILING,
        "{label} copied {copied} bytes"
    );
    move_over_and_draw(visual, window, hover_selector);
    let (frame_after, total_after_hover) = copied_bytes(visual, window);
    assert_eq!(frame_after, 0, "next frame after {label} must copy zero");
    assert_eq!(total_after_hover, after);
}

#[gpui::test]
fn b29_b30_b31_b34_copies_only_changed_field_then_zero_again(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "frame-copy-changed-field", |_| {});
    let detail = "d".repeat(ONE_MIB_BYTES);
    let reason = "r".repeat(ONE_MIB_BYTES);
    setup_thread(
        &mut visual,
        window,
        approval_projection(&detail, Some(&reason)),
    );
    settle(&mut visual);

    let changed_detail = flip_one_byte_deep(&detail);
    assert_single_field_copy_then_zero(
        &mut visual,
        window,
        REVISION_TWO,
        approval_projection(&changed_detail, Some(&reason)),
        SELECTOR_APPROVE,
        "detail-only change",
    );

    let changed_reason = flip_one_byte_deep(&reason);
    assert_single_field_copy_then_zero(
        &mut visual,
        window,
        REVISION_THREE,
        approval_projection(&changed_detail, Some(&changed_reason)),
        SELECTOR_DECLINE,
        "reason-only change",
    );
}

fn assert_unchanged_card_returns_focus_to_approve(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
) {
    tab_until_selector(visual, SELECTOR_APPROVE);
    open_overlay(visual, window);
    close_overlay(visual);
    assert_eq!(
        focused_element_id(visual).as_deref(),
        Some(SELECTOR_APPROVE),
        "unchanged card must return focus to Approve"
    );
}

#[gpui::test]
fn b28_b73_focus_return_guard_on_deep_one_mib_changes_and_reason_toggle(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "frame-copy-focus-guard", |_| {});
    let detail = "d".repeat(ONE_MIB_BYTES);
    let reason = "r".repeat(ONE_MIB_BYTES);
    setup_thread(
        &mut visual,
        window,
        approval_projection(&detail, Some(&reason)),
    );
    settle(&mut visual);
    assert_unchanged_card_returns_focus_to_approve(&mut visual, window);

    let changed_detail = flip_one_byte_deep(&detail);
    assert_focus_blocked_after_change(
        &mut visual,
        window,
        REVISION_TWO,
        approval_projection(&changed_detail, Some(&reason)),
        "deep command change",
    );

    let changed_reason = flip_one_byte_deep(&reason);
    assert_focus_blocked_after_change(
        &mut visual,
        window,
        REVISION_THREE,
        approval_projection(&changed_detail, Some(&changed_reason)),
        "deep reason change",
    );

    assert_focus_blocked_after_change(
        &mut visual,
        window,
        REVISION_FOUR,
        approval_projection(&changed_detail, None),
        "reason removal",
    );

    assert_focus_blocked_after_change(
        &mut visual,
        window,
        REVISION_FIVE,
        approval_projection(&changed_detail, Some(&changed_reason)),
        "reason addition",
    );
}
