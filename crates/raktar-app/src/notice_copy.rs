//! Shared notice reason copy control and selectable notice text. Spec 08 B72 and A38.

use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, ClickEvent, ClipboardItem, Div, FocusHandle, HighlightStyle, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Role, SharedString, Stateful, StyledText, Window,
    div, px, rgb,
};

use crate::a11y_label::as_accessible_label;
use crate::composer_model::{KeyModifiers, primary_only};
use crate::control_look::{ControlLook, apply_control_look, apply_selectable_text_cursor};
use crate::control_look_rule::FocusOrigin;
use crate::notice_copy_rule::{COPIED_REASON_LABEL, clamp_char_boundary, notice_copy_label};
use crate::shortcuts::Platform;
use crate::theme::{self, Palette};
use crate::timeline_view_parts::{is_async_wayland_clipboard, verify_clipboard_write};
use crate::window_frame::window_system_for_app;

pub const NOTICE_TEXT_MIN_WIDTH: f32 = 180.0;

pub struct NoticeCopyControlProps<'a> {
    pub id: String,
    pub debug_id: String,
    pub aria_label: &'static str,
    pub copied: bool,
    pub focus: &'a FocusHandle,
    pub palette: Palette,
    pub origin: FocusOrigin,
    pub bordered: bool,
}

/// Write `text` to the clipboard and verify readback before showing copied feedback.
pub fn write_clipboard_verified(text: String, cx: &mut App) -> bool {
    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
    let read_back = cx.read_from_clipboard().and_then(|item| item.text());
    verify_clipboard_write(
        &text,
        read_back.as_deref(),
        is_async_wayland_clipboard(window_system_for_app(cx)),
    )
    .is_ok()
}

/// Render the shared copy control used by floating and standing notices.
pub fn render_notice_copy_control(
    props: NoticeCopyControlProps<'_>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let debug_id = props.debug_id;
    let aria_label = if props.copied {
        COPIED_REASON_LABEL
    } else {
        props.aria_label
    };
    let mut button = div()
        .id(SharedString::from(props.id))
        .debug_selector(move || debug_id.clone())
        .role(Role::Button)
        .aria_label(aria_label)
        .flex_none()
        .whitespace_nowrap()
        .on_click(on_click)
        .child(notice_copy_label(props.copied));
    let look = if props.bordered {
        button = button
            .flex()
            .items_center()
            .justify_center()
            .px(px(theme::CONTROL_PADDING_X))
            .py(px(theme::CONTROL_PADDING_Y))
            .border_1()
            .border_color(rgb(props.palette.border))
            .rounded_sm()
            .text_size(px(theme::TEXT_SIZE_BODY))
            .text_color(rgb(props.palette.foreground));
        ControlLook::button(props.palette, props.origin, true)
    } else {
        ControlLook::borderless_button(props.palette, props.origin, true)
    };
    apply_control_look(button, Some(props.focus), look)
}

pub struct SelectableNoticeTextProps<'a> {
    pub id: String,
    pub debug_id: String,
    pub text: String,
    pub selection: Option<Range<usize>>,
    pub palette: Palette,
    pub focus: &'a FocusHandle,
    pub single_line: bool,
    pub expose_label: bool,
}

pub type TextOffsetAction = Rc<dyn Fn(usize, &mut Window, &mut App)>;
pub type TextUnitAction = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct SelectableNoticeTextActions {
    pub on_begin: TextOffsetAction,
    pub on_extend: TextOffsetAction,
    pub on_finish: TextUnitAction,
    pub on_copy: TextUnitAction,
}

/// Render notice text that supports pointer drag selection and secondary-C copy.
pub fn render_selectable_notice_text(
    props: SelectableNoticeTextProps<'_>,
    actions: SelectableNoticeTextActions,
) -> Stateful<Div> {
    let highlights = selection_highlights(&props.text, props.selection, props.palette);
    let has_selection = !highlights.is_empty();
    let aria_text = SharedString::from(props.text);
    let styled = StyledText::new(aria_text.clone()).with_highlights(highlights);
    let debug_id = props.debug_id;
    let mut element = div()
        .id(SharedString::from(props.id))
        .debug_selector(move || debug_id.clone())
        .flex_1()
        .min_w(px(0.0))
        .track_focus(props.focus);
    if props.expose_label && !aria_text.is_empty() {
        element = as_accessible_label(element, aria_text);
    }
    element = attach_text_handlers(element, styled, props.focus.clone(), has_selection, actions);
    if props.single_line {
        element = element.overflow_hidden().whitespace_nowrap();
    }
    apply_selectable_text_cursor(element)
}

pub(crate) fn is_primary_copy_key(event: &KeyDownEvent) -> bool {
    let modifiers = event.keystroke.modifiers;
    let flags = KeyModifiers {
        shift: modifiers.shift,
        alt: modifiers.alt,
        control: modifiers.control,
        platform: modifiers.platform,
        function: modifiers.function,
    };
    event.keystroke.key.eq_ignore_ascii_case("c") && primary_only(flags, Platform::current())
}

fn attach_text_handlers(
    element: Stateful<Div>,
    styled: StyledText,
    focus: FocusHandle,
    has_selection: bool,
    actions: SelectableNoticeTextActions,
) -> Stateful<Div> {
    let down_layout = styled.layout().clone();
    let move_layout = styled.layout().clone();
    let on_finish_move = Rc::clone(&actions.on_finish);
    let on_finish_out = Rc::clone(&actions.on_finish);
    let element = element
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                window.focus(&focus, cx);
                let index = match down_layout.index_for_position(event.position) {
                    Ok(i) | Err(i) => i,
                };
                (actions.on_begin)(index, window, cx);
            },
        )
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            if event.pressed_button == Some(MouseButton::Left) {
                let index = match move_layout.index_for_position(event.position) {
                    Ok(i) | Err(i) => i,
                };
                (actions.on_extend)(index, window, cx);
            } else {
                on_finish_move(window, cx);
            }
        })
        .on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, window, cx| {
            (actions.on_finish)(window, cx)
        })
        .on_mouse_up_out(MouseButton::Left, move |_: &MouseUpEvent, window, cx| {
            on_finish_out(window, cx)
        });
    attach_copy_key_handler(element, has_selection, actions.on_copy).child(styled)
}

fn attach_copy_key_handler(
    element: Stateful<Div>,
    has_selection: bool,
    on_copy: TextUnitAction,
) -> Stateful<Div> {
    element.on_key_down(move |event: &KeyDownEvent, window, cx| {
        if has_selection && is_primary_copy_key(event) {
            on_copy(window, cx);
            cx.stop_propagation();
        }
    })
}

pub(crate) fn selection_highlights(
    text: &str,
    selection: Option<Range<usize>>,
    palette: Palette,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let Some(range) = selection else {
        return Vec::new();
    };
    let start = clamp_char_boundary(text, range.start);
    let end = clamp_char_boundary(text, range.end);
    if start >= end {
        return Vec::new();
    }
    vec![(
        start..end,
        HighlightStyle {
            background_color: Some(theme::selected_text_background(palette)),
            ..Default::default()
        },
    )]
}
