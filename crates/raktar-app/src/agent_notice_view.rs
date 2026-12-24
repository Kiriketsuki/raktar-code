//! GPUI notice for an agent that is not ready. Spec 10 B81 to B83.

use gpui::{
    App, ClickEvent, Div, FocusHandle, InteractiveElement, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::agent_notice::AgentNoticeView;
use crate::chooser_texts;
use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::home_view::ClickAction;
use crate::shared_texts::{CLOSE_NOTICE_LABEL, CLOSE_NOTICE_TEXT, DISABLED_DESCRIPTION};
use crate::theme::{
    CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, TEXT_SIZE_HEADING, Theme,
};

pub struct AgentNoticeActions<'a> {
    pub check_click: ClickAction,
    pub settings_click: ClickAction,
    pub close_click: ClickAction,
    pub check_focus: &'a FocusHandle,
    pub settings_focus: &'a FocusHandle,
    pub close_focus: &'a FocusHandle,
    pub focus_origin: FocusOrigin,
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
    let body = notice_body(theme, view);
    let action_row = notice_actions(theme, view, actions);
    div()
        .id(view.notice_id)
        .debug_selector(|| chooser_texts::AGENT_NOTICE_ID.to_string())
        .role(Role::Alert)
        .aria_label(view.aria_label.clone())
        .flex()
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

fn notice_body(theme: &Theme, view: &AgentNoticeView) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w(px(0.0))
        .flex_1()
        .child(
            div()
                .id(view.name_id)
                .debug_selector(|| chooser_texts::AGENT_NOTICE_NAME_ID.to_string())
                .text_size(px(TEXT_SIZE_HEADING))
                .child(view.agent_name.clone()),
        )
        .child(
            div()
                .id(view.message_id)
                .debug_selector(|| chooser_texts::AGENT_NOTICE_MESSAGE_ID.to_string())
                .text_size(px(TEXT_SIZE_BODY))
                .text_color(rgb(theme.palette.muted_foreground))
                .child(view.message.clone()),
        )
}

fn notice_actions(theme: &Theme, view: &AgentNoticeView, actions: AgentNoticeActions<'_>) -> Div {
    let check_click = view.check_enabled.then_some(actions.check_click);
    let origin = actions.focus_origin;
    div()
        .flex()
        .items_center()
        .gap(px(CONTROL_PADDING_X))
        .child(notice_action(
            theme,
            view.check_id,
            view.check_label,
            view.check_label.to_string(),
            actions.check_focus,
            origin,
            check_click,
        ))
        .child(notice_action(
            theme,
            view.settings_id,
            chooser_texts::AGENT_NOTICE_SETTINGS_LABEL,
            chooser_texts::AGENT_NOTICE_SETTINGS_LABEL.to_string(),
            actions.settings_focus,
            origin,
            Some(actions.settings_click),
        ))
        .child(notice_action(
            theme,
            view.close_id,
            CLOSE_NOTICE_TEXT,
            CLOSE_NOTICE_LABEL.to_string(),
            actions.close_focus,
            origin,
            Some(actions.close_click),
        ))
}
