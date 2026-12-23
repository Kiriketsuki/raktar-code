#![allow(dead_code)]
use gpui::{KeyDownEvent, KeyUpEvent, Keystroke, VisualTestContext};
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
pub fn press(cx: &mut VisualTestContext, key: &'static str) {
    key_down(cx, key, false);
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse(key).expect("keystroke"),
    });
}
pub fn a11y_tree(cx: &mut VisualTestContext) -> String {
    cx.simulate_accessibility_activation();
    draw(cx);
    cx.update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default()
}
