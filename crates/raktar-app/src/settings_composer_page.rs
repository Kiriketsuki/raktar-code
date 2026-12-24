//! Composer preferences page of spec 15 B20 to B25.

use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Window, div, px};

use crate::control_look::window_focus_origin;
use crate::preferences::{DevicePreferences, SendShortcut};
use crate::settings_controls::{render_page_heading, render_radio_option, render_setting_section};
use crate::settings_model::{PreferenceChoice, SEND_SHORTCUTS};
use crate::settings_screen::SettingsScreen;
use crate::settings_texts as texts;
use crate::shortcuts::Platform;
use crate::theme::{SETTINGS_CONTENT_PADDING, Theme};

pub(crate) fn render(
    screen: &SettingsScreen,
    theme: &Theme,
    preferences: &DevicePreferences,
    window: &Window,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let platform = Platform::current();
    let origin = window_focus_origin(window, cx);
    let mut options = Vec::new();
    for (shortcut, focus) in SEND_SHORTCUTS.iter().copied().zip(screen.send_focus.iter()) {
        let click = cx.listener(
            move |this: &mut SettingsScreen, _: &ClickEvent, _window, cx| {
                this.change_preference(PreferenceChoice::SendShortcut(shortcut), cx);
            },
        );
        options.push(render_radio_option(
            theme,
            format!("settings-send-{}", send_key(shortcut)),
            texts::send_shortcut_label(shortcut, platform),
            preferences.send_shortcut == shortcut,
            focus,
            origin,
            click,
        ));
    }
    div()
        .id("settings-page-composer")
        .debug_selector(|| "settings-page-composer".to_string())
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .overflow_y_scroll()
        .track_scroll(&screen.page_scroll)
        .gap(px(SETTINGS_CONTENT_PADDING))
        .p(px(SETTINGS_CONTENT_PADDING))
        .child(render_page_heading(theme, texts::PAGE_COMPOSER_TITLE))
        .child(render_setting_section(theme, texts::SETTING_SEND, options))
        .into_any_element()
}

const fn send_key(shortcut: SendShortcut) -> &'static str {
    match shortcut {
        SendShortcut::Enter => "enter",
        SendShortcut::PrimaryModifierEnterMultiline => "multiline",
        SendShortcut::PrimaryModifierEnterAlways => "always",
    }
}
