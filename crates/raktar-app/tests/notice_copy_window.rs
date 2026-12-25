mod support;

use support::composer::*;

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size,
};
use raktar_app::chooser_texts::{AGENT_NOTICE_COPY_ID, AGENT_NOTICE_MESSAGE_ID};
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

fn advance(cx: &mut VisualTestContext, duration: Duration) {
    cx.executor().advance_clock(duration);
    cx.run_until_parked();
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
        "server_version": "0.1.0",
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

#[gpui::test]
fn g6_floating_notice_press_does_not_close_overlay_or_add_step(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_connected_thread_window(cx, "notice-occlude");
    visual.simulate_resize(size(px(500.0), px(640.0)));
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.toggle_sidebar(window, cx);
        view.push_notice(
            Notice::timed("occ-1", NoticeKind::Error, "Save failed: disk full")
                .with_reason("disk full"),
            cx,
        );
    });
    support::draw(&mut visual);
    assert!(with_main_view(&mut visual, window, |view, _, _| {
        view.sidebar_frame().overlay_open()
    }));
    let text = visual.debug_bounds("notice-text-0").expect("notice text");
    visual.simulate_click(text.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(
        with_main_view(&mut visual, window, |view, _, _| {
            view.sidebar_frame().overlay_open()
        }),
        "clicking floating notice text must not close sidebar overlay"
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
    assert!(!support::a11y_tree(&mut visual).contains(COPIED_REASON_LABEL));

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
    assert!(!support::a11y_tree(&mut visual).contains(COPIED_REASON_LABEL));

    drag_select_middle(&mut visual, AGENT_NOTICE_MESSAGE_ID);
    visual.simulate_keystrokes(&primary_copy_key());
    let selected = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("selected agent message");
    assert!(!selected.is_empty());
    assert!(reason.contains(&selected));

    // Warning agent notice has no copy button.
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

    // Send fails while composer already holds new text: B25 copy button only, no second copy.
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
