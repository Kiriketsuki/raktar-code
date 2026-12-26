//! App-wide GPUI wiring for the X11 held-key rule (active on X11 only).

use std::time::Instant;

use gpui::{App, Global, KeyDownEvent, KeyUpEvent};

use crate::window_frame::window_system_for_app;
use crate::window_frame_rule::WindowSystem;
use crate::x11_held_key_rule::{X11HeldKeyRule, canonical_key};

struct X11HeldKeyGlobal {
    origin: Instant,
    rule: X11HeldKeyRule,
    last_key_down: Option<(String, bool)>,
}

impl Global for X11HeldKeyGlobal {}

fn with_x11_state(cx: &mut App, f: impl FnOnce(&mut X11HeldKeyGlobal, u64)) {
    if window_system_for_app(cx) != Some(WindowSystem::X11) {
        return;
    }
    let now = cx.background_executor().now();
    if cx.try_global::<X11HeldKeyGlobal>().is_none() {
        cx.set_global(X11HeldKeyGlobal {
            origin: now,
            rule: X11HeldKeyRule::new(),
            last_key_down: None,
        });
    }
    let g = cx.global_mut::<X11HeldKeyGlobal>();
    let ms = u64::try_from(now.saturating_duration_since(g.origin).as_millis()).unwrap_or(u64::MAX);
    f(g, ms);
}

pub(crate) fn record_x11_key_down(event: &KeyDownEvent, cx: &mut App) {
    let key = event.keystroke.key.as_str();
    let held = event.is_held;
    with_x11_state(cx, |g, ms| {
        let is_held = g.rule.on_key_down(key, held, ms);
        g.last_key_down = Some((canonical_key(key), is_held));
    });
}

pub(crate) fn record_x11_key_up(event: &KeyUpEvent, cx: &mut App) {
    let key = event.keystroke.key.as_str();
    with_x11_state(cx, |g, ms| {
        g.rule.on_key_up(key, ms);
        g.last_key_down = None;
    });
}

pub fn is_key_held(event: &KeyDownEvent, cx: &App) -> bool {
    if event.is_held || window_system_for_app(cx) != Some(WindowSystem::X11) {
        return event.is_held;
    }
    let key = canonical_key(&event.keystroke.key);
    cx.try_global::<X11HeldKeyGlobal>()
        .and_then(|g| g.last_key_down.as_ref())
        .filter(|(last_key, _)| *last_key == key)
        .map_or(event.is_held, |(_, held)| *held)
}
