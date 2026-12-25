//! GPUI rendering of the top older-history control and failure notice of spec 11 B30 to B35.

use gpui::{
    AnyElement, App, ClickEvent, FocusHandle, InteractiveElement, IntoElement, ParentElement, Role,
    StatefulInteractiveElement, Styled, WeakEntity, Window, div, px, rgb,
};

use crate::a11y_label::as_accessible_label;
use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, TIMELINE_GAP,
    TIMELINE_MESSAGE_PADDING_Y, Theme,
};
use crate::timeline_history::HistoryPhase;
use crate::timeline_history_texts as texts;
use crate::timeline_view::{FocusMap, TimelineView};
use crate::timeline_view_parts::ensure_focus_in;

#[derive(Clone)]
pub(crate) struct HistoryHeaderRender {
    pub theme: Theme,
    pub focus_origin: FocusOrigin,
    pub column_width: f32,
    pub phase: HistoryPhase,
    pub focus: FocusMap,
    pub weak: WeakEntity<TimelineView>,
}

pub(crate) fn render_history_header(
    render: &HistoryHeaderRender,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let content = match &render.phase {
        HistoryPhase::Hidden => return div().into_any_element(),
        HistoryPhase::Ready { .. } => {
            let focus = ensure_focus_in(&render.focus, texts::HISTORY_LOAD_CONTROL_ID, cx);
            load_button(&render.theme, render.focus_origin, &focus, &render.weak)
        }
        HistoryPhase::Loading { .. } => loading_label(&render.theme),
        HistoryPhase::Failed { reason, .. } => {
            let focus = ensure_focus_in(&render.focus, texts::HISTORY_RETRY_CONTROL_ID, cx);
            failed_banner(
                &render.theme,
                render.focus_origin,
                reason,
                &focus,
                &render.weak,
            )
        }
    };
    div()
        .w_full()
        .flex()
        .justify_center()
        .child(
            div()
                .w(px(render.column_width))
                .py(px(TIMELINE_GAP / 2.0))
                .flex()
                .justify_center()
                .child(content),
        )
        .into_any_element()
}

fn load_button(
    theme: &Theme,
    focus_origin: FocusOrigin,
    focus: &FocusHandle,
    weak: &WeakEntity<TimelineView>,
) -> AnyElement {
    let weak = weak.clone();
    let button = div()
        .id(texts::HISTORY_LOAD_CONTROL_ID)
        .debug_selector(|| texts::HISTORY_LOAD_CONTROL_ID.to_string())
        .role(Role::Button)
        .aria_label(texts::HISTORY_LOAD_ARIA_LABEL)
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .bg(rgb(theme.palette.panel))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .on_click(
            move |_event: &ClickEvent, _window: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |view, cx| view.press_load_older_history(cx));
            },
        )
        .child(texts::HISTORY_LOAD_LABEL);
    apply_control_look(
        button,
        Some(focus),
        ControlLook::button(theme.palette, focus_origin, true),
    )
    .into_any_element()
}

fn loading_label(theme: &Theme) -> AnyElement {
    as_accessible_label(
        div()
            .id(texts::HISTORY_LOADING_ID)
            .debug_selector(|| texts::HISTORY_LOADING_ID.to_string()),
        texts::HISTORY_LOADING_LABEL,
    )
    .px(px(CONTROL_PADDING_X))
    .py(px(CONTROL_PADDING_Y))
    .text_size(px(TEXT_SIZE_BODY))
    .text_color(rgb(theme.palette.muted_foreground))
    .child(texts::HISTORY_LOADING_LABEL)
    .into_any_element()
}

fn failed_banner(
    theme: &Theme,
    focus_origin: FocusOrigin,
    reason: &str,
    focus: &FocusHandle,
    weak: &WeakEntity<TimelineView>,
) -> AnyElement {
    let notice = texts::history_failed_notice(reason);
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(CONTENT_GAP))
        .px(px(CONTROL_PADDING_X))
        .py(px(TIMELINE_MESSAGE_PADDING_Y))
        .bg(rgb(theme.palette.panel))
        .border_1()
        .border_color(rgb(theme.palette.danger))
        .rounded_sm()
        .child(
            as_accessible_label(
                div()
                    .id(texts::HISTORY_NOTICE_ID)
                    .debug_selector(|| texts::HISTORY_NOTICE_ID.to_string()),
                notice.clone(),
            )
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.danger))
            .child(notice),
        )
        .child(retry_button(theme, focus_origin, focus, weak))
        .into_any_element()
}

fn retry_button(
    theme: &Theme,
    focus_origin: FocusOrigin,
    focus: &FocusHandle,
    weak: &WeakEntity<TimelineView>,
) -> AnyElement {
    let weak = weak.clone();
    let button = div()
        .id(texts::HISTORY_RETRY_CONTROL_ID)
        .debug_selector(|| texts::HISTORY_RETRY_CONTROL_ID.to_string())
        .role(Role::Button)
        .aria_label(texts::HISTORY_RETRY_ARIA_LABEL)
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .bg(rgb(theme.palette.panel))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .on_click(
            move |_event: &ClickEvent, _window: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |view, cx| view.press_load_older_history(cx));
            },
        )
        .child(texts::HISTORY_RETRY_LABEL);
    apply_control_look(
        button,
        Some(focus),
        ControlLook::button(theme.palette, focus_origin, true),
    )
    .into_any_element()
}
