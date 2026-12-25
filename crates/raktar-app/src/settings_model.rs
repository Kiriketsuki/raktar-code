//! Pure settings screen model of spec 15 B213 to B218 and B39 to B40.

use crate::preferences::{
    AppearanceMode, ClockFormat, DevicePreferences, DeviceSetting, InterfaceLanguage,
    PreferenceWriteOutcome, SendShortcut,
};
use crate::settings_texts as texts;
use crate::theme::{
    SETTINGS_MARGIN, SETTINGS_MAX_HEIGHT, SETTINGS_MAX_WIDTH, SETTINGS_MODAL_MIN_WIDTH,
    SETTINGS_NARROW_WIDTH, SETTINGS_NAV_STRIP_WIDTH, SETTINGS_NAV_WIDTH, SETTINGS_WIDE_MARGIN,
    SETTINGS_WIDE_MARGIN_WIDTH, TOP_BAR_HEIGHT,
};

pub const APPEARANCE_MODES: [AppearanceMode; 3] = [
    AppearanceMode::System,
    AppearanceMode::Light,
    AppearanceMode::Dark,
];
pub const INTERFACE_LANGUAGES: [InterfaceLanguage; 2] =
    [InterfaceLanguage::SystemDefault, InterfaceLanguage::English];
pub const CLOCK_FORMATS: [ClockFormat; 3] = [
    ClockFormat::SystemDefault,
    ClockFormat::TwelveHour,
    ClockFormat::TwentyFourHour,
];
pub const SEND_SHORTCUTS: [SendShortcut; 3] = [
    SendShortcut::Enter,
    SendShortcut::PrimaryModifierEnterMultiline,
    SendShortcut::PrimaryModifierEnterAlways,
];

const AVAILABLE_PAGES: [SettingsPageDef; 5] = [
    SettingsPageDef {
        id: SettingsPageId::BasicPreferences,
        group: SettingsGroup::General,
        title: texts::PAGE_BASIC_TITLE,
        icon: texts::PAGE_BASIC_ICON,
    },
    SettingsPageDef {
        id: SettingsPageId::LookSettings,
        group: SettingsGroup::General,
        title: texts::PAGE_LOOK_TITLE,
        icon: texts::PAGE_LOOK_ICON,
    },
    SettingsPageDef {
        id: SettingsPageId::ComposerPreferences,
        group: SettingsGroup::General,
        title: texts::PAGE_COMPOSER_TITLE,
        icon: texts::PAGE_COMPOSER_ICON,
    },
    SettingsPageDef {
        id: SettingsPageId::KeyboardBindings,
        group: SettingsGroup::General,
        title: texts::PAGE_KEYBOARD_TITLE,
        icon: texts::PAGE_KEYBOARD_ICON,
    },
    SettingsPageDef {
        id: SettingsPageId::Providers,
        group: SettingsGroup::Agents,
        title: texts::PAGE_PROVIDERS_TITLE,
        icon: texts::PAGE_PROVIDERS_ICON,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsGroup {
    General,
    Agents,
}

impl SettingsGroup {
    pub const ALL: [Self; 2] = [Self::General, Self::Agents];

    pub const fn title(self) -> &'static str {
        match self {
            Self::General => texts::GROUP_GENERAL_LABEL,
            Self::Agents => texts::GROUP_AGENTS_LABEL,
        }
    }

    pub const fn has_visible_heading(self) -> bool {
        matches!(self, Self::Agents)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SettingsPageId {
    BasicPreferences,
    LookSettings,
    ComposerPreferences,
    KeyboardBindings,
    Providers,
}

impl SettingsPageId {
    pub const fn key(self) -> &'static str {
        match self {
            Self::BasicPreferences => "basic",
            Self::LookSettings => "look",
            Self::ComposerPreferences => "composer",
            Self::KeyboardBindings => "keyboard",
            Self::Providers => "providers",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsPageDef {
    pub id: SettingsPageId,
    pub group: SettingsGroup,
    pub title: &'static str,
    pub icon: &'static str,
}

pub fn available_pages() -> &'static [SettingsPageDef] {
    &AVAILABLE_PAGES
}

pub fn page_def(id: SettingsPageId) -> Option<SettingsPageDef> {
    available_pages().iter().copied().find(|page| page.id == id)
}

pub fn pages_in_group(group: SettingsGroup) -> Vec<SettingsPageDef> {
    available_pages()
        .iter()
        .copied()
        .filter(|page| page.group == group)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SettingsFrame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl SettingsFrame {
    pub fn for_window(window_width: f32, window_height: f32) -> Self {
        let content_height = (window_height - TOP_BAR_HEIGHT).max(0.0);
        if window_width < SETTINGS_MODAL_MIN_WIDTH {
            return Self {
                x: 0.0,
                y: TOP_BAR_HEIGHT,
                width: window_width.max(0.0),
                height: content_height,
            };
        }
        let margin = if window_width >= SETTINGS_WIDE_MARGIN_WIDTH {
            SETTINGS_WIDE_MARGIN
        } else {
            SETTINGS_MARGIN
        };
        let available_width = (window_width - 2.0 * margin).max(0.0);
        let width = available_width.min(SETTINGS_MAX_WIDTH);
        let available_height = (content_height - 2.0 * margin).max(0.0);
        let height = available_height.min(SETTINGS_MAX_HEIGHT);
        Self {
            x: (window_width - width) / 2.0,
            y: TOP_BAR_HEIGHT + (content_height - height) / 2.0,
            width,
            height,
        }
    }
}

pub fn is_narrow_navigation(window_width: f32) -> bool {
    window_width < SETTINGS_NARROW_WIDTH
}

pub fn navigation_width(window_width: f32) -> f32 {
    if is_narrow_navigation(window_width) {
        SETTINGS_NAV_STRIP_WIDTH
    } else {
        SETTINGS_NAV_WIDTH
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsModel {
    open: bool,
    page: SettingsPageId,
}

impl SettingsModel {
    pub const fn new() -> Self {
        Self {
            open: false,
            page: SettingsPageId::BasicPreferences,
        }
    }

    pub fn open(self, entry: Option<SettingsPageId>) -> Self {
        let page = entry
            .filter(|id| page_def(*id).is_some())
            .unwrap_or(SettingsPageId::BasicPreferences);
        Self { open: true, page }
    }

    pub const fn close(self) -> Self {
        Self::new()
    }

    pub fn select(self, page: SettingsPageId) -> Self {
        if page_def(page).is_some() {
            Self { page, ..self }
        } else {
            self
        }
    }

    pub const fn is_open(&self) -> bool {
        self.open
    }

    pub const fn page(&self) -> SettingsPageId {
        self.page
    }
}

impl Default for SettingsModel {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferenceChoice {
    Appearance(AppearanceMode),
    Language(InterfaceLanguage),
    Clock(ClockFormat),
    SendShortcut(SendShortcut),
}

impl PreferenceChoice {
    pub const fn setting(self) -> DeviceSetting {
        match self {
            Self::Appearance(_) => DeviceSetting::AppearanceMode,
            Self::Language(_) => DeviceSetting::InterfaceLanguage,
            Self::Clock(_) => DeviceSetting::ClockFormat,
            Self::SendShortcut(_) => DeviceSetting::SendShortcut,
        }
    }

    pub fn apply(self, preferences: DevicePreferences) -> DevicePreferences {
        match self {
            Self::Appearance(mode) => preferences.with_appearance_mode(mode),
            Self::Language(language) => preferences.with_interface_language(language),
            Self::Clock(format) => preferences.with_clock_format(format),
            Self::SendShortcut(shortcut) => preferences.with_send_shortcut(shortcut),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreferenceResolution {
    pub preferences: DevicePreferences,
    pub show_theme_notice: bool,
}

pub fn resolve_preference_write(
    current: DevicePreferences,
    outcome: PreferenceWriteOutcome,
) -> PreferenceResolution {
    if outcome.succeeded || outcome.has_newer_write {
        return PreferenceResolution {
            preferences: current,
            show_theme_notice: false,
        };
    }
    let file_appearance = outcome.file_preferences.appearance_mode;
    let preferences = if current.appearance_mode == file_appearance {
        current
    } else {
        current.with_appearance_mode(file_appearance)
    };
    let show_theme_notice =
        outcome.changed == DeviceSetting::AppearanceMode || preferences != current;
    PreferenceResolution {
        preferences,
        show_theme_notice,
    }
}

pub const fn setting_name(setting: DeviceSetting) -> &'static str {
    match setting {
        DeviceSetting::AppearanceMode => texts::SETTING_APPEARANCE,
        DeviceSetting::InterfaceLanguage => texts::SETTING_LANGUAGE,
        DeviceSetting::ClockFormat => texts::SETTING_CLOCK,
        DeviceSetting::SendShortcut => texts::SETTING_SEND,
    }
}

pub fn changed_setting_names(preferences: &DevicePreferences) -> Vec<&'static str> {
    preferences
        .changed_settings()
        .into_iter()
        .map(setting_name)
        .collect()
}

pub fn restore_dialog_text(preferences: &DevicePreferences) -> String {
    let names = changed_setting_names(preferences);
    format!("{}\n{}", texts::RESTORE_DIALOG_INTRO, names.join("\n"))
}
