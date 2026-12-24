//! Rows and header of the chooser list of spec 10 B6, B12 and B80.

use gpui::prelude::*;
use gpui::{Div, InteractiveElement, ParentElement, Role, Stateful, Styled, Window, div, px, rgb};

use crate::chooser_keys::OpenPanel;
use crate::chooser_model::{ModelRow, ProviderLine};
use crate::chooser_texts;
use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::settings_texts;
use crate::theme::{
    CHOOSER_LIST_MAX_HEIGHT, CHOOSER_LIST_MIN_HEIGHT, COMPOSER_ROW_HEIGHT, CONTENT_GAP,
    CONTROL_PADDING_X, TEXT_SIZE_BODY, TOP_BAR_HEIGHT, Theme,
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

pub(crate) fn model_row_element(
    theme: &Theme,
    row: &ModelRow,
    active: bool,
    origin: FocusOrigin,
) -> Stateful<Div> {
    let id = row.element_id.clone();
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
        .child(name_line);
    if let Some(reason) = &row.reason {
        element = element.child(
            div()
                .text_color(rgb(theme.palette.muted_foreground))
                .child(reason.clone()),
        );
    }
    apply_control_look(
        element,
        None,
        ControlLook::row(theme.palette, origin, row.enabled),
    )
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
