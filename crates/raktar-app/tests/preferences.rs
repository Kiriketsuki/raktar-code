use raktar_app::preferences::{
    AppearanceMode, ClockFormat, DevicePreferences, DeviceSetting, InterfaceLanguage, SendShortcut,
};

#[test]
fn preference_defaults_match_the_spec() {
    let defaults = DevicePreferences::defaults();
    assert_eq!(defaults, DevicePreferences::default());
    assert_eq!(defaults.appearance_mode, AppearanceMode::System);
    assert_eq!(defaults.interface_language, InterfaceLanguage::English);
    assert_eq!(defaults.clock_format, ClockFormat::SystemDefault);
    assert_eq!(defaults.send_shortcut, SendShortcut::Enter);
    assert!(!defaults.can_restore_defaults());
    assert!(defaults.changed_settings().is_empty());
}

#[test]
fn preference_changes_return_new_values_and_leave_the_input_alone() {
    let original = DevicePreferences::defaults();
    let next = original
        .with_appearance_mode(AppearanceMode::Dark)
        .with_interface_language(InterfaceLanguage::English)
        .with_clock_format(ClockFormat::TwentyFourHour)
        .with_send_shortcut(SendShortcut::PrimaryModifierEnterAlways);
    assert_eq!(original, DevicePreferences::defaults());
    assert_eq!(next.appearance_mode, AppearanceMode::Dark);
    assert_eq!(next.clock_format, ClockFormat::TwentyFourHour);
    assert_eq!(next.send_shortcut, SendShortcut::PrimaryModifierEnterAlways);
}

#[test]
fn changed_settings_list_only_the_changed_preferences_in_a_fixed_order() {
    let preferences = DevicePreferences::defaults()
        .with_send_shortcut(SendShortcut::PrimaryModifierEnterMultiline)
        .with_appearance_mode(AppearanceMode::Light)
        .with_clock_format(ClockFormat::TwelveHour);
    assert!(preferences.can_restore_defaults());
    assert_eq!(
        preferences.changed_settings(),
        vec![
            DeviceSetting::AppearanceMode,
            DeviceSetting::ClockFormat,
            DeviceSetting::SendShortcut,
        ]
    );
}

#[test]
fn restore_defaults_returns_the_default_record_and_lists_every_change() {
    let changed = DevicePreferences::defaults()
        .with_appearance_mode(AppearanceMode::Light)
        .with_interface_language(InterfaceLanguage::SystemDefault)
        .with_clock_format(ClockFormat::TwelveHour)
        .with_send_shortcut(SendShortcut::PrimaryModifierEnterMultiline);
    assert_eq!(
        changed.changed_settings(),
        vec![
            DeviceSetting::AppearanceMode,
            DeviceSetting::InterfaceLanguage,
            DeviceSetting::ClockFormat,
            DeviceSetting::SendShortcut,
        ]
    );
    let restored = changed.restore_defaults();
    assert_eq!(restored, DevicePreferences::defaults());
    assert!(changed.can_restore_defaults());
    assert!(!restored.can_restore_defaults());
}

#[test]
fn every_preference_value_round_trips_through_json() {
    let records = [
        DevicePreferences::defaults(),
        DevicePreferences::defaults()
            .with_appearance_mode(AppearanceMode::Light)
            .with_interface_language(InterfaceLanguage::SystemDefault)
            .with_clock_format(ClockFormat::TwelveHour)
            .with_send_shortcut(SendShortcut::PrimaryModifierEnterMultiline),
        DevicePreferences::defaults()
            .with_appearance_mode(AppearanceMode::Dark)
            .with_clock_format(ClockFormat::TwentyFourHour)
            .with_send_shortcut(SendShortcut::PrimaryModifierEnterAlways),
    ];
    for record in records {
        let json = serde_json::to_string(&record);
        assert!(json.is_ok());
        let Ok(text) = json else {
            continue;
        };
        let decoded = serde_json::from_str::<DevicePreferences>(&text);
        assert_eq!(decoded.expect("decode preferences"), record);
    }
}
