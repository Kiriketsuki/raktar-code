//! Pure shortcut-gating rule for bubble-phase dispatch of spec 08 and spec 15.

use crate::binding_dispatch::{KeyModifiers, ShortcutAction};

const KEY_ESCAPE: &str = "escape";
const FUNCTION_KEY_PREFIX: char = 'f';
const FUNCTION_KEY_MIN: u8 = 1;
const FUNCTION_KEY_MAX: u8 = 24;

/// Pure inputs deciding whether one matched shortcut chord may run in bubble phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutGateInput<'a> {
    pub key: &'a str,
    pub modifiers: KeyModifiers,
    pub prefer_character_input: bool,
    pub action: ShortcutAction,
    pub action_allowed: bool,
    pub composition_open: bool,
    pub text_field_focused: bool,
    pub unfocused_composer_takes_text: bool,
    pub control_focused: bool,
    pub open_part_focused: bool,
}

/// Decide whether one matched app shortcut may run in bubble phase:
/// - Blocked actions and open IME compositions never take a key.
/// - Plain Escape for Stop keeps the exact stop rule of main.
/// - A chord with a command modifier (control, alt, platform) or F1 to F24 runs when allowed,
///   except when `prefer_character_input` is true and a text field or unfocused composer takes text.
/// - A plain key (no command modifier, Shift alone counts as plain) runs only when no text field,
///   no control, no open part has focus and no unfocused composer takes text.
pub fn shortcut_may_run(input: ShortcutGateInput<'_>) -> bool {
    if input.composition_open || !input.action_allowed {
        return false;
    }
    if input.action == ShortcutAction::StopWork && is_plain_escape(input.key, input.modifiers) {
        return true;
    }
    let text_takes_input = input.text_field_focused || input.unfocused_composer_takes_text;
    if has_command_modifier(input.modifiers) || is_function_key(input.key) {
        return !(input.prefer_character_input && text_takes_input);
    }
    !text_takes_input && !input.control_focused && !input.open_part_focused
}

pub fn has_command_modifier(modifiers: KeyModifiers) -> bool {
    modifiers.control || modifiers.alt || modifiers.platform
}

pub fn is_function_key(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.eq_ignore_ascii_case(&FUNCTION_KEY_PREFIX) {
        return false;
    }
    let rest = chars.as_str();
    if rest.is_empty() || !rest.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    rest.parse::<u8>()
        .is_ok_and(|num| (FUNCTION_KEY_MIN..=FUNCTION_KEY_MAX).contains(&num))
}

fn is_plain_escape(key: &str, modifiers: KeyModifiers) -> bool {
    key.eq_ignore_ascii_case(KEY_ESCAPE)
        && !modifiers.control
        && !modifiers.alt
        && !modifiers.shift
        && !modifiers.platform
        && !modifiers.function
}
