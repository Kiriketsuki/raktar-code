//! User-facing text of the settings screen and its pages.

use crate::preferences::{AppearanceMode, ClockFormat, InterfaceLanguage, SendShortcut};
use crate::shortcuts::Platform;

pub const SCREEN_TITLE: &str = "Settings";
pub const CLOSE_LABEL: &str = "Close";
pub const CLOSE_ARIA_LABEL: &str = "Close settings";
pub const GROUP_GENERAL_LABEL: &str = "General";
pub const GROUP_AGENTS_LABEL: &str = "Agents";
pub const PAGE_BASIC_TITLE: &str = "Basic preferences";
pub const PAGE_LOOK_TITLE: &str = "Look settings";
pub const PAGE_COMPOSER_TITLE: &str = "Composer preferences";
pub const PAGE_KEYBOARD_TITLE: &str = "Keyboard bindings";
pub const PAGE_PROVIDERS_TITLE: &str = "Providers";
pub const PAGE_BASIC_ICON: &str = "≡";
pub const PAGE_LOOK_ICON: &str = "◐";
pub const PAGE_COMPOSER_ICON: &str = "↵";
pub const PAGE_KEYBOARD_ICON: &str = "⌘";
pub const PAGE_PROVIDERS_ICON: &str = "⚙";
pub const SETTING_LANGUAGE: &str = "Interface language";
pub const SETTING_CLOCK: &str = "Clock format";
pub const SETTING_APPEARANCE: &str = "Appearance mode";
pub const SETTING_SEND: &str = "Send shortcut";
pub const SETTING_LANGUAGE_DESCRIPTION: &str = "Choose the language of the app.";
pub const SETTING_CLOCK_DESCRIPTION: &str = "Choose how times of day show in the timeline.";
pub const SETTING_APPEARANCE_DESCRIPTION: &str = "Choose the light, dark, or system palette.";
pub const SETTING_SEND_DESCRIPTION: &str = "Choose which key sends a message from the composer.";
pub const APPEARANCE_SYSTEM: &str = "System";
pub const APPEARANCE_LIGHT: &str = "Light";
pub const APPEARANCE_DARK: &str = "Dark";
pub const LANGUAGE_SYSTEM: &str = "System default";
pub const LANGUAGE_ENGLISH: &str = "English";
pub const CLOCK_SYSTEM: &str = "System default";
pub const CLOCK_12_HOUR: &str = "12 hour";
pub const CLOCK_24_HOUR: &str = "24 hour";
pub const SEND_ENTER: &str = "Enter";
pub const SEND_MULTILINE_SUFFIX: &str = "+Enter for multiline prompts";
pub const SEND_ALWAYS_SUFFIX: &str = "+Enter always";
pub const RESTORE_BUTTON_LABEL: &str = "Restore device defaults";
pub const RESTORE_DIALOG_TITLE: &str = "Restore device defaults";
pub const RESTORE_DIALOG_INTRO: &str = "These settings return to their defaults:";
pub const RESTORE_CONFIRM_LABEL: &str = "Restore defaults";
pub const THEME_NOTICE_ID: &str = "settings-theme-not-saved";
pub const THEME_NOT_SAVED_NOTICE: &str = "The theme selection was not saved.";
pub const SELECTED_MARK: &str = "●";
pub const UNSELECTED_MARK: &str = "○";

pub const fn appearance_label(mode: AppearanceMode) -> &'static str {
    match mode {
        AppearanceMode::System => APPEARANCE_SYSTEM,
        AppearanceMode::Light => APPEARANCE_LIGHT,
        AppearanceMode::Dark => APPEARANCE_DARK,
    }
}

pub const fn language_label(language: InterfaceLanguage) -> &'static str {
    match language {
        InterfaceLanguage::SystemDefault => LANGUAGE_SYSTEM,
        InterfaceLanguage::English => LANGUAGE_ENGLISH,
    }
}

pub const fn clock_format_label(format: ClockFormat) -> &'static str {
    match format {
        ClockFormat::SystemDefault => CLOCK_SYSTEM,
        ClockFormat::TwelveHour => CLOCK_12_HOUR,
        ClockFormat::TwentyFourHour => CLOCK_24_HOUR,
    }
}

pub fn send_shortcut_label(shortcut: SendShortcut, platform: Platform) -> String {
    match shortcut {
        SendShortcut::Enter => SEND_ENTER.to_string(),
        SendShortcut::PrimaryModifierEnterMultiline => {
            format!("{}{SEND_MULTILINE_SUFFIX}", primary_label(platform))
        }
        SendShortcut::PrimaryModifierEnterAlways => {
            format!("{}{SEND_ALWAYS_SUFFIX}", primary_label(platform))
        }
    }
}

fn primary_label(platform: Platform) -> &'static str {
    match platform {
        Platform::MacOs => crate::shortcuts::PRIMARY_MODIFIER_MACOS_LABEL,
        Platform::Other => crate::shortcuts::PRIMARY_MODIFIER_OTHER_LABEL,
    }
}
