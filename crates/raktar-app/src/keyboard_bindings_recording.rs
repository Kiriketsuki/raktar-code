//! Pure shortcut recording rules of spec 15 B151, B219 and A66.

use crate::environment_bindings::parse_chord;
use crate::shortcuts::Platform;

const CHORD_SEPARATOR: &str = "+";
const TOKEN_PRIMARY: &str = "primary";
const TOKEN_COMMAND: &str = "command";
const TOKEN_CONTROL: &str = "control";
const TOKEN_ALT: &str = "alt";
const TOKEN_SHIFT: &str = "shift";
const RAW_SPACE_KEY: &str = " ";
const RAW_PLUS_KEY: &str = "+";
const KEY_SPACE: &str = "space";
const KEY_PLUS: &str = "plus";
const KEY_RETURN: &str = "return";
const KEY_ENTER: &str = "enter";
const KEY_ESCAPE: &str = "escape";
const KEY_DEAD: &str = "dead";

const MODIFIER_ONLY_KEYS: &[&str] = &[
    "",
    "shift",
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecordModifiers {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
    pub function: bool,
}

impl RecordModifiers {
    pub const fn any(self) -> bool {
        self.control || self.alt || self.shift || self.platform
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordKeyInput {
    pub key: String,
    pub modifiers: RecordModifiers,
    pub is_held: bool,
    pub is_dead_key: bool,
    pub composition_open: bool,
}

impl RecordKeyInput {
    pub fn plain(key: impl Into<String>, modifiers: RecordModifiers, is_held: bool) -> Self {
        Self {
            key: key.into(),
            modifiers,
            is_held,
            is_dead_key: false,
            composition_open: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordOutcome {
    Ignored,
    Cancelled,
    Recorded(String),
}

/// Return true when a key name holds no non-modifier key.
pub fn is_modifier_only_key(key: &str) -> bool {
    if key == RAW_SPACE_KEY {
        return false;
    }
    let normalized = key.trim().to_lowercase();
    MODIFIER_ONLY_KEYS.contains(&normalized.as_str())
}

/// Turn one key event during shortcut recording into an outcome.
pub fn process_record_key(input: &RecordKeyInput, platform: Platform) -> RecordOutcome {
    if input.is_held || input.is_dead_key || input.composition_open || input.modifiers.function {
        return RecordOutcome::Ignored;
    }
    let Some(raw_key) = normalize_raw_key(&input.key) else {
        return RecordOutcome::Ignored;
    };
    let lower = raw_key.to_lowercase();
    if lower == KEY_DEAD || is_modifier_only_key(&lower) {
        return RecordOutcome::Ignored;
    }
    if lower == KEY_ESCAPE && !input.modifiers.any() {
        return RecordOutcome::Cancelled;
    }
    let key = map_key_token(&lower);
    let chord = format_chord(input.modifiers, key, platform);
    if parse_chord(&chord).is_some() {
        RecordOutcome::Recorded(chord)
    } else {
        RecordOutcome::Ignored
    }
}

fn normalize_raw_key(key: &str) -> Option<&str> {
    if key == RAW_SPACE_KEY {
        return Some(KEY_SPACE);
    }
    let trimmed = key.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn map_key_token(lower: &str) -> &str {
    match lower {
        RAW_PLUS_KEY => KEY_PLUS,
        RAW_SPACE_KEY => KEY_SPACE,
        KEY_RETURN => KEY_ENTER,
        other => other,
    }
}

fn format_chord(modifiers: RecordModifiers, key: &str, platform: Platform) -> String {
    let mut parts = Vec::new();
    match platform {
        Platform::Other => {
            if modifiers.control {
                parts.push(TOKEN_PRIMARY);
            }
            if modifiers.platform {
                parts.push(TOKEN_COMMAND);
            }
        }
        Platform::MacOs => {
            if modifiers.platform {
                parts.push(TOKEN_PRIMARY);
            }
            if modifiers.control {
                parts.push(TOKEN_CONTROL);
            }
        }
    }
    if modifiers.alt {
        parts.push(TOKEN_ALT);
    }
    if modifiers.shift {
        parts.push(TOKEN_SHIFT);
    }
    parts.push(key);
    parts.join(CHORD_SEPARATOR)
}
