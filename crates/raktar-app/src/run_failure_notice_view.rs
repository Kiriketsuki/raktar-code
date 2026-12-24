//! GPUI rendering of the failed run notice under the top bar of spec 13 B47.

use gpui::prelude::*;
use gpui::{
    ClickEvent, FocusHandle, IntoElement, Role, StatefulInteractiveElement, Window, div, px, rgb,
};

use crate::run_failure_notice::RunFailureNotice;
use crate::stop_line_view::failure_close_button;
use crate::stop_texts;
use crate::theme::{CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme};

pub fn render_run_failure_notice(
    theme: &Theme,
    notice: &RunFailureNotice,
    close_focus: &FocusHandle,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(stop_texts::RUN_FAILURE_NOTICE_ID)
        .debug_selector(|| stop_texts::RUN_FAILURE_NOTICE_ID.to_string())
        .role(Role::Alert)
        .aria_label(notice.text.clone())
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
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
                .id("run-failure-notice-text")
                .debug_selector(|| "run-failure-notice-text".to_string())
                .min_w(px(0.0))
                .child(notice.text.clone()),
        )
        .child(failure_close_button(theme, close_focus, on_close))
}
