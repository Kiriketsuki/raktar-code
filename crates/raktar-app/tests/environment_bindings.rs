use raktar_app::environment_bindings::{
    DEFAULT_BINDINGS, KeyboardBindingRule, KeyboardBindings, effective_chords_for_action,
    parse_chord, parse_keyboard_bindings, unreadable_binding_actions,
};
use raktar_app::shortcuts::{
    Chord, Platform, chord_keybinding_text, effective_sidebar_toggle_chord,
    effective_sidebar_toggle_chords, shortcut_label,
};
use serde_json::json;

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
    assert_eq!(
        effective_sidebar_toggle_chord(None),
        Some(Chord::primary("b"))
    );
    assert_eq!(
        effective_sidebar_toggle_chords(None),
        vec![Chord::primary("b")]
    );
    assert_eq!(
        effective_sidebar_toggle_chord(Some(&KeyboardBindings::default())),
        None
    );
    let server = bindings(vec![rule("sidebar_show_hide", "primary+k")]);
    let from_server = effective_sidebar_toggle_chord(Some(&server)).expect("server chord");
    assert_eq!(from_server, parse_chord("primary+k").expect("chord"));
    assert_eq!(
        effective_sidebar_toggle_chords(Some(&server)),
        vec![from_server.clone()]
    );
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
fn y2_b30_b236_effective_chords_keep_order_and_drop_defaults_for_action() {
    let none: &[KeyboardBindingRule] = &[];
    let defaults = effective_chords_for_action(&DEFAULT_BINDINGS, none, "new_thread");
    assert_eq!(
        defaults,
        vec![
            parse_chord("primary+n").expect("chord"),
            parse_chord("primary+shift+o").expect("chord"),
        ]
    );
    let server = [
        rule("new_thread", "control+n"),
        rule("new_thread", "control+shift+o"),
        rule("sidebar_show_hide", "primary+k"),
    ];
    assert_eq!(
        effective_chords_for_action(&DEFAULT_BINDINGS, &server, "new_thread"),
        vec![
            parse_chord("control+n").expect("chord"),
            parse_chord("control+shift+o").expect("chord"),
        ]
    );
    assert_eq!(
        effective_chords_for_action(&DEFAULT_BINDINGS, &server, "sidebar_show_hide"),
        vec![parse_chord("primary+k").expect("chord")]
    );
    let unreadable = [rule("new_thread", "")];
    assert_eq!(
        effective_chords_for_action(&DEFAULT_BINDINGS, &unreadable, "new_thread"),
        defaults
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
        Some(Chord::primary("b"))
    );
    assert_eq!(
        unreadable_binding_actions(&server),
        vec!["sidebar_show_hide".to_string()]
    );
}

#[test]
fn y3_parse_keyboard_bindings_keeps_a_bad_rule_out_of_the_snapshot() {
    let value = json!({
        "effective": [
            {"action": "sidebar_show_hide", "chord": "primary+k"},
            {"action": "new_thread"},
            {"action": "stop_work", "chord": 7},
            "not-an-object"
        ],
        "problems": [{"kind": "unreadable-rule", "place": 1, "message": "bad rule"}, 5]
    });
    let parsed = parse_keyboard_bindings(value).expect("bindings");
    assert_eq!(parsed.effective.len(), 3);
    assert_eq!(parsed.problems.len(), 1);
    assert_eq!(
        unreadable_binding_actions(&parsed),
        vec!["new_thread".to_string(), "stop_work".to_string()]
    );
    assert_eq!(
        effective_chords_for_action(&DEFAULT_BINDINGS, &parsed.effective, "sidebar_show_hide"),
        vec![parse_chord("primary+k").expect("chord")]
    );
    assert_eq!(
        effective_chords_for_action(&DEFAULT_BINDINGS, &parsed.effective, "new_thread"),
        vec![
            parse_chord("primary+n").expect("chord"),
            parse_chord("primary+shift+o").expect("chord"),
        ]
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
    let minus = parse_chord("primary+-").expect("minus");
    assert!(minus.primary && minus.key == "-");
    let minus_word = parse_chord("primary+minus").expect("minus word");
    assert!(minus_word.primary && minus_word.key == "minus");
    let plus_word = parse_chord("primary+plus").expect("plus word");
    assert!(plus_word.primary && plus_word.key == "plus");
    for bad in [
        "",
        "primary+",
        "primary++",
        "primary+hyper+b",
        "primary+primary",
        "primary+a b",
    ] {
        assert_eq!(parse_chord(bad), None, "chord {bad:?} must be unreadable");
    }
}
