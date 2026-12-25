//! GPUI global and per-window integration for the X11 held-key rule of issue #624.

use std::collections::HashMap;

use gpui::{AnyWindowHandle, App, Global, KeyDownEvent, KeyUpEvent, Window};

use crate::app_log_writer::log_event;
use crate::x11_held_key_rule::{
    HeldKeyRuleState, KeyEventKind, KeyRuleInput, ServerKeyState, TrackedKey,
    should_log_query_warning, should_query_server,
};
use crate::x11_keymap_probe::{KeymapProbe, default_platform_probe};

/// Compositor name reported by GPUI when running on X11.
pub const X11_COMPOSITOR_NAME: &str = "X11";

/// Log event emitted once per app run when the X11 keymap query fails.
pub const X11_QUERY_WARNING_EVENT: &str = "x11_held_key_query_failed";

const WARNING_LEVEL_KEY: &str = "level";
const WARNING_LEVEL_VALUE: &str = "warn";
const WARNING_REASON_KEY: &str = "reason";
const WARNING_REASON_VALUE: &str = "query_failed";

/// Returns true only on Linux when GPUI runs on the X11 compositor.
pub fn is_x11_session(cx: &App) -> bool {
    cfg!(target_os = "linux") && cx.compositor_name() == X11_COMPOSITOR_NAME
}

struct WindowHeldKeyState {
    rule: HeldKeyRuleState,
    current_key_down: Option<(TrackedKey, bool)>,
    probe_override: Option<Box<dyn KeymapProbe>>,
    force_x11_active: Option<bool>,
}

impl Default for WindowHeldKeyState {
    fn default() -> Self {
        Self {
            rule: HeldKeyRuleState::new(),
            current_key_down: None,
            probe_override: None,
            force_x11_active: None,
        }
    }
}

#[derive(Default)]
struct X11HeldKeyGlobal {
    windows: HashMap<AnyWindowHandle, WindowHeldKeyState>,
    shared_probe: Option<Box<dyn KeymapProbe>>,
    warning_logged: bool,
    warning_log_count: usize,
}

impl Global for X11HeldKeyGlobal {}

impl Drop for X11HeldKeyGlobal {
    fn drop(&mut self) {
        close_all_probes(self);
    }
}

/// Records a key-down event for the given window using the held-key rule.
pub fn handle_window_key_down(event: &KeyDownEvent, window: &Window, cx: &mut App) {
    let handle = window.window_handle();
    let x11_active = resolve_x11_active(handle, cx);
    if !x11_active && cx.try_global::<X11HeldKeyGlobal>().is_none() {
        return;
    }
    ensure_global(cx);
    let key = TrackedKey::from_key_name(event.keystroke.key.as_str());
    let win = cx
        .global_mut::<X11HeldKeyGlobal>()
        .windows
        .entry(handle)
        .or_default();
    let (next_rule, decision) = win.rule.step(KeyRuleInput {
        key,
        kind: KeyEventKind::Press,
        platform_is_held: event.is_held,
        x11_active,
        server_state: None,
    });
    win.rule = next_rule;
    win.current_key_down = key.map(|tracked| (tracked, decision.effective_is_held));
}

/// Records a key-up event and returns true when the release is an X11 fake repeat release.
pub fn handle_window_key_up(event: &KeyUpEvent, window: &Window, cx: &mut App) -> bool {
    let handle = window.window_handle();
    let x11_active = resolve_x11_active(handle, cx);
    let key = TrackedKey::from_key_name(event.keystroke.key.as_str());
    if !should_query_server(x11_active, key, KeyEventKind::Release) {
        if cx.has_global::<X11HeldKeyGlobal>() {
            clear_current_key_down(cx.global_mut::<X11HeldKeyGlobal>(), handle);
        }
        return false;
    }
    let Some(tracked) = key else {
        return false;
    };
    ensure_global(cx);
    let global = cx.global_mut::<X11HeldKeyGlobal>();
    let answer = query_probe_for_window(global, handle, tracked);
    maybe_log_query_warning(global, answer);
    let win = global.windows.entry(handle).or_default();
    let (next_rule, decision) = win.rule.step(KeyRuleInput {
        key: Some(tracked),
        kind: KeyEventKind::Release,
        platform_is_held: false,
        x11_active,
        server_state: Some(answer),
    });
    win.rule = next_rule;
    win.current_key_down = None;
    decision.suppress_release
}

/// Reports whether the active key-down event counts as held for the given window.
pub fn key_event_is_held(event: &KeyDownEvent, window: &Window, cx: &App) -> bool {
    if event.is_held {
        return true;
    }
    let Some(tracked) = TrackedKey::from_key_name(event.keystroke.key.as_str()) else {
        return false;
    };
    let handle = window.window_handle();
    cx.try_global::<X11HeldKeyGlobal>()
        .and_then(|global| global.windows.get(&handle))
        .is_some_and(|win| win.current_key_down == Some((tracked, true)))
}

/// Resets tracked key state when a window loses activation.
pub fn on_window_deactivated(window: &Window, cx: &mut App) {
    if !cx.has_global::<X11HeldKeyGlobal>() {
        return;
    }
    let handle = window.window_handle();
    let Some(win) = cx.global_mut::<X11HeldKeyGlobal>().windows.get_mut(&handle) else {
        return;
    };
    win.rule = win.rule.on_window_deactivated();
    win.current_key_down = None;
}

/// Removes tracked state for a closed window and closes any installed probe override.
pub fn remove_window_held_key_state(window: AnyWindowHandle, cx: &mut App) {
    if !cx.has_global::<X11HeldKeyGlobal>() {
        return;
    }
    if let Some(mut removed) = cx.global_mut::<X11HeldKeyGlobal>().windows.remove(&window) {
        close_window_probe(&mut removed);
    }
}

/// Removes held-key state entries for windows that are no longer open.
pub fn prune_closed_window_held_key_states(cx: &mut App) {
    if cx.try_global::<X11HeldKeyGlobal>().is_none() {
        return;
    }
    let live = cx.windows();
    let closed: Vec<AnyWindowHandle> = cx
        .global::<X11HeldKeyGlobal>()
        .windows
        .keys()
        .copied()
        .filter(|handle| !live.contains(handle))
        .collect();
    let global = cx.global_mut::<X11HeldKeyGlobal>();
    for handle in closed {
        if let Some(mut removed) = global.windows.remove(&handle) {
            close_window_probe(&mut removed);
        }
    }
}

/// Closes the shared probe and every window override probe cleanly.
pub fn shutdown_x11_held_key(cx: &mut App) {
    if cx.has_global::<X11HeldKeyGlobal>() {
        close_all_probes(cx.global_mut::<X11HeldKeyGlobal>());
    }
}

/// Installs a per-window keymap probe override and forces X11 active mode for that window.
pub fn install_window_keymap_probe(
    window: &Window,
    x11_active: bool,
    probe: Box<dyn KeymapProbe>,
    cx: &mut App,
) {
    ensure_global(cx);
    let handle = window.window_handle();
    let global = cx.global_mut::<X11HeldKeyGlobal>();
    if let Some(mut previous) = global.windows.remove(&handle) {
        close_window_probe(&mut previous);
    }
    global.windows.insert(
        handle,
        WindowHeldKeyState {
            rule: HeldKeyRuleState::new(),
            current_key_down: None,
            probe_override: Some(probe),
            force_x11_active: Some(x11_active),
        },
    );
}

/// Returns how many times the one-time X11 query failure warning was logged.
pub fn x11_query_warning_count(cx: &App) -> usize {
    cx.try_global::<X11HeldKeyGlobal>()
        .map_or(0, |global| global.warning_log_count)
}

fn ensure_global(cx: &mut App) {
    if cx.try_global::<X11HeldKeyGlobal>().is_none() {
        cx.set_global(X11HeldKeyGlobal::default());
    }
}

fn resolve_x11_active(handle: AnyWindowHandle, cx: &App) -> bool {
    let forced = cx
        .try_global::<X11HeldKeyGlobal>()
        .and_then(|global| global.windows.get(&handle))
        .and_then(|win| win.force_x11_active);
    forced.unwrap_or_else(|| is_x11_session(cx))
}

fn clear_current_key_down(global: &mut X11HeldKeyGlobal, handle: AnyWindowHandle) {
    if let Some(win) = global.windows.get_mut(&handle) {
        win.current_key_down = None;
    }
}

fn query_probe_for_window(
    global: &mut X11HeldKeyGlobal,
    handle: AnyWindowHandle,
    key: TrackedKey,
) -> ServerKeyState {
    let has_override = global
        .windows
        .get(&handle)
        .is_some_and(|win| win.probe_override.is_some());
    if has_override {
        return global
            .windows
            .get_mut(&handle)
            .and_then(|win| win.probe_override.as_mut())
            .map_or(ServerKeyState::NoAnswer, |probe| probe.query_key_state(key));
    }
    if global.shared_probe.is_none() {
        global.shared_probe = default_platform_probe();
    }
    match global.shared_probe.as_mut() {
        Some(probe) => probe.query_key_state(key),
        None => ServerKeyState::NoAnswer,
    }
}

fn maybe_log_query_warning(global: &mut X11HeldKeyGlobal, answer: ServerKeyState) {
    if should_log_query_warning(global.warning_logged, answer) {
        global.warning_logged = true;
        global.warning_log_count = global.warning_log_count.saturating_add(1);
        log_event(
            X11_QUERY_WARNING_EVENT,
            &[
                (WARNING_LEVEL_KEY, WARNING_LEVEL_VALUE),
                (WARNING_REASON_KEY, WARNING_REASON_VALUE),
            ],
        );
    }
}

fn close_window_probe(state: &mut WindowHeldKeyState) {
    if let Some(mut probe) = state.probe_override.take() {
        probe.close();
    }
}

fn close_all_probes(global: &mut X11HeldKeyGlobal) {
    if let Some(mut probe) = global.shared_probe.take() {
        probe.close();
    }
    for win in global.windows.values_mut() {
        close_window_probe(win);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::rc::Rc;

    use gpui::{
        Context, IntoElement, KeyDownEvent, KeyUpEvent, Keystroke, Render, TestAppContext, Window,
        div,
    };

    use super::{
        KeymapProbe, ServerKeyState, TrackedKey, handle_window_key_down, handle_window_key_up,
        install_window_keymap_probe, key_event_is_held, on_window_deactivated,
        remove_window_held_key_state, shutdown_x11_held_key, x11_query_warning_count,
    };

    struct EmptyView;

    impl Render for EmptyView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    struct FakeProbeState {
        answers: VecDeque<ServerKeyState>,
        queries: usize,
        closed: usize,
    }

    struct FakeProbe {
        state: Rc<RefCell<FakeProbeState>>,
    }

    impl FakeProbe {
        fn new(answers: Vec<ServerKeyState>) -> (Self, Rc<RefCell<FakeProbeState>>) {
            let state = Rc::new(RefCell::new(FakeProbeState {
                answers: answers.into(),
                queries: 0,
                closed: 0,
            }));
            (
                Self {
                    state: Rc::clone(&state),
                },
                state,
            )
        }
    }

    impl KeymapProbe for FakeProbe {
        fn query_key_state(&mut self, _key: TrackedKey) -> ServerKeyState {
            let mut state = self.state.borrow_mut();
            state.queries += 1;
            state
                .answers
                .pop_front()
                .unwrap_or(ServerKeyState::NoAnswer)
        }

        fn close(&mut self) {
            self.state.borrow_mut().closed += 1;
        }
    }

    fn key_down(key: &'static str, is_held: bool) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke::parse(key).expect("keystroke"),
            is_held,
            prefer_character_input: false,
        }
    }

    fn key_up(key: &'static str) -> KeyUpEvent {
        KeyUpEvent {
            keystroke: Keystroke::parse(key).expect("keystroke"),
        }
    }

    #[gpui::test]
    fn split_repeat_suppresses_fake_release_and_marks_repeat_held(cx: &mut TestAppContext) {
        let (_, vis) = cx.add_window_view(|_, _| EmptyView);
        let (probe, probe_state) = FakeProbe::new(vec![ServerKeyState::Down, ServerKeyState::Up]);
        vis.update(|window, cx| {
            install_window_keymap_probe(window, true, Box::new(probe), cx);

            let first = key_down("enter", false);
            handle_window_key_down(&first, window, cx);
            assert!(!key_event_is_held(&first, window, cx));

            let fake_up = key_up("enter");
            assert!(handle_window_key_up(&fake_up, window, cx));

            let repeat = key_down("enter", false);
            handle_window_key_down(&repeat, window, cx);
            assert!(key_event_is_held(&repeat, window, cx));

            let real_up = key_up("enter");
            assert!(!handle_window_key_up(&real_up, window, cx));

            let next = key_down("enter", false);
            handle_window_key_down(&next, window, cx);
            assert!(!key_event_is_held(&next, window, cx));
        });
        assert_eq!(probe_state.borrow().queries, 2);
    }

    #[gpui::test]
    fn non_x11_never_queries_probe_and_uses_platform_held(cx: &mut TestAppContext) {
        let (_, vis) = cx.add_window_view(|_, _| EmptyView);
        let (probe, probe_state) = FakeProbe::new(vec![ServerKeyState::Down]);
        vis.update(|window, cx| {
            install_window_keymap_probe(window, false, Box::new(probe), cx);

            let press = key_down("space", false);
            handle_window_key_down(&press, window, cx);
            assert!(!key_event_is_held(&press, window, cx));

            let held = key_down("space", true);
            handle_window_key_down(&held, window, cx);
            assert!(key_event_is_held(&held, window, cx));

            assert!(!handle_window_key_up(&key_up("space"), window, cx));
            assert!(!key_event_is_held(&press, window, cx));
        });
        assert_eq!(probe_state.borrow().queries, 0);
    }

    #[gpui::test]
    fn no_answer_logs_warning_once_across_multiple_failures(cx: &mut TestAppContext) {
        let (_, vis) = cx.add_window_view(|_, _| EmptyView);
        let (probe, probe_state) =
            FakeProbe::new(vec![ServerKeyState::NoAnswer, ServerKeyState::NoAnswer]);
        vis.update(|window, cx| {
            install_window_keymap_probe(window, true, Box::new(probe), cx);
            assert!(!handle_window_key_up(&key_up("enter"), window, cx));
            assert!(!handle_window_key_up(&key_up("space"), window, cx));
            assert_eq!(x11_query_warning_count(cx), 1);
        });
        assert_eq!(probe_state.borrow().queries, 2);
    }

    #[gpui::test]
    fn deactivation_and_removal_reset_state_and_close_probe(cx: &mut TestAppContext) {
        let (_, vis) = cx.add_window_view(|_, _| EmptyView);
        let (probe, probe_state) = FakeProbe::new(vec![ServerKeyState::Down]);
        let removed_handle = Rc::new(Cell::new(None));
        let removed_copy = Rc::clone(&removed_handle);
        vis.update(|window, cx| {
            removed_copy.set(Some(window.window_handle()));
            install_window_keymap_probe(window, true, Box::new(probe), cx);

            let press = key_down("enter", false);
            handle_window_key_down(&press, window, cx);
            assert!(handle_window_key_up(&key_up("enter"), window, cx));

            on_window_deactivated(window, cx);
            handle_window_key_down(&press, window, cx);
            assert!(!key_event_is_held(&press, window, cx));

            if let Some(handle) = removed_copy.get() {
                remove_window_held_key_state(handle, cx);
            }
        });
        assert_eq!(probe_state.borrow().closed, 1);
    }

    #[gpui::test]
    fn shutdown_closes_window_override_probes(cx: &mut TestAppContext) {
        let (_, vis) = cx.add_window_view(|_, _| EmptyView);
        let (probe, probe_state) = FakeProbe::new(Vec::new());
        vis.update(|window, cx| {
            install_window_keymap_probe(window, true, Box::new(probe), cx);
            shutdown_x11_held_key(cx);
        });
        assert_eq!(probe_state.borrow().closed, 1);
    }
}
