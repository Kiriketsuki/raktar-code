use raktar_app::preferences::{
    AppearanceMode, ClockFormat, DevicePreferences, DeviceSetting, InterfaceLanguage,
    PreferenceWriteOutcome, SendShortcut,
};
use raktar_app::settings_model::{
    APPEARANCE_MODES, CLOCK_FORMATS, INTERFACE_LANGUAGES, PreferenceChoice, SEND_SHORTCUTS,
    SettingsFrame, SettingsGroup, SettingsModel, SettingsPageId, available_pages,
    changed_setting_names, is_narrow_navigation, navigation_width, page_def, pages_in_group,
    resolve_preference_write, restore_dialog_text, setting_name,
};
use raktar_app::settings_texts as texts;
use raktar_app::shortcuts::Platform;

fn near(first: f32, second: f32) -> bool {
    (first - second).abs() < 0.01
}

fn outcome(
    changed: DeviceSetting,
    preferences: DevicePreferences,
    file_preferences: DevicePreferences,
    has_newer_write: bool,
    succeeded: bool,
) -> PreferenceWriteOutcome {
    PreferenceWriteOutcome {
        changed,
        preferences,
        file_preferences,
        has_newer_write,
        succeeded,
    }
}

#[test]
fn b213_b214_a63_frame_geometry_matches_window_cases_and_edges() {
    let big = SettingsFrame::for_window(1600.0, 1200.0);
    assert!(near(big.width, 1280.0) && near(big.height, 960.0));
    assert!(near(big.x, 160.0) && near(big.y, 36.0 + 102.0));
    let normal = SettingsFrame::for_window(1100.0, 780.0);
    assert!(near(normal.x, 40.0) && near(normal.x + normal.width, 1060.0));
    let narrower = SettingsFrame::for_window(1000.0, 780.0);
    assert!(near(narrower.x, 24.0) && near(1000.0 - (narrower.x + narrower.width), 24.0));
    assert!(near(SettingsFrame::for_window(1024.0, 780.0).x, 40.0));
    assert!(near(SettingsFrame::for_window(1023.0, 780.0).x, 24.0));
    assert!(near(SettingsFrame::for_window(768.0, 780.0).width, 720.0));
    assert!(near(SettingsFrame::for_window(767.0, 780.0).width, 719.0));
    assert!(near(SettingsFrame::for_window(640.0, 780.0).x, 24.0));
    let filled = SettingsFrame::for_window(639.0, 780.0);
    assert!(near(filled.x, 0.0) && near(filled.y, 36.0));
    assert!(near(filled.width, 639.0) && near(filled.height, 744.0));
}

#[test]
fn b218_a65_navigation_width_is_240_wide_and_56_narrow() {
    assert!(near(navigation_width(768.0), 240.0));
    assert!(near(navigation_width(1100.0), 240.0));
    assert!(near(navigation_width(767.0), 56.0));
    assert!(near(navigation_width(639.0), 56.0));
    assert!(!is_narrow_navigation(768.0));
    assert!(is_narrow_navigation(767.0));
}

#[test]
fn b3_b4_b217_navigation_order_groups_and_available_pages() {
    let pages = available_pages();
    let ids: Vec<SettingsPageId> = pages.iter().map(|page| page.id).collect();
    assert_eq!(
        ids,
        vec![
            SettingsPageId::BasicPreferences,
            SettingsPageId::LookSettings,
            SettingsPageId::ComposerPreferences,
        ]
    );
    assert!(
        pages
            .iter()
            .all(|page| page.group == SettingsGroup::General)
    );
    assert!(
        pages
            .iter()
            .all(|page| !page.title.is_empty() && !page.icon.is_empty())
    );
    assert_eq!(SettingsGroup::General.title(), texts::GROUP_GENERAL_LABEL);
    assert_eq!(SettingsGroup::Agents.title(), texts::GROUP_AGENTS_LABEL);
    assert!(!SettingsGroup::General.has_visible_heading());
    assert!(SettingsGroup::Agents.has_visible_heading());
    assert!(pages_in_group(SettingsGroup::Agents).is_empty());
    assert_eq!(
        page_def(SettingsPageId::LookSettings),
        pages.get(1).copied()
    );
    assert!(page_def(SettingsPageId::Providers).is_none());
    assert!(page_def(SettingsPageId::KeyboardBindings).is_none());
}

#[test]
fn b216_a65_settings_model_opens_on_basic_and_resets_each_time() {
    let closed = SettingsModel::new();
    assert!(!closed.is_open());
    let opened = closed.open(None);
    assert!(opened.is_open());
    assert_eq!(opened.page(), SettingsPageId::BasicPreferences);
    let look = opened.select(SettingsPageId::LookSettings);
    assert_eq!(look.page(), SettingsPageId::LookSettings);
    let closed = look.close();
    assert!(!closed.is_open());
    let reopened = closed.open(None);
    assert_eq!(reopened.page(), SettingsPageId::BasicPreferences);
    let providers = closed.open(Some(SettingsPageId::Providers));
    assert_eq!(providers.page(), SettingsPageId::BasicPreferences);
    let look = closed.open(Some(SettingsPageId::LookSettings));
    assert_eq!(look.page(), SettingsPageId::LookSettings);
    let unknown = closed.select(SettingsPageId::KeyboardBindings);
    assert_eq!(unknown.page(), SettingsPageId::BasicPreferences);
}

#[test]
fn b14_b15_b17_b18_b20_b21_preference_option_values_and_defaults() {
    assert_eq!(
        APPEARANCE_MODES,
        [
            AppearanceMode::System,
            AppearanceMode::Light,
            AppearanceMode::Dark
        ]
    );
    assert_eq!(
        INTERFACE_LANGUAGES,
        [InterfaceLanguage::SystemDefault, InterfaceLanguage::English]
    );
    assert_eq!(
        CLOCK_FORMATS,
        [
            ClockFormat::SystemDefault,
            ClockFormat::TwelveHour,
            ClockFormat::TwentyFourHour
        ]
    );
    assert_eq!(
        SEND_SHORTCUTS,
        [
            SendShortcut::Enter,
            SendShortcut::PrimaryModifierEnterMultiline,
            SendShortcut::PrimaryModifierEnterAlways
        ]
    );
    let defaults = DevicePreferences::defaults();
    assert_eq!(defaults.appearance_mode, AppearanceMode::System);
    assert_eq!(defaults.interface_language, InterfaceLanguage::English);
    assert_eq!(defaults.clock_format, ClockFormat::SystemDefault);
    assert_eq!(defaults.send_shortcut, SendShortcut::Enter);
}

#[test]
fn b26_b27_b28_a10_preference_choices_apply_at_once_and_keep_the_input() {
    let start = DevicePreferences::defaults();
    let looks = PreferenceChoice::Appearance(AppearanceMode::Dark).apply(start);
    assert_eq!(looks.appearance_mode, AppearanceMode::Dark);
    assert_eq!(start, DevicePreferences::defaults());
    let language = PreferenceChoice::Language(InterfaceLanguage::SystemDefault).apply(start);
    assert_eq!(
        language.interface_language,
        InterfaceLanguage::SystemDefault
    );
    let clock = PreferenceChoice::Clock(ClockFormat::TwentyFourHour).apply(start);
    assert_eq!(clock.clock_format, ClockFormat::TwentyFourHour);
    let send =
        PreferenceChoice::SendShortcut(SendShortcut::PrimaryModifierEnterAlways).apply(start);
    assert_eq!(send.send_shortcut, SendShortcut::PrimaryModifierEnterAlways);
    assert_eq!(
        PreferenceChoice::Appearance(AppearanceMode::Light).setting(),
        DeviceSetting::AppearanceMode
    );
    assert_eq!(
        PreferenceChoice::Language(InterfaceLanguage::English).setting(),
        DeviceSetting::InterfaceLanguage
    );
    assert_eq!(
        PreferenceChoice::Clock(ClockFormat::TwelveHour).setting(),
        DeviceSetting::ClockFormat
    );
    assert_eq!(
        PreferenceChoice::SendShortcut(SendShortcut::Enter).setting(),
        DeviceSetting::SendShortcut
    );
}

#[test]
fn e1_e2_preference_write_failure_has_per_setting_results() {
    let file = DevicePreferences::defaults();
    let attempt = DevicePreferences::defaults().with_appearance_mode(AppearanceMode::Dark);
    let result = resolve_preference_write(
        attempt,
        outcome(DeviceSetting::AppearanceMode, attempt, file, false, false),
    );
    assert!(result.show_theme_notice);
    assert_eq!(result.preferences.appearance_mode, AppearanceMode::System);
    let language =
        DevicePreferences::defaults().with_interface_language(InterfaceLanguage::SystemDefault);
    let result = resolve_preference_write(
        language,
        outcome(
            DeviceSetting::InterfaceLanguage,
            language,
            file,
            false,
            false,
        ),
    );
    assert!(!result.show_theme_notice);
    assert_eq!(result.preferences, language);
    let result = resolve_preference_write(
        attempt,
        outcome(DeviceSetting::AppearanceMode, attempt, attempt, false, true),
    );
    assert!(!result.show_theme_notice);
    assert_eq!(result.preferences, attempt);
}

#[test]
fn s2_last_failed_write_returns_the_appearance_of_the_file_only_at_the_end() {
    let file = DevicePreferences::defaults();
    let light = file.with_appearance_mode(AppearanceMode::Light);
    let dark = file.with_appearance_mode(AppearanceMode::Dark);
    let mut current = dark;
    let first = resolve_preference_write(
        current,
        outcome(DeviceSetting::AppearanceMode, light, file, true, false),
    );
    assert!(!first.show_theme_notice && first.preferences == current);
    current = first.preferences;
    let last = resolve_preference_write(
        current,
        outcome(DeviceSetting::AppearanceMode, dark, file, false, false),
    );
    assert!(last.show_theme_notice);
    assert_eq!(last.preferences.appearance_mode, AppearanceMode::System);
    assert_eq!(current.appearance_mode, AppearanceMode::Dark);
}

#[test]
fn s2_newer_good_write_keeps_the_new_appearance_and_old_failure_is_ignored() {
    let file = DevicePreferences::defaults();
    let dark = file
        .with_appearance_mode(AppearanceMode::Dark)
        .with_clock_format(ClockFormat::TwentyFourHour);
    let first = resolve_preference_write(
        dark,
        outcome(DeviceSetting::AppearanceMode, dark, file, true, false),
    );
    assert!(!first.show_theme_notice && first.preferences == dark);
    let last = resolve_preference_write(
        first.preferences,
        outcome(DeviceSetting::ClockFormat, dark, dark, false, true),
    );
    assert!(!last.show_theme_notice && last.preferences == dark);
}

#[test]
fn s2_good_first_write_then_failed_second_write_returns_to_the_saved_value() {
    let file = DevicePreferences::defaults();
    let light = file.with_appearance_mode(AppearanceMode::Light);
    let dark = file.with_appearance_mode(AppearanceMode::Dark);
    let first = resolve_preference_write(
        dark,
        outcome(DeviceSetting::AppearanceMode, light, light, false, true),
    );
    assert!(!first.show_theme_notice && first.preferences == dark);
    let last = resolve_preference_write(
        first.preferences,
        outcome(DeviceSetting::AppearanceMode, dark, light, false, false),
    );
    assert!(last.show_theme_notice);
    assert_eq!(last.preferences.appearance_mode, AppearanceMode::Light);
}

#[test]
fn b39_b40_changed_names_and_restore_dialog_text_list_only_changed_settings() {
    let defaults = DevicePreferences::defaults();
    assert!(changed_setting_names(&defaults).is_empty());
    let changed = defaults
        .with_appearance_mode(AppearanceMode::Light)
        .with_clock_format(ClockFormat::TwelveHour);
    let names = changed_setting_names(&changed);
    assert_eq!(names, vec![texts::SETTING_APPEARANCE, texts::SETTING_CLOCK]);
    let dialog = restore_dialog_text(&changed);
    assert!(dialog.contains(texts::SETTING_APPEARANCE));
    assert!(dialog.contains(texts::SETTING_CLOCK));
    assert!(!dialog.contains(texts::SETTING_LANGUAGE));
    assert_eq!(
        setting_name(DeviceSetting::SendShortcut),
        texts::SETTING_SEND
    );
    assert_eq!(changed.restore_defaults(), defaults);
}

#[test]
fn b34_send_shortcut_labels_use_the_platform_primary_modifier_name() {
    assert_eq!(
        texts::send_shortcut_label(SendShortcut::Enter, Platform::Other),
        "Enter"
    );
    assert_eq!(
        texts::send_shortcut_label(SendShortcut::PrimaryModifierEnterMultiline, Platform::MacOs),
        "Command+Enter for multiline prompts"
    );
    assert_eq!(
        texts::send_shortcut_label(SendShortcut::PrimaryModifierEnterAlways, Platform::Other),
        "Control+Enter always"
    );
}
