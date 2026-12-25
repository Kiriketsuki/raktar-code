use raktar_app::environment_bindings::parse_chord;
use raktar_app::keyboard_bindings_recording::{
    RecordKeyInput, RecordModifiers, RecordOutcome, is_modifier_only_key, process_record_key,
};
use raktar_app::shortcuts::Platform;

fn input(key: &str, modifiers: RecordModifiers, is_held: bool) -> RecordKeyInput {
    RecordKeyInput::plain(key, modifiers, is_held)
}

fn ctrl() -> RecordModifiers {
    RecordModifiers {
        control: true,
        ..RecordModifiers::default()
    }
}

fn shift() -> RecordModifiers {
    RecordModifiers {
        shift: true,
        ..RecordModifiers::default()
    }
}

fn alt() -> RecordModifiers {
    RecordModifiers {
        alt: true,
        ..RecordModifiers::default()
    }
}

fn platform_mod() -> RecordModifiers {
    RecordModifiers {
        platform: true,
        ..RecordModifiers::default()
    }
}

fn assert_recorded(key_input: &RecordKeyInput, platform: Platform, expected: &str) {
    let outcome = process_record_key(key_input, platform);
    assert_eq!(outcome, RecordOutcome::Recorded(expected.to_string()));
    assert!(
        parse_chord(expected).is_some(),
        "chord {expected:?} must parse"
    );
}

#[test]
fn b219_a66_modifier_only_and_empty_keys_are_ignored() {
    let keys = [
        "",
        "   ",
        "shift",
        "Shift",
        "control",
        "ctrl",
        "alt",
        "option",
        "platform",
        "cmd",
        "command",
        "super",
        "win",
        "meta",
        "function",
        "fn",
        "capslock",
        "caps_lock",
        "numlock",
        "num_lock",
        "scrolllock",
        "scroll_lock",
        "primary",
    ];
    for key in keys {
        assert!(
            is_modifier_only_key(key),
            "key {key:?} must be modifier only"
        );
        assert_eq!(
            process_record_key(
                &input(key, RecordModifiers::default(), false),
                Platform::Other
            ),
            RecordOutcome::Ignored,
            "key {key:?} must be ignored"
        );
    }
    assert!(!is_modifier_only_key("k"));
    assert!(!is_modifier_only_key(" "));
    assert!(!is_modifier_only_key("escape"));
}

#[test]
fn b219_held_keys_are_ignored_for_chords_and_escape() {
    let held_chord = input("k", ctrl(), true);
    let held_escape = input("escape", RecordModifiers::default(), true);
    assert_eq!(
        process_record_key(&held_chord, Platform::Other),
        RecordOutcome::Ignored
    );
    assert_eq!(
        process_record_key(&held_escape, Platform::Other),
        RecordOutcome::Ignored
    );
    assert_eq!(
        process_record_key(&held_escape, Platform::MacOs),
        RecordOutcome::Ignored
    );
}

#[test]
fn b219_a66_plain_escape_cancels_and_modified_escape_records() {
    let plain_escape = input("escape", RecordModifiers::default(), false);
    assert_eq!(
        process_record_key(&plain_escape, Platform::Other),
        RecordOutcome::Cancelled
    );
    assert_eq!(
        process_record_key(&plain_escape, Platform::MacOs),
        RecordOutcome::Cancelled
    );
    assert_recorded(
        &input("Escape", ctrl(), false),
        Platform::Other,
        "primary+escape",
    );
    assert_recorded(
        &input("escape", shift(), false),
        Platform::Other,
        "shift+escape",
    );
    assert_recorded(
        &input("escape", platform_mod(), false),
        Platform::MacOs,
        "primary+escape",
    );
}

#[test]
fn b219_tab_and_enter_record_as_keys() {
    assert_recorded(
        &input("Tab", RecordModifiers::default(), false),
        Platform::Other,
        "tab",
    );
    assert_recorded(&input("Tab", shift(), false), Platform::Other, "shift+tab");
    assert_recorded(
        &input("Enter", RecordModifiers::default(), false),
        Platform::Other,
        "enter",
    );
    assert_recorded(
        &input("Enter", ctrl(), false),
        Platform::Other,
        "primary+enter",
    );
    assert_recorded(
        &input("return", ctrl(), false),
        Platform::Other,
        "primary+enter",
    );
}

#[test]
fn b151_standard_chords_use_platform_modifier_names() {
    let ctrl_shift = RecordModifiers {
        control: true,
        shift: true,
        ..RecordModifiers::default()
    };
    let cmd_shift = RecordModifiers {
        platform: true,
        shift: true,
        ..RecordModifiers::default()
    };
    assert_recorded(&input("K", ctrl(), false), Platform::Other, "primary+k");
    assert_recorded(
        &input("O", ctrl_shift, false),
        Platform::Other,
        "primary+shift+o",
    );
    assert_recorded(&input("B", alt(), false), Platform::Other, "alt+b");
    assert_recorded(
        &input("B", platform_mod(), false),
        Platform::Other,
        "command+b",
    );
    assert_recorded(
        &input("K", platform_mod(), false),
        Platform::MacOs,
        "primary+k",
    );
    assert_recorded(
        &input("O", cmd_shift, false),
        Platform::MacOs,
        "primary+shift+o",
    );
    assert_recorded(&input("K", ctrl(), false), Platform::MacOs, "control+k");
}

#[test]
fn b151_plus_and_minus_keys_record_and_parse() {
    assert_recorded(&input("+", ctrl(), false), Platform::Other, "primary+plus");
    assert_recorded(
        &input("+", platform_mod(), false),
        Platform::MacOs,
        "primary+plus",
    );
    assert_recorded(&input("-", ctrl(), false), Platform::Other, "primary+-");
    assert_recorded(
        &input("-", platform_mod(), false),
        Platform::MacOs,
        "primary+-",
    );
}

#[test]
fn b151_space_and_unicode_letter_keys_record_and_parse() {
    assert_recorded(
        &input(" ", RecordModifiers::default(), false),
        Platform::Other,
        "space",
    );
    assert_recorded(&input(" ", ctrl(), false), Platform::Other, "primary+space");
    assert_recorded(&input("Ö", ctrl(), false), Platform::Other, "primary+ö");
}

#[test]
fn invalid_key_tokens_are_ignored() {
    assert_eq!(
        process_record_key(&input("a b", ctrl(), false), Platform::Other),
        RecordOutcome::Ignored
    );
    assert_eq!(
        process_record_key(&input("a+b", ctrl(), false), Platform::Other),
        RecordOutcome::Ignored
    );
}

#[test]
fn m5_dead_key_open_composition_and_function_key_are_ignored() {
    let dead_flag = RecordKeyInput {
        key: "^".to_string(),
        modifiers: RecordModifiers::default(),
        is_held: false,
        is_dead_key: true,
        composition_open: false,
    };
    assert_eq!(
        process_record_key(&dead_flag, Platform::Other),
        RecordOutcome::Ignored
    );
    assert_eq!(
        process_record_key(
            &input("dead", RecordModifiers::default(), false),
            Platform::Other
        ),
        RecordOutcome::Ignored
    );
    let composing = RecordKeyInput {
        key: "k".to_string(),
        modifiers: ctrl(),
        is_held: false,
        is_dead_key: false,
        composition_open: true,
    };
    assert_eq!(
        process_record_key(&composing, Platform::Other),
        RecordOutcome::Ignored
    );
    let fn_mods = RecordModifiers {
        function: true,
        ..RecordModifiers::default()
    };
    assert_eq!(
        process_record_key(&input("k", fn_mods, false), Platform::Other),
        RecordOutcome::Ignored
    );
    assert_eq!(
        process_record_key(&input("escape", fn_mods, false), Platform::Other),
        RecordOutcome::Ignored
    );
}
