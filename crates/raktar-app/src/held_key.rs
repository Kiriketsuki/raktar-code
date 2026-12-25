//! Shared GPUI per-window held-key tracker and repeat reader.
//! Spec 08 B26 to B28, B33, B60 and spec 12 B5, B32.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, App, Global, KeyDownEvent, KeyUpEvent, Keystroke, PlatformInput, Task, Window,
};

use crate::held_key_rule::{
    HeldKeyMode, HeldKeyState, KeyUpDecision, ReleaseTimerDecision, normalize_key_name,
};

struct DeferredRelease {
    id: u64,
    event: KeyUpEvent,
    _task: Task<()>,
}

struct ActiveKeyDown {
    keystroke: Keystroke,
    raw_is_held: bool,
    effective_is_held: bool,
}

struct WindowHeldKeyState {
    tracker: HeldKeyState,
    current_key_down: Option<ActiveKeyDown>,
    deferred_releases: HashMap<String, DeferredRelease>,
    replaying_release: bool,
    was_active: bool,
}

impl WindowHeldKeyState {
    fn new(mode: HeldKeyMode, active: bool) -> Self {
        Self {
            tracker: HeldKeyState::new(mode),
            current_key_down: None,
            deferred_releases: HashMap::new(),
            replaying_release: false,
            was_active: active,
        }
    }

    fn reset_for_deactivation(&mut self) {
        let tracker = std::mem::take(&mut self.tracker);
        self.tracker = tracker.on_window_deactivated();
        self.current_key_down = None;
        self.deferred_releases.clear();
        self.replaying_release = false;
    }
}

#[derive(Default)]
struct HeldKeyGlobal {
    started: Option<Instant>,
    windows: HashMap<AnyWindowHandle, WindowHeldKeyState>,
}

impl Global for HeldKeyGlobal {}

/// Report whether a key down event is a held repeat, including inferred X11 repeats.
pub fn key_event_is_held(event: &KeyDownEvent, window: &Window, cx: &App) -> bool {
    if event.is_held {
        return true;
    }
    let key = window.window_handle();
    cx.try_global::<HeldKeyGlobal>()
        .and_then(|global| global.windows.get(&key))
        .and_then(|win| win.current_key_down.as_ref())
        .is_some_and(|active| {
            active.raw_is_held == event.is_held
                && active.keystroke == event.keystroke
                && active.effective_is_held
        })
}

/// Set the held-key detection mode for one window. Tests use this to exercise X11 mode.
pub fn set_window_held_key_mode(window: &Window, mode: HeldKeyMode, cx: &mut App) {
    ensure_held_key_global(cx);
    let key = window.window_handle();
    let active = window.is_window_active();
    let global = cx.global_mut::<HeldKeyGlobal>();
    global
        .windows
        .insert(key, WindowHeldKeyState::new(mode, active));
}

/// Reset per-window held-key state when a window becomes inactive so missed releases never stick.
pub(crate) fn sync_window_held_key_active(window: &Window, cx: &mut App) {
    if cx.try_global::<HeldKeyGlobal>().is_none() {
        return;
    }
    let key = window.window_handle();
    let active = window.is_window_active();
    let global = cx.global_mut::<HeldKeyGlobal>();
    if let Some(win) = global.windows.get_mut(&key) {
        if win.was_active && !active {
            win.reset_for_deactivation();
        }
        win.was_active = active;
    }
}

/// Track one root key down event before child listeners run and store its effective held flag.
pub(crate) fn handle_window_held_key_down(
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    sync_window_held_key_active(window, cx);
    ensure_window_state(window, cx);
    let now = elapsed_now(cx);
    let key = window.window_handle();
    let norm = normalize_key_name(event.keystroke.key.as_str());
    let global = cx.global_mut::<HeldKeyGlobal>();
    let Some(win) = global.windows.get_mut(&key) else {
        return event.is_held;
    };
    let tracker = std::mem::take(&mut win.tracker);
    let (next, decision) = tracker.on_key_down(event.keystroke.key.as_str(), event.is_held, now);
    win.tracker = next;
    if decision.is_held || decision.flush_expired_release.is_some() {
        win.deferred_releases.remove(&norm);
    }
    win.current_key_down = Some(ActiveKeyDown {
        keystroke: event.keystroke.clone(),
        raw_is_held: event.is_held,
        effective_is_held: decision.is_held,
    });
    decision.is_held
}

/// Track one root key up event and hold back activate releases briefly on X11.
pub(crate) fn handle_window_held_key_up(
    event: &KeyUpEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if take_replaying_release(window, cx) {
        return false;
    }
    sync_window_held_key_active(window, cx);
    ensure_window_state(window, cx);
    let defer_activate = !crate::text_field::any_text_field_focused(window, cx);
    let now = elapsed_now(cx);
    let key = window.window_handle();
    let decision = {
        let global = cx.global_mut::<HeldKeyGlobal>();
        let Some(win) = global.windows.get_mut(&key) else {
            return false;
        };
        win.current_key_down = None;
        let tracker = std::mem::take(&mut win.tracker);
        let (next, decision) = tracker.on_key_up(
            event.keystroke.key.as_str(),
            event.keystroke.modifiers.modified(),
            defer_activate,
            now,
        );
        win.tracker = next;
        decision
    };
    let KeyUpDecision::Defer { id, delay } = decision else {
        return false;
    };
    window.prevent_default();
    cx.stop_propagation();
    schedule_deferred_release(event.clone(), id, delay, window, cx);
    true
}

/// Remove held-key tracking state for a closed window.
pub(crate) fn remove_window_held_key_state(window: AnyWindowHandle, cx: &mut App) {
    if cx.try_global::<HeldKeyGlobal>().is_some() {
        cx.global_mut::<HeldKeyGlobal>().windows.remove(&window);
    }
}

/// Prune held-key tracking entries for windows that are no longer open.
pub(crate) fn prune_closed_window_held_key_states(cx: &mut App) {
    if cx.try_global::<HeldKeyGlobal>().is_none() {
        return;
    }
    let live = cx.windows();
    cx.global_mut::<HeldKeyGlobal>()
        .windows
        .retain(|handle, _| live.contains(handle));
}

fn schedule_deferred_release(
    event: KeyUpEvent,
    id: u64,
    delay: Duration,
    window: &mut Window,
    cx: &mut App,
) {
    let norm = normalize_key_name(event.keystroke.key.as_str());
    let task_key = norm.clone();
    let task = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(delay).await;
        let updated = cx.update(|window, cx| {
            on_release_timer_fired(&task_key, id, window, cx);
        });
        if updated.is_err() {
            // The window closed before the release timer fired.
        }
    });
    let handle = window.window_handle();
    if let Some(win) = cx.global_mut::<HeldKeyGlobal>().windows.get_mut(&handle) {
        win.deferred_releases.insert(
            norm,
            DeferredRelease {
                id,
                event,
                _task: task,
            },
        );
    }
}

fn on_release_timer_fired(key: &str, id: u64, window: &mut Window, cx: &mut App) {
    sync_window_held_key_active(window, cx);
    if cx.try_global::<HeldKeyGlobal>().is_none() {
        return;
    }
    let now = elapsed_now(cx);
    let handle = window.window_handle();
    let confirmed_event = {
        let global = cx.global_mut::<HeldKeyGlobal>();
        let Some(win) = global.windows.get_mut(&handle) else {
            return;
        };
        let tracker = std::mem::take(&mut win.tracker);
        let (next, decision) = tracker.on_release_timer(key, id, now);
        win.tracker = next;
        if decision != ReleaseTimerDecision::Dispatch {
            return;
        }
        let matching = win
            .deferred_releases
            .get(key)
            .is_some_and(|deferred| deferred.id == id);
        if !matching {
            return;
        }
        let event = win
            .deferred_releases
            .remove(key)
            .map(|deferred| deferred.event);
        if event.is_some() {
            win.replaying_release = true;
        }
        event
    };
    let Some(event) = confirmed_event else {
        return;
    };
    let _ = window.dispatch_event(PlatformInput::KeyUp(event), cx);
    set_replaying_release(window, false, cx);
}

fn take_replaying_release(window: &Window, cx: &mut App) -> bool {
    if cx.try_global::<HeldKeyGlobal>().is_none() {
        return false;
    }
    let key = window.window_handle();
    let Some(win) = cx.global_mut::<HeldKeyGlobal>().windows.get_mut(&key) else {
        return false;
    };
    if !win.replaying_release {
        return false;
    }
    win.replaying_release = false;
    win.current_key_down = None;
    true
}

fn set_replaying_release(window: &Window, value: bool, cx: &mut App) {
    if cx.try_global::<HeldKeyGlobal>().is_none() {
        return;
    }
    let key = window.window_handle();
    if let Some(win) = cx.global_mut::<HeldKeyGlobal>().windows.get_mut(&key) {
        win.replaying_release = value;
    }
}

fn ensure_held_key_global(cx: &mut App) {
    if cx.try_global::<HeldKeyGlobal>().is_none() {
        cx.set_global(HeldKeyGlobal::default());
    }
}

fn ensure_window_state(window: &Window, cx: &mut App) {
    ensure_held_key_global(cx);
    let key = window.window_handle();
    let active = window.is_window_active();
    let mode = HeldKeyMode::from_compositor(cx.compositor_name());
    let global = cx.global_mut::<HeldKeyGlobal>();
    global
        .windows
        .entry(key)
        .or_insert_with(|| WindowHeldKeyState::new(mode, active));
}

fn elapsed_now(cx: &mut App) -> Duration {
    ensure_held_key_global(cx);
    let now = cx.background_executor().now();
    let global = cx.global_mut::<HeldKeyGlobal>();
    let origin = *global.started.get_or_insert(now);
    now.saturating_duration_since(origin)
}
