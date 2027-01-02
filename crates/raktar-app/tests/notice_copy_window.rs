mod support;

use support::composer::*;

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, point, px, size,
};
use raktar_app::add_step::open_add_project;
use raktar_app::chooser_texts::{
    AGENT_NOTICE_CHECK_ID, AGENT_NOTICE_CLOSE_ID, AGENT_NOTICE_COPY_ID, AGENT_NOTICE_MESSAGE_ID,
    AGENT_NOTICE_NAME_ID, AGENT_NOTICE_SETTINGS_ID,
};
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::notice_copy_rule::{COPIED_REASON_LABEL, NOTICE_COPIED_DURATION};
use raktar_app::notices::{Notice, NoticeKind};
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::shortcuts::{GPUI_PRIMARY_MACOS, GPUI_PRIMARY_OTHER, Platform};
use raktar_app::standing_notice_view::{STANDING_COPY_ID, STANDING_TEXT_ID};
use raktar_client::{ClientError, ConnectionState, ConnectionUpdate, FailureReason};
use serde_json::json;

const SMALL_WIDTH: f32 = 400.0;
const SMALL_HEIGHT: f32 = 360.0;
const MIN_READABLE_TEXT_WIDTH: f32 = 160.0;
const OVERLAP_TOLERANCE: f32 = 0.5;

fn advance(cx: &mut VisualTestContext, duration: Duration) {
    cx.executor().advance_clock(duration);
    cx.run_until_parked();
}

/// Read the already-painted a11y tree without forcing a manual draw.
fn current_a11y_tree(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default()
}

fn primary_copy_key() -> String {
    match Platform::current() {
        Platform::MacOs => format!("{GPUI_PRIMARY_MACOS}-c"),
        Platform::Other => format!("{GPUI_PRIMARY_OTHER}-c"),
    }
}

fn drag_select_middle(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).expect("selectable text bounds");
    let line_y = bounds.origin.y + px(8.0);
    let start = point(bounds.origin.x + px(16.0), line_y);
    let end = point(bounds.origin.x + px(110.0), line_y);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    support::draw(cx);
}

fn agent_environment(status: &str, message: Option<&str>) -> EnvironmentViewData {
    let record = json!({
        "provider_id": "local-acp",
        "status": status,
        "found": status == "ready",
        "version": null,
        "sign_in_status": "unknown",
        "message": message,
        "checked_at": "2027-01-01T00:00:00Z",
        "models": [{"id": "model-a", "name": "Model A", "default_flag": true}],
        "permission_modes": ["ask_first", "accept_edits", "unrestricted"]
    });
    let profile = json!({
        "environment_identity": ENVIRONMENT_ID,
        "display_name": "Workstation",
        "platform": {"os": "windows", "architecture": "x86_64"},
        "server_version": env!("CARGO_PKG_VERSION"),
        "protocol_version": 1
    });
    let settings = LocalAgentSettings {
        provider_id: "local-acp".to_string(),
        enabled: true,
        display_name: Some("Local ACP".to_string()),
        executable: "/bin/agent".to_string(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    };
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(profile),
        server_settings: Arc::new(json!({"display_name": "Workstation"})),
        keyboard_bindings: Arc::new(KeyboardBindings {
            effective: Vec::new(),
            problems: Vec::new(),
        }),
        provider_records: Arc::new(json!([record])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(None),
    }))
}

fn failed_connection_snapshot() -> ShellEvent {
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
        server_ready: false,
        readiness_seen: true,
    })
}

fn open_connected_thread_window(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::Environment(agent_environment("ready", None)),
            Duration::ZERO,
            cx,
        );
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn floating_notice_points(
    visual: &mut VisualTestContext,
    row_sel: &'static str,
    text_sel: &'static str,
    copy_sel: &'static str,
) -> [Point<Pixels>; 3] {
    let row = visual.debug_bounds(row_sel).expect("notice row");
    let text = visual.debug_bounds(text_sel).expect("notice text");
    let copy = visual.debug_bounds(copy_sel).expect("reason copy");
    let edge = point(
        px((text.right().as_f32() + copy.origin.x.as_f32()) * 0.5),
        row.center().y,
    );
    assert!(
        edge.x > text.right() && edge.x < copy.origin.x,
        "expected free row gap between text={text:?} and copy={copy:?}"
    );
    [edge, copy.center(), text.center()]
}

fn point_in_bounds(bounds: Bounds<Pixels>, pt: Point<Pixels>) -> bool {
    pt.x >= bounds.origin.x
        && pt.x <= bounds.right()
        && pt.y >= bounds.origin.y
        && pt.y <= bounds.bottom()
}

fn rects_overlap(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    let ax1 = a.origin.x.as_f32();
    let ay1 = a.origin.y.as_f32();
    let ax2 = a.right().as_f32();
    let ay2 = a.bottom().as_f32();
    let bx1 = b.origin.x.as_f32();
    let by1 = b.origin.y.as_f32();
    let bx2 = b.right().as_f32();
    let by2 = b.bottom().as_f32();
    ax1 + OVERLAP_TOLERANCE < bx2
        && bx1 + OVERLAP_TOLERANCE < ax2
        && ay1 + OVERLAP_TOLERANCE < by2
        && by1 + OVERLAP_TOLERANCE < ay2
}

fn assert_layout_fits_small_window(
    visual: &mut VisualTestContext,
    text_selector: &'static str,
    selectors: &[&'static str],
    label: &str,
) {
    let text = visual
        .debug_bounds(text_selector)
        .unwrap_or_else(|| panic!("{label}: missing {text_selector}"));
    assert!(
        text.size.width.as_f32() >= MIN_READABLE_TEXT_WIDTH,
        "{label}: text width too small: {text:?}"
    );
    let rects: Vec<(&str, Bounds<Pixels>)> = selectors
        .iter()
        .map(|sel| {
            let b = visual
                .debug_bounds(sel)
                .unwrap_or_else(|| panic!("{label}: missing {sel}"));
            assert!(
                b.origin.x.as_f32() >= -OVERLAP_TOLERANCE
                    && b.right().as_f32() <= SMALL_WIDTH + OVERLAP_TOLERANCE
                    && b.origin.y.as_f32() >= -OVERLAP_TOLERANCE
                    && b.bottom().as_f32() <= SMALL_HEIGHT + OVERLAP_TOLERANCE,
                "{label}: {sel} out of {SMALL_WIDTH}x{SMALL_HEIGHT}: {b:?}"
            );
            (*sel, b)
        })
        .collect();
    for i in 0..rects.len() {
        for j in (i + 1)..rects.len() {
            assert!(
                !rects_overlap(rects[i].1, rects[j].1),
                "{label}: {} {:?} overlaps {} {:?}",
                rects[i].0,
                rects[i].1,
                rects[j].0,
                rects[j].1
            );
        }
    }
}

fn apply_agent_status(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    status: &str,
    message: Option<&str>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::Environment(agent_environment(status, message)),
            Duration::ZERO,
            cx,
        );
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
}

#[gpui::test]
fn h1_agent_notice_wraps_cleanly_at_400x360_in_all_states(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_connected_thread_window(cx, "agent-wrap-400");
    visual.simulate_resize(size(px(SMALL_WIDTH), px(SMALL_HEIGHT)));
    apply_agent_status(
        &mut visual,
        window,
        "error",
        Some("agent binary missing at /very/long/path/to/agent"),
    );
    let parts = [
        AGENT_NOTICE_NAME_ID,
        AGENT_NOTICE_MESSAGE_ID,
        AGENT_NOTICE_COPY_ID,
        AGENT_NOTICE_CHECK_ID,
        AGENT_NOTICE_SETTINGS_ID,
        AGENT_NOTICE_CLOSE_ID,
    ];
    assert_layout_fits_small_window(&mut visual, AGENT_NOTICE_MESSAGE_ID, &parts, "Copy+Check");
    let copy = visual.debug_bounds(AGENT_NOTICE_COPY_ID).expect("copy");
    visual.simulate_click(copy.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_layout_fits_small_window(&mut visual, AGENT_NOTICE_MESSAGE_ID, &parts, "Copied+Check");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.start_test_agent_notice_check("cmd-check-wrap", window, cx);
    });
    support::draw(&mut visual);
    assert_layout_fits_small_window(
        &mut visual,
        AGENT_NOTICE_MESSAGE_ID,
        &parts,
        "Copied+Checking",
    );
    advance(&mut visual, NOTICE_COPIED_DURATION);
    assert_layout_fits_small_window(
        &mut visual,
        AGENT_NOTICE_MESSAGE_ID,
        &parts,
        "Copy+Checking",
    );
}

#[gpui::test]
fn h1_connection_notice_wraps_cleanly_at_400x360_in_copy_and_copied_states(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_connected_thread_window(cx, "conn-wrap-400");
    visual.simulate_resize(size(px(SMALL_WIDTH), px(SMALL_HEIGHT)));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(failed_connection_snapshot(), Duration::from_secs(3), cx);
        view.poll_at(Duration::from_secs(3), cx);
    });
    support::draw(&mut visual);
    let parts = [STANDING_TEXT_ID, STANDING_COPY_ID, "standing-notice-retry"];
    assert_layout_fits_small_window(&mut visual, STANDING_TEXT_ID, &parts, "Conn+Copy");

    let copy = visual.debug_bounds(STANDING_COPY_ID).expect("copy");
    visual.simulate_click(copy.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_layout_fits_small_window(&mut visual, STANDING_TEXT_ID, &parts, "Conn+Copied");
}

fn sidebar_overlay_open(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, _, _| {
        view.sidebar_frame().overlay_open()
    })
}

fn assert_points_over_sidebar_rows(visual: &mut VisualTestContext, points: [Point<Pixels>; 3]) {
    let row_t1 = visual.debug_bounds("thread-row:t1").expect("row t1");
    let row_t2 = visual.debug_bounds("thread-row:t2").expect("row t2");
    for pt in points {
        assert!(
            point_in_bounds(row_t1, pt) || point_in_bounds(row_t2, pt),
            "expected {pt:?} over sidebar overlay rows {row_t1:?} or {row_t2:?}"
        );
    }
}

#[gpui::test]
fn h2_floating_notice_row_edge_copy_and_text_block_overlay_until_dismissed(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_connected_thread_window(cx, "notice-occlude-overlay");
    visual.simulate_resize(size(px(740.0), px(640.0)));
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.toggle_sidebar(window, cx);
        view.push_notice(
            Notice::timed("occ-1", NoticeKind::Error, "Save failed: disk full")
                .with_reason("disk full"),
            cx,
        );
        view.push_notice(
            Notice::timed(
                "occ-spacer",
                NoticeKind::Info,
                "Spacer line one\nSpacer line two",
            ),
            cx,
        );
    });
    support::draw(&mut visual);
    let points = floating_notice_points(
        &mut visual,
        "notice-item-1",
        "notice-text-1",
        "notice-reason-copy-1",
    );
    assert_points_over_sidebar_rows(&mut visual, points);
    for pt in points {
        visual.simulate_click(pt, Modifiers::none());
        support::draw(&mut visual);
        assert!(visual.debug_bounds("notice-item-1").is_some());
        assert!(sidebar_overlay_open(&mut visual, window));
    }
    let close = visual.debug_bounds("notice-close-1").expect("close");
    visual.simulate_click(close.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(sidebar_overlay_open(&mut visual, window));
    visual.simulate_click(points[0], Modifiers::none());
    support::draw(&mut visual);
    assert!(!sidebar_overlay_open(&mut visual, window));
}

#[gpui::test]
fn h2_floating_notice_row_edge_copy_and_text_block_add_step_until_dismissed(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_connected_thread_window(cx, "notice-occlude-addstep");
    with_main_view(&mut visual, window, |view, window, cx| {
        open_add_project(view, window, cx);
        view.push_notice(
            Notice::timed("occ-2", NoticeKind::Error, "Open failed: denied").with_reason("denied"),
            cx,
        );
    });
    support::draw(&mut visual);
    let backdrop = visual.debug_bounds("add-step").expect("add step backdrop");
    let panel = visual
        .debug_bounds("add-step-panel")
        .expect("add step panel");
    let points = floating_notice_points(
        &mut visual,
        "notice-item-0",
        "notice-text-0",
        "notice-reason-copy-0",
    );
    for pt in points {
        assert!(
            point_in_bounds(backdrop, pt) && !point_in_bounds(panel, pt),
            "expected {pt:?} over add-step dim {backdrop:?} outside {panel:?}"
        );
        visual.simulate_click(pt, Modifiers::none());
        support::draw(&mut visual);
        assert!(
            visual.debug_bounds("add-step-panel").is_some(),
            "floating notice press must keep AddStep open"
        );
    }
    let close = visual.debug_bounds("notice-close-0").expect("close");
    visual.simulate_click(close.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds("add-step-panel").is_some());
    visual.simulate_click(points[0], Modifiers::none());
    support::draw(&mut visual);
    assert!(
        visual.debug_bounds("add-step-panel").is_none(),
        "same point must close AddStep once notice is gone"
    );
}

#[gpui::test]
fn g7_standing_connection_error_copies_reason_and_selects_text(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_connected_thread_window(cx, "conn-copy");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(failed_connection_snapshot(), Duration::from_secs(3), cx);
        view.poll_at(Duration::from_secs(3), cx);
    });
    support::draw(&mut visual);
    let copy = visual
        .debug_bounds(STANDING_COPY_ID)
        .expect("standing notice copy button");
    visual.simulate_click(copy.center(), Modifiers::none());
    support::draw(&mut visual);
    let copied = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("copied connection reason");
    assert!(copied.contains("environment mismatch"));
    assert!(!copied.starts_with("Failed"));
    assert!(support::a11y_tree(&mut visual).contains(COPIED_REASON_LABEL));
    advance(&mut visual, NOTICE_COPIED_DURATION);
    assert!(!current_a11y_tree(&mut visual).contains(COPIED_REASON_LABEL));

    drag_select_middle(&mut visual, STANDING_TEXT_ID);
    visual.simulate_keystrokes(&primary_copy_key());
    let selected = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("selected standing text");
    assert!(!selected.is_empty());
}

#[gpui::test]
fn g7_agent_error_notice_copies_reason_and_selects_text(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_connected_thread_window(cx, "agent-copy");
    let reason = "agent binary missing at /bad/path";
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::Environment(agent_environment("error", Some(reason))),
            Duration::ZERO,
            cx,
        );
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    let copy = visual
        .debug_bounds(AGENT_NOTICE_COPY_ID)
        .expect("agent notice copy button");
    visual.simulate_click(copy.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some(reason.to_string())
    );
    assert!(support::a11y_tree(&mut visual).contains(COPIED_REASON_LABEL));
    advance(&mut visual, NOTICE_COPIED_DURATION);
    assert!(!current_a11y_tree(&mut visual).contains(COPIED_REASON_LABEL));

    drag_select_middle(&mut visual, AGENT_NOTICE_MESSAGE_ID);
    visual.simulate_keystrokes(&primary_copy_key());
    let selected = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("selected agent message");
    assert!(!selected.is_empty());
    assert!(reason.contains(&selected));

    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::Environment(agent_environment("warning", Some("sign in soon"))),
            Duration::ZERO,
            cx,
        );
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(AGENT_NOTICE_COPY_ID).is_none());
}

#[gpui::test]
fn g8_a38_main_window_send_failure_filled_vs_empty_composer(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_connected_thread_window(cx, "send-a38");
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(send_call.clone());
    });
    set_composer_text(&mut visual, window, "original unsent message");
    let send = visual.debug_bounds("composer-send").expect("send button");
    visual.simulate_click(send.center(), Modifiers::none());
    let requests = wait_send_calls(&mut visual, window, &send_call, 1);
    let (cmd1, _) = requests[0].clone();
    set_composer_text(&mut visual, window, "new draft typed after send");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::SendMessage {
                command_id: cmd1,
                result: Err(ClientError::runtime("server busy")),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds("notice-copy-0").is_some());
    assert!(visual.debug_bounds("notice-reason-copy-0").is_none());
    let copy_msg = visual.debug_bounds("notice-copy-0").expect("b25 copy");
    visual.simulate_click(copy_msg.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some("original unsent message".to_string())
    );
}

#[gpui::test]
fn g8_a38_main_window_send_failure_empty_composer_copies_reason(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_connected_thread_window(cx, "send-a38-empty");
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(send_call.clone());
    });
    set_composer_text(&mut visual, window, "message to restore");
    let send = visual.debug_bounds("composer-send").expect("send button");
    visual.simulate_click(send.center(), Modifiers::none());
    let requests = wait_send_calls(&mut visual, window, &send_call, 1);
    let (cmd1, _) = requests[0].clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::SendMessage {
                command_id: cmd1,
                result: Err(ClientError::runtime("quota limit reached")),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds("notice-copy-0").is_none());
    let copy = visual
        .debug_bounds("notice-reason-copy-0")
        .expect("reason copy button");
    visual.simulate_click(copy.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some("quota limit reached".to_string())
    );
}

#[gpui::test]
fn g11_window_reactivation_leaves_focus_in_notice_text(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_connected_thread_window(cx, "notice-reactivate");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.push_notice(
            Notice::timed("act-1", NoticeKind::Error, "Failed: timeout").with_reason("timeout"),
            cx,
        );
    });
    support::draw(&mut visual);
    let text = visual.debug_bounds("notice-text-0").expect("notice text");
    visual.simulate_click(text.center(), Modifiers::none());
    support::draw(&mut visual);
    let notice_focus = visual
        .update(|w, cx| w.focused(cx))
        .expect("notice text focus");
    assert!(!composer_focused(&mut visual, window));

    visual.deactivate_window();
    support::draw(&mut visual);
    support::activate(&mut visual);
    support::draw(&mut visual);
    assert_eq!(
        visual.update(|w, cx| w.focused(cx)),
        Some(notice_focus),
        "window reactivation must leave focus in notice text"
    );
    assert!(!composer_focused(&mut visual, window));
}
