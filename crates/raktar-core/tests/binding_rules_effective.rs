mod binding_support;

use binding_support::{
    new_thread_primary as np, new_thread_rule as nt, new_thread_secondary as ns, problem_places,
    reset_command, rule, save, saved_stop_rules, saved_stop_state_with_unreadable_first, stop_rule,
};
use raktar_core::binding_rules::{
    BINDING_ACTIONS as ACTIONS, BINDING_LIST_FULL_REASON as FULL_REASON,
    BINDING_LIST_LIMIT as LIMIT, BINDING_PROBLEM_UNREADABLE_RULE_KIND as PROBLEM_KIND,
    BINDING_RULE_KIND as KIND, BINDING_RULE_RESET_EVENT as RESET_EVENT,
    BINDING_RULE_SAVED_EVENT as SAVED_EVENT, BindingAction, BindingPlatform, BindingReply,
    BindingState, CLOSE_PANEL_TAB_ACTION as CLOSE, DefaultBinding, NEW_THREAD_ACTION as NT,
    NEW_THREAD_DEFAULT_CONDITION as NTC, SIDEBAR_SHOW_HIDE_ACTION as SB,
    SIDEBAR_SHOW_HIDE_DEFAULT_CHORD as SB_CHORD, SLICE_ONE_EDITABLE_ACTIONS as EDITABLE,
    STOP_WORK_ACTION as STOP, STOP_WORK_DEFAULT_CONDITION as STOP_COND,
    WORK_PANEL_SHOW_HIDE_ACTION as WORK, WORK_PANEL_SHOW_HIDE_DEFAULT_CHORD as WORK_CHORD,
    binding_candidates_for_chord, binding_for_chord, decide, default_bindings,
    default_bindings_for_action, effective_bindings, effective_bindings_with_actions,
    evaluate_condition,
};

const OTHER: BindingPlatform = BindingPlatform::Other;
const MAC: BindingPlatform = BindingPlatform::MacOs;

#[test]
fn a37_default_effective_list_has_five_actions_and_table_defaults() {
    let names: Vec<&str> = ACTIONS.iter().map(|action| action.name).collect();
    assert_eq!(names, vec![SB, WORK, CLOSE, STOP, NT]);
    assert_eq!(EDITABLE, &[NT]);
    let expected = vec![
        rule(SB, SB_CHORD, None),
        rule(WORK, WORK_CHORD, None),
        rule(CLOSE, "primary+w", Some(NTC)),
        rule(STOP, "escape", Some(STOP_COND)),
        np(),
        ns(),
    ];
    assert_eq!(default_bindings(), expected);
    let effective = effective_bindings(&[]);
    assert_eq!(effective.bindings, expected);
    assert!(effective.problems.is_empty());
    assert_eq!(KIND, "binding_rule");
    assert_eq!(PROBLEM_KIND, "unreadable-rule");
    assert_eq!(FULL_REASON, "binding-list-full");
    assert_eq!(SAVED_EVENT, "environment.binding_rule_saved");
    assert_eq!(RESET_EVENT, "environment.binding_rule_reset");
}

#[test]
fn a37_effective_list_with_one_saved_rule_uses_defaults_once() {
    let saved = vec![nt("primary+k")];
    let effective = effective_bindings(&saved);
    assert_eq!(effective.bindings.len(), 5);
    assert_eq!(
        effective
            .bindings
            .iter()
            .filter(|rule| rule.action == NT)
            .count(),
        1
    );
    assert_eq!(effective.bindings.last(), saved.first());
}

#[test]
fn a37_effective_limit_at_253_and_256_stop_rules() {
    let at_253 = saved_stop_rules(253);
    let limited = effective_bindings(&at_253);
    assert_eq!(limited.bindings.len(), LIMIT);
    let head = vec![rule(CLOSE, "primary+w", Some(NTC)), np(), ns()];
    assert_eq!(limited.bindings.get(..3), Some(head.as_slice()));
    assert_eq!(limited.bindings.get(3..), Some(at_253.as_slice()));
    let at_256 = saved_stop_rules(256);
    let full = effective_bindings(&at_256);
    assert_eq!(full.bindings.len(), LIMIT);
    assert_eq!(full.bindings, at_256);
}

#[test]
fn a37_last_matching_rule_and_windows_primary_control() {
    let first = rule(STOP, "primary+x", None);
    let second = rule(SB, "primary+x", None);
    let effective = effective_bindings(&[first.clone(), second.clone()]);
    assert_eq!(
        binding_for_chord(&effective.bindings, "primary+x", OTHER, |_| true),
        Some(&second)
    );
    assert_eq!(
        binding_for_chord(&[second, first.clone()], "PRIMARY+X", OTHER, |_| true),
        Some(&first)
    );
    let primary = rule(SB, "primary+n", None);
    let control = rule(WORK, "control+n", None);
    let effective = effective_bindings(&[primary.clone(), control.clone()]);
    assert_eq!(
        binding_for_chord(&effective.bindings, "primary+n", OTHER, |_| true),
        Some(&control)
    );
    assert_eq!(
        binding_for_chord(&effective.bindings, "control+n", OTHER, |_| true),
        Some(&control)
    );
    assert_eq!(
        binding_for_chord(&effective.bindings, "primary+n", MAC, |_| true),
        Some(&primary)
    );
}

#[test]
fn b150_binding_for_chord_respects_condition_and_candidates_stay_in_order() {
    let first = rule(STOP, "primary+x", Some("alpha"));
    let second = rule(SB, "primary+x", Some("beta"));
    let third = rule(WORK, "primary+x", Some("gamma"));
    let effective = [first.clone(), second.clone(), third.clone()];
    let candidates = binding_candidates_for_chord(&effective, "primary+x", OTHER);
    assert_eq!(candidates, vec![&first, &second, &third]);
    let alpha = |condition: Option<&str>| {
        condition.is_none_or(|text| evaluate_condition(text, |name| name == "alpha") == Some(true))
    };
    assert_eq!(
        binding_for_chord(&effective, "primary+x", OTHER, alpha),
        Some(&first)
    );
    let beta = |condition: Option<&str>| {
        condition.is_none_or(|text| evaluate_condition(text, |name| name == "beta") == Some(true))
    };
    assert_eq!(
        binding_for_chord(&effective, "primary+x", OTHER, beta),
        Some(&second)
    );
    let gamma = |condition: Option<&str>| {
        condition.is_none_or(|text| evaluate_condition(text, |name| name == "gamma") == Some(true))
    };
    assert_eq!(
        binding_for_chord(&effective, "primary+x", OTHER, gamma),
        Some(&third)
    );
    let none = |condition: Option<&str>| condition.is_none();
    assert_eq!(
        binding_for_chord(&effective, "primary+x", OTHER, none),
        None
    );
    assert_eq!(
        evaluate_condition("not (alpha and beta) or gamma", |name| name == "gamma"),
        Some(true)
    );
    assert_eq!(evaluate_condition("not (alpha", |_| true), None);
}

#[test]
fn a43_unreadable_rules_problems_in_save_and_reset_replies() {
    let readable = rule(SB, "primary+x", None);
    let default_sidebar = rule(SB, SB_CHORD, None);
    let (state, _) = save(
        &BindingState::default(),
        0,
        readable.clone(),
        Some(default_sidebar),
    )
    .expect("save readable");
    let bad_chord = rule(STOP, "primary+n+o", None);
    let (state, _) = save(&state, 1, bad_chord.clone(), None).expect("save bad chord");
    let bad_condition = rule(WORK, "primary+y", Some("not (alpha"));
    let (state, decision) =
        save(&state, 2, bad_condition.clone(), None).expect("save bad condition");
    let BindingReply::Saved {
        effective,
        problems,
    } = &decision.reply
    else {
        panic!("save reply expected");
    };
    assert!(effective.contains(&readable));
    assert_eq!(problems.len(), 2);
    assert_eq!(problems[0].kind, PROBLEM_KIND);
    assert_eq!((problems[0].place, problems[1].place), (1, 2));
    assert!(problems[0].message.contains(STOP));
    assert!(problems[0].message.contains("primary+n+o"));
    assert!(problems[0].message.contains("chord"));
    assert!(problems[1].message.contains(WORK));
    assert!(problems[1].message.contains("primary+y"));
    assert!(problems[1].message.contains("condition"));
    let reset_default = rule(SB, "primary+b", None);
    let decision = decide(&state, &reset_command(3, reset_default, bad_chord), 4).expect("reset");
    let BindingReply::Reset { problems, .. } = &decision.reply else {
        panic!("reset reply expected");
    };
    assert_eq!(
        problems
            .iter()
            .map(|problem| problem.place)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
    let next = binding_support::apply_decision(state, &decision).expect("apply reset");
    assert_eq!(effective_bindings(next.saved()).problems.len(), 2);
}

#[test]
fn a44_unreadable_save_keeps_defaults_and_adds_none() {
    let unreadable = rule(NT, "primary+n+o", Some(NTC));
    let (state, decision) =
        save(&BindingState::default(), 0, unreadable.clone(), None).expect("unreadable save");
    assert_eq!(state.saved(), std::slice::from_ref(&unreadable));
    let BindingReply::Saved { problems, .. } = &decision.reply else {
        panic!("save reply expected");
    };
    assert_eq!((problems.len(), problems[0].place), (1, 0));
    let effective = effective_bindings(state.saved());
    assert_eq!(effective.problems.len(), 1);
    for default in default_bindings_for_action(NT).expect("new thread defaults") {
        assert!(effective.bindings.contains(&default));
    }
    assert!(!effective.bindings.contains(&unreadable));
}

#[test]
fn a44_readable_save_backfills_defaults_around_unreadable() {
    let unreadable = rule(NT, "primary+n+o", Some(NTC));
    let (state, _) =
        save(&BindingState::default(), 0, unreadable.clone(), None).expect("unreadable save");
    assert_eq!(problem_places(&state), vec![0]);
    let readable = nt("primary+k");
    let (state, _) = save(&state, 1, readable.clone(), None).expect("readable save");
    let expected = vec![np(), ns(), unreadable.clone(), readable.clone()];
    assert_eq!(state.saved(), expected.as_slice());
    let effective = effective_bindings(state.saved());
    assert_eq!(
        (effective.problems.len(), effective.problems[0].place),
        (1, 2)
    );
    assert!(effective.bindings.contains(&readable));
    assert!(!effective.bindings.contains(&unreadable));
}

#[test]
fn a44_save_and_reset_naming_unreadable_stay_and_repeat() {
    let unreadable = rule(STOP, "primary+n+o", None);
    let (state, _) =
        save(&BindingState::default(), 0, unreadable.clone(), None).expect("unreadable save");
    let readable = rule(SB, "primary+x", None);
    let (state, _) =
        save(&state, 1, readable, Some(unreadable.clone())).expect("save naming unreadable");
    assert!(state.saved().contains(&unreadable));
    let reset_default = rule(SB, SB_CHORD, None);
    let (state, _) = binding_support::reset(&state, 2, reset_default, unreadable.clone())
        .expect("reset naming unreadable");
    assert!(state.saved().contains(&unreadable));
    let (state, _) = save(&state, 3, unreadable.clone(), None).expect("repeat unreadable");
    assert_eq!(
        state
            .saved()
            .iter()
            .filter(|rule| *rule == &unreadable)
            .count(),
        2
    );
    assert_eq!(state.saved().last(), Some(&unreadable));
}

#[test]
fn a44_drop_at_full_and_unknown_action() {
    let (state, unreadable) = saved_stop_state_with_unreadable_first();
    assert_eq!(state.saved().len(), LIMIT);
    assert_eq!(state.saved().first(), Some(&unreadable));
    let next = stop_rule(255);
    let (state, decision) = save(&state, 0, next.clone(), None).expect("save over full list");
    assert_eq!(decision.dropped_rule_count, 1);
    assert!(!state.saved().contains(&unreadable));
    assert_eq!(state.saved().len(), LIMIT);
    assert_eq!(state.saved().last(), Some(&next));
    assert!(effective_bindings(state.saved()).problems.is_empty());
    let unknown = rule("future_action", "primary+k", None);
    let absent = effective_bindings(std::slice::from_ref(&unknown));
    assert_eq!(absent.problems.len(), 1);
    assert!(absent.problems[0].message.contains("future_action"));
    assert!(absent.problems[0].message.contains("primary+k"));
    assert!(absent.problems[0].message.contains("action"));
    let actions: &[BindingAction] = &[BindingAction {
        name: "future_action",
        defaults: &[],
    }];
    let known = effective_bindings_with_actions(std::slice::from_ref(&unknown), actions);
    assert!(known.problems.is_empty());
    assert_eq!(known.bindings, vec![unknown]);
}

#[test]
fn a41_new_default_bindings_and_saved_rules_stay() {
    let empty = BindingState::default();
    assert!(empty.saved().is_empty());
    assert_eq!(
        effective_bindings(empty.saved()).bindings,
        default_bindings()
    );
    let saved = vec![rule(SB, "primary+q", None)];
    const ACTIONS: &[BindingAction] = &[
        BindingAction {
            name: SB,
            defaults: &[DefaultBinding {
                chord: "primary+z",
                condition: None,
            }],
        },
        BindingAction {
            name: NT,
            defaults: &[
                DefaultBinding {
                    chord: "primary+y",
                    condition: None,
                },
                DefaultBinding {
                    chord: "primary+shift+o",
                    condition: Some(NTC),
                },
            ],
        },
    ];
    let effective = effective_bindings_with_actions(&saved, ACTIONS);
    assert!(effective.bindings.contains(&saved[0]));
    let ids: Vec<(&str, &str)> = effective
        .bindings
        .iter()
        .map(|r| (r.action.as_str(), r.chord.as_str()))
        .collect();
    assert!(ids.contains(&(NT, "primary+y")));
    assert!(!ids.contains(&(SB, "primary+z")));
    assert!(effective.problems.is_empty());
}
