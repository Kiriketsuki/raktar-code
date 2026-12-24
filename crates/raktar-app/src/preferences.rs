use gpui::Global;
use serde::{Deserialize, Serialize};

pub const DEFAULT_APPEARANCE_MODE: AppearanceMode = AppearanceMode::System;
pub const DEFAULT_INTERFACE_LANGUAGE: InterfaceLanguage = InterfaceLanguage::English;
pub const DEFAULT_CLOCK_FORMAT: ClockFormat = ClockFormat::SystemDefault;
pub const DEFAULT_SEND_SHORTCUT: SendShortcut = SendShortcut::Enter;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppearanceMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum InterfaceLanguage {
    #[default]
    #[serde(rename = "system")]
    SystemDefault,
    #[serde(rename = "en")]
    English,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ClockFormat {
    #[default]
    #[serde(rename = "system")]
    SystemDefault,
    #[serde(rename = "12_hour")]
    TwelveHour,
    #[serde(rename = "24_hour")]
    TwentyFourHour,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendShortcut {
    #[default]
    Enter,
    PrimaryModifierEnterMultiline,
    PrimaryModifierEnterAlways,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceSetting {
    AppearanceMode,
    InterfaceLanguage,
    ClockFormat,
    SendShortcut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreferenceWriteOutcome {
    pub changed: DeviceSetting,
    pub preferences: DevicePreferences,
    pub file_preferences: DevicePreferences,
    pub has_newer_write: bool,
    pub succeeded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DevicePreferences {
    pub appearance_mode: AppearanceMode,
    pub interface_language: InterfaceLanguage,
    pub clock_format: ClockFormat,
    pub send_shortcut: SendShortcut,
}

impl Default for DevicePreferences {
    fn default() -> Self {
        Self::defaults()
    }
}

impl Global for DevicePreferences {}

impl DevicePreferences {
    pub const fn defaults() -> Self {
        Self {
            appearance_mode: DEFAULT_APPEARANCE_MODE,
            interface_language: DEFAULT_INTERFACE_LANGUAGE,
            clock_format: DEFAULT_CLOCK_FORMAT,
            send_shortcut: DEFAULT_SEND_SHORTCUT,
        }
    }

    pub fn with_appearance_mode(mut self, mode: AppearanceMode) -> Self {
        self.appearance_mode = mode;
        self
    }

    pub fn with_interface_language(mut self, language: InterfaceLanguage) -> Self {
        self.interface_language = language;
        self
    }

    pub fn with_clock_format(mut self, format: ClockFormat) -> Self {
        self.clock_format = format;
        self
    }

    pub fn with_send_shortcut(mut self, shortcut: SendShortcut) -> Self {
        self.send_shortcut = shortcut;
        self
    }

    pub fn changed_settings(&self) -> Vec<DeviceSetting> {
        let defaults = Self::defaults();
        let mut changed = Vec::new();
        if self.appearance_mode != defaults.appearance_mode {
            changed.push(DeviceSetting::AppearanceMode);
        }
        if self.interface_language != defaults.interface_language {
            changed.push(DeviceSetting::InterfaceLanguage);
        }
        if self.clock_format != defaults.clock_format {
            changed.push(DeviceSetting::ClockFormat);
        }
        if self.send_shortcut != defaults.send_shortcut {
            changed.push(DeviceSetting::SendShortcut);
        }
        changed
    }

    pub fn can_restore_defaults(&self) -> bool {
        !self.changed_settings().is_empty()
    }

    pub const fn restore_defaults(self) -> Self {
        Self::defaults()
    }
}
