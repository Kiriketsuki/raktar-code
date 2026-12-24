use super::*;
use crate::environment_bindings::KeyboardBindingRule;

const FOCUS_PLACES: [StopFocusPlace; 5] = [
    StopFocusPlace::TextField,
    StopFocusPlace::EmptyComposer,
    StopFocusPlace::ComposerWithText,
    StopFocusPlace::WorkPanel,
    StopFocusPlace::Other,
];

#[derive(Clone, Copy)]
struct Flags {
    repeat: bool,
    composition_open: bool,
    open_parts_free: bool,
    settings_screen_open: bool,
    work_can_stop: bool,
    connected: bool,
}

fn event(key: &str, modifiers: StopModifiers, focus: StopFocusPlace, flags: Flags) -> StopKeyEvent {
    StopKeyEvent {
        key: key.to_string(),
        modifiers,
        repeat: flags.repeat,
        composition_open: flags.composition_open,
        open_parts_free: flags.open_parts_free,
        focus,
        settings_screen_open: flags.settings_screen_open,
        work_can_stop: flags.work_can_stop,
        connected: flags.connected,
    }
}

fn expected(focus: StopFocusPlace, flags: Flags) -> StopShortcutDecision {
    let focus_ok = matches!(focus, StopFocusPlace::EmptyComposer | StopFocusPlace::Other);
    let allowed = !flags.repeat
        && flags.open_parts_free
        && !flags.settings_screen_open
        && !flags.composition_open
        && flags.work_can_stop
        && flags.connected
        && focus_ok;
    if allowed {
        StopShortcutDecision::Stop
    } else {
        StopShortcutDecision::Ignore
    }
}

#[test]
fn a18_b31_b32_b33_b48_e11_e12_table_covers_default_escape_and_another_chord() {
    let bindings = KeyboardBindings {
        effective: vec![KeyboardBindingRule {
            action: STOP_WORK_ACTION.to_string(),
            chord: "primary+shift+s".to_string(),
            condition: None,
        }],
        problems: Vec::new(),
    };
    let custom = stop_work_chords(Some(&bindings));
    assert_eq!(custom.len(), 1);
    assert!(custom[0].primary && custom[0].shift && custom[0].key == "s");
    let default = stop_work_chords(None);
    assert_eq!(default.len(), 1);
    assert_eq!(default[0].key, "escape");
    for repeat in [false, true] {
        for composition_open in [false, true] {
            for open_parts_free in [false, true] {
                for settings_screen_open in [false, true] {
                    for work_can_stop in [false, true] {
                        for connected in [false, true] {
                            let flags = Flags {
                                repeat,
                                composition_open,
                                open_parts_free,
                                settings_screen_open,
                                work_can_stop,
                                connected,
                            };
                            assert_table_row(&default, &custom, flags);
                        }
                    }
                }
            }
        }
    }
}

fn assert_table_row(default: &[Chord], custom: &[Chord], flags: Flags) {
    for focus in FOCUS_PLACES {
        let want = expected(focus, flags);
        let escape = event("escape", StopModifiers::default(), focus, flags);
        assert_eq!(
            stop_shortcut_decision(default, &escape, Platform::Other),
            want
        );
        let custom_mods = StopModifiers {
            control: true,
            shift: true,
            ..StopModifiers::default()
        };
        let custom_event = event("s", custom_mods, focus, flags);
        assert_eq!(
            stop_shortcut_decision(custom, &custom_event, Platform::Other),
            want
        );
    }
}

#[test]
fn a18_b31_b32_primary_chord_matches_command_on_macos_and_control_elsewhere() {
    let chord = Chord::primary("s");
    let mac = StopModifiers {
        platform: true,
        ..StopModifiers::default()
    };
    let other = StopModifiers {
        control: true,
        ..StopModifiers::default()
    };
    let flags = Flags {
        repeat: false,
        composition_open: false,
        open_parts_free: true,
        settings_screen_open: false,
        work_can_stop: true,
        connected: true,
    };
    let focus = StopFocusPlace::Other;
    let chords = vec![chord];
    assert_eq!(
        stop_shortcut_decision(&chords, &event("s", mac, focus, flags), Platform::MacOs),
        StopShortcutDecision::Stop
    );
    assert_eq!(
        stop_shortcut_decision(&chords, &event("s", other, focus, flags), Platform::Other),
        StopShortcutDecision::Stop
    );
    assert_eq!(
        stop_shortcut_decision(&chords, &event("s", other, focus, flags), Platform::MacOs),
        StopShortcutDecision::Ignore
    );
    assert_eq!(
        stop_shortcut_decision(&chords, &event("s", mac, focus, flags), Platform::Other),
        StopShortcutDecision::Ignore
    );
}

#[test]
fn a18_b48_extra_modifier_and_repeat_ignore_custom_chord() {
    let bindings = KeyboardBindings {
        effective: vec![KeyboardBindingRule {
            action: STOP_WORK_ACTION.to_string(),
            chord: "primary+shift+s".to_string(),
            condition: None,
        }],
        problems: Vec::new(),
    };
    let chords = stop_work_chords(Some(&bindings));
    let flags = Flags {
        repeat: false,
        composition_open: false,
        open_parts_free: true,
        settings_screen_open: false,
        work_can_stop: true,
        connected: true,
    };
    let focus = StopFocusPlace::EmptyComposer;
    let extra_alt = StopModifiers {
        control: true,
        shift: true,
        alt: true,
        ..StopModifiers::default()
    };
    assert_eq!(
        stop_shortcut_decision(
            &chords,
            &event("s", extra_alt, focus, flags),
            Platform::Other
        ),
        StopShortcutDecision::Ignore
    );
    let repeat = Flags {
        repeat: true,
        ..flags
    };
    let good = StopModifiers {
        control: true,
        shift: true,
        ..StopModifiers::default()
    };
    assert_eq!(
        stop_shortcut_decision(&chords, &event("s", good, focus, repeat), Platform::Other),
        StopShortcutDecision::Ignore
    );
}
