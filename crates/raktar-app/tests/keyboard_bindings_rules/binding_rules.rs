//! Integration tests for app keyboard binding rules of spec 15.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use raktar_app::binding_condition::{
    BindingConditionContext, CONDITION_MAX_BRACKET_DEPTH, CONDITION_MAX_NOT_RUN,
    condition_is_readable, conditions_equal, evaluate_condition,
};
use raktar_app::binding_dispatch::{
    KeyModifiers, ShortcutAction, binding_for_chord, binding_for_key_event, canonical_chord,
    chord_matches_key_event, default_binding_rules, default_bindings_for_action,
    effective_binding_rules, is_default_binding_for_action, reset_default_binding, rules_equal,
};
use raktar_app::binding_problem_notice::{
    BindingProblemNoticeTracker, UNREADABLE_BINDING_NOTICE_ID,
};
use raktar_app::environment_bindings::{
    CLOSE_PANEL_TAB_ACTION, DEFAULT_BINDING_DEFS, KeyboardBindingProblem, KeyboardBindingRule,
    KeyboardBindings, NEW_THREAD_ACTION, SIDEBAR_SHOW_HIDE_ACTION, SLICE_ONE_EDITABLE_ACTIONS,
    STOP_WORK_ACTION, WORK_PANEL_SHOW_HIDE_ACTION, parse_chord,
};
use raktar_app::notices::NoticeKind;
use raktar_app::shortcuts::Platform;

fn app_rule(action: &str, chord: &str, condition: Option<&str>) -> KeyboardBindingRule {
    KeyboardBindingRule {
        action: action.to_string(),
        chord: chord.to_string(),
        condition: condition.map(str::to_string),
    }
}

fn core_binding_rules_source() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../raktar-core/src/binding_rules.rs");
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

fn parse_core_str_consts(source: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in source.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("pub const ") else {
            continue;
        };
        let Some((name, tail)) = rest.split_once(": &str = \"") else {
            continue;
        };
        if let Some((value, _)) = tail.split_once("\";") {
            map.insert(name.trim().to_string(), value.to_string());
        }
    }
    map
}

fn resolve_core_str(token: &str, consts: &HashMap<String, String>) -> String {
    let trimmed = token.trim();
    if let Some(lit) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return lit.to_string();
    }
    consts
        .get(trimmed)
        .cloned()
        .unwrap_or_else(|| panic!("unknown core string token {trimmed:?}"))
}

fn parse_core_default_bindings(source: &str) -> Vec<KeyboardBindingRule> {
    let consts = parse_core_str_consts(source);
    let start = source
        .find("pub const BINDING_ACTIONS:")
        .expect("BINDING_ACTIONS start");
    let block = &source[start..];
    let end = block.find("];").expect("BINDING_ACTIONS end");
    let body = &block[..end];
    let mut out = Vec::new();
    for section in body.split("BindingAction {").skip(1) {
        let name_after = section.split_once("name:").expect("action name").1;
        let name_tok = name_after.split_once(',').expect("name comma").0;
        let action = resolve_core_str(name_tok, &consts);
        for call in section.split("binding(").skip(1) {
            let args = take_balanced_args(call);
            let (chord_tok, cond_tok) = args.split_once(',').expect("chord and condition");
            let chord = resolve_core_str(chord_tok, &consts);
            let cond_trimmed = cond_tok.trim().trim_end_matches(',').trim();
            let condition = if cond_trimmed == "None" {
                None
            } else {
                let inner = cond_trimmed
                    .strip_prefix("Some(")
                    .and_then(|rest| rest.strip_suffix(')'))
                    .expect("Some condition");
                Some(resolve_core_str(inner, &consts))
            };
            out.push(KeyboardBindingRule {
                action: action.clone(),
                chord,
                condition,
            });
        }
    }
    out
}

fn take_balanced_args(call: &str) -> &str {
    let mut depth = 1_usize;
    for (idx, ch) in call.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return &call[..idx];
                }
            }
            _ => {}
        }
    }
    panic!("unclosed binding(...) call")
}

fn problem(place: usize, message: &str) -> KeyboardBindingProblem {
    KeyboardBindingProblem {
        kind: "unreadable-rule".to_string(),
        place,
        message: message.to_string(),
    }
}

fn ctrl_modifiers() -> KeyModifiers {
    KeyModifiers {
        control: true,
        ..KeyModifiers::default()
    }
}

fn mac_cmd_modifiers() -> KeyModifiers {
    KeyModifiers {
        platform: true,
        ..KeyModifiers::default()
    }
}

#[test]
fn default_binding_defs_match_core_defaults() {
    let source = core_binding_rules_source();
    let app_defaults = default_binding_rules();
    let core_defaults = parse_core_default_bindings(&source);

    assert_eq!(DEFAULT_BINDING_DEFS.len(), core_defaults.len());
    assert_eq!(app_defaults, core_defaults);
    assert!(source.contains(&format!(
        "CONDITION_MAX_BRACKET_DEPTH: usize = {CONDITION_MAX_BRACKET_DEPTH};"
    )));
    assert!(source.contains(&format!(
        "CONDITION_MAX_NOT_RUN: usize = {CONDITION_MAX_NOT_RUN};"
    )));
    assert_eq!(SLICE_ONE_EDITABLE_ACTIONS, &[NEW_THREAD_ACTION]);
    assert!(source.contains("SLICE_ONE_EDITABLE_ACTIONS: &[&str] = &[NEW_THREAD_ACTION];"));

    for def in DEFAULT_BINDING_DEFS {
        let action = ShortcutAction::from_name(def.action);
        assert!(action.is_some());
        assert_eq!(action.map(ShortcutAction::as_str), Some(def.action));
    }

    assert_eq!(default_bindings_for_action(NEW_THREAD_ACTION).len(), 2);
    assert!(default_bindings_for_action("unknown_action").is_empty());
}

#[test]
fn parse_and_canonical_chord_match_core_cases() {
    let cases = [
        ("primary+-", Some("control+-"), Some("command+-")),
        (
            "primary+minus",
            Some("control+minus"),
            Some("command+minus"),
        ),
        ("primary+plus", Some("control+plus"), Some("command+plus")),
        ("primary+=", Some("control+="), Some("command+=")),
        ("primary+ö", Some("control+ö"), Some("command+ö")),
        ("primary+Ö", Some("control+ö"), Some("command+ö")),
        ("primary++", None, None),
        ("", None, None),
        ("primary+", None, None),
        ("primary+primary", None, None),
        ("primary+a b", None, None),
        (
            "shift+alt+control+command+primary+k",
            Some("alt+command+control+shift+k"),
            Some("alt+command+control+shift+k"),
        ),
        (
            "PRIMARY+SHIFT+O",
            Some("control+shift+o"),
            Some("command+shift+o"),
        ),
        ("escape", Some("escape"), Some("escape")),
    ];

    for (input, other_expected, mac_expected) in cases {
        assert_chord_matches_core(input, other_expected, mac_expected);
    }
}

fn assert_chord_matches_core(
    input: &str,
    other_expected: Option<&str>,
    mac_expected: Option<&str>,
) {
    assert_eq!(
        canonical_chord(input, Platform::Other).as_deref(),
        other_expected,
        "other canonical mismatch for {input:?}"
    );
    assert_eq!(
        canonical_chord(input, Platform::MacOs).as_deref(),
        mac_expected,
        "macos canonical mismatch for {input:?}"
    );
    assert_eq!(parse_chord(input).is_some(), other_expected.is_some());

    let probe_app = [app_rule(NEW_THREAD_ACTION, input, None)];
    let app_other = binding_for_chord(&probe_app, input, Platform::Other, |_| true);
    assert_eq!(app_other.is_some(), other_expected.is_some());

    let app_mac = binding_for_chord(&probe_app, input, Platform::MacOs, |_| true);
    assert_eq!(app_mac.is_some(), mac_expected.is_some());
}

#[test]
fn canonical_chord_keeps_minus_and_hyphen_distinct_while_event_aliases_match() {
    assert_ne!(
        canonical_chord("primary+-", Platform::Other),
        canonical_chord("primary+minus", Platform::Other)
    );

    let hyphen = parse_chord("primary+-").expect("valid hyphen chord");
    let minus = parse_chord("primary+minus").expect("valid minus chord");
    assert!(chord_matches_key_event(
        &hyphen,
        "minus",
        ctrl_modifiers(),
        Platform::Other
    ));
    assert!(chord_matches_key_event(
        &minus,
        "-",
        ctrl_modifiers(),
        Platform::Other
    ));
}

#[test]
fn event_matching_handles_key_aliases_unicode_and_function_modifier() {
    let plus = parse_chord("primary+plus").expect("valid plus chord");
    assert!(chord_matches_key_event(
        &plus,
        "+",
        mac_cmd_modifiers(),
        Platform::MacOs
    ));

    let space = parse_chord("primary+space").expect("valid space chord");
    assert!(chord_matches_key_event(
        &space,
        " ",
        ctrl_modifiers(),
        Platform::Other
    ));

    let enter = parse_chord("primary+return").expect("valid return chord");
    assert!(chord_matches_key_event(
        &enter,
        "enter",
        ctrl_modifiers(),
        Platform::Other
    ));

    let umlaut = parse_chord("primary+ö").expect("valid umlaut chord");
    assert!(chord_matches_key_event(
        &umlaut,
        "Ö",
        ctrl_modifiers(),
        Platform::Other
    ));

    let mut with_fn = ctrl_modifiers();
    with_fn.function = true;
    assert!(!chord_matches_key_event(
        &umlaut,
        "ö",
        with_fn,
        Platform::Other
    ));
}

#[test]
fn b236_b148_b149_server_list_counts_alone_after_load() {
    assert_eq!(effective_binding_rules(None), default_binding_rules());

    let empty = KeyboardBindings::default();
    assert!(effective_binding_rules(Some(&empty)).is_empty());

    let only_sidebar = KeyboardBindings {
        effective: vec![app_rule(SIDEBAR_SHOW_HIDE_ACTION, "primary+b", None)],
        problems: Vec::new(),
    };
    let effective = effective_binding_rules(Some(&only_sidebar));
    assert_eq!(effective.len(), 1);
    assert_eq!(effective[0].action, SIDEBAR_SHOW_HIDE_ACTION);

    let unreadable_new_thread = KeyboardBindings {
        effective: vec![
            app_rule(SIDEBAR_SHOW_HIDE_ACTION, "primary+b", None),
            app_rule(NEW_THREAD_ACTION, "primary++", None),
        ],
        problems: vec![problem(1, "bad chord")],
    };
    let fallback = effective_binding_rules(Some(&unreadable_new_thread));
    assert_eq!(fallback.len(), 3);
    assert_eq!(fallback[0].action, NEW_THREAD_ACTION);
    assert_eq!(fallback[1].action, NEW_THREAD_ACTION);
    assert_eq!(fallback[2].action, SIDEBAR_SHOW_HIDE_ACTION);

    let readable_and_unreadable = KeyboardBindings {
        effective: vec![
            app_rule(NEW_THREAD_ACTION, "primary+j", None),
            app_rule(NEW_THREAD_ACTION, "primary++", None),
        ],
        problems: vec![problem(1, "bad chord")],
    };
    let kept = effective_binding_rules(Some(&readable_and_unreadable));
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].chord, "primary+j");
}

#[test]
fn b236_unreadable_condition_triggers_action_fallback() {
    let bindings = KeyboardBindings {
        effective: vec![app_rule(
            CLOSE_PANEL_TAB_ACTION,
            "primary+w",
            Some("terminal_focused and"),
        )],
        problems: vec![problem(0, "bad condition")],
    };
    let effective = effective_binding_rules(Some(&bindings));
    assert_eq!(
        effective,
        default_bindings_for_action(CLOSE_PANEL_TAB_ACTION)
    );

    let unknown = KeyboardBindings {
        effective: vec![app_rule("custom_action", "primary++", None)],
        problems: vec![problem(0, "unknown and bad")],
    };
    assert!(effective_binding_rules(Some(&unknown)).is_empty());
}

#[test]
fn b150_a37_last_matching_binding_wins_and_primary_maps_to_control() {
    let effective = vec![
        app_rule(SIDEBAR_SHOW_HIDE_ACTION, "primary+k", None),
        app_rule(WORK_PANEL_SHOW_HIDE_ACTION, "control+k", None),
        app_rule(NEW_THREAD_ACTION, "primary+k", Some("terminal_focused")),
    ];
    let normal = BindingConditionContext::default();
    let winner = binding_for_key_event(&effective, "k", ctrl_modifiers(), Platform::Other, &normal);
    assert_eq!(
        winner.map(|rule| rule.action.as_str()),
        Some(WORK_PANEL_SHOW_HIDE_ACTION)
    );

    let terminal = BindingConditionContext {
        terminal_focused: true,
        ..BindingConditionContext::default()
    };
    let terminal_winner = binding_for_key_event(
        &effective,
        "k",
        ctrl_modifiers(),
        Platform::Other,
        &terminal,
    );
    assert_eq!(
        terminal_winner.map(|rule| rule.action.as_str()),
        Some(NEW_THREAD_ACTION)
    );

    let same_action = vec![
        app_rule(NEW_THREAD_ACTION, "primary+n", None),
        app_rule(NEW_THREAD_ACTION, "control+n", None),
    ];
    let chosen = binding_for_chord(&same_action, "primary+n", Platform::Other, |_| true);
    assert_eq!(chosen.map(|rule| rule.chord.as_str()), Some("control+n"));
}

#[test]
fn b152_a42_condition_parsing_and_context_evaluation() {
    let cases = [
        ("terminal_focused", true, false),
        ("terminal_not_focused", false, true),
        ("not terminal_focused", false, true),
        ("notnot terminal_focused", true, false),
        ("notnotnot terminal_focused", false, true),
        ("terminal_focused and preview_focused", false, false),
        ("terminal_focused or preview_not_focused", true, true),
        (
            "terminal_not_focused and preview_not_focused and (not editable_field_focused or empty_composer_focused)",
            false,
            true,
        ),
        ("unknown_flag", false, false),
    ];

    let terminal = BindingConditionContext {
        terminal_focused: true,
        ..BindingConditionContext::default()
    };
    let idle = BindingConditionContext::default();

    for (expr, expected_terminal, expected_idle) in cases {
        assert!(condition_is_readable(expr), "expected readable: {expr}");
        assert_eq!(
            evaluate_condition(expr, |name| terminal.name_is_true(name)),
            Some(expected_terminal)
        );
        assert_eq!(
            evaluate_condition(expr, |name| idle.name_is_true(name)),
            Some(expected_idle)
        );
        assert_eq!(terminal.evaluate_optional(Some(expr)), expected_terminal);
        assert_eq!(idle.evaluate_optional(Some(expr)), expected_idle);
    }

    assert!(idle.evaluate_optional(None));
    assert!(!condition_is_readable(""));
    assert!(!condition_is_readable("terminal_focused and"));
}

#[test]
fn b152_a42_condition_limits_and_equality() {
    let depth_ok = format!(
        "{}terminal_focused{}",
        "(".repeat(CONDITION_MAX_BRACKET_DEPTH),
        ")".repeat(CONDITION_MAX_BRACKET_DEPTH)
    );
    let depth_bad = format!(
        "{}terminal_focused{}",
        "(".repeat(CONDITION_MAX_BRACKET_DEPTH + 1),
        ")".repeat(CONDITION_MAX_BRACKET_DEPTH + 1)
    );
    assert!(condition_is_readable(&depth_ok));
    assert!(!condition_is_readable(&depth_bad));

    let not_ok = format!("{} terminal_focused", "not".repeat(CONDITION_MAX_NOT_RUN));
    let not_bad = format!(
        "{} terminal_focused",
        "not".repeat(CONDITION_MAX_NOT_RUN + 1)
    );
    assert!(condition_is_readable(&not_ok));
    assert!(!condition_is_readable(&not_bad));

    assert!(conditions_equal(None, None));
    assert!(!conditions_equal(None, Some("terminal_focused")));
    assert!(conditions_equal(
        Some("(terminal_focused and preview_focused) and editable_field_focused"),
        Some("terminal_focused and (preview_focused and editable_field_focused)")
    ));
    assert!(conditions_equal(
        Some("notnot terminal_focused"),
        Some("not not terminal_focused")
    ));
}

#[test]
fn b152_a42_rules_equal_and_default_detection() {
    let first = app_rule(
        NEW_THREAD_ACTION,
        "shift+primary+O",
        Some("((terminal_not_focused))"),
    );
    let second = app_rule(
        NEW_THREAD_ACTION,
        "primary+shift+o",
        Some("terminal_not_focused"),
    );
    assert!(rules_equal(&first, &second));
    assert!(is_default_binding_for_action(&first));

    let custom = app_rule(STOP_WORK_ACTION, "primary+x", None);
    assert!(!is_default_binding_for_action(&custom));
}

#[test]
fn b145_a41_reset_default_binding_matches_core_for_zero_to_three_rules() {
    let defaults = default_bindings_for_action(NEW_THREAD_ACTION);
    let d0 = defaults[0].clone();
    let d1 = defaults[1].clone();
    let extra = app_rule(NEW_THREAD_ACTION, "primary+j", Some("terminal_not_focused"));

    let states = vec![
        (vec![], d0.clone()),
        (vec![d0.clone()], d1.clone()),
        (vec![d1.clone()], d0.clone()),
        (vec![d0.clone(), d1.clone()], d0.clone()),
        (vec![d0.clone(), d1.clone(), extra], d0.clone()),
    ];

    for (state, expected) in states {
        assert_eq!(
            reset_default_binding(NEW_THREAD_ACTION, &state),
            Some(expected)
        );
    }

    assert!(reset_default_binding("unknown_action", &[]).is_none());
}

#[test]
fn b159_a43_notice_tracker_shows_first_problem_once_until_change_or_clear() {
    let mut tracker = BindingProblemNoticeTracker::new();
    assert!(tracker.observe_live(&[]).is_none());

    let first = [problem(0, "bad chord"), problem(1, "second issue")];
    let notice = tracker
        .observe_live(&first)
        .expect("first problem shows a notice");
    assert_eq!(notice.id, UNREADABLE_BINDING_NOTICE_ID);
    assert_eq!(notice.kind, NoticeKind::Warning);
    assert!(notice.is_timed());
    assert_eq!(
        notice.text,
        "An unreadable keyboard binding was ignored: bad chord"
    );

    // A reconnect does not call observe_live, so the same first message stays silent.
    assert!(tracker.observe_live(&first).is_none());

    let changed = [problem(0, "bad condition")];
    let second = tracker
        .observe_live(&changed)
        .expect("changed message shows a new notice");
    assert_eq!(
        second.text,
        "An unreadable keyboard binding was ignored: bad condition"
    );

    assert!(tracker.observe_live(&[]).is_none());
    let returned = tracker
        .observe_live(&changed)
        .expect("message returning after clear shows again");
    assert_eq!(returned.text, second.text);
}
