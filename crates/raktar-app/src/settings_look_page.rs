//! Look settings page of spec 15 B9 to B13.

use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, div, px};

use crate::preferences::{AppearanceMode, DevicePreferences};
use crate::settings_controls::{render_page_heading, render_radio_option, render_setting_section};
use crate::settings_model::{APPEARANCE_MODES, PreferenceChoice, SettingsScreen};
use crate::settings_texts as texts;
use crate::theme::{SETTINGS_CONTENT_PADDING, Theme};

pub(crate) fn render(
    screen: &SettingsScreen,
    theme: &Theme,
    preferences: &DevicePreferences,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let mut options = Vec::new();
    for (mode, focus) in APPEARANCE_MODES
        .iter()
        .copied()
        .zip(screen.look_focus.iter())
    {
        let click = cx.listener(
            move |this: &mut SettingsScreen, _: &ClickEvent, _window, cx| {
                this.change_preference(PreferenceChoice::Appearance(mode), cx);
            },
        );
        options.push(render_radio_option(
            theme,
            format!("settings-appearance-{}", appearance_key(mode)),
            appearance_debug_id(mode),
            texts::appearance_label(mode).to_string(),
            preferences.appearance_mode == mode,
            focus,
            click,
        ));
    }
    div()
        .id("settings-page-look")
        .debug_selector(|| "settings-page-look".to_string())
        .flex()
        .flex_col()
        .flex_1()
        .gap(px(SETTINGS_CONTENT_PADDING))
        .p(px(SETTINGS_CONTENT_PADDING))
        .child(render_page_heading(theme, texts::PAGE_LOOK_TITLE))
        .child(render_setting_section(
            theme,
            texts::SETTING_APPEARANCE,
            options,
        ))
        .into_any_element()
}

const fn appearance_key(mode: AppearanceMode) -> &'static str {
    match mode {
        AppearanceMode::System => "system",
        AppearanceMode::Light => "light",
        AppearanceMode::Dark => "dark",
    }
}

const fn appearance_debug_id(mode: AppearanceMode) -> &'static str {
    match mode {
        AppearanceMode::System => "settings-appearance-system",
        AppearanceMode::Light => "settings-appearance-light",
        AppearanceMode::Dark => "settings-appearance-dark",
    }
}
