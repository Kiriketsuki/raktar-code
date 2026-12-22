mod binding_support;

use binding_support::{
    new_thread_primary as np, new_thread_rule as nt, reset_command, rule, save, save_command,
    saved_stop_state, stop_default,
};
use raktar_core::binding_rules::{
    BINDING_RULE_RESET_EVENT as RESET_EVENT, BINDING_RULE_SAVED_EVENT as SAVED_EVENT,
    BindingPlatform as Platform, BindingReply, BindingRule, BindingRuleError as Error,
    BindingState, CHORD_LENGTH_LIMIT as CHORD_LIMIT, CONDITION_LENGTH_LIMIT as COND_LIMIT,
    NEW_THREAD_ACTION as NT, NEW_THREAD_DEFAULT_CONDITION as NTC, SIDEBAR_SHOW_HIDE_ACTION as SB,
    SIDEBAR_SHOW_HIDE_DEFAULT_CHORD as SB_CHORD, STOP_WORK_ACTION as STOP, apply,
    binding_for_chord, decide, effective_bindings, rebuild,
};
use raktar_messages::to_text;

#[test]
fn a38_accepts_chord_64_and_condition_256_ascii() {
    let chord = "a".repeat(CHORD_LIMIT);
    let (state, _) = save(
        &BindingState::default(),
        0,
        rule(STOP, chord.as_str(), None),
        Some(stop_default()),
    )
    .expect("64 unit chord");
    assert_eq!(
        state.saved().first().map(|r| r.chord.as_str()),
        Some(chord.as_str())
    );
    let condition = "c".repeat(COND_LIMIT);
    let (state, _) = save(
        &BindingState::default(),
        0,
        rule(STOP, "primary+m", Some(condition.as_str())),
        Some(stop_default()),
    )
    .expect("256 unit condition");
    assert_eq!(
        state.saved().first().and_then(|r| r.condition.as_deref()),
        Some(condition.as_str())
    );
}

#[test]
fn a38_chord_limit_counts_utf16_code_units() {
    let chord_64 = "😀".repeat(32);
    let (state, _) = save(
        &BindingState::default(),
        0,
        rule(STOP, chord_64.as_str(), None),
        Some(stop_default()),
    )
    .expect("64 UTF-16 unit chord");
    assert_eq!(state.saved().len(), 1);
    let chord_65 = format!("{chord_64}a");
    let error = decide(
        &BindingState::default(),
        &save_command(0, rule(STOP, chord_65.as_str(), None), Some(stop_default())),
        1,
    )
    .expect_err("65 UTF-16 unit chord");
    assert_eq!(
        error,
        Error::ChordOutOfRange {
            units: 65,
            limit: CHORD_LIMIT
        }
    );
}

#[test]
fn a38_condition_limit_counts_utf16_code_units() {
    let condition_256 = "😀".repeat(128);
    let (state, _) = save(
        &BindingState::default(),
        0,
        rule(STOP, "primary+m", Some(condition_256.as_str())),
        Some(stop_default()),
    )
    .expect("256 UTF-16 unit condition");
    assert_eq!(state.saved().len(), 1);
    let condition_257 = format!("{condition_256}a");
    let error = decide(
        &BindingState::default(),
        &save_command(
            0,
            rule(STOP, "primary+m", Some(condition_257.as_str())),
            Some(stop_default()),
        ),
        1,
    )
    .expect_err("257 UTF-16 unit condition");
    assert_eq!(
        error,
        Error::ConditionOutOfRange {
            units: 257,
            limit: COND_LIMIT
        }
    );
}

#[test]
fn a38_trims_chord_and_condition_but_not_action() {
    let default = rule(SB, SB_CHORD, None);
    let padded = rule(SB, "  primary+k  ", Some("  terminal_not_focused  "));
    let (state, _) = save(&BindingState::default(), 0, padded, Some(default)).expect("trim save");
    assert_eq!(
        state.saved(),
        &[rule(SB, "primary+k", Some("terminal_not_focused"))]
    );
    let error = decide(
        &BindingState::default(),
        &save_command(1, rule(" new_thread", "primary+k", None), None),
        1,
    )
    .expect_err("leading space action");
    assert_eq!(
        error,
        Error::UnknownAction {
            action: " new_thread".into()
        }
    );
    let error = decide(
        &BindingState::default(),
        &save_command(2, rule("new_thread ", "primary+k", None), None),
        1,
    )
    .expect_err("trailing space action");
    assert!(matches!(error, Error::UnknownAction { .. }));
}

#[test]
fn a38_refuses_blank_chord_unknown_action_and_action_case() {
    let state = BindingState::default();
    let cases = [
        (
            rule(STOP, "   ", None),
            Error::ChordOutOfRange {
                units: 0,
                limit: CHORD_LIMIT,
            },
        ),
        (
            rule(STOP, "primary+k", Some("   ")),
            Error::ConditionOutOfRange {
                units: 0,
                limit: COND_LIMIT,
            },
        ),
        (
            rule("unknown_action", "primary+k", None),
            Error::UnknownAction {
                action: "unknown_action".into(),
            },
        ),
        (
            rule("New_Thread", "primary+k", None),
            Error::UnknownAction {
                action: "New_Thread".into(),
            },
        ),
    ];
    for (index, (binding, expected)) in cases.into_iter().enumerate() {
        let error =
            decide(&state, &save_command(index, binding, None), 1).expect_err("refused save");
        assert_eq!(error, expected);
    }
}

#[test]
fn a38_checks_replaced_rule_limits_and_action() {
    let good = rule(STOP, "primary+k", None);
    let long_chord = "a".repeat(CHORD_LIMIT + 1);
    let long_condition = "c".repeat(COND_LIMIT + 1);
    let cases = [
        (
            rule(STOP, long_chord.as_str(), None),
            Error::ChordOutOfRange {
                units: 65,
                limit: CHORD_LIMIT,
            },
        ),
        (
            rule(STOP, "primary+b", Some(long_condition.as_str())),
            Error::ConditionOutOfRange {
                units: 257,
                limit: COND_LIMIT,
            },
        ),
        (
            rule("unknown_action", "primary+b", None),
            Error::UnknownAction {
                action: "unknown_action".into(),
            },
        ),
    ];
    for (replaced, expected) in cases {
        let error = decide(
            &BindingState::default(),
            &save_command(0, good.clone(), Some(replaced)),
            1,
        )
        .expect_err("refused save");
        assert_eq!(error, expected);
    }
}

#[test]
fn a38_length_check_runs_before_count_check() {
    let state = saved_stop_state(255);
    let overlong = rule(NT, &"a".repeat(CHORD_LIMIT + 1), Some(NTC));
    let error =
        decide(&state, &save_command(0, overlong, Some(np())), 1).expect_err("length first");
    assert_eq!(
        error,
        Error::ChordOutOfRange {
            units: 65,
            limit: CHORD_LIMIT
        }
    );
    let unknown = rule("unknown_action", "primary+k", Some(NTC));
    let error = decide(&state, &save_command(1, unknown, Some(np())), 1).expect_err("action first");
    assert!(matches!(error, Error::UnknownAction { .. }));
}

fn check_save_and_readability(binding: BindingRule, readable: bool) -> BindingState {
    let (state, decision) =
        save(&BindingState::default(), 0, binding.clone(), None).expect("save succeeds");
    if readable {
        let BindingReply::Saved {
            effective,
            problems,
        } = &decision.reply
        else {
            panic!("save reply expected");
        };
        assert!(problems.is_empty());
        assert!(effective.contains(&binding));
    }
    let effective = effective_bindings(std::slice::from_ref(&binding));
    assert_eq!(effective.problems.is_empty(), readable, "{binding:?}");
    assert_eq!(
        effective.bindings.contains(&binding),
        readable,
        "{binding:?}"
    );
    state
}

#[test]
fn a42_readable_rules_and_unreadable_forms() {
    let chord = "primary+command+control+shift+alt+k";
    let boolean = "not (alpha and beta) or (gamma and not delta)";
    let full = rule(SB, chord, Some(boolean));
    check_save_and_readability(full.clone(), true);
    let effective = effective_bindings(std::slice::from_ref(&full));
    assert_eq!(
        binding_for_chord(&effective.bindings, chord, Platform::Other, |_| true),
        Some(&full)
    );
    check_save_and_readability(rule(SB, "primary+n+o", None), false);
    check_save_and_readability(rule(SB, "primary+", None), false);
    check_save_and_readability(rule(SB, "shift", None), false);
    let brackets_64 = format!("{}alpha{}", "(".repeat(64), ")".repeat(64));
    let brackets_65 = format!("{}alpha{}", "(".repeat(65), ")".repeat(65));
    check_save_and_readability(rule(SB, "primary+k", Some(brackets_64.as_str())), true);
    check_save_and_readability(rule(SB, "primary+k", Some(brackets_65.as_str())), false);
    let nots_64 = format!("{} alpha", "not".repeat(64));
    let nots_65 = format!("{} alpha", "not".repeat(65));
    check_save_and_readability(rule(SB, "primary+k", Some(nots_64.as_str())), true);
    check_save_and_readability(rule(SB, "primary+k", Some(nots_65.as_str())), false);
}

#[test]
fn binding_rule_rebuild_from_event_text_equals_incremental_apply() {
    let k = nt("primary+k");
    let unreadable = rule(STOP, "primary+n+o", None);
    let primary = np();
    let commands = vec![
        save_command(0, k.clone(), Some(primary.clone())),
        save_command(1, unreadable.clone(), None),
        save_command(2, primary.clone(), None),
        reset_command(3, primary, k),
    ];
    let mut state = BindingState::default();
    let mut event_texts = Vec::new();
    let mut position = 0u64;
    for command in &commands {
        position += 1;
        let decision = decide(&state, command, position).expect("decide command");
        for event in &decision.events {
            assert!(
                event.event_type == SAVED_EVENT || event.event_type == RESET_EVENT,
                "unexpected event type {}",
                event.event_type
            );
            state = apply(state, event).expect("apply event");
            event_texts.push(to_text(event).expect("encode event"));
        }
        assert_eq!(
            decision.events.first().map(|event| event.stream_position),
            Some(position)
        );
    }
    let rebuilt = rebuild(&event_texts).expect("rebuild state");
    assert_eq!(rebuilt, state);
    assert!(
        rebuilt
            .saved()
            .iter()
            .any(|rule| rule.chord == "primary+n+o")
    );
}
