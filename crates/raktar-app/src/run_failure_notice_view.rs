//! Rendering of the failed run notice under the top bar of spec 13 B47.

use std::ops::Range;

use gpui::prelude::*;
use gpui::{
    ClickEvent, Div, FocusHandle, Role, Stateful, StatefulInteractiveElement, Window, div, px, rgb,
};

use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::notice_copy::{
    NoticeCopyControlProps, SelectableNoticeTextActions, SelectableNoticeTextProps,
    render_notice_copy_control, render_selectable_notice_text,
};
use crate::run_failure_notice::RunFailureNotice;
use crate::run_failure_texts as texts;
use crate::theme::{CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme};

pub struct RunFailureNoticeProps<'a> {
    pub theme: &'a Theme,
    pub notice: &'a RunFailureNotice,
    pub close_focus: &'a FocusHandle,
    pub copy_focus: &'a FocusHandle,
    pub text_focus: &'a FocusHandle,
    pub origin: FocusOrigin,
    pub copied: bool,
    pub selection: Option<Range<usize>>,
}

pub fn render_run_failure_notice(
    props: RunFailureNoticeProps<'_>,
    text_actions: SelectableNoticeTextActions,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    on_copy: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    let text_el = render_failure_text(&props, text_actions);
    let mut row = div()
        .id(texts::NOTICE_ID)
        .debug_selector(|| texts::NOTICE_ID.to_string())
        .role(Role::Alert)
        .aria_label(props.notice.text.clone())
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .flex_none()
        .gap(px(CONTENT_GAP))
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .bg(rgb(props.theme.palette.panel))
        .border_b_1()
        .border_color(rgb(props.theme.palette.border))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(props.theme.palette.foreground))
        .child(text_el);
    if props.notice.reason.is_some() {
        row = row.child(render_failure_copy(&props, on_copy));
    }
    row = row.child(close_button(
        props.theme,
        props.close_focus,
        props.origin,
        on_close,
    ));
    div().w_full().flex_none().child(row)
}

fn render_failure_text(
    props: &RunFailureNoticeProps<'_>,
    text_actions: SelectableNoticeTextActions,
) -> Stateful<Div> {
    render_selectable_notice_text(
        SelectableNoticeTextProps {
            id: texts::TEXT_ID.to_string(),
            debug_id: texts::TEXT_ID.to_string(),
            text: props.notice.display.clone(),
            selection: props.selection.clone(),
            palette: props.theme.palette,
            focus: props.text_focus,
            single_line: true,
        },
        text_actions,
    )
}

fn render_failure_copy(
    props: &RunFailureNoticeProps<'_>,
    on_copy: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    let copy_props = NoticeCopyControlProps {
        id: texts::COPY_ID.to_string(),
        debug_id: texts::COPY_ID.to_string(),
        aria_label: texts::COPY_ARIA_LABEL,
        copied: props.copied,
        focus: props.copy_focus,
        palette: props.theme.palette,
        origin: props.origin,
        bordered: true,
    };
    render_notice_copy_control(copy_props, on_copy)
}

fn close_button(
    theme: &Theme,
    focus: &FocusHandle,
    origin: FocusOrigin,
    click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    let button = div()
        .id(texts::CLOSE_ID)
        .debug_selector(|| texts::CLOSE_ID.to_string())
        .role(Role::Button)
        .aria_label(texts::CLOSE_ARIA_LABEL)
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
        .child(texts::CLOSE_LABEL);
    apply_control_look(
        button,
        Some(focus),
        ControlLook::button(theme.palette, origin, true),
    )
}
