//! Pure keyboard binding rules for the local environment of spec 15 B29, B30, B236.

use serde_json::Value;

use crate::shortcuts::Chord;

pub const SIDEBAR_SHOW_HIDE_ACTION: &str = "sidebar_show_hide";
pub const WORK_PANEL_SHOW_HIDE_ACTION: &str = "work_panel_show_hide";
pub const CLOSE_PANEL_TAB_ACTION: &str = "close_panel_tab";
pub const STOP_WORK_ACTION: &str = "stop_work";
pub const NEW_THREAD_ACTION: &str = "new_thread";
pub const SIDEBAR_DEFAULT_CHORD: &str = "primary+b";
pub const WORK_PANEL_DEFAULT_CHORD: &str = "primary+alt+b";
pub const CLOSE_PANEL_DEFAULT_CHORD: &str = "primary+w";
pub const STOP_WORK_DEFAULT_CHORD: &str = "escape";
pub const NEW_THREAD_DEFAULT_CHORD: &str = "primary+n";
pub const NEW_THREAD_SECONDARY_DEFAULT_CHORD: &str = "primary+shift+o";
pub const NEW_THREAD_DEFAULT_CONDITION: &str = "terminal_not_focused";
pub const STOP_WORK_DEFAULT_CONDITION: &str = "terminal_not_focused and preview_not_focused and (not editable_field_focused or empty_composer_focused)";
pub const SLICE_ONE_EDITABLE_ACTIONS: &[&str] = &[NEW_THREAD_ACTION];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultBindingDef {
    pub action: &'static str,
    pub chord: &'static str,
    pub condition: Option<&'static str>,
}

pub const DEFAULT_BINDING_DEFS: [DefaultBindingDef; 6] = [
    DefaultBindingDef {
        action: SIDEBAR_SHOW_HIDE_ACTION,
        chord: SIDEBAR_DEFAULT_CHORD,
        condition: None,
    },
    DefaultBindingDef {
        action: WORK_PANEL_SHOW_HIDE_ACTION,
        chord: WORK_PANEL_DEFAULT_CHORD,
        condition: None,
    },
    DefaultBindingDef {
        action: CLOSE_PANEL_TAB_ACTION,
        chord: CLOSE_PANEL_DEFAULT_CHORD,
        condition: Some(NEW_THREAD_DEFAULT_CONDITION),
    },
    DefaultBindingDef {
        action: STOP_WORK_ACTION,
        chord: STOP_WORK_DEFAULT_CHORD,
        condition: Some(STOP_WORK_DEFAULT_CONDITION),
    },
    DefaultBindingDef {
        action: NEW_THREAD_ACTION,
        chord: NEW_THREAD_DEFAULT_CHORD,
        condition: Some(NEW_THREAD_DEFAULT_CONDITION),
    },
    DefaultBindingDef {
        action: NEW_THREAD_ACTION,
        chord: NEW_THREAD_SECONDARY_DEFAULT_CHORD,
        condition: Some(NEW_THREAD_DEFAULT_CONDITION),
    },
];

pub type DefaultBinding = (&'static str, &'static str);
pub const DEFAULT_BINDINGS: [DefaultBinding; 6] = [
    (SIDEBAR_SHOW_HIDE_ACTION, SIDEBAR_DEFAULT_CHORD),
    (WORK_PANEL_SHOW_HIDE_ACTION, WORK_PANEL_DEFAULT_CHORD),
    (CLOSE_PANEL_TAB_ACTION, CLOSE_PANEL_DEFAULT_CHORD),
    (STOP_WORK_ACTION, STOP_WORK_DEFAULT_CHORD),
    (NEW_THREAD_ACTION, NEW_THREAD_DEFAULT_CHORD),
    (NEW_THREAD_ACTION, NEW_THREAD_SECONDARY_DEFAULT_CHORD),
];

const MODIFIER_SEPARATOR: &str = "+";
const TOKEN_PRIMARY: &str = "primary";
const TOKEN_COMMAND: &str = "command";
const TOKEN_CONTROL: &str = "control";
const TOKEN_SHIFT: &str = "shift";
const TOKEN_ALT: &str = "alt";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardBindingRule {
    pub action: String,
    pub chord: String,
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardBindingProblem {
    pub kind: String,
    pub place: usize,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyboardBindings {
    pub effective: Vec<KeyboardBindingRule>,
    pub problems: Vec<KeyboardBindingProblem>,
}

/// Parse the keyboard bindings part rule by rule. A bad rule is skipped or kept as unreadable.
pub fn parse_keyboard_bindings(value: Value) -> Option<KeyboardBindings> {
    let Value::Object(mut object) = value else {
        return None;
    };
    let Value::Array(effective) = object.remove("effective")? else {
        return None;
    };
    let effective: Vec<KeyboardBindingRule> = effective
        .into_iter()
        .filter_map(parse_binding_rule)
        .collect();
    let problems: Vec<KeyboardBindingProblem> = match object.remove("problems") {
        Some(Value::Array(problems)) => problems
            .into_iter()
            .filter_map(parse_binding_problem)
            .collect(),
        _ => Vec::new(),
    };
    Some(KeyboardBindings {
        effective,
        problems,
    })
}

fn parse_binding_rule(value: Value) -> Option<KeyboardBindingRule> {
    let Value::Object(object) = value else {
        return None;
    };
    let action = object.get("action")?.as_str()?.to_string();
    let chord = object
        .get("chord")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_default();
    let condition = object
        .get("condition")
        .and_then(Value::as_str)
        .map(str::to_string);
    Some(KeyboardBindingRule {
        action,
        chord,
        condition,
    })
}

fn parse_binding_problem(value: Value) -> Option<KeyboardBindingProblem> {
    let Value::Object(object) = value else {
        return None;
    };
    let place = usize::try_from(object.get("place")?.as_u64()?).ok()?;
    Some(KeyboardBindingProblem {
        kind: object.get("kind")?.as_str()?.to_string(),
        place,
        message: object.get("message")?.as_str()?.to_string(),
    })
}

pub fn parse_chord(text: &str) -> Option<Chord> {
    let tokens: Vec<&str> = text.split(MODIFIER_SEPARATOR).map(str::trim).collect();
    let (key_token, modifier_tokens) = tokens.split_last()?;
    let key = key_token.to_lowercase();
    if key_token.is_empty() || key_token.chars().any(char::is_whitespace) || is_modifier_token(&key)
    {
        return None;
    }
    let mut chord = Chord {
        primary: false,
        command: false,
        control: false,
        alt: false,
        shift: false,
        key,
    };
    for token in modifier_tokens {
        apply_modifier(&mut chord, token)?;
    }
    Some(chord)
}

/// All chords for one action in effective list order.
/// When `server` is loaded, only an unreadable rule for `action` falls back to `defaults`.
pub fn effective_chords_for_action(
    defaults: &[DefaultBinding],
    server: &[KeyboardBindingRule],
    action: &str,
) -> Vec<Chord> {
    let mut chords = Vec::new();
    let mut had_unreadable = false;
    for rule in server.iter().filter(|rule| rule.action == action) {
        match parse_chord(&rule.chord) {
            Some(chord) => chords.push(chord),
            None => had_unreadable = true,
        }
    }
    if !chords.is_empty() {
        return chords;
    }
    if had_unreadable || server.is_empty() {
        return defaults
            .iter()
            .filter(|(candidate, _)| *candidate == action)
            .filter_map(|(_, chord)| parse_chord(chord))
            .collect();
    }
    Vec::new()
}

/// All chords for one action after the server bindings have been read (spec 15 B236, B148, B149).
/// Falls back to defaults only when the server sent an unreadable rule for this action.
pub fn effective_chords_for_loaded_action(
    server: &[KeyboardBindingRule],
    action: &str,
) -> Vec<Chord> {
    let mut chords = Vec::new();
    let mut had_unreadable = false;
    for rule in server.iter().filter(|rule| rule.action == action) {
        let condition_ok = rule
            .condition
            .as_deref()
            .is_none_or(crate::binding_condition::condition_is_readable);
        match (parse_chord(&rule.chord), condition_ok) {
            (Some(chord), true) => chords.push(chord),
            _ => had_unreadable = true,
        }
    }
    if !chords.is_empty() {
        return chords;
    }
    if had_unreadable {
        return DEFAULT_BINDINGS
            .iter()
            .filter(|(candidate, _)| *candidate == action)
            .filter_map(|(_, chord)| parse_chord(chord))
            .collect();
    }
    Vec::new()
}

pub fn unreadable_binding_actions(bindings: &KeyboardBindings) -> Vec<String> {
    let mut actions = Vec::new();
    for rule in &bindings.effective {
        let known = DEFAULT_BINDINGS
            .iter()
            .any(|(action, _)| *action == rule.action);
        if !known || parse_chord(&rule.chord).is_some() {
            continue;
        }
        if !actions.contains(&rule.action) {
            actions.push(rule.action.clone());
        }
    }
    actions
}

fn is_modifier_token(token: &str) -> bool {
    matches!(
        token,
        TOKEN_PRIMARY | TOKEN_COMMAND | TOKEN_CONTROL | TOKEN_SHIFT | TOKEN_ALT
    )
}

fn apply_modifier(chord: &mut Chord, token: &str) -> Option<()> {
    if token.is_empty() || token.chars().any(char::is_whitespace) {
        return None;
    }
    match token.to_ascii_lowercase().as_str() {
        TOKEN_PRIMARY => chord.primary = true,
        TOKEN_COMMAND => chord.command = true,
        TOKEN_CONTROL => chord.control = true,
        TOKEN_SHIFT => chord.shift = true,
        TOKEN_ALT => chord.alt = true,
        _ => return None,
    }
    Some(())
}
