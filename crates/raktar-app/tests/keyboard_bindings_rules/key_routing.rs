//! Pure table tests for the bubble-phase shortcut-gating rule (A3, A4, H4, H5, M1).

use raktar_app::binding_dispatch::{KeyModifiers, ShortcutAction};
use raktar_app::key_routing::{
    ShortcutGateInput, has_command_modifier, is_function_key, shortcut_may_run,
};

fn mods(control: bool, alt: bool, shift: bool, platform: bool) -> KeyModifiers {
    KeyModifiers {
        control,
        alt,
        shift,
        platform,
        function: false,
    }
}

fn gate(key: &str, modifiers: KeyModifiers, action: ShortcutAction) -> ShortcutGateInput<'_> {
    ShortcutGateInput {
        key,
        modifiers,
        prefer_character_input: false,
        action,
        action_allowed: true,
        composition_open: false,
        text_field_focused: false,
        unfocused_composer_takes_text: false,
        control_focused: false,
        open_part_focused: false,
    }
}

#[test]
fn a3_table_covers_command_modifiers_function_keys_plain_keys_and_stop_escape() {
    struct Case {
        name: &'static str,
        input: ShortcutGateInput<'static>,
        expected: bool,
    }

    let cases = [
        Case {
            name: "cmd-mod allowed in main window",
            input: gate(
                "b",
                mods(true, false, false, false),
                ShortcutAction::SidebarShowHide,
            ),
            expected: true,
        },
        Case {
            name: "cmd-mod allowed over open settings (B222)",
            input: ShortcutGateInput {
                open_part_focused: true,
                ..gate(
                    "b",
                    mods(true, false, false, false),
                    ShortcutAction::SidebarShowHide,
                )
            },
            expected: true,
        },
        Case {
            name: "cmd-mod blocked action takes no key (A4)",
            input: ShortcutGateInput {
                action_allowed: false,
                ..gate(
                    "n",
                    mods(true, false, false, false),
                    ShortcutAction::NewThread,
                )
            },
            expected: false,
        },
        Case {
            name: "cmd-mod prefer_character_input yields in focused text field (AltGr H4)",
            input: ShortcutGateInput {
                prefer_character_input: true,
                text_field_focused: true,
                ..gate(
                    "b",
                    mods(true, true, false, false),
                    ShortcutAction::WorkPanelShowHide,
                )
            },
            expected: false,
        },
        Case {
            name: "cmd-mod prefer_character_input yields to unfocused composer (M1)",
            input: ShortcutGateInput {
                prefer_character_input: true,
                unfocused_composer_takes_text: true,
                ..gate(
                    "b",
                    mods(true, true, false, false),
                    ShortcutAction::WorkPanelShowHide,
                )
            },
            expected: false,
        },
        Case {
            name: "cmd-mod prefer_character_input runs when nothing takes text",
            input: ShortcutGateInput {
                prefer_character_input: true,
                ..gate(
                    "b",
                    mods(true, true, false, false),
                    ShortcutAction::WorkPanelShowHide,
                )
            },
            expected: true,
        },
        Case {
            name: "function key F5 runs even with control focused",
            input: ShortcutGateInput {
                control_focused: true,
                ..gate(
                    "f5",
                    mods(false, false, false, false),
                    ShortcutAction::NewThread,
                )
            },
            expected: true,
        },
        Case {
            name: "function key F24 runs when allowed",
            input: gate(
                "F24",
                mods(false, false, false, false),
                ShortcutAction::SidebarShowHide,
            ),
            expected: true,
        },
        Case {
            name: "plain key runs when nothing else has focus or takes text",
            input: gate(
                "enter",
                mods(false, false, false, false),
                ShortcutAction::NewThread,
            ),
            expected: true,
        },
        Case {
            name: "shift-only letter counts as plain and yields to focused control",
            input: ShortcutGateInput {
                control_focused: true,
                ..gate(
                    "a",
                    mods(false, false, true, false),
                    ShortcutAction::NewThread,
                )
            },
            expected: false,
        },
        Case {
            name: "plain Enter yields to focused button (H5)",
            input: ShortcutGateInput {
                control_focused: true,
                ..gate(
                    "enter",
                    mods(false, false, false, false),
                    ShortcutAction::SidebarShowHide,
                )
            },
            expected: false,
        },
        Case {
            name: "plain Space yields to focused button (H5)",
            input: ShortcutGateInput {
                control_focused: true,
                ..gate(
                    "space",
                    mods(false, false, false, false),
                    ShortcutAction::NewThread,
                )
            },
            expected: false,
        },
        Case {
            name: "plain letter yields to focused text field",
            input: ShortcutGateInput {
                text_field_focused: true,
                ..gate(
                    "k",
                    mods(false, false, false, false),
                    ShortcutAction::NewThread,
                )
            },
            expected: false,
        },
        Case {
            name: "plain letter yields to unfocused composer",
            input: ShortcutGateInput {
                unfocused_composer_takes_text: true,
                ..gate(
                    "k",
                    mods(false, false, false, false),
                    ShortcutAction::NewThread,
                )
            },
            expected: false,
        },
        Case {
            name: "plain key yields to open part",
            input: ShortcutGateInput {
                open_part_focused: true,
                ..gate(
                    "k",
                    mods(false, false, false, false),
                    ShortcutAction::SidebarShowHide,
                )
            },
            expected: false,
        },
        Case {
            name: "Escape for Stop keeps main rule with empty composer focused",
            input: ShortcutGateInput {
                text_field_focused: true,
                ..gate(
                    "escape",
                    mods(false, false, false, false),
                    ShortcutAction::StopWork,
                )
            },
            expected: true,
        },
        Case {
            name: "Escape for Stop keeps main rule with control focused",
            input: ShortcutGateInput {
                control_focused: true,
                ..gate(
                    "escape",
                    mods(false, false, false, false),
                    ShortcutAction::StopWork,
                )
            },
            expected: true,
        },
        Case {
            name: "open IME composition blocks every shortcut",
            input: ShortcutGateInput {
                composition_open: true,
                ..gate(
                    "escape",
                    mods(false, false, false, false),
                    ShortcutAction::StopWork,
                )
            },
            expected: false,
        },
    ];

    for case in cases {
        assert_eq!(shortcut_may_run(case.input), case.expected, "{}", case.name);
    }
}

#[test]
fn a3_command_modifier_and_function_key_helpers() {
    assert!(!has_command_modifier(mods(false, false, false, false)));
    assert!(!has_command_modifier(mods(false, false, true, false)));
    assert!(has_command_modifier(mods(true, false, false, false)));
    assert!(has_command_modifier(mods(false, true, false, false)));
    assert!(has_command_modifier(mods(false, false, false, true)));

    for valid in ["f1", "F1", "f12", "F24"] {
        assert!(is_function_key(valid), "expected function key {valid}");
    }
    for invalid in ["", "f", "f0", "f25", "f1a", "enter", "escape", "foo"] {
        assert!(
            !is_function_key(invalid),
            "unexpected function key {invalid}"
        );
    }
}
