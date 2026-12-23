//! Pure keyboard binding rules for the local environment of spec 15 B29, B30, B236.
use crate::shortcuts::Chord;
use serde::Deserialize;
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
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KeyboardBindingRule {
    pub action: String,
    pub chord: String,
    #[serde(default)]
    pub condition: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KeyboardBindingProblem {
    pub kind: String,
    pub place: usize,
    pub message: String,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct KeyboardBindings {
    #[serde(default)]
    pub effective: Vec<KeyboardBindingRule>,
    #[serde(default)]
    pub problems: Vec<KeyboardBindingProblem>,
}
pub fn parse_chord(text: &str) -> Option<Chord> {
    let tokens: Vec<&str> = text.split(MODIFIER_SEPARATOR).map(str::trim).collect();
    let (key_token, modifier_tokens) = tokens.split_last()?;
    let key = key_token.to_lowercase();
    if key_token.is_empty()
        || key_token.chars().any(char::is_whitespace)
        || key.contains('-')
        || is_modifier_token(&key)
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
pub fn effective_chord_for_action(
    defaults: &[DefaultBinding],
    server: &[KeyboardBindingRule],
    action: &str,
) -> Option<Chord> {
    let from_server = server
        .iter()
        .filter(|rule| rule.action == action)
        .find_map(|rule| parse_chord(&rule.chord));
    if from_server.is_some() {
        return from_server;
    }
    defaults
        .iter()
        .filter(|(candidate, _)| *candidate == action)
        .find_map(|(_, chord)| parse_chord(chord))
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
