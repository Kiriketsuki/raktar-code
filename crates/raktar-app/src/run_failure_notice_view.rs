//! Rendering of the failed run notice under the top bar of spec 13 B47.

use gpui::prelude::*;
use gpui::{
    ClickEvent, Div, FocusHandle, Role, Stateful, StatefulInteractiveElement, Window, div, px, rgb,
};

use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::run_failure_notice::RunFailureNotice;
use crate::run_failure_texts as texts;
use crate::theme::{CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme};

#[allow(clippy::too_many_arguments)]
pub fn render_run_failure_notice(
    theme: &Theme,
    notice: &RunFailureNotice,
    close_focus: &FocusHandle,
    copy_focus: &FocusHandle,
    origin: FocusOrigin,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    on_copy: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    let row = div()
        .id(texts::NOTICE_ID)
        .debug_selector(|| texts::NOTICE_ID.to_string())
        .role(Role::Alert)
        .aria_label(notice.text.clone())
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .flex_none()
        .gap(px(CONTENT_GAP))
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .bg(rgb(theme.palette.panel))
        .border_b_1()
        .border_color(rgb(theme.palette.border))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .child(
            div()
                .id(texts::TEXT_ID)
                .debug_selector(|| texts::TEXT_ID.to_string())
                .flex_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .child(notice.display.clone()),
        )
        .child(notice_button(
            theme,
            texts::COPY_ID,
            texts::COPY_LABEL,
            texts::COPY_ARIA_LABEL,
            copy_focus,
            origin,
            on_copy,
        ))
        .child(notice_button(
            theme,
            texts::CLOSE_ID,
            texts::CLOSE_LABEL,
            texts::CLOSE_ARIA_LABEL,
            close_focus,
            origin,
            on_close,
        ));
    div().w_full().flex_none().child(row)
}

fn notice_button(
    theme: &Theme,
    id: &'static str,
    label: &'static str,
    aria: &'static str,
    focus: &FocusHandle,
    origin: FocusOrigin,
    click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    let button = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(aria)
        .flex_none()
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
        .on_click(click)
        .child(label);
    apply_control_look(
        button,
        Some(focus),
        ControlLook::button(theme.palette, origin, true),
    )
}
