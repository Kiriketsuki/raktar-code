//! Rows and header of the chooser list of spec 10 B6, B12 and B80.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Div, FocusHandle, InteractiveElement, ParentElement, Role,
    Stateful, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::chooser_keys::OpenPanel;
use crate::chooser_model::{ChooserViewModel, ModelRow, ProviderLine};
use crate::chooser_texts;
use crate::composer_texts;
use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::home_view::ClickAction;
use crate::settings_texts;
use crate::theme::{
    CHOOSER_LIST_MAX_HEIGHT, CHOOSER_LIST_MIN_HEIGHT, COMPOSER_ROW_HEIGHT, CONTENT_GAP,
    CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, TOP_BAR_HEIGHT, Theme,
};

const LIST_HEADER_ID: &str = "chooser-list-header";
const LIST_HEADER_PADDING_Y: f32 = 6.0;
const LIST_ROW_PADDING_Y: f32 = 4.0;

pub(crate) fn panel_ids(panel: OpenPanel) -> (&'static str, &'static str) {
    match panel {
        OpenPanel::Modes => (
            chooser_texts::MODE_LIST_ID,
            chooser_texts::PERMISSION_MODE_LABEL,
        ),
        _ => (chooser_texts::CHOOSER_LIST_ID, chooser_texts::CHOOSER_LABEL),
    }
}

pub(crate) fn list_max_height(window: &Window) -> f32 {
    let viewport = window.viewport_size().height.as_f32();
    (viewport - TOP_BAR_HEIGHT - COMPOSER_ROW_HEIGHT - 4.0 * CONTENT_GAP)
        .clamp(CHOOSER_LIST_MIN_HEIGHT, CHOOSER_LIST_MAX_HEIGHT)
}

fn model_name_line(row: &ModelRow) -> Div {
    let mut name_line = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(CONTROL_PADDING_X))
        .child(div().flex_1().min_w(px(0.0)).child(row.name.clone()));
    if row.selected {
        name_line = name_line.child(
            div()
                .id("chooser-model-selected")
                .debug_selector(|| "chooser-model-selected".to_string())
                .child(settings_texts::SELECTED_MARK),
        );
    }
    name_line
}

pub(crate) fn model_row_element(
    theme: &Theme,
    row: &ModelRow,
    active: bool,
    origin: FocusOrigin,
) -> Stateful<Div> {
    let id = row.element_id.clone();
    let mut element = div()
        .id(id.clone())
        .debug_selector(move || id.clone())
        .role(Role::ListBoxOption)
        .aria_label(row.aria_label.clone())
        .aria_selected(row.selected)
        .flex()
        .flex_none()
        .flex_col()
        .justify_center()
        .min_h(px(COMPOSER_ROW_HEIGHT))
        .px(px(CONTROL_PADDING_X))
        .py(px(LIST_ROW_PADDING_Y))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .when(active || row.selected, |element| {
            element.bg(rgb(theme.palette.sidebar))
        })
        .child(model_name_line(row));
    if let Some(reason) = &row.reason {
        element = element.child(
            div()
                .text_color(rgb(theme.palette.muted_foreground))
                .child(reason.clone()),
        );
    }
    let look = ControlLook::row(theme.palette, origin, row.enabled)
        .with_disabled_reason((!row.enabled).then(|| row.reason.clone()).flatten());
    apply_control_look(element, None, look)
}

pub(crate) fn model_header(
    theme: &Theme,
    provider_line: &ProviderLine,
    mode_control: impl IntoElement,
) -> Stateful<Div> {
    let mut header = div()
        .id(LIST_HEADER_ID)
        .debug_selector(|| LIST_HEADER_ID.to_string())
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(px(CONTROL_PADDING_X))
        .px(px(CONTROL_PADDING_X))
        .py(px(LIST_HEADER_PADDING_Y))
        .border_b_1()
        .border_color(rgb(theme.palette.border));
    if provider_line.provider_id.is_some() {
        let label = match provider_line.status_words {
            Some(status) => format!("{}: {status}", provider_line.name),
            None => provider_line.name.clone(),
        };
        let mut name = div()
            .id("chooser-provider-line")
            .role(Role::Label)
            .flex()
            .flex_col()
            .min_w(px(0.0))
            .aria_label(label)
            .child(provider_line.name.clone());
        if let Some(status) = provider_line.status_words {
            name = name.child(
                div()
                    .text_size(px(TEXT_SIZE_BODY))
                    .text_color(rgb(theme.palette.muted_foreground))
                    .child(status),
            );
        }
        header = header.child(name);
    }
    header.child(mode_control)
}

fn chooser_label(view: &ChooserViewModel) -> String {
    let line = &view.provider_line;
    if line.provider_id.is_none() {
        return chooser_texts::CHOOSER_LABEL.to_string();
    }
    let model = view
        .model_rows
        .iter()
        .find(|row| row.selected)
        .map(|row| row.name.as_str());
    match model {
        Some(name) => format!("{}: {}", line.name, name),
        None => line.name.clone(),
    }
}

#[allow(clippy::too_many_arguments)]
fn row_button(
    theme: &Theme,
    id: &'static str,
    aria: String,
    width: f32,
    focus: &FocusHandle,
    origin: FocusOrigin,
    enabled: bool,
    click: Option<ClickAction>,
    disabled_reason: Option<String>,
    label: AnyElement,
) -> Stateful<Div> {
    let mut button = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .accessibility_id(id)
        .role(Role::Button)
        .aria_label(aria)
        .w(px(width))
        .h(px(COMPOSER_ROW_HEIGHT))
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
    if let Some(click) = click {
        button = button.on_click(
            move |event: &ClickEvent, window: &mut Window, cx: &mut App| click(event, window, cx),
        );
    }
    if !enabled {
        button = crate::mode_view::attach_disabled_tooltip(button, disabled_reason.clone());
    }
    let look =
        ControlLook::button(theme.palette, origin, enabled).with_disabled_reason(disabled_reason);
    apply_control_look(button, Some(focus), look)
}

pub(crate) fn chooser_button(
    theme: &Theme,
    view: &ChooserViewModel,
    width: f32,
    focus: &FocusHandle,
    origin: FocusOrigin,
    click: ClickAction,
) -> Stateful<Div> {
    let label = chooser_label(view);
    let enabled = view.provider_line.provider_id.is_some() && !view.controls_locked;
    let aria = format!("{}{}", chooser_texts::CHOOSER_ARIA_PREFIX, label);
    let body = if enabled {
        div().w_full().truncate().child(label).into_any_element()
    } else {
        label.into_any_element()
    };
    let disabled_reason = (!enabled)
        .then_some(view.controls_lock_reason)
        .flatten()
        .map(str::to_string);
    row_button(
        theme,
        chooser_texts::CHOOSER_CONTROL_ID,
        aria,
        width,
        focus,
        origin,
        enabled,
        enabled.then_some(click),
        disabled_reason,
        body,
    )
    .overflow_hidden()
}

pub(crate) fn settings_button(
    theme: &Theme,
    width: f32,
    focus: &FocusHandle,
    origin: FocusOrigin,
    click: ClickAction,
) -> Stateful<Div> {
    let body = div()
        .w_full()
        .truncate()
        .child(chooser_texts::AGENT_NOTICE_SETTINGS_LABEL)
        .into_any_element();
    row_button(
        theme,
        chooser_texts::CHOOSER_SETTINGS_ID,
        chooser_texts::AGENT_NOTICE_SETTINGS_LABEL.to_string(),
        width,
        focus,
        origin,
        true,
        Some(click),
        None,
        body,
    )
    .overflow_hidden()
}

pub(crate) fn send_button(
    theme: &Theme,
    view: &ChooserViewModel,
    width: f32,
    focus: &FocusHandle,
    origin: FocusOrigin,
    click: ClickAction,
) -> Stateful<Div> {
    let disabled_reason = (!view.send.enabled)
        .then(|| view.send.reason_text.clone())
        .flatten();
    let sending_press = view.send.reason == Some(crate::composer_model::SendBlocker::Sending);
    let click = (view.send.enabled || sending_press).then_some(click);
    row_button(
        theme,
        "composer-send",
        composer_texts::SEND_ARIA_LABEL.to_string(),
        width,
        focus,
        origin,
        view.send.enabled,
        click,
        disabled_reason,
        composer_texts::SEND_LABEL.into_any_element(),
    )
}
