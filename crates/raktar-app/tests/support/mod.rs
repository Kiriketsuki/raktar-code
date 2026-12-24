#![allow(dead_code)]

pub mod composer;

use gpui::{
    AppContext, Entity, KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext,
};
use raktar_app::OpenPartsState;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_client::{ConnectionState, ConnectionUpdate};

pub fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

pub fn activate(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
}

pub fn key_down(cx: &mut VisualTestContext, key: &'static str, is_held: bool) {
    cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse(key).expect("keystroke"),
        is_held,
        prefer_character_input: false,
    });
}

pub fn key_up(cx: &mut VisualTestContext, key: &'static str) {
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse(key).expect("keystroke"),
    });
}

pub fn press(cx: &mut VisualTestContext, key: &'static str) {
    key_down(cx, key, false);
    key_up(cx, key);
}

pub fn open_parts(cx: &mut TestAppContext) -> Entity<OpenPartsState> {
    cx.update(|cx| cx.new(|_| OpenPartsState::new()))
}

pub fn connected_snapshot(identity: &str) -> ShellEvent {
    connected_snapshot_optional(Some(identity))
}

pub fn connected_snapshot_optional(identity: Option<&str>) -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: identity.map(str::to_string),
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
}

pub fn a11y_tree(cx: &mut VisualTestContext) -> String {
    cx.simulate_accessibility_activation();
    draw(cx);
    cx.update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default()
}
