mod binding_support;

use binding_support::{
    RowTable, new_thread_primary as np, new_thread_rule as nt, new_thread_secondary as ns, reset,
    reset_with_choice, rule, save, saved_stop_rules, saved_stop_state, stop_default, stop_rule,
};
use raktar_core::binding_rules::{
    BINDING_LIST_FULL_REASON as FULL_REASON, BINDING_LIST_LIMIT as LIMIT,
    BINDING_RULE_RESET_EVENT as RESET_EVENT, BINDING_RULE_SAVED_EVENT as SAVED_EVENT,
    BindingDecision, BindingPlatform, BindingReply, BindingRuleError as Error, BindingState,
    NEW_THREAD_ACTION as NT, SIDEBAR_SHOW_HIDE_ACTION as SB,
    SIDEBAR_SHOW_HIDE_DEFAULT_CHORD as SB_CHORD, STOP_WORK_ACTION as STOP,
    STOP_WORK_DEFAULT_CONDITION as STC, binding_for_chord, effective_bindings,
};

fn change_primary_to_k(
    state: &BindingState,
    seq: usize,
) -> Result<(BindingState, BindingDecision), Error> {
    save(state, seq, nt("primary+k"), Some(np()))
}

#[test]
fn a39_saved_list_order_append_and_replace() {
    let first = stop_rule(0);
    let second = stop_rule(1);
    let third = stop_rule(2);
    let (state, decision) = save(
        &BindingState::default(),
        0,
        first.clone(),
        Some(stop_default()),
    )
    .expect("first save");
    assert_eq!(state.saved(), std::slice::from_ref(&first));
    let event = decision.events.first().expect("save event");
    assert_eq!(event.event_type, SAVED_EVENT);
    assert_eq!(event.stream_position, 1);
    assert_eq!(event.command_id.as_deref(), Some("cmd-0"));
    assert_eq!(event.event_id, "evt-0");
    assert!(matches!(decision.reply, BindingReply::Saved { .. }));
    assert_eq!(decision.read_model_changes.len(), 1);
    let (state, _) = save(&state, 1, second.clone(), None).expect("append save");
    assert_eq!(state.saved(), &[first.clone(), second.clone()]);
    let (state, _) = save(&state, 2, third.clone(), Some(first)).expect("replace save");
    assert_eq!(state.saved(), &[second, third]);
}

#[test]
fn a39_equal_rule_ignores_chord_parts_and_condition_brackets() {
    let first = rule(STOP, "primary+shift+m", Some(STC));
    let second = stop_rule(1);
    let (state, _) =
        save(&BindingState::default(), 0, first, Some(stop_default())).expect("first save");
    let (state, _) = save(&state, 1, second.clone(), None).expect("second save");
    let condition = format!("(({STC}))");
    let variant = rule(STOP, "SHIFT+PRIMARY+M", Some(condition.as_str()));
    let (state, _) = save(&state, 2, variant.clone(), None).expect("equal save");
    assert_eq!(state.saved(), &[second, variant.clone()]);
    let (state, _) = save(&state, 3, variant.clone(), None).expect("repeat equal save");
    assert_eq!(state.saved().len(), 2);
    assert_eq!(state.saved().last(), Some(&variant));
}

#[test]
fn a39_equal_rule_ignores_unicode_key_letter_case() {
    let upper = rule(STOP, "primary+Ö", None);
    let lower = rule(STOP, "primary+ö", None);
    let (state, _) =
        save(&BindingState::default(), 0, upper, Some(stop_default())).expect("upper key");
    let (state, _) = save(&state, 1, lower.clone(), None).expect("lower key is equal");
    assert_eq!(state.saved(), std::slice::from_ref(&lower));
    let effective = effective_bindings(state.saved());
    assert_eq!(
        binding_for_chord(
            &effective.bindings,
            "primary+Ö",
            BindingPlatform::Other,
            |_| true
        ),
        Some(&lower)
    );
    let parsed = rule(STOP, "primary+Ö", Some("alpha"));
    let (state, _) =
        save(&BindingState::default(), 0, parsed, Some(stop_default())).expect("condition case");
    let variant = rule(STOP, "PRIMARY+ö", Some("(alpha)"));
    let (state, _) = save(&state, 1, variant.clone(), None).expect("unicode equal save");
    assert_eq!(state.saved(), std::slice::from_ref(&variant));
}

#[test]
fn a39_condition_name_order_makes_distinct_rule() {
    let first = rule(STOP, "primary+f0", Some("alpha and beta"));
    let second = rule(STOP, "primary+f0", Some("beta and alpha"));
    let (state, _) = save(
        &BindingState::default(),
        0,
        first.clone(),
        Some(stop_default()),
    )
    .expect("first condition order");
    let (state, _) = save(&state, 1, second.clone(), None).expect("swapped condition order");
    assert_eq!(state.saved(), &[first, second]);
    let effective = effective_bindings(state.saved());
    assert!(effective.problems.is_empty());
    assert_eq!(
        effective
            .bindings
            .iter()
            .filter(|rule| rule.action == STOP)
            .count(),
        2
    );
}

#[test]
fn a39_list_full_drops_first_rule_and_counts_drop() {
    let state = saved_stop_state(255);
    let next = stop_rule(255);
    let (state, decision) = save(&state, 0, next.clone(), None).expect("fill list");
    assert_eq!(decision.dropped_rule_count, 0);
    assert_eq!(state.saved().len(), LIMIT);
    assert_eq!(state.saved().first(), Some(&stop_rule(0)));
    assert_eq!(state.saved().last(), Some(&next));
    let overflow = stop_rule(256);
    let (state, decision) = save(&state, 1, overflow.clone(), None).expect("overflow save");
    assert_eq!(decision.dropped_rule_count, 1);
    assert_eq!(state.saved().len(), LIMIT);
    assert_eq!(state.saved().first(), Some(&stop_rule(1)));
    assert_eq!(state.saved().last(), Some(&overflow));
}

#[test]
fn a40_first_new_thread_save_backfills_defaults_at_start() {
    let binding = nt("primary+k");
    let expected = vec![np(), ns(), binding.clone()];
    let (state, decision) =
        save(&BindingState::default(), 0, binding.clone(), None).expect("new thread save");
    assert_eq!(state.saved(), expected.as_slice());
    assert_eq!(decision.dropped_rule_count, 0);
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

#[test]
fn a40_default_backfill_at_254_stop_rules_fits() {
    let state = saved_stop_state(254);
    let binding = nt("primary+k");
    let (state, decision) = change_primary_to_k(&state, 0).expect("save fits with backfill");
    assert_eq!(decision.dropped_rule_count, 0);
    assert_eq!(state.saved().len(), LIMIT);
    assert_eq!(state.saved().first(), Some(&ns()));
    assert_eq!(state.saved().last(), Some(&binding));
    assert_eq!(
        state.saved().get(1..255),
        Some(saved_stop_rules(254).as_slice())
    );
}

#[test]
fn a40_default_backfill_at_255_stop_rules_fails_list_full() {
    let state = saved_stop_state(255);
    let error = change_primary_to_k(&state, 0).expect_err("backfill does not fit");
    assert_eq!(error, Error::BindingListFull);
    assert_eq!(FULL_REASON, "binding-list-full");
    assert_eq!(state.saved().len(), 255);
}

#[test]
fn a40_at_256_stop_rules_save_succeeds_without_backfill() {
    let state = saved_stop_state(256);
    let binding = nt("primary+k");
    let (state, decision) = change_primary_to_k(&state, 0).expect("full list save");
    assert_eq!(decision.dropped_rule_count, 1);
    assert_eq!(state.saved().len(), LIMIT);
    assert_eq!(state.saved().first(), Some(&stop_rule(1)));
    assert_eq!(state.saved().last(), Some(&binding));
    assert_eq!(
        state
            .saved()
            .iter()
            .filter(|rule| rule.action == NT)
            .count(),
        1
    );
    assert!(!state.saved().contains(&ns()));
}

#[test]
fn a41_edit_and_reset_sequence_moves_rules() {
    let k = nt("primary+k");
    let l = nt("primary+l");
    let primary = np();
    let secondary = ns();
    let (state, _) = save(
        &BindingState::default(),
        0,
        k.clone(),
        Some(primary.clone()),
    )
    .expect("first edit");
    assert_eq!(state.saved(), &[secondary.clone(), k.clone()]);
    let (state, _) = save(&state, 1, l.clone(), Some(secondary.clone())).expect("second edit");
    assert_eq!(state.saved(), &[k.clone(), l.clone()]);
    let (state, _, used) = reset_with_choice(&state, 2, k).expect("reset first rule");
    assert_eq!(used, primary);
    assert_eq!(state.saved(), &[l.clone(), primary.clone()]);
    let (state, _, used) = reset_with_choice(&state, 3, l).expect("reset second rule");
    assert_eq!(used, secondary);
    assert_eq!(state.saved(), &[primary, secondary]);
}

#[test]
fn a41_reset_third_rule_returns_defaults_order() {
    let k = nt("primary+k");
    let third = nt("primary+t");
    let primary = np();
    let secondary = ns();
    let (state, _) = save(&BindingState::default(), 0, k.clone(), Some(primary)).expect("edit k");
    let (state, _, used) = reset_with_choice(&state, 1, k).expect("reset to save defaults");
    assert_eq!(used, np());
    assert_eq!(state.saved(), &[secondary.clone(), np()]);
    let (state, _) = save(&state, 2, third.clone(), None).expect("save third rule");
    let (state, _, used) = reset_with_choice(&state, 3, third).expect("reset third rule");
    assert_eq!(used, np());
    assert_eq!(state.saved(), &[secondary, np()]);
}

#[test]
fn issue_164_two_saves_keep_one_row_per_saved_entry() {
    let b = rule(SB, "primary+x", None);
    let d = rule(SB, SB_CHORD, None);
    let (state, first) =
        save(&BindingState::default(), 0, b.clone(), Some(d.clone())).expect("save B with D");
    assert_eq!(
        first.events.first().map(|event| event.event_type.as_str()),
        Some(SAVED_EVENT)
    );
    let mut rows = RowTable::default();
    rows.apply(&first);
    assert_eq!(state.saved(), std::slice::from_ref(&b));
    assert_eq!(rows.row_count(), 1);
    assert_eq!(rows.decoded_rules(), state.saved());
    let (state, second) = save(&state, 1, d.clone(), None).expect("save D");
    rows.apply(&second);
    assert_eq!(state.saved(), &[b.clone(), d.clone()]);
    assert_eq!(rows.row_count(), 2);
    assert_eq!(rows.keys().len(), 2);
    assert_eq!(rows.decoded_rules(), state.saved());
    let (state, third) = reset(&state, 2, d.clone(), b).expect("reset B");
    assert_eq!(
        third.events.first().map(|event| event.event_type.as_str()),
        Some(RESET_EVENT)
    );
    rows.apply(&third);
    assert_eq!(state.saved(), std::slice::from_ref(&d));
    assert_eq!(rows.row_count(), 1);
    assert_eq!(rows.keys().len(), state.saved().len());
    assert_eq!(rows.decoded_rules(), state.saved());
}
