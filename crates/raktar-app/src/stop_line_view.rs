//! GPUI rendering of the stop line at the end of the timeline of spec 13 B46.

use gpui::prelude::*;
use gpui::{
    ClickEvent, Div, FocusHandle, InteractiveElement, IntoElement, Role,
    StatefulInteractiveElement, Window, div, px, rgb,
};

use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::stop_host::StopButtonInput;
use crate::stop_model::StopLine;
use crate::stop_texts;
use crate::theme::{CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme};

pub fn render_stop_line(
    theme: &Theme,
    line: &StopLine,
    column_width: f32,
    emergency_focus: &FocusHandle,
    origin: FocusOrigin,
    on_emergency: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    let mut row = div()
        .id(stop_texts::STOP_LINE_ID)
        .debug_selector(|| stop_texts::STOP_LINE_ID.to_string())
        .role(Role::Status)
        .aria_label(line.accessible_label)
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .w(px(column_width))
        .gap(px(CONTENT_GAP))
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .bg(rgb(theme.palette.panel))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .child(
            div()
                .id("stop-line-text")
                .debug_selector(|| "stop-line-text".to_string())
                .child(line.text.clone()),
        );
    if line.is_unanswered() {
        row = row.child(emergency_button(
            theme,
            line,
            emergency_focus,
            origin,
            on_emergency,
        ));
    }
    div()
        .flex_none()
        .w_full()
        .flex()
        .justify_center()
        .py(px(CONTENT_GAP))
        .child(row)
}

fn emergency_button(
    theme: &Theme,
    line: &StopLine,
    focus: &FocusHandle,
    origin: FocusOrigin,
    on_emergency: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let (label, aria) = if line.emergency_busy {
        (
            stop_texts::EMERGENCY_STOP_BUSY_LABEL,
            stop_texts::EMERGENCY_STOP_BUSY_LABEL,
        )
    } else {
        (
            stop_texts::EMERGENCY_STOP_LABEL,
            stop_texts::EMERGENCY_STOP_ARIA_LABEL,
        )
    };
    let mut button = div()
        .id(stop_texts::STOP_LINE_EMERGENCY_ID)
        .debug_selector(|| stop_texts::STOP_LINE_EMERGENCY_ID.to_string())
        .role(Role::Button)
        .aria_label(aria)
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .child(label);
    if line.emergency_enabled {
        button = button.on_click(on_emergency);
    }
    if let Some(reason) = line.emergency_disabled_reason {
        button = button.aria_description(reason);
    }
    apply_control_look(
        button,
        Some(focus),
        ControlLook::button(theme.palette, origin, line.emergency_enabled),
    )
}

pub fn render_composer_stop_button(
    theme: &Theme,
    stop: &StopButtonInput,
    focus: &FocusHandle,
    origin: FocusOrigin,
    on_stop: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let mut button = div()
        .id("composer-stop")
        .debug_selector(|| "composer-stop".to_string())
        .role(Role::Button)
        .aria_label(stop_texts::STOP_ARIA_LABEL)
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .child(stop_texts::STOP_LABEL);
    if stop.enabled {
        button = button.on_click(on_stop);
    } else if let Some(reason) = stop.disabled_reason.as_ref() {
        button = button.aria_description(reason.clone());
    }
    apply_control_look(
        button,
        Some(focus),
        ControlLook::button(theme.palette, origin, stop.enabled),
    )
}
