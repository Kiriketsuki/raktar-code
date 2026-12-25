//! Pure keyboard binding resolution and dispatch of spec 15.

use crate::binding_condition::{BindingConditionContext, condition_is_readable, conditions_equal};
use crate::environment_bindings::{
    CLOSE_PANEL_TAB_ACTION, DEFAULT_BINDING_DEFS, DefaultBindingDef, KeyboardBindingRule,
    KeyboardBindings, NEW_THREAD_ACTION, SIDEBAR_SHOW_HIDE_ACTION, STOP_WORK_ACTION,
    WORK_PANEL_SHOW_HIDE_ACTION, parse_chord,
};
use crate::shortcuts::{Chord, Platform};

const MODIFIER_SEPARATOR: &str = "+";
const TOKEN_ALT: &str = "alt";
const TOKEN_COMMAND: &str = "command";
const TOKEN_CONTROL: &str = "control";
const TOKEN_SHIFT: &str = "shift";

const KEY_MINUS_NAME: &str = "minus";
const KEY_MINUS_SYMBOL: &str = "-";
const KEY_PLUS_NAME: &str = "plus";
const KEY_PLUS_SYMBOL: &str = "+";
const KEY_SPACE_NAME: &str = "space";
const KEY_SPACE_SYMBOL: &str = " ";
const KEY_RETURN_NAME: &str = "return";
const KEY_ENTER_NAME: &str = "enter";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyModifiers {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
    pub function: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutAction {
    SidebarShowHide,
    WorkPanelShowHide,
    ClosePanelTab,
    StopWork,
    NewThread,
}

impl ShortcutAction {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            SIDEBAR_SHOW_HIDE_ACTION => Some(Self::SidebarShowHide),
            WORK_PANEL_SHOW_HIDE_ACTION => Some(Self::WorkPanelShowHide),
            CLOSE_PANEL_TAB_ACTION => Some(Self::ClosePanelTab),
            STOP_WORK_ACTION => Some(Self::StopWork),
            NEW_THREAD_ACTION => Some(Self::NewThread),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SidebarShowHide => SIDEBAR_SHOW_HIDE_ACTION,
            Self::WorkPanelShowHide => WORK_PANEL_SHOW_HIDE_ACTION,
            Self::ClosePanelTab => CLOSE_PANEL_TAB_ACTION,
            Self::StopWork => STOP_WORK_ACTION,
            Self::NewThread => NEW_THREAD_ACTION,
        }
    }
}

pub fn default_binding_rules() -> Vec<KeyboardBindingRule> {
    DEFAULT_BINDING_DEFS
        .iter()
        .map(rule_from_default_def)
        .collect()
}

pub fn default_bindings_for_action(action: &str) -> Vec<KeyboardBindingRule> {
    DEFAULT_BINDING_DEFS
        .iter()
        .filter(|def| def.action == action)
        .map(rule_from_default_def)
        .collect()
}

/// Resolve effective binding rules from defaults or the loaded server list.
/// After the server list loads, only unreadable rules fall back per action.
pub fn effective_binding_rules(bindings: Option<&KeyboardBindings>) -> Vec<KeyboardBindingRule> {
    let Some(server) = bindings else {
        return default_binding_rules();
    };
    let mut readable = Vec::new();
    let mut readable_actions = Vec::new();
    let mut unreadable_actions = Vec::new();
    for rule in &server.effective {
        if rule_is_readable(rule) {
            push_unique(&mut readable_actions, rule.action.as_str());
            readable.push(rule.clone());
        } else if ShortcutAction::from_name(&rule.action).is_some() {
            push_unique(&mut unreadable_actions, rule.action.as_str());
        }
    }
    let mut result = fallback_defaults(&unreadable_actions, &readable_actions);
    result.extend(readable);
    result
}

pub fn rules_equal(left: &KeyboardBindingRule, right: &KeyboardBindingRule) -> bool {
    if left.action != right.action {
        return false;
    }
    let (Some(left_chord), Some(right_chord)) =
        (parse_chord(&left.chord), parse_chord(&right.chord))
    else {
        return false;
    };
    if left_chord != right_chord {
        return false;
    }
    conditions_equal(left.condition.as_deref(), right.condition.as_deref())
}

pub fn is_default_binding_for_action(rule: &KeyboardBindingRule) -> bool {
    default_bindings_for_action(&rule.action)
        .iter()
        .any(|default| rules_equal(rule, default))
}

pub fn reset_default_binding(
    action: &str,
    effective: &[KeyboardBindingRule],
) -> Option<KeyboardBindingRule> {
    let defaults = default_bindings_for_action(action);
    if defaults.is_empty() {
        return None;
    }
    let missing = defaults.iter().find(|default| {
        !effective
            .iter()
            .any(|binding| rules_equal(binding, default))
    });
    missing.cloned().or_else(|| defaults.first().cloned())
}

pub fn canonical_chord(text: &str, platform: Platform) -> Option<String> {
    canonical_chord_with_key(text, platform, |key| key.to_string())
}

/// Canonical chord form that normalizes key aliases for conflict matching (B37, B151).
pub fn canonical_conflict_chord(text: &str, platform: Platform) -> Option<String> {
    canonical_chord_with_key(text, platform, canonical_event_key)
}

fn canonical_chord_with_key(
    text: &str,
    platform: Platform,
    map_key: impl Fn(&str) -> String,
) -> Option<String> {
    let chord = parse_chord(text)?;
    let mut names = Vec::new();
    // Push in sorted alphabetical order to keep one canonical modifier list.
    if chord.alt {
        names.push(TOKEN_ALT);
    }
    if chord.command || (chord.primary && platform == Platform::MacOs) {
        names.push(TOKEN_COMMAND);
    }
    if chord.control || (chord.primary && platform == Platform::Other) {
        names.push(TOKEN_CONTROL);
    }
    if chord.shift {
        names.push(TOKEN_SHIFT);
    }
    let key = map_key(&chord.key);
    if names.is_empty() {
        Some(key)
    } else {
        let modifiers = names.join(MODIFIER_SEPARATOR);
        Some(format!("{modifiers}{MODIFIER_SEPARATOR}{key}"))
    }
}

pub fn chord_matches_key_event(
    chord: &Chord,
    key: &str,
    modifiers: KeyModifiers,
    platform: Platform,
) -> bool {
    let expected_control = chord.control || (chord.primary && platform == Platform::Other);
    let expected_platform = chord.command || (chord.primary && platform == Platform::MacOs);
    modifiers.control == expected_control
        && modifiers.platform == expected_platform
        && modifiers.alt == chord.alt
        && modifiers.shift == chord.shift
        && !modifiers.function
        && canonical_event_key(&chord.key) == canonical_event_key(key)
}

pub fn binding_for_key_event<'a>(
    effective: &'a [KeyboardBindingRule],
    key: &str,
    modifiers: KeyModifiers,
    platform: Platform,
    context: &BindingConditionContext,
) -> Option<&'a KeyboardBindingRule> {
    effective.iter().rev().find(|rule| {
        parse_chord(&rule.chord)
            .is_some_and(|chord| chord_matches_key_event(&chord, key, modifiers, platform))
            && context.evaluate_optional(rule.condition.as_deref())
    })
}

pub fn binding_for_chord<'a>(
    effective: &'a [KeyboardBindingRule],
    chord: &str,
    platform: Platform,
    condition_is_true: impl Fn(Option<&str>) -> bool,
) -> Option<&'a KeyboardBindingRule> {
    let target = canonical_chord(chord, platform)?;
    effective.iter().rev().find(|rule| {
        canonical_chord(&rule.chord, platform).as_deref() == Some(target.as_str())
            && condition_is_true(rule.condition.as_deref())
    })
}

fn rule_from_default_def(def: &DefaultBindingDef) -> KeyboardBindingRule {
    KeyboardBindingRule {
        action: def.action.to_string(),
        chord: def.chord.to_string(),
        condition: def.condition.map(str::to_string),
    }
}

fn rule_is_readable(rule: &KeyboardBindingRule) -> bool {
    parse_chord(&rule.chord).is_some()
        && rule.condition.as_deref().is_none_or(condition_is_readable)
}

fn push_unique<'a>(items: &mut Vec<&'a str>, value: &'a str) {
    if !items.contains(&value) {
        items.push(value);
    }
}

fn fallback_defaults(
    unreadable_actions: &[&str],
    readable_actions: &[&str],
) -> Vec<KeyboardBindingRule> {
    let mut fallback = Vec::new();
    for def in DEFAULT_BINDING_DEFS {
        if unreadable_actions.contains(&def.action) && !readable_actions.contains(&def.action) {
            fallback.push(rule_from_default_def(&def));
        }
    }
    fallback
}

fn canonical_event_key(key: &str) -> String {
    let lowered = key.to_lowercase();
    match lowered.as_str() {
        KEY_MINUS_NAME => KEY_MINUS_SYMBOL.to_string(),
        KEY_PLUS_NAME => KEY_PLUS_SYMBOL.to_string(),
        KEY_SPACE_NAME => KEY_SPACE_SYMBOL.to_string(),
        KEY_RETURN_NAME => KEY_ENTER_NAME.to_string(),
        _ => lowered,
    }
}
