mod support;

use support::composer::*;

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, ClipboardItem, Modifiers, MouseButton, Pixels, TestAppContext,
    VisualTestContext, point, px,
};
use raktar_app::composer_texts;
use raktar_app::shortcuts::{GPUI_PRIMARY_MACOS, GPUI_PRIMARY_OTHER, Platform};
use raktar_app::theme::CONTENT_GAP;
use raktar_client::{ClientError, FailureReason};
use serde_json::{Value, json};

const PIXEL_TOLERANCE: f32 = 1.0;
const PAST_TEN_SECONDS: Duration = Duration::from_secs(11);
const LONG_THREAD_ROWS: u64 = 40;
const LAST_ROW_SELECTOR: &str = "timeline-row-u40";
const FIELD_SELECTOR: &str = "text-field";
const EARLY_BOX_SELECTOR: &str = "timeline-early-box";
const SELECTABLE_SELECTOR: &str = "message-text-selectable-0";
const SETTINGS_SCREEN_SELECTOR: &str = "settings-screen";
const TOAST_ITEM_SELECTOR: &str = "notice-item-0";
const COPY_CONTROL_SELECTOR: &str = "notice-copy-0";
const CLOSE_CONTROL_SELECTOR: &str = "notice-close-0";
const SEND_SELECTOR: &str = "composer-send";
const NOT_CONFIRMED_TEXT: &str = "The server did not confirm the message.";
const SELECTION_SENTINEL: &str = "SENTINEL";
const DRAG_INSET: f32 = 1.0;

fn copy_shortcut() -> String {
    match Platform::current() {
        Platform::MacOs => format!("{GPUI_PRIMARY_MACOS}-c"),
        Platform::Other => format!("{GPUI_PRIMARY_OTHER}-c"),
    }
}

fn bounds_top(bounds: Bounds<Pixels>) -> f32 {
    bounds.origin.y.as_f32()
}

fn bounds_bottom(bounds: Bounds<Pixels>) -> f32 {
    bounds.origin.y.as_f32() + bounds.size.height.as_f32()
}

fn bounds_left(bounds: Bounds<Pixels>) -> f32 {
    bounds.origin.x.as_f32()
}

fn bounds_right(bounds: Bounds<Pixels>) -> f32 {
    bounds.origin.x.as_f32() + bounds.size.width.as_f32()
}

fn assert_approx(label: &str, left: f32, right: f32) {
    let diff = (left - right).abs();
    assert!(
        diff <= PIXEL_TOLERANCE,
        "{label}: left {left}, right {right}, diff {diff}, limit {PIXEL_TOLERANCE}"
    );
}

fn attach_send_call(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    dir: &TempDir,
) -> Arc<RecordingSendCall> {
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    call
}

fn advance_clock(visual: &mut VisualTestContext, duration: Duration) {
    visual.executor().advance_clock(duration);
    visual.run_until_parked();
    support::draw(visual);
}

fn user_item_at(message_id: &str, ordinal: u64, text: &str) -> Value {
    json!({
        "item_id": message_id,
        "thread_id": THREAD_ID,
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "user",
            "maker": "user",
            "text": text,
            "created_at": "2026-12-23T18:00:00Z"
        },
        "updated_at": "2026-12-23T18:00:00Z"
    })
}

fn drag_select_bounds(visual: &mut VisualTestContext, bounds: Bounds<Pixels>) {
    let start = point(bounds.origin.x + px(DRAG_INSET), bounds.center().y);
    let end = point(bounds.right() - px(DRAG_INSET), bounds.center().y);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    support::draw(visual);
}

// Send a message. Refused send shows the early row and removes it on error reply. 11 A4, B8.
#[gpui::test]
fn a4_b8_refused_send_shows_then_removes_early_row(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "refused-early-row", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = attach_send_call(&mut visual, window, &dir);
    visual.simulate_input("refuse me");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    let command_id = requests[0].0.clone();
    let message_id = requests[0].1.message_id.clone();
    let row_selector = format!("timeline-row-{message_id}");
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, &row_selector).is_some());
    assert!(visual.debug_bounds(EARLY_BOX_SELECTOR).is_some());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&command_id, Err(ClientError::runtime("refused")), cx);
    });
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, &row_selector).is_none());
    assert!(visual.debug_bounds(EARLY_BOX_SELECTOR).is_none());
    let early = with_main_view(&mut visual, window, |view, _window, cx| {
        view.timeline_early_message_id(cx)
    });
    assert_eq!(early, None);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("refuse me")
    );
}

// Send a message. Time limit clears early row, restores text, notifies and sends again with a new id. 10 A23, 14 A42.
#[gpui::test]
fn a23_a42_time_limit_clears_early_row_restores_text_and_notifies(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "time-limit-send", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = attach_send_call(&mut visual, window, &dir);
    visual.simulate_input("slow message");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    let command_id = requests[0].0.clone();
    let message_id = requests[0].1.message_id.clone();
    let row_selector = format!("timeline-row-{message_id}");
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, &row_selector).is_some());
    assert!(visual.debug_bounds(EARLY_BOX_SELECTOR).is_some());
    let error = ClientError::transport(FailureReason::TimeLimit, "time limit");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&command_id, Err(error), cx);
    });
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, &row_selector).is_none());
    assert!(visual.debug_bounds(EARLY_BOX_SELECTOR).is_none());
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("slow message")
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(NOT_CONFIRMED_TEXT));
    support::press(&mut visual, "enter");
    let retried = wait_send_calls(&mut visual, window, &call, 2);
    assert_eq!(retried[1].1.text, "slow message");
    assert_ne!(retried[1].1.message_id, message_id);
    assert_ne!(retried[1].0, command_id);
}

// Send a message. Over-limit notice stands above the composer and stays past ten seconds. 08 A26, B54.
#[gpui::test]
fn a26_b54_limit_notice_sits_at_composer_and_stays_past_ten_seconds(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "limit-notice-place", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = attach_send_call(&mut visual, window, &dir);
    let big = "a".repeat(BIG_CHARS);
    set_composer_text(&mut visual, window, &big);
    let send = visual.debug_bounds(SEND_SELECTOR).expect("send control");
    visual.simulate_click(send.center(), Modifiers::none());
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert!(call.requests().is_empty());
    let notice = visual
        .debug_bounds(composer_texts::COMPOSER_LIMIT_NOTICE_ID)
        .expect("limit notice");
    let field = visual.debug_bounds(FIELD_SELECTOR).expect("composer field");
    assert!(visual.debug_bounds(TOAST_ITEM_SELECTOR).is_none());
    let notice_ids = with_main_view(&mut visual, window, |view, _window, cx| view.notice_ids(cx));
    assert!(
        !notice_ids
            .iter()
            .any(|id| id == composer_texts::COMPOSER_LIMIT_NOTICE_ID)
    );
    assert_approx(
        "gap above field",
        bounds_top(field) - bounds_bottom(notice),
        CONTENT_GAP,
    );
    assert_approx("notice left edge", bounds_left(notice), bounds_left(field));
    assert!(
        bounds_right(notice) <= bounds_right(field) + PIXEL_TOLERANCE,
        "notice right {} exceeds field right {}",
        bounds_right(notice),
        bounds_right(field)
    );
    advance_clock(&mut visual, PAST_TEN_SECONDS);
    assert!(
        visual
            .debug_bounds(composer_texts::COMPOSER_LIMIT_NOTICE_ID)
            .is_some()
    );
    assert!(support::a11y_tree(&mut visual).contains("character over"));
}

// Send a message. Copy notice stays past ten seconds until the person closes it. 10 A6, B25, B49.
#[gpui::test]
fn a6_b25_copy_notice_stays_past_ten_seconds_until_closed(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "copy-notice-persist", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = attach_send_call(&mut visual, window, &dir);
    visual.simulate_input("original");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    let command_id = requests[0].0.clone();
    support::draw(&mut visual);
    visual.simulate_input("new text");
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&command_id, Err(ClientError::runtime("refused")), cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("new text")
    );
    assert!(visual.debug_bounds(COPY_CONTROL_SELECTOR).is_some());
    advance_clock(&mut visual, PAST_TEN_SECONDS);
    let copy = visual
        .debug_bounds(COPY_CONTROL_SELECTOR)
        .expect("copy control");
    visual.simulate_click(copy.center(), Modifiers::none());
    support::draw(&mut visual);
    let copied = visual.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("original"));
    let close = visual
        .debug_bounds(CLOSE_CONTROL_SELECTOR)
        .expect("close control");
    visual.simulate_click(close.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(COPY_CONTROL_SELECTOR).is_none());
    assert!(visual.debug_bounds(TOAST_ITEM_SELECTOR).is_none());
}

// Read the answer. Typing while settings is open over a thread leaves composer unchanged. 10 A26, B89, 15 B221.
#[gpui::test]
fn a26_b89_settings_open_blocks_typing_into_composer(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "settings-blocks-typing", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    set_composer_text(&mut visual, window, "stay");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(None, window, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SETTINGS_SCREEN_SELECTOR).is_some());
    visual.simulate_input("x");
    visual.simulate_keystrokes("y");
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("stay"));
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SETTINGS_SCREEN_SELECTOR).is_none());
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("stay"));
}

// Read the answer. Timeline selection keeps focus off the composer after window reactivation. 10 A26, B90.
#[gpui::test]
fn a26_b90_timeline_selection_prevents_composer_focus_on_reactivate(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "selection-reactivate", |_| {});
    setup_thread(
        &mut visual,
        window,
        json!({"runs": [], "items": [user_item_at("m1", 1, "alpha beta gamma")]}),
    );
    visual.update(|_window, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(SELECTION_SENTINEL.to_string()));
    });
    let bounds = visual
        .debug_bounds(SELECTABLE_SELECTOR)
        .expect("selectable timeline text");
    drag_select_bounds(&mut visual, bounds);
    visual.deactivate_window();
    visual.update(|window, _cx| window.activate_window());
    support::draw(&mut visual);
    assert!(!composer_focused(&mut visual, window));
    let copy = copy_shortcut();
    visual.simulate_keystrokes(&copy);
    let clipboard = visual.read_from_clipboard().and_then(|item| item.text());
    let text = clipboard.expect("copied selection");
    assert_ne!(text, SELECTION_SENTINEL);
    assert!(text.contains("alpha"), "copied text {text} lacked alpha");
}

// Read the answer. Home with composer text moves cursor to start without scrolling timeline. 11 A23, B75.
#[gpui::test]
fn a23_b75_home_moves_composer_cursor_without_scrolling_timeline(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "home-composer-cursor", |_| {});
    let items: Vec<Value> = (1..=LONG_THREAD_ROWS)
        .map(|ordinal| {
            user_item_at(
                &format!("u{ordinal}"),
                ordinal,
                &format!("message {ordinal}"),
            )
        })
        .collect();
    setup_thread(&mut visual, window, json!({"runs": [], "items": items}));
    assert!(visual.debug_bounds("timeline-row-u1").is_none());
    let last_before = visual
        .debug_bounds(LAST_ROW_SELECTOR)
        .expect("last row visible");
    visual.simulate_input("end");
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("end"));
    support::press(&mut visual, "home");
    support::draw(&mut visual);
    assert!(visual.debug_bounds("timeline-row-u1").is_none());
    let last_after = visual
        .debug_bounds(LAST_ROW_SELECTOR)
        .expect("last row stays visible");
    assert_approx(
        "last row y",
        bounds_top(last_after),
        bounds_top(last_before),
    );
    visual.simulate_input("start ");
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("start end")
    );
}
