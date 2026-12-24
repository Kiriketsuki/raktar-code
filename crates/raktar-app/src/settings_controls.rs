//! Shared controls of the settings pages.

use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, FocusHandle, Role, Toggled, Window, div, px, rgb};

use crate::control_look::{ControlLook, apply_control_look, control_focus_handle};
use crate::control_look_rule::FocusOrigin;
use crate::main_window::heading_text;
use crate::settings_model::{SettingsGroup, SettingsPageDef};
use crate::settings_texts as texts;
use crate::theme::{CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme};

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_radio_option(
    theme: &Theme,
    id: String,
    label: String,
    selected: bool,
    focus: &FocusHandle,
    origin: FocusOrigin,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let border = if selected {
        theme.palette.accent
    } else {
        theme.palette.border
    };
    let mark = if selected {
        texts::SELECTED_MARK
    } else {
        texts::UNSELECTED_MARK
    };
    let selector = id.clone();
    let element = div()
        .id(id)
        .debug_selector(move || selector)
        .role(Role::RadioButton)
        .aria_label(label.clone())
        .aria_toggled(if selected {
            Toggled::True
        } else {
            Toggled::False
        })
        .flex()
        .items_center()
        .gap(px(CONTENT_GAP))
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .on_click(on_click)
        .child(mark)
        .child(label);
    apply_control_look(
        element,
        Some(focus),
        ControlLook::button(theme.palette, origin, true),
    )
    .into_any_element()
}

pub(crate) fn render_page_heading(theme: &Theme, title: &'static str) -> AnyElement {
    div()
        .id("settings-page-heading")
        .role(Role::Heading)
        .aria_label(title)
        .child(heading_text(theme, title))
        .into_any_element()
}

pub(crate) fn render_setting_section(
    theme: &Theme,
    label: &'static str,
    options: Vec<AnyElement>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP))
        .child(
            div()
                .id(format!("settings-label-{label}"))
                .role(Role::Label)
                .aria_label(label)
                .child(heading_text(theme, label)),
        )
        .child(
            div()
                .id(format!("settings-radio-group-{label}"))
                .role(Role::RadioGroup)
                .aria_label(label)
                .flex()
                .flex_col()
                .gap(px(CONTENT_GAP))
                .children(options),
        )
        .into_any_element()
}

pub(crate) fn focus_list(count: usize, cx: &mut App) -> Vec<FocusHandle> {
    (0..count).map(|_| control_focus_handle(cx)).collect()
}

pub(crate) fn nav_item_content(page: SettingsPageDef, narrow: bool) -> AnyElement {
    if narrow {
        return div().child(page.icon).into_any_element();
    }
    div()
        .flex()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(page.icon)
        .child(page.title)
        .into_any_element()
}

pub(crate) fn render_group_heading(
    theme: &Theme,
    group: SettingsGroup,
    narrow: bool,
) -> AnyElement {
    if group.has_visible_heading() && !narrow {
        return div()
            .id(format!("settings-group-visible-{}", group.title()))
            .role(Role::Heading)
            .aria_label(group.title())
            .px(px(CONTROL_PADDING_X))
            .py(px(CONTROL_PADDING_Y))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.muted_foreground))
            .child(group.title())
            .into_any_element();
    }
    div()
        .id(format!("settings-group-{}", group.title()))
        .role(Role::Heading)
        .aria_label(group.title())
        .h(px(0.0))
        .overflow_hidden()
        .into_any_element()
}
