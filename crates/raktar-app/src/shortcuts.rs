//! Shortcut chords and platform labels of spec 08 B22, B34 and A19.

use crate::environment_bindings::{
    CLOSE_PANEL_TAB_ACTION, DEFAULT_BINDINGS, KeyboardBindings, NEW_THREAD_ACTION,
    SIDEBAR_SHOW_HIDE_ACTION, WORK_PANEL_SHOW_HIDE_ACTION, effective_chords_for_action,
    effective_chords_for_loaded_action,
};

pub const PRIMARY_MODIFIER_MACOS_LABEL: &str = "Command";
pub const PRIMARY_MODIFIER_OTHER_LABEL: &str = "Control";
pub const COMMAND_MODIFIER_LABEL: &str = "Command";
pub const CONTROL_MODIFIER_LABEL: &str = "Control";
pub const ALT_MODIFIER_LABEL: &str = "Alt";
pub const SHIFT_MODIFIER_LABEL: &str = "Shift";
pub const SIDEBAR_TOGGLE_KEY: &str = "b";
pub const WORK_PANEL_TOGGLE_KEY: &str = "b";
pub const CLOSE_PANEL_TAB_KEY: &str = "w";
pub const LABEL_SEPARATOR: &str = "+";
pub const GPUI_SEPARATOR: &str = "-";
pub const GPUI_PRIMARY_MACOS: &str = "cmd";
pub const GPUI_PRIMARY_OTHER: &str = "ctrl";
pub const GPUI_COMMAND: &str = "cmd";
pub const GPUI_CONTROL: &str = "ctrl";
pub const GPUI_ALT: &str = "alt";
pub const GPUI_SHIFT: &str = "shift";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Other,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Other
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    pub primary: bool,
    pub command: bool,
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: String,
}

impl Chord {
    pub fn primary(key: &str) -> Self {
        Self {
            primary: true,
            command: false,
            control: false,
            alt: false,
            shift: false,
            key: key.to_string(),
        }
    }
}

/// The effective sidebar shortcut of the local environment bindings.
pub fn effective_sidebar_toggle_chord(bindings: Option<&KeyboardBindings>) -> Option<Chord> {
    effective_sidebar_toggle_chords(bindings).into_iter().next()
}

/// All effective sidebar shortcuts of the local environment bindings.
pub fn effective_sidebar_toggle_chords(bindings: Option<&KeyboardBindings>) -> Vec<Chord> {
    action_chords(bindings, SIDEBAR_SHOW_HIDE_ACTION)
}

/// All effective work panel toggle shortcuts of the local environment bindings.
pub fn effective_work_panel_toggle_chords(bindings: Option<&KeyboardBindings>) -> Vec<Chord> {
    action_chords(bindings, WORK_PANEL_SHOW_HIDE_ACTION)
}

/// The effective work panel shortcut of spec 16 B3.
pub fn effective_work_panel_toggle_chord(bindings: Option<&KeyboardBindings>) -> Option<Chord> {
    effective_work_panel_toggle_chords(bindings)
        .into_iter()
        .next()
}

/// All effective close panel tab shortcuts of the local environment bindings.
pub fn effective_close_panel_tab_chords(bindings: Option<&KeyboardBindings>) -> Vec<Chord> {
    action_chords(bindings, CLOSE_PANEL_TAB_ACTION)
}

/// The effective close panel tab shortcut of spec 15.
pub fn effective_close_panel_tab_chord(bindings: Option<&KeyboardBindings>) -> Option<Chord> {
    effective_close_panel_tab_chords(bindings)
        .into_iter()
        .next()
}

/// All effective new thread shortcuts of the local environment bindings.
pub fn effective_new_thread_chords(bindings: Option<&KeyboardBindings>) -> Vec<Chord> {
    action_chords(bindings, NEW_THREAD_ACTION)
}

fn action_chords(bindings: Option<&KeyboardBindings>, action: &str) -> Vec<Chord> {
    match bindings {
        None => effective_chords_for_action(&DEFAULT_BINDINGS, &[], action),
        Some(bindings) => effective_chords_for_loaded_action(&bindings.effective, action),
    }
}

/// Turn one chord and platform into the words that a control label shows.
pub fn shortcut_label(chord: &Chord, platform: Platform) -> String {
    let mut parts = Vec::new();
    let primary_label = match platform {
        Platform::MacOs => PRIMARY_MODIFIER_MACOS_LABEL,
        Platform::Other => PRIMARY_MODIFIER_OTHER_LABEL,
    };
    if chord.primary {
        push_unique_label(&mut parts, primary_label);
    }
    if chord.command {
        push_unique_label(&mut parts, COMMAND_MODIFIER_LABEL);
    }
    if chord.control {
        push_unique_label(&mut parts, CONTROL_MODIFIER_LABEL);
    }
    if chord.alt {
        push_unique_label(&mut parts, ALT_MODIFIER_LABEL);
    }
    if chord.shift {
        push_unique_label(&mut parts, SHIFT_MODIFIER_LABEL);
    }
    parts.push(display_key_label(&chord.key));
    parts.join(LABEL_SEPARATOR)
}

fn push_unique_label(parts: &mut Vec<String>, label: &str) {
    if !parts.iter().any(|existing| existing == label) {
        parts.push(label.to_string());
    }
}

fn display_key_label(key: &str) -> String {
    match key.to_ascii_lowercase().as_str() {
        "plus" => "+".to_string(),
        "minus" => "-".to_string(),
        "tab" => "Tab".to_string(),
        "enter" | "return" => "Enter".to_string(),
        "space" | " " => "Space".to_string(),
        "escape" => "Escape".to_string(),
        "backspace" => "Backspace".to_string(),
        "delete" => "Delete".to_string(),
        "up" => "Up".to_string(),
        "down" => "Down".to_string(),
        "left" => "Left".to_string(),
        "right" => "Right".to_string(),
        "home" => "Home".to_string(),
        "end" => "End".to_string(),
        "pageup" => "PageUp".to_string(),
        "pagedown" => "PageDown".to_string(),
        _ => key.to_uppercase(),
    }
}

/// Turn one chord into the text form that the GPUI keymap reads.
pub fn chord_keybinding_text(chord: &Chord, platform: Platform) -> String {
    let mut parts = Vec::new();
    if chord.primary {
        let primary = match platform {
            Platform::MacOs => GPUI_PRIMARY_MACOS,
            Platform::Other => GPUI_PRIMARY_OTHER,
        };
        parts.push(primary.to_string());
    }
    if chord.command {
        parts.push(GPUI_COMMAND.to_string());
    }
    if chord.control {
        parts.push(GPUI_CONTROL.to_string());
    }
    if chord.alt {
        parts.push(GPUI_ALT.to_string());
    }
    if chord.shift {
        parts.push(GPUI_SHIFT.to_string());
    }
    parts.push(chord.key.to_lowercase());
    parts.join(GPUI_SEPARATOR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b22_a12_effective_sidebar_chord_is_primary_modifier_plus_b() {
        let chord = effective_sidebar_toggle_chord(None).expect("default sidebar chord");
        assert!(chord.primary);
        assert!(!chord.control && !chord.alt && !chord.shift);
        assert_eq!(chord.key, "b");
    }

    #[test]
    fn b34_a19_shortcut_labels_use_command_on_macos_and_control_elsewhere() {
        let chord = effective_sidebar_toggle_chord(None).expect("default sidebar chord");
        assert_eq!(shortcut_label(&chord, Platform::MacOs), "Command+B");
        assert_eq!(shortcut_label(&chord, Platform::Other), "Control+B");
        assert_eq!(
            shortcut_label(
                &Chord {
                    primary: true,
                    command: false,
                    control: false,
                    alt: false,
                    shift: true,
                    key: "o".to_string(),
                },
                Platform::MacOs
            ),
            "Command+Shift+O"
        );
        assert_eq!(
            shortcut_label(
                &Chord {
                    primary: true,
                    command: false,
                    control: false,
                    alt: false,
                    shift: true,
                    key: "o".to_string(),
                },
                Platform::Other
            ),
            "Control+Shift+O"
        );
    }

    #[test]
    fn b22_a12_keybinding_text_names_the_primary_modifier_per_platform() {
        let chord = effective_sidebar_toggle_chord(None).expect("default sidebar chord");
        assert_eq!(chord_keybinding_text(&chord, Platform::MacOs), "cmd-b");
        assert_eq!(chord_keybinding_text(&chord, Platform::Other), "ctrl-b");
    }

    #[test]
    fn b3_b13_a1_a2_work_panel_chords_match_the_default_bindings() {
        let toggle = effective_work_panel_toggle_chord(None).expect("default toggle chord");
        assert!(toggle.primary && toggle.alt && !toggle.control && !toggle.shift);
        assert_eq!(toggle.key, "b");
        assert_eq!(shortcut_label(&toggle, Platform::MacOs), "Command+Alt+B");
        assert_eq!(shortcut_label(&toggle, Platform::Other), "Control+Alt+B");
        assert_eq!(chord_keybinding_text(&toggle, Platform::MacOs), "cmd-alt-b");
        assert_eq!(
            chord_keybinding_text(&toggle, Platform::Other),
            "ctrl-alt-b"
        );
        let close = effective_close_panel_tab_chord(None).expect("default close chord");
        assert!(close.primary && !close.alt && !close.control && !close.shift);
        assert_eq!(close.key, "w");
        assert_eq!(chord_keybinding_text(&close, Platform::MacOs), "cmd-w");
        assert_eq!(chord_keybinding_text(&close, Platform::Other), "ctrl-w");
    }
}
