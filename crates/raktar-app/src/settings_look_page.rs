//! Look settings page of spec 15 B9 to B13.

use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Window, div, px};

use crate::control_look::window_focus_origin;
use crate::preferences::{AppearanceMode, DevicePreferences};
use crate::settings_controls::{render_page_heading, render_radio_option, render_setting_section};
use crate::settings_model::{APPEARANCE_MODES, PreferenceChoice, SettingsPageId};
use crate::settings_screen::SettingsScreen;
use crate::settings_search_model::SettingEntry;
use crate::settings_texts as texts;
use crate::theme::{SETTINGS_CONTENT_PADDING, Theme};

pub const ROW_APPEARANCE_ID: &str = "settings-row-appearance";

const APPEARANCE_ENTRY: SettingEntry = SettingEntry {
    row_id: ROW_APPEARANCE_ID,
    name: texts::SETTING_APPEARANCE,
    description: texts::SETTING_APPEARANCE_DESCRIPTION,
};

pub const SEARCH_ENTRIES: &[SettingEntry] = &[APPEARANCE_ENTRY];

pub(crate) fn render(
    screen: &SettingsScreen,
    theme: &Theme,
    preferences: &DevicePreferences,
    window: &Window,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let options = render_options(screen, theme, preferences, window, cx);
    div()
        .id("settings-page-look")
        .debug_selector(|| "settings-page-look".to_string())
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .overflow_y_scroll()
        .track_scroll(&screen.page_scroll)
        .gap(px(SETTINGS_CONTENT_PADDING))
        .p(px(SETTINGS_CONTENT_PADDING))
        .child(render_page_heading(theme, texts::PAGE_LOOK_TITLE))
        .child(render_setting_section(
            theme,
            SettingsPageId::LookSettings,
            APPEARANCE_ENTRY,
            &screen.page_scroll,
            &screen.page_bar,
            &screen.pending_scroll,
            options,
        ))
        .into_any_element()
}

fn render_options(
    screen: &SettingsScreen,
    theme: &Theme,
    preferences: &DevicePreferences,
    window: &Window,
    cx: &mut Context<SettingsScreen>,
) -> Vec<AnyElement> {
    let origin = window_focus_origin(window, cx);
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
            texts::appearance_label(mode).to_string(),
            preferences.appearance_mode == mode,
            focus,
            origin,
            click,
        ));
    }
    options
}

const fn appearance_key(mode: AppearanceMode) -> &'static str {
    match mode {
        AppearanceMode::System => "system",
        AppearanceMode::Light => "light",
        AppearanceMode::Dark => "dark",
    }
}
