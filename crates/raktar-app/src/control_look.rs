//! Shared GPUI focus handles, focus origin tracking, control look and Tab navigation.
//! Spec 08 B60 to B64, B73.

use gpui::{
    AnyElement, App, BoxShadow, DispatchPhase, Div, FocusHandle, Global, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseDownEvent, Stateful, StyleRefinement, Styled, Subscription,
    Window, canvas, point, px, rgb,
};

use crate::control_look_rule::{
    ControlCursor, ControlKind, FocusInputKind, FocusOrigin, FocusOriginState, PendingFocusReturn,
    control_look_plan, next_focus_index, shows_focus_mark,
};
use crate::theme::{
    DISABLED_CONTROL_OPACITY, FOCUS_MARK_BORDERLESS_SPREAD, FOCUS_MARK_RING_SPREAD, Palette,
};

#[derive(Default)]
struct FocusOriginGlobal {
    state: FocusOriginState,
    last_handle: Option<FocusHandle>,
    next_id: u64,
    pending_return: PendingFocusReturn,
    pending_handle: Option<FocusHandle>,
    _keystroke_interceptor: Option<Subscription>,
}

impl Global for FocusOriginGlobal {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlLook {
    pub palette: Palette,
    pub kind: ControlKind,
    pub origin: FocusOrigin,
    pub enabled: bool,
    pub bordered: bool,
}

impl ControlLook {
    pub const fn button(palette: Palette, origin: FocusOrigin, enabled: bool) -> Self {
        Self {
            palette,
            kind: ControlKind::Button,
            origin,
            enabled,
            bordered: true,
        }
    }

    pub const fn borderless_button(palette: Palette, origin: FocusOrigin, enabled: bool) -> Self {
        Self {
            palette,
            kind: ControlKind::Button,
            origin,
            enabled,
            bordered: false,
        }
    }

    pub const fn row(palette: Palette, origin: FocusOrigin, enabled: bool) -> Self {
        Self {
            palette,
            kind: ControlKind::Row,
            origin,
            enabled,
            bordered: false,
        }
    }

    pub const fn link(palette: Palette, origin: FocusOrigin, enabled: bool) -> Self {
        Self {
            palette,
            kind: ControlKind::Link,
            origin,
            enabled,
            bordered: false,
        }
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
        Self {
            palette,
            kind,
            origin,
            enabled,
            bordered: true,
        }
    }

    pub const fn scroll_box(palette: Palette, origin: FocusOrigin) -> Self {
        Self {
            palette,
            kind: ControlKind::ScrollBox,
            origin,
            enabled: true,
            bordered: true,
        }
    }
}

/// Create the focus handle of a keyboard-reachable control and mark it as a Tab stop.
/// GPUI ignores `tab_stop(true)` on an element that calls `track_focus`, and reads the handle.
pub fn control_focus_handle(cx: &mut App) -> FocusHandle {
    cx.focus_handle().tab_stop(true)
}

/// Install the global focus-origin tracker once on the app.
pub fn install_focus_origin(cx: &mut App) {
    if cx.try_global::<FocusOriginGlobal>().is_some() {
        return;
    }
    let subscription = cx.intercept_keystrokes(|_event, window, cx| {
        record_focus_input(FocusInputKind::Key, window, cx);
    });
    cx.set_global(FocusOriginGlobal {
        state: FocusOriginState::new(),
        last_handle: None,
        next_id: 0,
        pending_return: PendingFocusReturn::new(),
        pending_handle: None,
        _keystroke_interceptor: Some(subscription),
    });
}

/// Read whether the current focus arrived from a key or from the pointer.
pub fn current_focus_origin(cx: &App) -> FocusOrigin {
    cx.try_global::<FocusOriginGlobal>()
        .map(|global| global.state.origin())
        .unwrap_or_default()
}

/// Check whether a focused control currently shows its focus mark under B61.
pub fn focus_mark_visible(
    handle: &FocusHandle,
    kind: ControlKind,
    window: &Window,
    cx: &App,
) -> bool {
    handle.is_focused(window) && shows_focus_mark(kind, current_focus_origin(cx))
}

/// Record a raw input kind and sync focus origin once the event finishes moving focus.
pub fn record_focus_input(input: FocusInputKind, window: &mut Window, cx: &mut App) {
    ensure_focus_global(cx);
    {
        let global = cx.global_mut::<FocusOriginGlobal>();
        global.state = global.state.on_input(input);
    }
    window.defer(cx, |window, cx| {
        sync_focus_origin(window, cx);
    });
}

/// Sync the locked focus origin against the currently focused handle of the window.
pub fn sync_focus_origin(window: &mut Window, cx: &mut App) {
    ensure_focus_global(cx);
    let focused = window.focused(cx);
    let origin_changed = {
        let global = cx.global_mut::<FocusOriginGlobal>();
        if global.last_handle == focused {
            false
        } else {
            let before = global.state.origin();
            let id = focused.as_ref().map(|_| {
                global.next_id = global.next_id.wrapping_add(1);
                global.next_id
            });
            global.last_handle = focused;
            global.state = global.state.on_focus_change(id);
            global.state.origin() != before
        }
    };
    if origin_changed {
        window.refresh();
        cx.refresh_windows();
    }
}

/// Mark the current focused handle as reached by an explicit keyboard navigation step.
pub fn record_keyboard_focus_step(window: &mut Window, cx: &mut App) {
    ensure_focus_global(cx);
    let focused = window.focused(cx);
    let origin_changed = {
        let global = cx.global_mut::<FocusOriginGlobal>();
        let before = global.state.origin();
        let id = if global.last_handle == focused {
            focused.as_ref().map(|_| global.next_id)
        } else {
            global.last_handle = focused.clone();
            focused.as_ref().map(|_| {
                global.next_id = global.next_id.wrapping_add(1);
                global.next_id
            })
        };
        global.state = global.state.on_keyboard_step(id);
        global.pending_return = global.pending_return.on_user_move();
        global.pending_handle = None;
        global.state.origin() != before
    };
    if origin_changed {
        window.refresh();
        cx.refresh_windows();
    }
}

/// Remember a control whose focus disappeared so it regains focus if it returns at once (B73).
pub fn record_lost_control_focus(handle: FocusHandle, cx: &mut App) {
    if !handle.tab_stop {
        return;
    }
    ensure_focus_global(cx);
    let global = cx.global_mut::<FocusOriginGlobal>();
    global.next_id = global.next_id.wrapping_add(1);
    let id = global.next_id;
    global.pending_return = global.pending_return.record_loss(id);
    global.pending_handle = Some(handle);
}

/// Clear any pending focus return when the person intentionally moves focus elsewhere.
pub fn clear_pending_focus_return(cx: &mut App) {
    if cx.try_global::<FocusOriginGlobal>().is_some() {
        let global = cx.global_mut::<FocusOriginGlobal>();
        global.pending_return = global.pending_return.on_user_move();
        global.pending_handle = None;
    }
}

/// Restore focus to a temporarily disabled or hidden control as soon as it renders again (B73).
pub fn restore_pending_focus_if_returned(window: &mut Window, cx: &mut App) -> bool {
    let Some((pending_rule, handle)) = cx
        .try_global::<FocusOriginGlobal>()
        .and_then(|global| Some((global.pending_return, global.pending_handle.clone()?)))
    else {
        return false;
    };
    let rendered = handle.is_rendered(window);
    let (next_rule, taken) = pending_rule.take_if_returned(rendered);
    if taken.is_none() {
        return false;
    }
    {
        let global = cx.global_mut::<FocusOriginGlobal>();
        global.pending_return = next_rule;
        global.pending_handle = None;
    }
    window.focus(&handle, cx);
    sync_focus_origin(window, cx);
    true
}

/// Zero-size window watcher that tracks pointer presses and focus changes, even over overlays.
pub fn focus_origin_watcher() -> AnyElement {
    canvas(
        |_, _, _| {},
        |_, _, window, cx| {
            window.on_mouse_event(|_: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    clear_pending_focus_return(cx);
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

/// Apply the shared focus mark, pointer hover, disabled look and cursor style to one control.
/// Borderless controls receive no border so layout never grows; their mark is a 2px inset shadow.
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
        return element
            .opacity(DISABLED_CONTROL_OPACITY)
            .text_color(rgb(look.palette.muted_foreground));
    }
    if let Some(handle) = focus {
        element = element.track_focus(handle);
    }
    element = element
        .capture_any_mouse_down(|_, window, cx| {
            clear_pending_focus_return(cx);
            record_focus_input(FocusInputKind::PointerPress, window, cx);
        })
        .capture_key_down(|_, window, cx| {
            record_focus_input(FocusInputKind::Key, window, cx);
        });
    if plan.hover_fill {
        let hover_bg = look.palette.hover_background;
        element = element.hover(move |style| style.bg(rgb(hover_bg)));
    }
    if plan.focus_mark {
        let mark = look.palette.focus_mark;
        let bordered = look.bordered;
        element = element.focus(move |style| focus_mark_style(style, mark, bordered));
    }
    element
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
mod tests {
    use super::*;
    use crate::theme::LIGHT_PALETTE;

    #[test]
    fn k2_borderless_focus_mark_uses_two_pixel_inset_shadow_with_no_border() {
        let style = focus_mark_style(StyleRefinement::default(), LIGHT_PALETTE.focus_mark, false);
        assert!(style.border_color.is_none());
        let shadows = style.box_shadow.expect("inset shadow");
        assert_eq!(shadows.len(), 1);
        assert!(shadows[0].inset);
        assert_eq!(shadows[0].spread_radius, px(FOCUS_MARK_BORDERLESS_SPREAD));
        assert_eq!(shadows[0].blur_radius, px(0.0));
        assert_eq!(shadows[0].color, Hsla::from(rgb(LIGHT_PALETTE.focus_mark)));
    }

    #[test]
    fn k2_bordered_focus_mark_sets_border_color_and_one_pixel_inset_shadow() {
        let style = focus_mark_style(StyleRefinement::default(), LIGHT_PALETTE.focus_mark, true);
        assert_eq!(
            style.border_color,
            Some(Hsla::from(rgb(LIGHT_PALETTE.focus_mark)))
        );
        let shadows = style.box_shadow.expect("inset shadow");
        assert_eq!(shadows.len(), 1);
        assert!(shadows[0].inset);
        assert_eq!(shadows[0].spread_radius, px(FOCUS_MARK_RING_SPREAD));
    }
}
