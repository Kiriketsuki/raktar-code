//! GPUI notice for an agent that is not ready. Spec 10 B81 to B83 and 08 B72.

use std::ops::Range;

use gpui::{
    App, ClickEvent, Div, FocusHandle, InteractiveElement, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::agent_notice::AgentNoticeView;
use crate::chooser_texts;
use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::home_view::ClickAction;
use crate::notice_copy::{
    NOTICE_TEXT_MIN_WIDTH, NoticeCopyControlProps, SelectableNoticeTextActions,
    SelectableNoticeTextProps, render_notice_copy_control, render_selectable_notice_text,
};
use crate::notice_copy_rule::COPY_REASON_ARIA_LABEL;
use crate::shared_texts::{CLOSE_NOTICE_LABEL, CLOSE_NOTICE_TEXT, DISABLED_DESCRIPTION};
use crate::theme::{
    CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, TEXT_SIZE_HEADING, Theme,
};

pub struct AgentNoticeActions<'a> {
    pub copy_click: Option<ClickAction>,
    pub check_click: ClickAction,
    pub settings_click: ClickAction,
    pub close_click: ClickAction,
    pub copy_focus: &'a FocusHandle,
    pub text_focus: &'a FocusHandle,
    pub check_focus: &'a FocusHandle,
    pub settings_focus: &'a FocusHandle,
    pub close_focus: &'a FocusHandle,
    pub focus_origin: FocusOrigin,
    pub copied: bool,
    pub selection: Option<Range<usize>>,
    pub text_actions: SelectableNoticeTextActions,
}

#[allow(clippy::too_many_arguments)]
fn notice_action(
    theme: &Theme,
    id: &str,
    label: &str,
    aria: String,
    focus: &FocusHandle,
    origin: FocusOrigin,
    click: Option<ClickAction>,
) -> Stateful<Div> {
    let enabled = click.is_some();
    let mut button = div()
        .id(id.to_string())
        .debug_selector({
            let id = id.to_string();
            move || id.clone()
        })
        .role(Role::Button)
        .aria_label(aria)
        .flex_none()
        .whitespace_nowrap()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .child(label.to_string());
    if let Some(click) = click {
        button = button.on_click(
            move |event: &ClickEvent, window: &mut Window, cx: &mut App| click(event, window, cx),
        );
    } else {
        button = button.aria_description(DISABLED_DESCRIPTION);
    }
    apply_control_look(
        button,
        Some(focus),
        ControlLook::button(theme.palette, origin, enabled),
    )
}

pub fn render_agent_notice(
    theme: &Theme,
    view: &AgentNoticeView,
    actions: AgentNoticeActions<'_>,
) -> Stateful<Div> {
    let (body, row_props) = split_agent_notice_parts(theme, view, actions);
    let action_row = notice_actions(theme, view, row_props);
    div()
        .id(view.notice_id)
        .debug_selector(|| chooser_texts::AGENT_NOTICE_ID.to_string())
        .role(Role::Alert)
        .aria_label(view.aria_label.clone())
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .w_full()
        .gap(px(CONTROL_PADDING_X))
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .bg(rgb(theme.palette.panel))
        .border_b_1()
        .border_color(rgb(theme.palette.border))
        .text_color(rgb(theme.palette.foreground))
        .child(body)
        .child(action_row)
}

fn notice_body(
    theme: &Theme,
    view: &AgentNoticeView,
    text_focus: &FocusHandle,
    selection: Option<Range<usize>>,
    text_actions: SelectableNoticeTextActions,
) -> Div {
    let message = render_selectable_notice_text(
        SelectableNoticeTextProps {
            id: view.message_id.to_string(),
            debug_id: chooser_texts::AGENT_NOTICE_MESSAGE_ID.to_string(),
            text: view.message.clone(),
            selection,
            palette: theme.palette,
            focus: text_focus,
            single_line: false,
            // The parent Alert already exposes both agent_name and message.
            expose_label: false,
        },
        text_actions,
    )
    .w_full()
    .text_size(px(TEXT_SIZE_BODY))
    .text_color(rgb(theme.palette.muted_foreground));
    div()
        .flex()
        .flex_col()
        .min_w(px(NOTICE_TEXT_MIN_WIDTH))
        .flex_1()
        .child(
            div()
                .id(view.name_id)
                .debug_selector(|| chooser_texts::AGENT_NOTICE_NAME_ID.to_string())
                .text_size(px(TEXT_SIZE_HEADING))
                .child(view.agent_name.clone()),
        )
        .child(message)
}

struct ActionRowProps<'a> {
    copy_focus: &'a FocusHandle,
    check_focus: &'a FocusHandle,
    settings_focus: &'a FocusHandle,
    close_focus: &'a FocusHandle,
    origin: FocusOrigin,
    copied: bool,
    copy_click: Option<ClickAction>,
    check_click: ClickAction,
    settings_click: ClickAction,
    close_click: ClickAction,
}

fn split_agent_notice_parts<'a>(
    theme: &Theme,
    view: &AgentNoticeView,
    actions: AgentNoticeActions<'a>,
) -> (Div, ActionRowProps<'a>) {
    let body = notice_body(
        theme,
        view,
        actions.text_focus,
        actions.selection,
        actions.text_actions,
    );
    let props = ActionRowProps {
        copy_focus: actions.copy_focus,
        check_focus: actions.check_focus,
        settings_focus: actions.settings_focus,
        close_focus: actions.close_focus,
        origin: actions.focus_origin,
        copied: actions.copied,
        copy_click: actions.copy_click,
        check_click: actions.check_click,
        settings_click: actions.settings_click,
        close_click: actions.close_click,
    };
    (body, props)
}

fn agent_copy_button(
    theme: &Theme,
    view: &AgentNoticeView,
    props: &mut ActionRowProps<'_>,
) -> Option<Stateful<Div>> {
    view.copy_reason.as_ref()?;
    let copy_click = props.copy_click.take()?;
    let copy_props = NoticeCopyControlProps {
        id: view.copy_id.to_string(),
        debug_id: view.copy_id.to_string(),
        aria_label: COPY_REASON_ARIA_LABEL,
        copied: props.copied,
        focus: props.copy_focus,
        palette: theme.palette,
        origin: props.origin,
        bordered: true,
    };
    Some(render_notice_copy_control(copy_props, move |e, w, cx| {
        copy_click(e, w, cx)
    }))
}

fn notice_actions(theme: &Theme, view: &AgentNoticeView, mut props: ActionRowProps<'_>) -> Div {
    let mut row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .flex_none()
        .max_w_full()
        .gap(px(CONTROL_PADDING_X));
    if let Some(copy) = agent_copy_button(theme, view, &mut props) {
        row = row.child(copy);
    }
    let check_click = view.check_enabled.then_some(props.check_click);
    row.child(notice_action(
        theme,
        view.check_id,
        view.check_label,
        view.check_label.to_string(),
        props.check_focus,
        props.origin,
        check_click,
    ))
    .child(notice_action(
        theme,
        view.settings_id,
        chooser_texts::AGENT_NOTICE_SETTINGS_LABEL,
        chooser_texts::AGENT_NOTICE_SETTINGS_LABEL.to_string(),
        props.settings_focus,
        props.origin,
        Some(props.settings_click),
    ))
    .child(notice_action(
        theme,
        view.close_id,
        CLOSE_NOTICE_TEXT,
        CLOSE_NOTICE_LABEL.to_string(),
        props.close_focus,
        props.origin,
        Some(props.close_click),
    ))
}
