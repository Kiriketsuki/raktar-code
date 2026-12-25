//! Basic preferences page of spec 15 B14 to B19 and B39 to B40.

use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Role, Window, div, px, rgb};

use crate::control_look::{ControlLook, apply_control_look, window_focus_origin};
use crate::preferences::{ClockFormat, DevicePreferences, InterfaceLanguage};
use crate::settings_controls::{render_page_heading, render_radio_option, render_setting_section};
use crate::settings_model::{CLOCK_FORMATS, INTERFACE_LANGUAGES, PreferenceChoice, SettingsPageId};
use crate::settings_screen::SettingsScreen;
use crate::settings_search_model::SettingEntry;
use crate::settings_texts as texts;
use crate::shared_texts::DISABLED_DESCRIPTION;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, SETTINGS_CONTENT_PADDING, TEXT_SIZE_BODY,
    Theme,
};

pub const ROW_LANGUAGE_ID: &str = "settings-row-language";
pub const ROW_CLOCK_ID: &str = "settings-row-clock";

const LANGUAGE_ENTRY: SettingEntry = SettingEntry {
    row_id: ROW_LANGUAGE_ID,
    name: texts::SETTING_LANGUAGE,
    description: texts::SETTING_LANGUAGE_DESCRIPTION,
};
const CLOCK_ENTRY: SettingEntry = SettingEntry {
    row_id: ROW_CLOCK_ID,
    name: texts::SETTING_CLOCK,
    description: texts::SETTING_CLOCK_DESCRIPTION,
};

pub const SEARCH_ENTRIES: &[SettingEntry] = &[LANGUAGE_ENTRY, CLOCK_ENTRY];

pub(crate) fn render(
    screen: &SettingsScreen,
    theme: &Theme,
    preferences: &DevicePreferences,
    window: &Window,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let origin = window_focus_origin(window, cx);
    let mut column = div()
        .id("settings-page-basic")
        .debug_selector(|| "settings-page-basic".to_string())
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .overflow_y_scroll()
        .track_scroll(&screen.page_scroll)
        .gap(px(SETTINGS_CONTENT_PADDING))
        .p(px(SETTINGS_CONTENT_PADDING))
        .child(render_page_heading(theme, texts::PAGE_BASIC_TITLE))
        .child(render_language_section(
            screen,
            theme,
            preferences,
            origin,
            cx,
        ))
        .child(render_clock_section(screen, theme, preferences, origin, cx));
    if preferences.can_restore_defaults() {
        column = column.child(render_restore_control(screen, theme, true, origin, cx));
    }
    column.into_any_element()
}

fn render_language_section(
    screen: &SettingsScreen,
    theme: &Theme,
    preferences: &DevicePreferences,
    origin: crate::control_look_rule::FocusOrigin,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let mut options = Vec::new();
    for (language, focus) in INTERFACE_LANGUAGES
        .iter()
        .copied()
        .zip(screen.language_focus.iter())
    {
        let click = cx.listener(
            move |this: &mut SettingsScreen, _: &ClickEvent, _window, cx| {
                this.change_preference(PreferenceChoice::Language(language), cx);
            },
        );
        options.push(render_radio_option(
            theme,
            format!("settings-language-{}", language_key(language)),
            texts::language_label(language).to_string(),
            preferences.interface_language == language,
            focus,
            origin,
            click,
        ));
    }
    render_setting_section(
        theme,
        SettingsPageId::BasicPreferences,
        LANGUAGE_ENTRY,
        &screen.page_scroll,
        &screen.page_bar,
        &screen.pending_scroll,
        options,
    )
}

fn render_clock_section(
    screen: &SettingsScreen,
    theme: &Theme,
    preferences: &DevicePreferences,
    origin: crate::control_look_rule::FocusOrigin,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let mut options = Vec::new();
    for (format, focus) in CLOCK_FORMATS.iter().copied().zip(screen.clock_focus.iter()) {
        let click = cx.listener(
            move |this: &mut SettingsScreen, _: &ClickEvent, _window, cx| {
                this.change_preference(PreferenceChoice::Clock(format), cx);
            },
        );
        options.push(render_radio_option(
            theme,
            format!("settings-clock-{}", clock_key(format)),
            texts::clock_format_label(format).to_string(),
            preferences.clock_format == format,
            focus,
            origin,
            click,
        ));
    }
    render_setting_section(
        theme,
        SettingsPageId::BasicPreferences,
        CLOCK_ENTRY,
        &screen.page_scroll,
        &screen.page_bar,
        &screen.pending_scroll,
        options,
    )
}

fn render_restore_control(
    screen: &SettingsScreen,
    theme: &Theme,
    enabled: bool,
    origin: crate::control_look_rule::FocusOrigin,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let mut element = div()
        .id("settings-restore-defaults")
        .debug_selector(|| "settings-restore-defaults".to_string())
        .role(Role::Button)
        .aria_label(texts::RESTORE_BUTTON_LABEL)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(CONTENT_GAP))
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .child(texts::RESTORE_BUTTON_LABEL);
    let focus = if enabled {
        let click = cx.listener(|this: &mut SettingsScreen, _: &ClickEvent, window, cx| {
            this.request_restore(window, cx);
        });
        element = element.on_click(click);
        Some(&screen.restore_focus)
    } else {
        element = element.aria_description(DISABLED_DESCRIPTION);
        None
    };
    apply_control_look(
        element,
        focus,
        ControlLook::button(theme.palette, origin, enabled),
    )
    .into_any_element()
}

const fn language_key(language: InterfaceLanguage) -> &'static str {
    match language {
        InterfaceLanguage::SystemDefault => "system",
        InterfaceLanguage::English => "en",
    }
}

const fn clock_key(format: ClockFormat) -> &'static str {
    match format {
        ClockFormat::SystemDefault => "system",
        ClockFormat::TwelveHour => "12",
        ClockFormat::TwentyFourHour => "24",
    }
}
