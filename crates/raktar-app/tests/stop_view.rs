mod support;

use support::composer::*;
use support::stop::*;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, point, px, size};
use raktar_app::environment_bindings::STOP_WORK_ACTION;
use raktar_app::environment_data::{
    EnvironmentAction, EnvironmentDataController, EnvironmentEvent, EnvironmentViewData,
};
use raktar_app::shell_runner::ShellEvent;
use raktar_app::stop_texts;
use raktar_app::work_panel_view::WORK_PANEL_PANEL_ID;
use raktar_client::{ClientError, EmergencyStopOutcome, EmergencyStopReply, MessageDelivery};
use raktar_wire::EnvironmentSnapshot;
use serde_json::json;

#[gpui::test]
fn a14_a6_stop_line_emergency_stop_and_run_end(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "stop-line");
    assert!(visual.debug_bounds("composer-stop").is_some());
    assert!(visual.debug_bounds("composer-send").is_none());
    click_selector(&mut visual, "composer-stop");
    let stops = calls.stops();
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0].1.thread_id, THREAD_ID);
    assert!(visual.debug_bounds("stop-line").is_some());
    assert!(visual.debug_bounds("stop-line-emergency-stop").is_none());
    assert!(with_main_view(&mut visual, window, |view, _window, _cx| {
        view.stop_timer_running()
    }));
    advance_stop_clock(&mut visual, 10);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("The agent did not answer Stop"));
    assert!(visual.debug_bounds("stop-line-emergency-stop").is_some());
    click_selector(&mut visual, "stop-line-emergency-stop");
    let emergencies = calls.emergencies();
    assert_eq!(emergencies.len(), 1);
    assert_eq!(emergencies[0].1.thread_id, THREAD_ID);
    assert_eq!(emergencies[0].1.run_id.as_deref(), Some(RUN_ID));
    let (command_id, input) = emergencies[0].clone();
    let reply = EmergencyStopReply {
        cursor: 1,
        outcome: EmergencyStopOutcome::Released,
        shared_thread_ids: Vec::new(),
    };
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::EmergencyStop {
                command_id,
                input,
                result: Ok(reply),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(stop_texts::EMERGENCY_RELEASED_TEXT));
    apply_status(&mut visual, window, "interrupted", Vec::new());
    support::draw(&mut visual);
    assert!(visual.debug_bounds("stop-line").is_none());
    assert!(!with_main_view(
        &mut visual,
        window,
        |view, _window, _cx| { view.stop_timer_running() }
    ));
}

#[gpui::test]
fn a17_b20_second_stop_after_ten_seconds_sends_new_command(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual, calls) = open_running_thread(cx, "second-stop");
    click_selector(&mut visual, "composer-stop");
    let first = calls.stops();
    assert_eq!(first.len(), 1);
    advance_stop_clock(&mut visual, 10);
    assert!(visual.debug_bounds("stop-line-emergency-stop").is_some());
    click_selector(&mut visual, "composer-stop");
    let stops = calls.stops();
    assert_eq!(stops.len(), 2);
    assert_ne!(stops[0].0, stops[1].0);
    assert_eq!(stops[1].1.thread_id, THREAD_ID);
    assert!(visual.debug_bounds("stop-line-emergency-stop").is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Stopping the run"));
    advance_stop_clock(&mut visual, 10);
    assert!(visual.debug_bounds("stop-line-emergency-stop").is_some());
}

#[gpui::test]
fn a7_b26_b27_composer_stop_yields_to_send_and_send_never_stops(cx: &mut TestAppContext) {
    let (dir, window, mut visual, calls) = open_running_thread(cx, "composer-stop");
    let send = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(send.clone());
    });
    assert!(visual.debug_bounds("composer-stop").is_some());
    focus_composer(&mut visual, window);
    visual.simulate_input("draft");
    support::draw(&mut visual);
    assert!(visual.debug_bounds("composer-send").is_some());
    assert!(visual.debug_bounds("composer-stop").is_none());
    click_selector(&mut visual, "composer-send");
    assert!(calls.stops().is_empty());
    let requests = wait_send_calls(&mut visual, window, &send, 1);
    assert_eq!(requests[0].1.delivery, MessageDelivery::Steer);
    set_composer_text(&mut visual, window, "");
    assert!(visual.debug_bounds("composer-stop").is_some());
    click_selector(&mut visual, "composer-stop");
    assert_eq!(calls.stops().len(), 1);
    click_selector(&mut visual, "composer-stop");
    assert_eq!(calls.stops().len(), 1);
}

#[gpui::test]
fn b20_failed_stop_shows_notice_and_ends_pending_state(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "failed-stop");
    click_selector(&mut visual, "composer-stop");
    let command_id = calls.stops()[0].0.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::StopThread {
                command_id,
                result: Err(ClientError::runtime("the server refused")),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds("stop-line").is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Could not stop the run: the server refused"));
    assert!(visual.debug_bounds("composer-stop").is_some());
    click_selector(&mut visual, "composer-stop");
    assert_eq!(calls.stops().len(), 2);
}

#[gpui::test]
fn a10_e17_offline_disables_controls_and_sends_no_command(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "stop-offline");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(reconnecting_snapshot(), Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(stop_texts::STOP_DISABLED_CONNECTION));
    click_selector(&mut visual, "composer-stop");
    assert!(calls.stops().is_empty());
    focus_root(&mut visual, window);
    support::key_down(&mut visual, "escape", false);
    support::key_up(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(calls.stops().is_empty());
}

#[gpui::test]
fn a18_b31_b33_e11_e12_shortcut_ignores_text_repeat_and_no_work(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "shortcut");
    focus_composer(&mut visual, window);
    visual.simulate_input("text");
    support::draw(&mut visual);
    support::press(&mut visual, "escape");
    assert!(calls.stops().is_empty());
    set_composer_text(&mut visual, window, "");
    focus_root(&mut visual, window);
    support::press(&mut visual, "escape");
    assert_eq!(calls.stops().len(), 1);
    support::key_down(&mut visual, "escape", true);
    support::key_up(&mut visual, "escape");
    assert_eq!(calls.stops().len(), 1);
    advance_stop_clock(&mut visual, 10);
    support::press(&mut visual, "escape");
    assert_eq!(calls.stops().len(), 2);
    assert_ne!(calls.stops()[0].0, calls.stops()[1].0);
    apply_status(&mut visual, window, "interrupted", Vec::new());
    support::press(&mut visual, "escape");
    assert_eq!(calls.stops().len(), 2);
}

fn environment_with_stop_chord(chord: &str) -> EnvironmentViewData {
    let now = Instant::now();
    let (controller, actions) =
        EnvironmentDataController::new().apply(EnvironmentEvent::Connected, now);
    let token = match actions.as_slice() {
        [EnvironmentAction::Subscribe(token)] => *token,
        other => panic!("expected subscribe, got {other:?}"),
    };
    let snapshot = EnvironmentSnapshot {
        environment_profile: json!({"environment_identity": "env-1", "display_name": "Workstation", "platform": {"os": "windows", "architecture": "x86_64"}, "server_version": env!("CARGO_PKG_VERSION"), "protocol_version": 1}),
        server_settings: json!({"display_name": "Workstation"}),
        keyboard_bindings: json!({"effective": [{"action": STOP_WORK_ACTION, "chord": chord}], "problems": []}),
        provider_records: json!([]),
        local_agent_settings: json!([]),
        startup_report: None,
    };
    let event = EnvironmentEvent::Snapshot(token, Box::new(snapshot));
    controller.apply(event, now).0.view().clone()
}

fn custom_stop_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-shift-s"
    } else {
        "ctrl-shift-s"
    }
}

#[gpui::test]
fn a18_shortcut_chord_comes_from_stored_bindings(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "custom-chord");
    let data = environment_with_stop_chord("primary+shift+s");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_environment_data(data, cx);
    });
    focus_root(&mut visual, window);
    support::press(&mut visual, "escape");
    assert!(calls.stops().is_empty());
    support::press(&mut visual, custom_stop_key());
    assert_eq!(calls.stops().len(), 1);
}

#[gpui::test]
fn a25_settings_screen_escape_closes_screen_before_stop(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "settings-escape");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(None, window, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_none());
    assert!(calls.stops().is_empty());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert_eq!(calls.stops().len(), 1);
}

#[gpui::test]
fn a25_b31_work_panel_overlay_closes_and_focus_wins_over_stop(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "panel-escape");
    visual.simulate_resize(size(px(700.0), px(700.0)));
    visual.run_until_parked();
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.toggle_work_panel(window, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    assert!(calls.stops().is_empty());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert_eq!(calls.stops().len(), 1);
}

#[gpui::test]
fn a18_b31_work_panel_focus_blocks_stop_shortcut(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "panel-focus");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.toggle_work_panel(window, cx);
        let focus = view.work_panel_panel_focus().clone();
        window.focus(&focus, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    assert!(calls.stops().is_empty());
}

#[gpui::test]
fn s2_stop_session_in_a_survives_b_and_ends_from_catalog_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "session-across-thread");
    click_selector(&mut visual, "composer-stop");
    assert_eq!(calls.stops().len(), 1);
    assert!(visual.debug_bounds("stop-line").is_some());
    open_route_only(&mut visual, window, OTHER_THREAD_ID);
    assert!(visual.debug_bounds("stop-line").is_none());
    apply_catalog(&mut visual, window, catalog(RUN_ID, "running"));
    open_route_only(&mut visual, window, THREAD_ID);
    assert!(visual.debug_bounds("stop-line").is_some());
    open_route_only(&mut visual, window, OTHER_THREAD_ID);
    apply_catalog(&mut visual, window, catalog(RUN_ID, "interrupted"));
    open_route_only(&mut visual, window, THREAD_ID);
    assert!(visual.debug_bounds("stop-line").is_none());
    assert!(!with_main_view(
        &mut visual,
        window,
        |view, _window, _cx| view.stop_timer_running()
    ));
}

#[gpui::test]
fn v1_double_click_on_stop_sends_nothing_and_single_click_stops(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual, calls) = open_running_thread(cx, "stop-click-count");
    click_selector_with_count(&mut visual, "composer-stop", 2);
    assert!(calls.stops().is_empty());
    click_selector_with_count(&mut visual, "composer-stop", 1);
    assert_eq!(calls.stops().len(), 1);
}

#[gpui::test]
fn b46_stop_line_uses_the_same_column_as_the_composer(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual, _calls) = open_running_thread(cx, "stop-line-column");
    click_selector(&mut visual, "composer-stop");
    let line = visual.debug_bounds("stop-line").expect("stop line");
    let field = visual.debug_bounds("text-field").expect("composer field");
    assert!((line.size.width.as_f32() - field.size.width.as_f32()).abs() < 0.5);
    assert!((line.origin.x.as_f32() - field.origin.x.as_f32()).abs() < 0.5);
}

#[gpui::test]
fn u2_stop_line_at_live_end_keeps_last_row_above_line(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual, _calls) =
        open_running_thread_with_items(cx, "stop-line-live-end", long_items());
    assert!(visual.debug_bounds("timeline-row-m20").is_some());
    click_selector(&mut visual, "composer-stop");
    let line = visual.debug_bounds("stop-line").expect("stop line");
    let last = visual
        .debug_bounds("timeline-row-m20")
        .expect("last row after line");
    assert!(
        last.origin.y.as_f32() + last.size.height.as_f32() <= line.origin.y.as_f32() + 0.5,
        "last row ends above line: last={last:?} line={line:?}"
    );
}

#[gpui::test]
fn u2_stop_line_above_live_end_keeps_first_visible_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "stop-line-above-end", long_items());
    let scroll_at = point(px(600.0), px(300.0));
    visual.simulate_mouse_move(scroll_at, None::<MouseButton>, Modifiers::default());
    support::draw(&mut visual);
    visual.simulate_event(ScrollEvent {
        position: scroll_at,
        delta: ScrollDelta::Lines(point(0.0, 20.0)),
        ..Default::default()
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(
        visual.debug_bounds("timeline-scroll-to-end").is_some(),
        "scrolled away from live end"
    );
    let (selector, before) = first_visible_row(&mut visual);
    click_selector(&mut visual, "composer-stop");
    let line = visual.debug_bounds("stop-line").expect("stop line");
    let control = visual
        .debug_bounds("timeline-scroll-to-end")
        .expect("scroll control");
    assert!(
        control.origin.y.as_f32() + control.size.height.as_f32() <= line.origin.y.as_f32() + 0.5,
        "scroll control above line: control={control:?} line={line:?}"
    );
    let with_line = visual.debug_bounds(selector).expect("first row after line");
    assert!(
        (with_line.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5,
        "first visible row stays when line comes"
    );
    apply_catalog(&mut visual, window, catalog(RUN_ID, "interrupted"));
    assert!(visual.debug_bounds("stop-line").is_none());
    let after_end = visual
        .debug_bounds(selector)
        .expect("first row after line leaves");
    assert!(
        (after_end.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5,
        "first visible row stays when line leaves"
    );
}

#[gpui::test]
fn b72_failed_stop_notice_copies_reason_only(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "stop-fail-copy");
    click_selector(&mut visual, "composer-stop");
    let (command_id, _) = calls.stops().pop().expect("stop command");
    let reason = "missing the right to stop";
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::StopThread {
                command_id,
                result: Err(ClientError::runtime(reason)),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    click_selector(&mut visual, "notice-reason-copy-0");
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some(reason.to_string())
    );
}

#[gpui::test]
fn b72_failed_emergency_stop_notice_copies_reason_only(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "emergency-fail-copy");
    click_selector(&mut visual, "composer-stop");
    advance_stop_clock(&mut visual, 10);
    click_selector(&mut visual, "stop-line-emergency-stop");
    let (command_id, input) = calls.emergencies().pop().expect("emergency command");
    let reason = "worker refused emergency stop";
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::EmergencyStop {
                command_id,
                input,
                result: Err(ClientError::runtime(reason)),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    click_selector(&mut visual, "notice-reason-copy-0");
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some(reason.to_string())
    );
}
