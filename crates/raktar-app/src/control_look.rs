//! Shared GPUI focus handles, focus origin tracking, control look and Tab navigation.
//! Spec 08 B60 to B64.

use gpui::{
    AnyElement, App, BoxShadow, DispatchPhase, Div, FocusHandle, Global, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseDownEvent, Stateful, StyleRefinement, Styled, Subscription,
    Window, canvas, point, px, rgb, transparent_black,
};

use crate::control_look_rule::{
    ControlCursor, ControlKind, FocusInputKind, FocusOrigin, FocusOriginState, control_look_plan,
    next_focus_index,
};
use crate::theme::{DISABLED_CONTROL_OPACITY, FOCUS_MARK_RING_SPREAD, Palette};

#[derive(Default)]
struct FocusOriginGlobal {
    state: FocusOriginState,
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
        _keystroke_interceptor: Some(subscription),
    });
}

/// Read whether the last focus step came from a key or from the pointer.
pub fn current_focus_origin(cx: &App) -> FocusOrigin {
    cx.try_global::<FocusOriginGlobal>()
        .map(|global| global.state.origin())
        .unwrap_or_default()
}

/// Record a key or pointer press so every control updates its focus mark rule.
pub fn record_focus_input(input: FocusInputKind, window: &mut Window, cx: &mut App) {
    if cx.try_global::<FocusOriginGlobal>().is_none() {
        cx.set_global(FocusOriginGlobal::default());
    }
    let changed = {
        let global = cx.global_mut::<FocusOriginGlobal>();
        let next = global.state.on_input(input);
        let changed = next != global.state;
        global.state = next;
        changed
    };
    if changed {
        window.refresh();
        cx.refresh_windows();
    }
}

/// Zero-size window watcher that catches pointer presses in capture phase, even over overlays.
pub fn focus_origin_watcher() -> AnyElement {
    canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|_: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    record_focus_input(FocusInputKind::PointerPress, window, cx);
                }
            });
        },
    )
    .absolute()
    .size(px(0.0))
    .into_any_element()
}

/// Apply the shared focus mark, pointer hover, disabled look and cursor style to one control.
pub fn apply_control_look(
    mut element: Stateful<Div>,
    focus: Option<&FocusHandle>,
    look: ControlLook,
) -> Stateful<Div> {
    let plan = control_look_plan(look.kind, look.origin, look.enabled);
    if !look.bordered {
        element = element.border_1().border_color(transparent_black());
    }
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
        element = element.focus(move |style| focus_mark_style(style, mark));
    }
    element
}

/// Set the text cursor on selectable text elements. Spec 08 B64.
pub fn apply_selectable_text_cursor(element: Stateful<Div>) -> Stateful<Div> {
    element.cursor_text()
}

pub fn focus_mark_style(style: StyleRefinement, mark_color: u32) -> StyleRefinement {
    style
        .border_color(rgb(mark_color))
        .shadow(vec![focus_ring_shadow(mark_color)])
}

fn focus_ring_shadow(mark_color: u32) -> BoxShadow {
    BoxShadow {
        color: Hsla::from(rgb(mark_color)),
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(0.0),
        spread_radius: px(FOCUS_MARK_RING_SPREAD),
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
    record_focus_input(FocusInputKind::Key, window, cx);
    if event.keystroke.modifiers.shift {
        window.focus_prev(cx);
    } else {
        window.focus_next(cx);
    }
    true
}

/// Cycle focus inside a fixed list of stops for a modal dialog or screen.
pub fn cycle_focus_handles(
    handles: &[FocusHandle],
    backwards: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<usize> {
    record_focus_input(FocusInputKind::Key, window, cx);
    let current = handles.iter().position(|handle| handle.is_focused(window));
    let next = next_focus_index(current, handles.len(), backwards)?;
    let handle = handles.get(next)?;
    window.focus(handle, cx);
    Some(next)
}

/// Trap Tab inside an open list so focus never leaves it.
pub fn trap_tab_key(event: &KeyDownEvent, window: &mut Window, cx: &mut App) -> bool {
    if !is_plain_tab_key(event) {
        return false;
    }
    record_focus_input(FocusInputKind::Key, window, cx);
    true
}
