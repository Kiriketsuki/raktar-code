use raktar_app::environment_bindings::{
    DEFAULT_BINDINGS, KeyboardBindingRule, KeyboardBindings, effective_chord_for_action,
    parse_chord, unreadable_binding_actions,
};
use raktar_app::shortcuts::{
    Chord, Platform, chord_keybinding_text, effective_sidebar_toggle_chord, shortcut_label,
};
fn rule(action: &str, chord: &str) -> KeyboardBindingRule {
    KeyboardBindingRule {
        action: action.to_string(),
        chord: chord.to_string(),
        condition: None,
    }
}
fn bindings(effective: Vec<KeyboardBindingRule>) -> KeyboardBindings {
    KeyboardBindings {
        effective,
        problems: Vec::new(),
    }
}
#[test]
fn b30_b236_defaults_apply_until_the_server_bindings_are_read() {
    assert_eq!(effective_sidebar_toggle_chord(None), Chord::primary("b"));
    assert_eq!(
        effective_sidebar_toggle_chord(Some(&KeyboardBindings::default())),
        Chord::primary("b")
    );
    let server = bindings(vec![rule("sidebar_show_hide", "primary+k")]);
    let from_server = effective_sidebar_toggle_chord(Some(&server));
    assert_eq!(from_server, parse_chord("primary+k").expect("chord"));
    assert_eq!(shortcut_label(&from_server, Platform::MacOs), "Command+K");
    assert_eq!(shortcut_label(&from_server, Platform::Other), "Control+K");
    assert_eq!(
        chord_keybinding_text(&from_server, Platform::MacOs),
        "cmd-k"
    );
    assert_eq!(
        chord_keybinding_text(&from_server, Platform::Other),
        "ctrl-k"
    );
}
#[test]
fn b30_b236_effective_chord_takes_defaults_and_server_bindings_for_an_action() {
    let none: &[KeyboardBindingRule] = &[];
    assert_eq!(
        effective_chord_for_action(&DEFAULT_BINDINGS, none, "work_panel_show_hide"),
        parse_chord("primary+alt+b")
    );
    assert_eq!(
        effective_chord_for_action(&DEFAULT_BINDINGS, none, "new_thread"),
        parse_chord("primary+n")
    );
    let server = [rule("new_thread", "control+n")];
    assert_eq!(
        effective_chord_for_action(&DEFAULT_BINDINGS, &server, "new_thread"),
        parse_chord("control+n")
    );
}
#[test]
fn b236_unreadable_binding_keeps_default_and_names_only_the_action() {
    let server = bindings(vec![
        rule("sidebar_show_hide", "hyper+x"),
        rule("new_thread", "primary+n"),
        rule("other_action", "hyper+y"),
    ]);
    assert_eq!(
        effective_sidebar_toggle_chord(Some(&server)),
        Chord::primary("b")
    );
    assert_eq!(
        unreadable_binding_actions(&server),
        vec!["sidebar_show_hide".to_string()]
    );
}
#[test]
fn b151_b152_chord_text_parses_modifiers_and_rejects_bad_rules() {
    let full = parse_chord(" Primary + Command + Control + Shift + Alt + B ").expect("chord");
    assert!(
        full.primary && full.command && full.control && full.shift && full.alt && full.key == "b"
    );
    let escaped = parse_chord("escape").expect("escape");
    assert_eq!(escaped.key, "escape");
    assert!(!escaped.primary && !escaped.command && !escaped.control);
    for bad in [
        "",
        "primary+",
        "primary+hyper+b",
        "primary+b-",
        "primary+primary",
        "primary+a b",
    ] {
        assert_eq!(parse_chord(bad), None, "chord {bad:?} must be unreadable");
    }
}
