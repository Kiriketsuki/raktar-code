mod support;

use support::composer::*;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, EntityInputHandler, Modifiers, Pixels, TestAppContext,
    VisualTestContext,
};
use raktar_app::composer_texts;
use raktar_app::draft_view::DRAFT_COMPOSER_ID;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_state::Draft;
use raktar_app::preferences::{DevicePreferences, SendShortcut};
use raktar_app::route_view::Route;
use raktar_app::send_machine::SendState;
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::shortcuts::Platform;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_client::{
    ClientError, ConnectionState, ConnectionUpdate, FailureReason, SendMessageReply,
};
use serde_json::{Value, json};

const PIXEL_TOLERANCE: f32 = 1.0;
const SPEC_COMPOSER_MAX_HEIGHT: f32 = 208.0;
const DRAFT_ID: &str = "draft-1";
const GROWTH_MID_BREAKS: usize = 3;
const GROWTH_EXTRA_BREAKS: usize = 20;
const GROWTH_TOTAL_LINES: usize = GROWTH_MID_BREAKS + GROWTH_EXTRA_BREAKS + 1;
const RECONNECT_START: Duration = Duration::from_secs(1);
const RECONNECT_EARLY_POLL: Duration = Duration::from_secs(2);
const RECONNECT_SHOWN_POLL: Duration = Duration::from_secs(3);
const SEND_SELECTOR: &str = "composer-send";
const FIELD_SELECTOR: &str = "text-field";
const BANNER_SELECTOR: &str = "standing-notice";
const COMPOSITION_TEXT: &str = "あ";
const WHITESPACE_TEXT: &str = "   \n  ";
const FIRST_LINE_BREAKS: usize = 1;
const SECOND_LINE_BREAKS: usize = 2;
const THREAD_ITEM_ORDINALS: [u64; 3] = [1, 2, 3];
const PRIMARY_ENTER_MACOS: &str = "cmd-enter";
const PRIMARY_ENTER_OTHER: &str = "ctrl-enter";
const ROLE_BUTTON: &str = "Button";

fn primary_enter() -> &'static str {
    match Platform::current() {
        Platform::MacOs => PRIMARY_ENTER_MACOS,
        Platform::Other => PRIMARY_ENTER_OTHER,
    }
}

fn bounds_top(bounds: Bounds<Pixels>) -> f32 {
    bounds.origin.y.as_f32()
}

fn bounds_bottom(bounds: Bounds<Pixels>) -> f32 {
    bounds.origin.y.as_f32() + bounds.size.height.as_f32()
}

fn assert_approx(label: &str, left: f32, right: f32) {
    let diff = (left - right).abs();
    assert!(
        diff <= PIXEL_TOLERANCE,
        "{label}: left {left}, right {right}, diff {diff}, limit {PIXEL_TOLERANCE}"
    );
}

fn failed_snapshot() -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Failed,
        failure: Some(ClientError::protocol_with(
            FailureReason::EnvironmentMismatch,
            "environment mismatch",
        )),
        retry_delay: None,
        address_generation: 0,
        identity: Some(ENVIRONMENT_ID.to_string()),
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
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

fn set_shortcut(visual: &mut VisualTestContext, shortcut: SendShortcut) {
    visual.update(|_window, cx| {
        cx.set_global(DevicePreferences::defaults().with_send_shortcut(shortcut));
    });
    support::draw(visual);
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

fn assert_nothing_sent(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingSendCall>,
    expected_count: usize,
) {
    settle_poll(visual, window);
    assert_eq!(call.requests().len(), expected_count);
    let machines = with_main_view(visual, window, |view, _window, _cx| {
        view.composer_machine_count()
    });
    assert_eq!(machines, 0);
}

fn ack_send(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    command_id: &str,
    cursor: i64,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_send_result(command_id, Ok(SendMessageReply { cursor }), cx);
        assert_eq!(view.composer_send_state(), SendState::Idle);
    });
    support::draw(visual);
}

fn visible_field_rows(visual: &mut VisualTestContext, window: AnyWindowHandle) -> usize {
    with_main_view(visual, window, |view, _window, cx| {
        let composer = view.composer_view().expect("composer view");
        let field = composer.read_with(cx, |composer, _| composer.field().clone());
        field.read_with(cx, |field, _| field.visible_rows().len())
    })
}

fn send_button_description(tree: &str) -> Option<String> {
    let root: Value = serde_json::from_str(tree).ok()?;
    root.get("nodes")?.as_object()?.values().find_map(|node| {
        let aria = node.get("aria")?;
        if aria.get("role")?.as_str() != Some(ROLE_BUTTON)
            || aria.get("label")?.as_str() != Some(composer_texts::SEND_ARIA_LABEL)
        {
            return None;
        }
        aria.get("description")?.as_str().map(str::to_string)
    })
}

fn assert_send_disabled_with(tree: &str, reason: &str) {
    let desc = send_button_description(tree).expect("send button disabled description");
    assert!(
        desc.contains("Disabled"),
        "send button missing Disabled state: {desc:?}"
    );
    assert!(
        desc.contains(reason),
        "send button missing reason {reason:?}: {desc:?}"
    );
}

fn click_send(visual: &mut VisualTestContext) {
    let send = visual.debug_bounds(SEND_SELECTOR).expect("send control");
    visual.simulate_click(send.center(), Modifiers::none());
    support::draw(visual);
}

fn saved_draft() -> Draft {
    Draft {
        draft_id: DRAFT_ID.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: 1,
        text: String::new(),
        configured_provider: None,
        model: None,
        permission_mode: Some("unrestricted".to_string()),
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn assert_field_grew_up(
    label: &str,
    field: Bounds<Pixels>,
    send: Bounds<Pixels>,
    baseline_field: Bounds<Pixels>,
    baseline_send: Bounds<Pixels>,
    previous_top: f32,
) {
    assert_approx(
        &format!("{label} field bottom"),
        bounds_bottom(field),
        bounds_bottom(baseline_field),
    );
    assert_approx(
        &format!("{label} send bottom"),
        bounds_bottom(send),
        bounds_bottom(baseline_send),
    );
    assert!(
        bounds_top(field) < previous_top - PIXEL_TOLERANCE,
        "{label} field top {} did not move above {previous_top}",
        bounds_top(field)
    );
}

fn check_thread_grows_up(cx: &mut TestAppContext, name: &str, projection: Value) {
    let (_dir, window, mut visual) = open_window(cx, name, |_| {});
    setup_thread(&mut visual, window, projection);
    let field_empty = visual.debug_bounds(FIELD_SELECTOR).expect("empty field");
    let send_empty = visual.debug_bounds(SEND_SELECTOR).expect("empty send");
    for _ in 0..GROWTH_MID_BREAKS {
        support::press(&mut visual, "shift-enter");
    }
    support::draw(&mut visual);
    let field_mid = visual.debug_bounds(FIELD_SELECTOR).expect("mid field");
    let send_mid = visual.debug_bounds(SEND_SELECTOR).expect("mid send");
    assert_field_grew_up(
        "mid",
        field_mid,
        send_mid,
        field_empty,
        send_empty,
        bounds_top(field_empty),
    );
    for _ in 0..GROWTH_EXTRA_BREAKS {
        support::press(&mut visual, "shift-enter");
    }
    support::draw(&mut visual);
    let field_full = visual.debug_bounds(FIELD_SELECTOR).expect("full field");
    let send_full = visual.debug_bounds(SEND_SELECTOR).expect("full send");
    assert_field_grew_up(
        "full",
        field_full,
        send_full,
        field_empty,
        send_empty,
        bounds_top(field_mid),
    );
    assert_approx(
        "capped field height",
        field_full.size.height.as_f32(),
        SPEC_COMPOSER_MAX_HEIGHT,
    );
    let text = composer_text(&mut visual, window).expect("composer text");
    assert_eq!(text.matches('\n').count(), GROWTH_TOTAL_LINES - 1);
    let shown = visible_field_rows(&mut visual, window);
    assert!(
        shown < GROWTH_TOTAL_LINES,
        "visible rows {shown} must be below total lines {GROWTH_TOTAL_LINES}"
    );
}

// Send a message. Enter with Shift or Alt inserts a line break and sends nothing. 08 A15.
#[gpui::test]
fn a15_shift_and_alt_enter_insert_line_break_without_sending(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "shift-alt-enter", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = attach_send_call(&mut visual, window, &dir);
    visual.simulate_input("a");
    support::draw(&mut visual);
    support::press(&mut visual, "shift-enter");
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("a\n"));
    assert_nothing_sent(&mut visual, window, &call, 0);
    visual.simulate_input("b");
    support::draw(&mut visual);
    support::press(&mut visual, "alt-enter");
    support::draw(&mut visual);
    visual.simulate_input("c");
    support::draw(&mut visual);
    let text = composer_text(&mut visual, window).expect("composer text");
    assert_eq!(text, "a\nb\nc");
    assert_eq!(text.matches('\n').count(), SECOND_LINE_BREAKS);
    assert_nothing_sent(&mut visual, window, &call, 0);
}

// Send a message. Enter during composition commits text only and held Enter sends nothing. 08 A15.
#[gpui::test]
fn a15_composition_and_held_enter_send_nothing(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "ime-held-enter", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = attach_send_call(&mut visual, window, &dir);
    let (composer, field) = with_main_view(&mut visual, window, |view, _window, cx| {
        let composer = view.composer_view().expect("composer view");
        let field = composer.read_with(cx, |composer, _| composer.field().clone());
        (composer, field)
    });
    field.update_in(&mut visual, |field, window, cx| {
        field.replace_and_mark_text_in_range(None, COMPOSITION_TEXT, None, window, cx);
    });
    support::draw(&mut visual);
    assert!(composer.read_with(&visual, |composer, cx| composer.is_composing(cx)));
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert!(!composer.read_with(&visual, |composer, cx| composer.is_composing(cx)));
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some(COMPOSITION_TEXT)
    );
    assert_nothing_sent(&mut visual, window, &call, 0);
    support::key_down(&mut visual, "enter", true);
    support::key_up(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some(COMPOSITION_TEXT)
    );
    assert_nothing_sent(&mut visual, window, &call, 0);
}

// Send a message. Enter shortcut sends on plain Enter and ignores primary Enter. 15 A9, B20 to B22.
#[gpui::test]
fn a9_b22_send_shortcut_enter_mode(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "shortcut-enter", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    set_shortcut(&mut visual, SendShortcut::Enter);
    let call = attach_send_call(&mut visual, window, &dir);
    visual.simulate_input("one");
    support::draw(&mut visual);
    support::press(&mut visual, primary_enter());
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("one"));
    assert_nothing_sent(&mut visual, window, &call, 0);
    support::press(&mut visual, "shift-enter");
    visual.simulate_input("two");
    support::draw(&mut visual);
    support::press(&mut visual, primary_enter());
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("one\ntwo")
    );
    assert_nothing_sent(&mut visual, window, &call, 0);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    assert_eq!(requests[0].1.text, "one\ntwo");
}

// Send a message. Multiline shortcut sends single line on Enter and multiline on primary Enter. 15 A9, B23, B24.
#[gpui::test]
fn a9_b23_b24_send_shortcut_multiline_mode(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "shortcut-multiline", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    set_shortcut(&mut visual, SendShortcut::PrimaryModifierEnterMultiline);
    let call = attach_send_call(&mut visual, window, &dir);
    visual.simulate_input("single");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    assert_eq!(requests[0].1.text, "single");
    ack_send(&mut visual, window, &requests[0].0, 1);
    visual.simulate_input("line1");
    support::press(&mut visual, "shift-enter");
    visual.simulate_input("line2");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let text = composer_text(&mut visual, window).expect("composer text");
    assert_eq!(text, "line1\nline2\n");
    assert_eq!(text.matches('\n').count(), SECOND_LINE_BREAKS);
    assert_nothing_sent(&mut visual, window, &call, 1);
    visual.simulate_input("line3");
    support::draw(&mut visual);
    support::press(&mut visual, primary_enter());
    let requests = wait_send_calls(&mut visual, window, &call, 2);
    assert_eq!(requests[1].1.text, "line1\nline2\nline3");
}

// Send a message. Always shortcut inserts a line break on Enter and sends on primary Enter. 15 A9, B25.
#[gpui::test]
fn a9_b25_send_shortcut_always_primary_mode(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "shortcut-always", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    set_shortcut(&mut visual, SendShortcut::PrimaryModifierEnterAlways);
    let call = attach_send_call(&mut visual, window, &dir);
    visual.simulate_input("only");
    support::draw(&mut visual);
    support::press(&mut visual, primary_enter());
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    assert_eq!(requests[0].1.text, "only");
    ack_send(&mut visual, window, &requests[0].0, 1);
    visual.simulate_input("always");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let text = composer_text(&mut visual, window).expect("composer text");
    assert_eq!(text, "always\n");
    assert_eq!(text.matches('\n').count(), FIRST_LINE_BREAKS);
    assert_nothing_sent(&mut visual, window, &call, 1);
    visual.simulate_input("more");
    support::draw(&mut visual);
    support::press(&mut visual, primary_enter());
    let requests = wait_send_calls(&mut visual, window, &call, 2);
    assert_eq!(requests[1].1.text, "always\nmore");
}

// Send a message. Blank text disables Send, ignores clicks and Enter, and stays in field. 10 A6, B17, E1, E2.
#[gpui::test]
fn a6_blank_text_disables_send_and_keeps_text(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "blank-send", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = attach_send_call(&mut visual, window, &dir);
    let empty_tree = support::a11y_tree(&mut visual);
    assert_send_disabled_with(&empty_tree, composer_texts::SEND_DISABLED_BLANK);
    click_send(&mut visual);
    support::press(&mut visual, "enter");
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
    assert_nothing_sent(&mut visual, window, &call, 0);
    set_composer_text(&mut visual, window, WHITESPACE_TEXT);
    let space_tree = support::a11y_tree(&mut visual);
    assert_send_disabled_with(&space_tree, composer_texts::SEND_DISABLED_BLANK);
    click_send(&mut visual);
    support::press(&mut visual, "enter");
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some(WHITESPACE_TEXT)
    );
    assert_nothing_sent(&mut visual, window, &call, 0);
}

// Send a message. Reconnecting waits two seconds to show banner while blocking send at once. 10 A6, 14 A4, B9.
#[gpui::test]
fn a6_a4_reconnecting_delays_banner_and_disables_send(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "reconnecting-send", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = attach_send_call(&mut visual, window, &dir);
    visual.simulate_input("keep while reconnecting");
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(reconnecting_snapshot(), RECONNECT_START, cx);
        view.poll_at(RECONNECT_START, cx);
        view.poll_at(RECONNECT_EARLY_POLL, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(BANNER_SELECTOR).is_none());
    let early_tree = support::a11y_tree(&mut visual);
    assert_send_disabled_with(&early_tree, composer_texts::SEND_DISABLED_CONNECTION);
    click_send(&mut visual);
    support::press(&mut visual, "enter");
    assert_nothing_sent(&mut visual, window, &call, 0);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.poll_at(RECONNECT_SHOWN_POLL, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(BANNER_SELECTOR).is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Reconnecting"));
    assert_send_disabled_with(&tree, composer_texts::SEND_DISABLED_CONNECTION);
    click_send(&mut visual);
    support::press(&mut visual, "enter");
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("keep while reconnecting")
    );
    assert_nothing_sent(&mut visual, window, &call, 0);
}

// Send a message. Failed connection shows banner immediately and disables send. 10 A6, 14 A4, B9.
#[gpui::test]
fn a6_a4_failed_connection_shows_banner_immediately_and_disables_send(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "failed-send", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = attach_send_call(&mut visual, window, &dir);
    visual.simulate_input("keep while failed");
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(failed_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(BANNER_SELECTOR).is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Failed"));
    assert_send_disabled_with(&tree, composer_texts::SEND_DISABLED_CONNECTION);
    click_send(&mut visual);
    support::press(&mut visual, "enter");
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("keep while failed")
    );
    assert_nothing_sent(&mut visual, window, &call, 0);
}

// Send a message. Thread composer grows up from the bottom edge with no rows. 10 A17, B72, B75.
#[gpui::test]
fn a17_b75_thread_composer_grows_up_without_rows(cx: &mut TestAppContext) {
    check_thread_grows_up(cx, "grow-empty-thread", json!({"runs": [], "items": []}));
}

// Send a message. Thread composer grows up from the bottom edge with rows present. 10 A17, B72, B75.
#[gpui::test]
fn a17_b75_thread_composer_grows_up_with_rows(cx: &mut TestAppContext) {
    let items: Vec<Value> = THREAD_ITEM_ORDINALS
        .iter()
        .map(|ordinal| user_item_at(&format!("u{ordinal}"), *ordinal, &format!("row {ordinal}")))
        .collect();
    check_thread_grows_up(
        cx,
        "grow-filled-thread",
        json!({"runs": [], "items": items}),
    );
}

fn open_seeded_draft(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let seeded = saved_draft();
    let (dir, window, mut visual) = open_window(cx, name, move |dir| {
        let map = BTreeMap::from([(DRAFT_ID.to_string(), seeded)]);
        FileStateStore::new(dir.path())
            .save_drafts(&map)
            .expect("save draft");
    });
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
        view.apply_catalog_data(live_catalog(&[]), cx);
    });
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Draft {
                draft_id: DRAFT_ID.to_string(),
            },
            window,
            cx,
        );
    });
    support::activate(&mut visual);
    support::draw(&mut visual);
    (dir, window, visual)
}

// Send a message. Draft connection banner stands below the composer and keeps composer y. 10 A19, B77.
#[gpui::test]
fn a19_b77_draft_banner_stands_below_composer_without_moving_it(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_seeded_draft(cx, "draft-banner");
    let before = visual
        .debug_bounds(DRAFT_COMPOSER_ID)
        .expect("draft composer before");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(reconnecting_snapshot(), RECONNECT_START, cx);
        view.poll_at(RECONNECT_START, cx);
        view.poll_at(RECONNECT_EARLY_POLL, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(BANNER_SELECTOR).is_none());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.poll_at(RECONNECT_SHOWN_POLL, cx);
    });
    support::draw(&mut visual);
    let after = visual
        .debug_bounds(DRAFT_COMPOSER_ID)
        .expect("draft composer after");
    let send = visual.debug_bounds(SEND_SELECTOR).expect("draft send row");
    let banner = visual.debug_bounds(BANNER_SELECTOR).expect("draft banner");
    assert_approx("draft composer y", bounds_top(after), bounds_top(before));
    assert!(
        bounds_top(banner) >= bounds_bottom(after) - PIXEL_TOLERANCE,
        "banner top {} must sit at or below composer bottom {}",
        bounds_top(banner),
        bounds_bottom(after)
    );
    assert!(
        bounds_top(banner) >= bounds_bottom(send) - PIXEL_TOLERANCE,
        "banner top {} must sit at or below send row bottom {}",
        bounds_top(banner),
        bounds_bottom(send)
    );
}
