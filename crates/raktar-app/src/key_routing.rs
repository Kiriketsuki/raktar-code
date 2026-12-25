//! Pure key-press routing order of spec 08 and spec 15 (H4, H5, B219, B222).

use crate::binding_dispatch::{KeyModifiers, ShortcutAction};
use crate::shortcuts::Platform;

const KEY_ENTER: &str = "enter";
const KEY_RETURN: &str = "return";
const KEY_SPACE: &str = "space";
const KEY_SPACE_CHAR: &str = " ";
const KEY_ESCAPE: &str = "escape";
const KEY_TAB: &str = "tab";
const KEY_BACKSPACE: &str = "backspace";
const KEY_DELETE: &str = "delete";
const KEY_UP: &str = "up";
const KEY_DOWN: &str = "down";
const KEY_LEFT: &str = "left";
const KEY_RIGHT: &str = "right";
const KEY_HOME: &str = "home";
const KEY_END: &str = "end";
const KEY_PAGE_UP: &str = "pageup";
const KEY_PAGE_DOWN: &str = "pagedown";
const KEY_C: &str = "c";
const KEY_V: &str = "v";
const KEY_X: &str = "x";
const KEY_A: &str = "a";
const KEY_Z: &str = "z";
const KEY_Y: &str = "y";

/// Focused control or overlay that may own a key press before app shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyActor {
    Composer,
    ProviderField,
    RenameField,
    FocusedButton,
    Chooser,
    Dialog,
    RowMenu,
    OpenSettings,
    CopyableText,
    MainWindow,
}

impl KeyActor {
    pub const fn is_text_field(self) -> bool {
        matches!(
            self,
            Self::Composer | Self::ProviderField | Self::RenameField
        )
    }
}

/// Pure summary of one key-down event for routing decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPressInfo<'a> {
    pub key: &'a str,
    pub modifiers: KeyModifiers,
    pub prefer_character_input: bool,
    pub is_held: bool,
    pub platform: Platform,
}

/// Complete input to the pure key-press routing function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyRouteInput<'a> {
    pub recording: bool,
    pub composition_open: bool,
    pub actor: KeyActor,
    pub open_part_handles_escape: bool,
    pub key: KeyPressInfo<'a>,
    pub matched_shortcut: Option<ShortcutAction>,
    pub shortcut_allowed: bool,
}

/// Result of routing one key press through the four priority stages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRouteDecision {
    /// Stage 1: shortcut recording takes the key and stops all other handlers.
    Record,
    /// Stage 2, Stage 3, or a blocked Stage 4 shortcut: pass the key onward.
    PassToControl,
    /// Stage 4: run one allowed app shortcut and stop all other handlers.
    RunShortcut(ShortcutAction),
}

/// Route one key press in strict order:
/// 1. Shortcut recording
/// 2. Composition or character input (`prefer_character_input`) in a text field
/// 3. Control or overlay that uses the key itself
/// 4. Allowed app shortcut (blocked shortcuts take no key)
pub fn route_key_press(input: KeyRouteInput<'_>) -> KeyRouteDecision {
    if input.recording {
        return KeyRouteDecision::Record;
    }
    if input.composition_open {
        return KeyRouteDecision::PassToControl;
    }
    if input.actor.is_text_field() && is_text_field_character_key(input.key) {
        return KeyRouteDecision::PassToControl;
    }
    if is_plain_escape(input.key) && input.open_part_handles_escape {
        return KeyRouteDecision::PassToControl;
    }
    if actor_uses_key(input.actor, input.key) {
        return KeyRouteDecision::PassToControl;
    }
    match input.matched_shortcut {
        Some(action) if input.shortcut_allowed => KeyRouteDecision::RunShortcut(action),
        _ => KeyRouteDecision::PassToControl,
    }
}

fn is_plain_escape(key: KeyPressInfo<'_>) -> bool {
    key.key.eq_ignore_ascii_case(KEY_ESCAPE) && !has_any_modifier(key.modifiers)
}

fn is_plain_tab(key: KeyPressInfo<'_>) -> bool {
    key.key.eq_ignore_ascii_case(KEY_TAB)
        && !key.modifiers.control
        && !key.modifiers.alt
        && !key.modifiers.platform
        && !key.modifiers.function
}

fn is_plain_activate_key(key: KeyPressInfo<'_>) -> bool {
    !has_any_modifier(key.modifiers) && is_enter_or_space(key.key)
}

fn is_enter_or_space(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        KEY_ENTER | KEY_RETURN | KEY_SPACE | KEY_SPACE_CHAR
    )
}

fn has_any_modifier(modifiers: KeyModifiers) -> bool {
    modifiers.control
        || modifiers.alt
        || modifiers.shift
        || modifiers.platform
        || modifiers.function
}

fn has_command_modifier(modifiers: KeyModifiers) -> bool {
    modifiers.control || modifiers.alt || modifiers.platform || modifiers.function
}

fn is_primary_key(key: KeyPressInfo<'_>, expected: &str, allow_shift: bool) -> bool {
    let primary = match key.platform {
        Platform::MacOs => key.modifiers.platform && !key.modifiers.control,
        Platform::Other => key.modifiers.control && !key.modifiers.platform,
    };
    primary
        && !key.modifiers.alt
        && !key.modifiers.function
        && (allow_shift || !key.modifiers.shift)
        && key.key.eq_ignore_ascii_case(expected)
}

fn is_text_field_character_key(key: KeyPressInfo<'_>) -> bool {
    if key.prefer_character_input {
        return true;
    }
    if has_command_modifier(key.modifiers) {
        return false;
    }
    is_printable_or_space_key(key.key)
}

fn is_printable_or_space_key(key: &str) -> bool {
    if key == KEY_SPACE_CHAR || key.eq_ignore_ascii_case(KEY_SPACE) {
        return true;
    }
    let mut chars = key.chars();
    matches!((chars.next(), chars.next()), (Some(ch), None) if !ch.is_control())
}

fn is_text_field_edit_key(key: KeyPressInfo<'_>) -> bool {
    if is_plain_tab(key) || is_enter_key(key.key) || is_plain_or_shift_space(key) {
        return true;
    }
    if is_primary_edit_shortcut(key) {
        return true;
    }
    let lower = key.key.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        KEY_BACKSPACE
            | KEY_DELETE
            | KEY_UP
            | KEY_DOWN
            | KEY_LEFT
            | KEY_RIGHT
            | KEY_HOME
            | KEY_END
            | KEY_PAGE_UP
            | KEY_PAGE_DOWN
    )
}

fn is_enter_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    matches!(lower.as_str(), KEY_ENTER | KEY_RETURN)
}

fn is_plain_or_shift_space(key: KeyPressInfo<'_>) -> bool {
    !has_command_modifier(key.modifiers)
        && (key.key == KEY_SPACE_CHAR || key.key.eq_ignore_ascii_case(KEY_SPACE))
}

fn is_primary_edit_shortcut(key: KeyPressInfo<'_>) -> bool {
    is_primary_key(key, KEY_C, false)
        || is_primary_key(key, KEY_V, false)
        || is_primary_key(key, KEY_X, false)
        || is_primary_key(key, KEY_A, false)
        || is_primary_key(key, KEY_Z, true)
        || is_primary_key(key, KEY_Y, false)
}

fn actor_uses_key(actor: KeyActor, key: KeyPressInfo<'_>) -> bool {
    match actor {
        KeyActor::Composer => is_text_field_edit_key(key),
        KeyActor::ProviderField | KeyActor::RenameField => {
            is_plain_escape(key) || is_text_field_edit_key(key)
        }
        KeyActor::FocusedButton => is_plain_activate_key(key) || is_plain_tab(key),
        KeyActor::Chooser | KeyActor::Dialog | KeyActor::RowMenu => {
            is_plain_escape(key)
                || is_plain_tab(key)
                || is_plain_activate_key(key)
                || is_text_field_character_key(key)
                || is_text_field_edit_key(key)
        }
        KeyActor::OpenSettings => is_plain_escape(key) || is_plain_tab(key),
        KeyActor::CopyableText => is_primary_key(key, KEY_C, false),
        KeyActor::MainWindow => false,
    }
}
