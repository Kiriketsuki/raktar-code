//! Per-window GPUI wiring for the X11 held-key rule (active on X11 only).

use std::collections::HashMap;
use std::time::Instant;

use gpui::{AnyWindowHandle, App, Global, KeyDownEvent, KeyUpEvent, Window};

use crate::window_frame::window_system_for_app;
use crate::window_frame_rule::WindowSystem;
use crate::x11_held_key_rule::X11HeldKeyRule;

#[derive(Default)]
struct WindowState {
    rule: X11HeldKeyRule,
    current_is_held: bool,
}

struct X11HeldKeyGlobal {
    origin: Instant,
    windows: HashMap<AnyWindowHandle, WindowState>,
}

impl Global for X11HeldKeyGlobal {}

fn with_x11_state(window: &Window, cx: &mut App, f: impl FnOnce(&mut WindowState, u64)) {
    if window_system_for_app(cx) != Some(WindowSystem::X11) {
        return;
    }
    let now = cx.background_executor().now();
    if cx.try_global::<X11HeldKeyGlobal>().is_none() {
        cx.set_global(X11HeldKeyGlobal {
            origin: now,
            windows: HashMap::new(),
        });
    }
    let g = cx.global_mut::<X11HeldKeyGlobal>();
    let ms = u64::try_from(now.saturating_duration_since(g.origin).as_millis()).unwrap_or(u64::MAX);
    f(g.windows.entry(window.window_handle()).or_default(), ms);
}

pub(crate) fn record_x11_key_down(event: &KeyDownEvent, window: &Window, cx: &mut App) {
    with_x11_state(window, cx, |s, ms| {
        s.current_is_held = s.rule.on_key_down(&event.keystroke.key, event.is_held, ms);
    });
}

pub(crate) fn record_x11_key_up(event: &KeyUpEvent, window: &Window, cx: &mut App) {
    with_x11_state(window, cx, |s, ms| {
        s.rule.on_key_up(&event.keystroke.key, ms);
        s.current_is_held = false;
    });
}

pub fn reset_x11_held_keys(window: &Window, cx: &mut App) {
    remove_window_held_key_state(window.window_handle(), cx);
}

pub(crate) fn remove_window_held_key_state(window: AnyWindowHandle, cx: &mut App) {
    if cx.try_global::<X11HeldKeyGlobal>().is_some() {
        cx.global_mut::<X11HeldKeyGlobal>().windows.remove(&window);
    }
}

pub fn is_key_held(event: &KeyDownEvent, window: &Window, cx: &App) -> bool {
    if event.is_held || window_system_for_app(cx) != Some(WindowSystem::X11) {
        return event.is_held;
    }
    cx.try_global::<X11HeldKeyGlobal>()
        .and_then(|g| g.windows.get(&window.window_handle()))
        .is_some_and(|s| s.current_is_held)
}
