//! Shared GPUI focus handles, focus origin tracking, control look and Tab navigation.
//! Spec 08 B60 to B64, B70, B73.

use std::collections::HashMap;

use gpui::{
    AnyElement, AnyWindowHandle, App, BorderStyle, BoxShadow, DispatchPhase, Div, Edges,
    FocusHandle, Global, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseDownEvent,
    ParentElement, Position, SharedString, Stateful, StatefulInteractiveElement, StyleRefinement,
    Styled, Subscription, Window, canvas, outline, point, px, rgb,
};

use crate::control_hint::{
    handle_window_hint_key, hint_frame_reset_element, hint_overlay_element,
    prune_closed_window_hint_states, remove_window_hint_state,
};
pub use crate::control_hint::{with_control_hint, with_sign_control_hint};
use crate::control_look_rule::{
    ControlCursor, ControlKind, FocusInputKind, FocusOrigin, FocusOriginState, PendingFocusReturn,
    control_look_plan, next_focus_index, shows_focus_mark,
};
use crate::shared_texts::DISABLED_DESCRIPTION;
use crate::theme::{
    DISABLED_CONTROL_OPACITY, FOCUS_MARK_BORDERLESS_SPREAD, FOCUS_MARK_RING_SPREAD, Palette,
};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ApprovalActionStamp {
    pub item_id: String,
    pub request_id: String,
    pub kind_word: &'static str,
    pub detail: String,
    pub reason: Option<String>,
}

impl std::fmt::Debug for ApprovalActionStamp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ApprovalActionStamp")
            .field("item_id", &self.item_id)
            .field("request_id", &self.request_id)
            .field("kind_word", &self.kind_word)
            .field(
                "detail_len",
                &crate::local_state::debug_text_len(&self.detail),
            )
            .field(
                "reason_len",
                &self
                    .reason
                    .as_deref()
                    .map(crate::local_state::debug_text_len),
            )
            .finish()
    }
}

#[derive(Default)]
struct WindowFocusState {
    state: FocusOriginState,
    last_handle: Option<FocusHandle>,
    next_id: u64,
    pending_return: PendingFocusReturn,
    pending_handle: Option<FocusHandle>,
    pending_fallback: Option<FocusHandle>,
    approval_actions: Vec<(FocusHandle, ApprovalActionStamp)>,
    composer_focus: Option<FocusHandle>,
    pointer_press_on_button: bool,
    button_focus_handles: Vec<FocusHandle>,
}

impl WindowFocusState {
    fn clear_pending(&mut self) {
        self.pending_return = self.pending_return.on_user_move();
        self.pending_handle = None;
        self.pending_fallback = None;
    }

    fn next_focus_id(&mut self) -> u64 {
        self.next_id = self.next_id.wrapping_add(1);
        self.next_id
    }
}

#[derive(Default)]
struct FocusOriginGlobal {
    windows: HashMap<AnyWindowHandle, WindowFocusState>,
    _keystroke_interceptor: Option<Subscription>,
}

impl Global for FocusOriginGlobal {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlLook {
    pub palette: Palette,
    pub kind: ControlKind,
    pub origin: FocusOrigin,
    pub enabled: bool,
    pub bordered: bool,
    pub acts_as_button: bool,
    pub disabled_reason: Option<SharedString>,
}

impl ControlLook {
    const fn make(
        palette: Palette,
        kind: ControlKind,
        origin: FocusOrigin,
        enabled: bool,
        bordered: bool,
        acts_as_button: bool,
    ) -> Self {
        Self {
            palette,
            kind,
            origin,
            enabled,
            bordered,
            acts_as_button,
            disabled_reason: None,
        }
    }

    pub const fn button(palette: Palette, origin: FocusOrigin, enabled: bool) -> Self {
        Self::make(palette, ControlKind::Button, origin, enabled, true, true)
    }

    pub const fn borderless_button(palette: Palette, origin: FocusOrigin, enabled: bool) -> Self {
        Self::make(palette, ControlKind::Button, origin, enabled, false, true)
    }

    pub const fn hidden_button(palette: Palette, origin: FocusOrigin) -> Self {
        Self::make(palette, ControlKind::HiddenButton, origin, true, true, true)
    }

    pub const fn row(palette: Palette, origin: FocusOrigin, enabled: bool) -> Self {
        Self::make(palette, ControlKind::Row, origin, enabled, false, false)
    }

    pub const fn link(palette: Palette, origin: FocusOrigin, enabled: bool) -> Self {
        Self::make(palette, ControlKind::Link, origin, enabled, false, false)
    }

    pub const fn text_field(
        palette: Palette,
        origin: FocusOrigin,
        enabled: bool,
        composer_mode: bool,
    ) -> Self {
        let kind = if composer_mode {
            ControlKind::ComposerField
        } else {
            ControlKind::TextField
        };
        Self::make(palette, kind, origin, enabled, true, false)
    }

    pub const fn scroll_box(palette: Palette, origin: FocusOrigin) -> Self {
        Self::make(palette, ControlKind::ScrollBox, origin, true, true, false)
    }

    pub const fn as_button(mut self) -> Self {
        self.acts_as_button = true;
        self
    }

    pub fn with_disabled_reason(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        self.disabled_reason = reason.map(Into::into);
        self
    }
}

/// Create the focus handle of a keyboard-reachable control and mark it as a Tab stop.
/// GPUI ignores `tab_stop(true)` on an element that calls `track_focus`, and reads the handle.
pub fn control_focus_handle(cx: &mut App) -> FocusHandle {
    cx.focus_handle().tab_stop(true)
}

/// Install the per-window focus-origin tracker once on the app.
pub fn install_focus_origin(cx: &mut App) {
    if cx.try_global::<FocusOriginGlobal>().is_some() {
        return;
    }
    let subscription = cx.intercept_keystrokes(|_event, window, cx| {
        clear_pending_focus_return(window, cx);
        set_pointer_press_on_button(false, window, cx);
        record_focus_input(FocusInputKind::Key, window, cx);
    });
    cx.set_global(FocusOriginGlobal {
        windows: HashMap::new(),
        _keystroke_interceptor: Some(subscription),
    });
}

/// Remove focus tracking state for a window that has closed.
pub fn remove_window_focus_state(window: AnyWindowHandle, cx: &mut App) {
    if cx.try_global::<FocusOriginGlobal>().is_some() {
        cx.global_mut::<FocusOriginGlobal>().windows.remove(&window);
    }
    remove_window_hint_state(window, cx);
    crate::x11_held_key::remove_window_held_key_state(window, cx);
}

/// Remove focus tracking entries for any windows that are no longer open.
pub fn prune_closed_window_focus_states(cx: &mut App) {
    if cx.try_global::<FocusOriginGlobal>().is_none() {
        return;
    }
    let live = cx.windows();
    cx.global_mut::<FocusOriginGlobal>()
        .windows
        .retain(|handle, _| live.contains(handle));
    prune_closed_window_hint_states(cx);
    crate::x11_held_key::prune_closed_window_held_key_states(cx);
}

/// Count how many windows currently have tracked focus state.
pub fn tracked_window_focus_count(cx: &App) -> usize {
    cx.try_global::<FocusOriginGlobal>()
        .map_or(0, |global| global.windows.len())
}

/// Read the focus origin tracked for one specific window.
pub fn window_focus_origin(window: &Window, cx: &App) -> FocusOrigin {
    let key = window.window_handle();
    cx.try_global::<FocusOriginGlobal>()
        .and_then(|global| global.windows.get(&key))
        .map(|win| win.state.origin())
        .unwrap_or_default()
}

pub(crate) fn update_window_approval_actions(
    window: &Window,
    actions: Vec<(FocusHandle, ApprovalActionStamp)>,
    cx: &mut App,
) {
    ensure_focus_global(cx);
    let key = window.window_handle();
    let win = cx
        .global_mut::<FocusOriginGlobal>()
        .windows
        .entry(key)
        .or_default();
    win.approval_actions = actions;
}

pub(crate) fn update_window_composer_focus(
    window: &Window,
    composer: Option<FocusHandle>,
    cx: &mut App,
) {
    ensure_focus_global(cx);
    let key = window.window_handle();
    let win = cx
        .global_mut::<FocusOriginGlobal>()
        .windows
        .entry(key)
        .or_default();
    win.composer_focus = composer;
}

pub(crate) fn approval_action_stamp(
    window: &Window,
    handle: &FocusHandle,
    cx: &App,
) -> Option<ApprovalActionStamp> {
    let key = window.window_handle();
    cx.try_global::<FocusOriginGlobal>()
        .and_then(|global| global.windows.get(&key))
        .and_then(|win| {
            win.approval_actions
                .iter()
                .find(|(h, _)| h == handle)
                .map(|(_, stamp)| stamp.clone())
        })
}

pub(crate) fn window_composer_focus(window: &Window, cx: &App) -> Option<FocusHandle> {
    let key = window.window_handle();
    cx.try_global::<FocusOriginGlobal>()
        .and_then(|global| global.windows.get(&key))
        .and_then(|win| win.composer_focus.clone())
}

/// True when the most recent pointer press in this window landed on a button control.
pub(crate) fn last_pointer_press_was_button(window: &Window, cx: &App) -> bool {
    let key = window.window_handle();
    cx.try_global::<FocusOriginGlobal>()
        .and_then(|global| global.windows.get(&key))
        .is_some_and(|win| win.pointer_press_on_button)
}

fn set_pointer_press_on_button(on_button: bool, window: &Window, cx: &mut App) {
    ensure_focus_global(cx);
    let key = window.window_handle();
    let win = cx
        .global_mut::<FocusOriginGlobal>()
        .windows
        .entry(key)
        .or_default();
    win.pointer_press_on_button = on_button;
}

/// Check whether a focused control currently shows its focus mark under B61.
pub fn focus_mark_visible(
    handle: &FocusHandle,
    kind: ControlKind,
    window: &Window,
    cx: &App,
) -> bool {
    handle.is_focused(window) && shows_focus_mark(kind, window_focus_origin(window, cx))
}

/// Record a raw input kind and sync focus origin once the event finishes moving focus.
pub fn record_focus_input(input: FocusInputKind, window: &mut Window, cx: &mut App) {
    ensure_focus_global(cx);
    let key = window.window_handle();
    {
        let global = cx.global_mut::<FocusOriginGlobal>();
        let win = global.windows.entry(key).or_default();
        win.state = win.state.on_input(input);
    }
    window.defer(cx, |window, cx| {
        sync_focus_origin(window, cx);
    });
}

/// Record a pointer press on a control. Pressing the focused control hides its mark (B61).
pub fn record_pointer_press_on_control(
    handle: Option<&FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) {
    ensure_focus_global(cx);
    let key = window.window_handle();
    let on_focused = handle.is_some_and(|candidate| candidate.is_focused(window));
    let origin_changed = {
        let global = cx.global_mut::<FocusOriginGlobal>();
        let win = global.windows.entry(key).or_default();
        win.clear_pending();
        let before = win.state.origin();
        if on_focused {
            win.state = win.state.on_press_on_focused();
        } else {
            win.state = win.state.on_input(FocusInputKind::PointerPress);
        }
        win.state.origin() != before
    };
    if origin_changed {
        window.refresh();
    }
    window.defer(cx, |window, cx| {
        sync_focus_origin(window, cx);
    });
}

/// Sync the locked focus origin against the currently focused handle of this window.
pub fn sync_focus_origin(window: &mut Window, cx: &mut App) {
    ensure_focus_global(cx);
    prune_closed_window_focus_states(cx);
    let key = window.window_handle();
    let focused = window.focused(cx);
    let origin_changed = {
        let global = cx.global_mut::<FocusOriginGlobal>();
        let win = global.windows.entry(key).or_default();
        if win.last_handle == focused {
            false
        } else {
            if let Some(target) = focused.as_ref()
                && win.pending_handle.as_ref() != Some(target)
                && win.pending_fallback.as_ref() != Some(target)
            {
                win.clear_pending();
            }
            let before = win.state.origin();
            let id = focused.as_ref().map(|_| win.next_focus_id());
            win.last_handle = focused;
            win.state = win.state.on_focus_change(id);
            win.state.origin() != before
        }
    };
    if origin_changed {
        window.refresh();
    }
}

/// Mark the current focused handle of this window as reached by a keyboard navigation step.
pub fn record_keyboard_focus_step(window: &mut Window, cx: &mut App) {
    record_focus_step(window, cx, true);
}

/// Mark the current focused handle of this window as reached by a pointer action (J5).
pub(crate) fn record_pointer_focus_step(window: &mut Window, cx: &mut App) {
    record_focus_step(window, cx, false);
}

fn record_focus_step(window: &mut Window, cx: &mut App, by_keyboard: bool) {
    ensure_focus_global(cx);
    let key = window.window_handle();
    let focused = window.focused(cx);
    let origin_changed = {
        let global = cx.global_mut::<FocusOriginGlobal>();
        let win = global.windows.entry(key).or_default();
        let before = win.state.origin();
        let id = if win.last_handle == focused {
            focused.as_ref().map(|_| win.next_id)
        } else {
            win.last_handle = focused.clone();
            focused.as_ref().map(|_| win.next_focus_id())
        };
        win.state = if by_keyboard {
            win.state.on_keyboard_step(id)
        } else {
            win.state
                .on_input(FocusInputKind::PointerPress)
                .on_focus_change(id)
        };
        win.clear_pending();
        win.state.origin() != before
    };
    if origin_changed {
        window.refresh();
    }
}

/// Remember a check control disabled briefly in place so it regains focus when ready (B73).
pub fn record_pending_check_return(handle: FocusHandle, window: &Window, cx: &mut App) {
    if !handle.tab_stop {
        return;
    }
    ensure_focus_global(cx);
    let key = window.window_handle();
    let global = cx.global_mut::<FocusOriginGlobal>();
    let win = global.windows.entry(key).or_default();
    let origin = win.state.origin();
    let id = win.next_focus_id();
    win.pending_return = win.pending_return.record_loss(id, origin);
    win.pending_handle = Some(handle);
    win.pending_fallback = None;
}

/// Record the automatic fallback handle chosen during focus recovery so it does not cancel
/// a pending check return.
pub fn record_recovery_fallback_handle(handle: Option<FocusHandle>, window: &Window, cx: &mut App) {
    if cx.try_global::<FocusOriginGlobal>().is_none() {
        return;
    }
    let key = window.window_handle();
    let global = cx.global_mut::<FocusOriginGlobal>();
    if let Some(win) = global.windows.get_mut(&key)
        && win.pending_handle.is_some()
    {
        win.pending_fallback = handle;
    }
}

/// Clear any pending focus return in this window after a key, text edit, press or move.
pub fn clear_pending_focus_return(window: &Window, cx: &mut App) {
    if cx.try_global::<FocusOriginGlobal>().is_none() {
        return;
    }
    let key = window.window_handle();
    let global = cx.global_mut::<FocusOriginGlobal>();
    if let Some(win) = global.windows.get_mut(&key) {
        win.clear_pending();
    }
}

/// Check whether a pending check return is still waiting for this exact focus handle.
pub fn has_pending_focus_return_for(handle: &FocusHandle, window: &Window, cx: &App) -> bool {
    let key = window.window_handle();
    cx.try_global::<FocusOriginGlobal>()
        .and_then(|global| global.windows.get(&key))
        .is_some_and(|win| win.pending_handle.as_ref() == Some(handle))
}

/// Restore focus to a temporarily disabled check control as soon as it renders again (B73).
pub fn restore_pending_focus_if_returned(window: &mut Window, cx: &mut App) -> bool {
    let key = window.window_handle();
    let Some((pending_rule, handle)) = cx
        .try_global::<FocusOriginGlobal>()
        .and_then(|global| global.windows.get(&key))
        .and_then(|win| Some((win.pending_return, win.pending_handle.clone()?)))
    else {
        return false;
    };
    let rendered = handle.is_rendered(window);
    let (next_rule, taken) = pending_rule.take_if_returned(rendered);
    let Some((_, saved_origin)) = taken else {
        return false;
    };
    {
        let global = cx.global_mut::<FocusOriginGlobal>();
        if let Some(win) = global.windows.get_mut(&key) {
            win.pending_return = next_rule;
            win.pending_handle = None;
            win.pending_fallback = None;
        }
    }
    window.focus(&handle, cx);
    if saved_origin == FocusOrigin::Keyboard {
        record_keyboard_focus_step(window, cx);
    } else {
        sync_focus_origin(window, cx);
    }
    true
}

fn is_held_activate_key(event: &KeyDownEvent, window: &Window, cx: &App) -> bool {
    crate::x11_held_key::key_event_is_held(event, window, cx)
        && !event.keystroke.modifiers.modified()
        && matches!(event.keystroke.key.as_str(), "enter" | "space" | " ")
}

/// W1 safety guard: a held Enter or Space with no modifier never arms on_click on any control
/// outside a text field, while text fields keep repeats and IME composition intact.
pub fn guard_held_activate_key(event: &KeyDownEvent, window: &mut Window, cx: &mut App) -> bool {
    if is_held_activate_key(event, window, cx)
        && !crate::text_field::any_text_field_focused(window, cx)
    {
        window.prevent_default();
        cx.stop_propagation();
        return true;
    }
    false
}

/// Attach the window-root held-key capture guard, hint layer and focus watcher in one place.
pub fn with_window_focus_watcher(root: Stateful<Div>) -> Stateful<Div> {
    root.capture_key_down(|event, window, cx| {
        crate::x11_held_key::handle_window_key_down(event, window, cx);
        handle_window_hint_key(event, window, cx);
        let _ = guard_held_activate_key(event, window, cx);
    })
    .capture_key_up(|event, window, cx| {
        if crate::x11_held_key::handle_window_key_up(event, window, cx) {
            window.prevent_default();
            cx.stop_propagation();
        }
    })
    .child(hint_frame_reset_element())
    .child(hint_overlay_element())
    .child(focus_origin_watcher())
}

/// Zero-size window watcher that tracks pointer presses and focus changes, even over overlays.
pub fn focus_origin_watcher() -> AnyElement {
    canvas(
        |_, window, cx| {
            clear_registered_button_focus_handles(window, cx);
        },
        |_, _, window, cx| {
            window.on_mouse_event(|_: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    clear_pending_focus_return(window, cx);
                    set_pointer_press_on_button(false, window, cx);
                    record_focus_input(FocusInputKind::PointerPress, window, cx);
                }
            });
            window.defer(cx, |window, cx| {
                if !restore_pending_focus_if_returned(window, cx) {
                    sync_focus_origin(window, cx);
                }
            });
        },
    )
    .absolute()
    .size(px(0.0))
    .into_any_element()
}

fn clear_registered_button_focus_handles(window: &Window, cx: &mut App) {
    if cx.try_global::<FocusOriginGlobal>().is_none() {
        return;
    }
    let key = window.window_handle();
    if let Some(win) = cx.global_mut::<FocusOriginGlobal>().windows.get_mut(&key) {
        win.button_focus_handles.clear();
    }
}

/// Apply the shared focus mark, pointer hover, disabled look, screen-reader state and cursor.
/// Borderless controls receive no border so layout never grows. Their mark paints inside bounds.
pub fn apply_control_look(
    mut element: Stateful<Div>,
    focus: Option<&FocusHandle>,
    look: ControlLook,
) -> Stateful<Div> {
    let plan = control_look_plan(look.kind, look.origin, look.enabled);
    element = match plan.cursor {
        ControlCursor::Pointer => element.cursor_pointer(),
        ControlCursor::Text => element.cursor_text(),
        ControlCursor::Default => element.cursor_default(),
    };
    if !look.enabled {
        let description = disabled_aria_description(look.disabled_reason.as_deref());
        return element
            .aria_description(description)
            .opacity(DISABLED_CONTROL_OPACITY)
            .text_color(rgb(look.palette.muted_foreground));
    }
    let control_handle = focus.cloned();
    let is_button =
        look.acts_as_button || matches!(look.kind, ControlKind::Button | ControlKind::HiddenButton);
    if let Some(handle) = focus {
        element = element.track_focus(handle);
        if is_button {
            element = element.child(register_button_focus_marker(handle.clone()));
        }
    }
    element = element.capture_any_mouse_down(move |_, window, cx| {
        set_pointer_press_on_button(is_button, window, cx);
        record_pointer_press_on_control(control_handle.as_ref(), window, cx);
    });
    if plan.hover_fill {
        let hover_bg = look.palette.hover_background;
        element = element.hover(move |style| style.bg(rgb(hover_bg)));
    }
    if plan.focus_mark {
        element = apply_focus_mark(element, focus, look.palette.focus_mark, look.bordered);
    }
    element
}

fn disabled_aria_description(reason: Option<&str>) -> SharedString {
    match reason {
        Some(existing) if existing.contains(DISABLED_DESCRIPTION) => existing.to_string().into(),
        Some(existing) if !existing.is_empty() => {
            format!("{DISABLED_DESCRIPTION}, {existing}").into()
        }
        _ => DISABLED_DESCRIPTION.into(),
    }
}

fn apply_focus_mark(
    mut element: Stateful<Div>,
    focus: Option<&FocusHandle>,
    mark_color: u32,
    bordered: bool,
) -> Stateful<Div> {
    if bordered {
        return element.focus(move |style| focus_mark_style(style, mark_color, true));
    }
    if let Some(handle) = focus {
        element.style().position.get_or_insert(Position::Relative);
        element = element.child(borderless_focus_mark_overlay(handle.clone(), mark_color));
    }
    element
}

fn borderless_focus_mark_overlay(handle: FocusHandle, mark_color: u32) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            if handle.is_focused(window) {
                let mut quad = outline(bounds, rgb(mark_color), BorderStyle::Solid);
                quad.border_widths = Edges::all(px(FOCUS_MARK_BORDERLESS_SPREAD));
                window.paint_quad(quad);
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

fn register_button_focus_marker(handle: FocusHandle) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            register_button_focus_handle(handle.clone(), window, cx);
        },
    )
    .absolute()
    .size(px(0.0))
    .into_any_element()
}

fn register_button_focus_handle(handle: FocusHandle, window: &Window, cx: &mut App) {
    ensure_focus_global(cx);
    let key = window.window_handle();
    let win = cx
        .global_mut::<FocusOriginGlobal>()
        .windows
        .entry(key)
        .or_default();
    if !win.button_focus_handles.contains(&handle) {
        win.button_focus_handles.push(handle);
    }
}

/// Whether `handle` belongs to any rendered button styled with `apply_control_look` (11 B3).
pub(crate) fn is_registered_button_focus(handle: &FocusHandle, window: &Window, cx: &App) -> bool {
    let key = window.window_handle();
    cx.try_global::<FocusOriginGlobal>()
        .and_then(|global| global.windows.get(&key))
        .is_some_and(|win| win.button_focus_handles.contains(handle))
}

/// Set the text cursor on selectable text elements. Spec 08 B64.
pub fn apply_selectable_text_cursor(element: Stateful<Div>) -> Stateful<Div> {
    element.cursor_text()
}

pub fn focus_mark_style(
    style: StyleRefinement,
    mark_color: u32,
    bordered: bool,
) -> StyleRefinement {
    if bordered {
        style
            .border_color(rgb(mark_color))
            .shadow(vec![focus_ring_shadow(mark_color, FOCUS_MARK_RING_SPREAD)])
    } else {
        style.shadow(vec![focus_ring_shadow(
            mark_color,
            FOCUS_MARK_BORDERLESS_SPREAD,
        )])
    }
}

fn focus_ring_shadow(mark_color: u32, spread: f32) -> BoxShadow {
    BoxShadow {
        color: Hsla::from(rgb(mark_color)),
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(0.0),
        spread_radius: px(spread),
        inset: true,
    }
}

pub fn is_plain_tab_key(event: &KeyDownEvent) -> bool {
    let modifiers = event.keystroke.modifiers;
    event.keystroke.key.as_str() == "tab"
        && !modifiers.control
        && !modifiers.alt
        && !modifiers.platform
        && !modifiers.function
}

/// Move focus one stop forward or backward in a window on Tab or Shift+Tab.
pub fn handle_window_tab(event: &KeyDownEvent, window: &mut Window, cx: &mut App) -> bool {
    if !is_plain_tab_key(event) {
        return false;
    }
    if event.keystroke.modifiers.shift {
        window.focus_prev(cx);
    } else {
        window.focus_next(cx);
    }
    record_keyboard_focus_step(window, cx);
    true
}

/// Cycle focus inside a fixed list of stops for a modal dialog or screen.
pub fn cycle_focus_handles(
    handles: &[FocusHandle],
    backwards: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<usize> {
    let current = handles.iter().position(|handle| handle.is_focused(window));
    let next = next_focus_index(current, handles.len(), backwards)?;
    let handle = handles.get(next)?;
    window.focus(handle, cx);
    record_keyboard_focus_step(window, cx);
    Some(next)
}

/// Trap Tab inside an open list so focus never leaves it.
pub fn trap_tab_key(event: &KeyDownEvent, window: &mut Window, cx: &mut App) -> bool {
    if !is_plain_tab_key(event) {
        return false;
    }
    record_keyboard_focus_step(window, cx);
    true
}

fn ensure_focus_global(cx: &mut App) {
    if cx.try_global::<FocusOriginGlobal>().is_none() {
        cx.set_global(FocusOriginGlobal::default());
    }
}

#[cfg(test)]
#[path = "control_look_tests.rs"]
mod tests;
