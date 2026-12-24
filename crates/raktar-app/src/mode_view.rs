//! GPUI control and rows for the permission mode of the composer. Spec 10 B12, B79.

use gpui::prelude::*;
use gpui::{
    Div, FocusHandle, InteractiveElement, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, div, px, rgb,
};

use crate::chooser_model::ChooserViewModel;
use crate::chooser_texts;
use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::home_view::ClickAction;
use crate::permission_mode_view::ModeRow;
use crate::settings_texts;
use crate::shared_texts::DISABLED_DESCRIPTION;
use crate::sidebar_view::sidebar_tooltip_entity;
use crate::theme::{
    COMPOSER_ROW_HEIGHT, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme,
};

pub(crate) fn attach_disabled_tooltip(
    button: Stateful<Div>,
    reason: Option<String>,
) -> Stateful<Div> {
    match reason {
        Some(reason) if !reason.is_empty() => {
            button.tooltip(move |_window, cx| sidebar_tooltip_entity(reason.clone(), cx).into())
        }
        _ => button,
    }
}

pub(crate) fn mode_slot(
    theme: &Theme,
    view: &ChooserViewModel,
    width: f32,
    mode_changing: bool,
    focus: FocusHandle,
    origin: FocusOrigin,
    click: ClickAction,
) -> Stateful<Div> {
    let mut label = view
        .mode_label
        .unwrap_or(chooser_texts::PERMISSION_MODE_LABEL)
        .to_string();
    if mode_changing {
        label.push_str(chooser_texts::MODE_CHANGING_LABEL);
    }
    let enabled = view.mode_known && !view.controls_locked;
    mode_control(
        theme,
        &label,
        focus,
        click,
        width,
        enabled,
        origin,
        view.controls_lock_reason,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn mode_control(
    theme: &Theme,
    label: &str,
    focus: FocusHandle,
    click: ClickAction,
    width: f32,
    enabled: bool,
    origin: FocusOrigin,
    disabled_reason: Option<&'static str>,
) -> Stateful<Div> {
    let aria = if enabled {
        format!("{}{}", chooser_texts::PERMISSION_MODE_ARIA_PREFIX, label)
    } else {
        label.to_string()
    };
    let text = div()
        .min_w(px(0.0))
        .max_w_full()
        .truncate()
        .child(label.to_string());
    let mut button = div()
        .id(chooser_texts::MODE_CONTROL_ID)
        .debug_selector(|| chooser_texts::MODE_CONTROL_ID.to_string())
        .accessibility_id(chooser_texts::MODE_CONTROL_ID)
        .role(Role::Button)
        .aria_label(aria)
        .w(px(width))
        .h(px(COMPOSER_ROW_HEIGHT))
        .overflow_hidden()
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
        .child(text);
    if enabled {
        button = button.on_click(click);
    } else {
        button = attach_disabled_tooltip(button, disabled_reason.map(str::to_string));
    }
    let look = ControlLook::button(theme.palette, origin, enabled)
        .with_disabled_reason((!enabled).then_some(disabled_reason).flatten());
    apply_control_look(button, Some(&focus), look)
}

pub(crate) fn mode_header_control(
    theme: &Theme,
    label: &str,
    focus: &FocusHandle,
    enabled: bool,
    origin: FocusOrigin,
) -> Stateful<Div> {
    let aria = if enabled {
        format!("{}{}", chooser_texts::PERMISSION_MODE_ARIA_PREFIX, label)
    } else {
        label.to_string()
    };
    let mut control = div()
        .id(chooser_texts::CHOOSER_MODE_CONTROL_ID)
        .debug_selector(|| chooser_texts::CHOOSER_MODE_CONTROL_ID.to_string())
        .accessibility_id(chooser_texts::CHOOSER_MODE_CONTROL_ID)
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
    if !enabled {
        control = control.aria_description(DISABLED_DESCRIPTION);
    }
    apply_control_look(
        control,
        Some(focus),
        ControlLook::button(theme.palette, origin, enabled),
    )
}

pub(crate) fn mode_row(
    theme: &Theme,
    row: &ModeRow,
    active: bool,
    origin: FocusOrigin,
) -> Stateful<Div> {
    let mut element = div()
        .id(row.element_id.clone())
        .debug_selector({
            let id = row.element_id.clone();
            move || id.clone()
        })
        .accessibility_id(row.element_id.clone())
        .role(Role::ListBoxOption)
        .aria_label(row.label)
        .aria_selected(row.selected)
        .flex()
        .flex_none()
        .items_center()
        .h(px(COMPOSER_ROW_HEIGHT))
        .px(px(CONTROL_PADDING_X))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .when(active || row.selected, |row| {
            row.bg(rgb(theme.palette.sidebar))
        });
    let mut line = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .child(row.label);
    if row.selected {
        line = line.child(
            div()
                .id("permission-mode-selected")
                .debug_selector(|| "permission-mode-selected".to_string())
                .child(settings_texts::SELECTED_MARK),
        );
    }
    element = element.child(line);
    if !row.enabled {
        element = element.aria_description(DISABLED_DESCRIPTION);
    }
    apply_control_look(
        element,
        None,
        ControlLook::row(theme.palette, origin, row.enabled),
    )
}
