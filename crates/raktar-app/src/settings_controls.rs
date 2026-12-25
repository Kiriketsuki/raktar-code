//! Shared controls of the settings pages.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Entity, FocusHandle, Role, ScrollHandle, Toggled, Window, div, px,
    rgb,
};

use crate::a11y_label::as_accessible_label;
use crate::control_look::{ControlLook, apply_control_look, control_focus_handle};
use crate::control_look_rule::FocusOrigin;
use crate::main_window::heading_text;
use crate::scroll_bar_view::ScrollBarView;
use crate::settings_model::{SettingsGroup, SettingsPageDef, SettingsPageId};
use crate::settings_scroll::{self, PendingRowScroll};
use crate::settings_search_model::SettingEntry;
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

fn setting_description(theme: &Theme, row_id: &'static str, text: &'static str) -> AnyElement {
    as_accessible_label(div().id(format!("settings-description-{row_id}")), text)
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.muted_foreground))
        .child(text)
        .into_any_element()
}

pub(crate) fn render_setting_section(
    theme: &Theme,
    page: SettingsPageId,
    entry: SettingEntry,
    scroll: &ScrollHandle,
    bar: &Entity<ScrollBarView>,
    pending: &PendingRowScroll,
    options: Vec<AnyElement>,
) -> AnyElement {
    let row_id = entry.row_id;
    let label_id = format!("settings-label-{}", entry.name);
    let group_id = format!("settings-radio-group-{}", entry.name);
    div()
        .id(row_id)
        .debug_selector(move || row_id.to_string())
        .relative()
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP))
        .child(
            as_accessible_label(div().id(label_id), entry.name)
                .child(heading_text(theme, entry.name)),
        )
        .child(setting_description(theme, row_id, entry.description))
        .child(
            div()
                .id(group_id)
                .role(Role::RadioGroup)
                .aria_label(entry.name)
                .flex()
                .flex_col()
                .gap(px(CONTENT_GAP))
                .children(options),
        )
        .child(settings_scroll::row_scroll_probe(
            page,
            row_id,
            scroll.clone(),
            bar.clone(),
            pending.clone(),
        ))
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
