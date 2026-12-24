//! GPUI rendering of the stop line at the end of the timeline of spec 13 B46.

use gpui::prelude::*;
use gpui::{
    ClickEvent, Div, FocusHandle, InteractiveElement, IntoElement, Role,
    StatefulInteractiveElement, Window, div, px, rgb,
};

use crate::shared_texts;
use crate::stop_host::StopButtonInput;
use crate::stop_model::StopLine;
use crate::stop_texts;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, TIMELINE_COLUMN_MAX_WIDTH,
    TIMELINE_SCROLL_INSET, Theme,
};

pub fn render_stop_line(
    theme: &Theme,
    line: &StopLine,
    emergency_focus: &FocusHandle,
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
        .w_full()
        .max_w(px(TIMELINE_COLUMN_MAX_WIDTH))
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
    if line.shows_emergency_stop() {
        row = row.child(emergency_button(theme, line, emergency_focus, on_emergency));
    }
    div()
        .absolute()
        .bottom(px(TIMELINE_SCROLL_INSET))
        .left(px(0.0))
        .right(px(0.0))
        .flex()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .child(row)
}

fn emergency_button(
    theme: &Theme,
    line: &StopLine,
    focus: &FocusHandle,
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
    let text_color = if line.emergency_enabled {
        theme.palette.foreground
    } else {
        theme.palette.muted_foreground
    };
    let mut button = div()
        .id(stop_texts::STOP_LINE_EMERGENCY_ID)
        .debug_selector(|| stop_texts::STOP_LINE_EMERGENCY_ID.to_string())
        .role(Role::Button)
        .aria_label(aria)
        .track_focus(focus)
        .tab_stop(true)
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(text_color))
        .on_click(on_emergency)
        .child(label);
    if let Some(reason) = line.emergency_disabled_reason {
        button = button.aria_description(reason);
    }
    button
}

pub(crate) fn failure_close_button(
    theme: &Theme,
    focus: &FocusHandle,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(stop_texts::RUN_FAILURE_CLOSE_ID)
        .debug_selector(|| stop_texts::RUN_FAILURE_CLOSE_ID.to_string())
        .role(Role::Button)
        .aria_label(stop_texts::RUN_FAILURE_CLOSE_LABEL)
        .track_focus(focus)
        .tab_stop(true)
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
        .on_click(on_close)
        .child(shared_texts::CLOSE_NOTICE_TEXT)
}

pub fn render_composer_stop_button(
    theme: &Theme,
    stop: &StopButtonInput,
    focus: &FocusHandle,
    on_stop: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let mut button = div()
        .id("composer-stop")
        .debug_selector(|| "composer-stop".to_string())
        .role(Role::Button)
        .aria_label(stop_texts::STOP_ARIA_LABEL)
        .track_focus(focus)
        .tab_stop(true)
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .child(stop_texts::STOP_LABEL);
    if stop.enabled {
        button = button
            .text_color(rgb(theme.palette.foreground))
            .on_click(on_stop);
    } else {
        if let Some(reason) = stop.disabled_reason.as_ref() {
            button = button.aria_description(reason.clone());
        }
        button = button.text_color(rgb(theme.palette.muted_foreground));
    }
    button
}
