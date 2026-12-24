//! Keyboard bindings page stub of spec 15 B212.

use gpui::prelude::*;
use gpui::{AnyElement, Context, Role, div, px, rgb};

use crate::preferences::DevicePreferences;
use crate::settings_controls::render_page_heading;
use crate::settings_screen::SettingsScreen;
use crate::settings_texts as texts;
use crate::theme::{SETTINGS_CONTENT_PADDING, TEXT_SIZE_BODY, Theme};

pub(crate) fn render(
    screen: &SettingsScreen,
    theme: &Theme,
    _preferences: &DevicePreferences,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let environment = screen
        .providers_page()
        .read_with(cx, |page, _| page.environment().clone());
    let mut column = div()
        .id("settings-page-keyboard")
        .debug_selector(|| "settings-page-keyboard".to_string())
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .overflow_y_scroll()
        .track_scroll(&screen.page_scroll)
        .gap(px(SETTINGS_CONTENT_PADDING))
        .p(px(SETTINGS_CONTENT_PADDING))
        .child(render_page_heading(theme, texts::PAGE_KEYBOARD_TITLE));
    if !environment.connected {
        let note = texts::keyboard_not_connected_note(&environment.environment_name);
        column = column.child(
            div()
                .id("settings-keyboard-note")
                .role(Role::Label)
                .aria_label(note.clone())
                .text_size(px(TEXT_SIZE_BODY))
                .text_color(rgb(theme.palette.muted_foreground))
                .child(note),
        );
    }
    column.into_any_element()
}
