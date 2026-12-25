//! Pure stop shortcut decision of spec 08 B31 to B33, B48, E11 and E12.

use crate::environment_bindings::{
    DEFAULT_BINDINGS, KeyboardBindings, STOP_WORK_ACTION, effective_chords_for_action,
    effective_chords_for_loaded_action,
};
use crate::shortcuts::{Chord, Platform};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopFocusPlace {
    TextField,
    EmptyComposer,
    ComposerWithText,
    WorkPanel,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StopModifiers {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
    pub function: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopKeyEvent {
    pub key: String,
    pub modifiers: StopModifiers,
    pub repeat: bool,
    pub composition_open: bool,
    pub open_parts_free: bool,
    pub focus: StopFocusPlace,
    pub settings_screen_open: bool,
    pub work_can_stop: bool,
    pub connected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopShortcutDecision {
    Stop,
    Ignore,
}

/// All effective stop chords from the stored server bindings or the default before load.
pub fn stop_work_chords(bindings: Option<&KeyboardBindings>) -> Vec<Chord> {
    match bindings {
        None => effective_chords_for_action(&DEFAULT_BINDINGS, &[], STOP_WORK_ACTION),
        Some(bindings) => effective_chords_for_loaded_action(&bindings.effective, STOP_WORK_ACTION),
    }
}

/// Decide whether one key event asks for a stop. Spec 08 B31 to B33 and B48.
pub fn stop_shortcut_decision(
    chords: &[Chord],
    event: &StopKeyEvent,
    platform: Platform,
) -> StopShortcutDecision {
    let blocked = event.repeat
        || !event.open_parts_free
        || event.settings_screen_open
        || event.composition_open
        || !event.work_can_stop
        || !event.connected;
    if blocked || !focus_allows_stop(event.focus) {
        return StopShortcutDecision::Ignore;
    }
    if chords
        .iter()
        .any(|chord| chord_matches(chord, &event.key, event.modifiers, platform))
    {
        StopShortcutDecision::Stop
    } else {
        StopShortcutDecision::Ignore
    }
}

fn focus_allows_stop(place: StopFocusPlace) -> bool {
    matches!(place, StopFocusPlace::EmptyComposer | StopFocusPlace::Other)
}

fn chord_matches(chord: &Chord, key: &str, modifiers: StopModifiers, platform: Platform) -> bool {
    let expected_control = chord.control || (chord.primary && platform == Platform::Other);
    let expected_platform = chord.command || (chord.primary && platform == Platform::MacOs);
    modifiers.control == expected_control
        && modifiers.platform == expected_platform
        && modifiers.alt == chord.alt
        && modifiers.shift == chord.shift
        && !modifiers.function
        && key.eq_ignore_ascii_case(&chord.key)
}

#[cfg(test)]
#[path = "stop_shortcut_tests.rs"]
mod tests;
