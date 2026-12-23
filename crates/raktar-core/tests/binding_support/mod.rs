#![allow(dead_code)]

use std::collections::BTreeMap;

use raktar_core::binding_rules::{
    BINDING_RULE_KIND, BindingCommand, BindingDecision, BindingRule, BindingRuleError,
    BindingState, NEW_THREAD_ACTION, NEW_THREAD_DEFAULT_CONDITION, NEW_THREAD_PRIMARY_CHORD,
    NEW_THREAD_SECONDARY_CHORD, ResetBindingRule, STOP_WORK_ACTION, STOP_WORK_DEFAULT_CHORD,
    STOP_WORK_DEFAULT_CONDITION, SaveBindingRule, apply, decide, decode_saved_binding_rule,
    effective_bindings, reset_default_binding,
};
use raktar_messages::ReadModelChange;

pub const STREAM: &str = "environment:env-1";
pub const TIME: &str = "2026-12-21T16:00:00Z";
const READABLE_AFTER_UNREADABLE: usize = 254;

pub fn rule(action: &str, chord: &str, condition: Option<&str>) -> BindingRule {
    BindingRule {
        action: action.to_string(),
        chord: chord.to_string(),
        condition: condition.map(str::to_string),
    }
}

pub fn new_thread_rule(chord: &str) -> BindingRule {
    rule(NEW_THREAD_ACTION, chord, Some(NEW_THREAD_DEFAULT_CONDITION))
}

pub fn new_thread_primary() -> BindingRule {
    new_thread_rule(NEW_THREAD_PRIMARY_CHORD)
}

pub fn new_thread_secondary() -> BindingRule {
    new_thread_rule(NEW_THREAD_SECONDARY_CHORD)
}

pub fn stop_default() -> BindingRule {
    rule(
        STOP_WORK_ACTION,
        STOP_WORK_DEFAULT_CHORD,
        Some(STOP_WORK_DEFAULT_CONDITION),
    )
}

pub fn save_command(
    seq: usize,
    binding: BindingRule,
    replaced_binding: Option<BindingRule>,
) -> BindingCommand {
    BindingCommand::Save(SaveBindingRule {
        command_id: format!("cmd-{seq}"),
        event_id: format!("evt-{seq}"),
        stream: STREAM.to_string(),
        occurred_at: TIME.to_string(),
        binding,
        replaced_binding,
    })
}

pub fn reset_command(
    seq: usize,
    default_binding: BindingRule,
    replaced_binding: BindingRule,
) -> BindingCommand {
    BindingCommand::Reset(ResetBindingRule {
        command_id: format!("cmd-{seq}"),
        event_id: format!("evt-{seq}"),
        stream: STREAM.to_string(),
        occurred_at: TIME.to_string(),
        default_binding,
        replaced_binding,
    })
}

pub fn apply_decision(
    mut state: BindingState,
    decision: &BindingDecision,
) -> Result<BindingState, BindingRuleError> {
    for event in &decision.events {
        state = apply(state, event)?;
    }
    Ok(state)
}

pub fn save(
    state: &BindingState,
    seq: usize,
    binding: BindingRule,
    replaced_binding: Option<BindingRule>,
) -> Result<(BindingState, BindingDecision), BindingRuleError> {
    let position = u64::try_from(seq).expect("sequence fits") + 1;
    let decision = decide(
        state,
        &save_command(seq, binding, replaced_binding),
        position,
    )?;
    let next = apply_decision(state.clone(), &decision)?;
    Ok((next, decision))
}

pub fn reset(
    state: &BindingState,
    seq: usize,
    default_binding: BindingRule,
    replaced_binding: BindingRule,
) -> Result<(BindingState, BindingDecision), BindingRuleError> {
    let position = u64::try_from(seq).expect("sequence fits") + 1;
    let decision = decide(
        state,
        &reset_command(seq, default_binding, replaced_binding),
        position,
    )?;
    let next = apply_decision(state.clone(), &decision)?;
    Ok((next, decision))
}

pub fn reset_with_choice(
    state: &BindingState,
    seq: usize,
    replaced_binding: BindingRule,
) -> Result<(BindingState, BindingDecision, BindingRule), BindingRuleError> {
    let effective = effective_bindings(state.saved());
    let default_binding = reset_default_binding(NEW_THREAD_ACTION, &effective.bindings)
        .expect("new thread default binding");
    let (next, decision) = reset(state, seq, default_binding.clone(), replaced_binding)?;
    Ok((next, decision, default_binding))
}

pub fn stop_rule(index: usize) -> BindingRule {
    rule(
        STOP_WORK_ACTION,
        &format!("primary+f{index}"),
        Some(STOP_WORK_DEFAULT_CONDITION),
    )
}

pub fn saved_stop_rules(count: usize) -> Vec<BindingRule> {
    (0..count).map(stop_rule).collect()
}

pub fn saved_stop_state(count: usize) -> BindingState {
    if count == 0 {
        return BindingState::default();
    }
    let (mut state, _) = save(
        &BindingState::default(),
        0,
        stop_rule(0),
        Some(stop_default()),
    )
    .expect("first stop rule");
    for index in 1..count {
        let (next, _) = save(&state, index, stop_rule(index), None).expect("stop rule");
        state = next;
    }
    state
}

pub fn problem_places(state: &BindingState) -> Vec<usize> {
    effective_bindings(state.saved())
        .problems
        .iter()
        .map(|problem| problem.place)
        .collect()
}

pub fn saved_stop_state_with_unreadable_first() -> (BindingState, BindingRule) {
    let unreadable = rule(STOP_WORK_ACTION, "primary+n+o", None);
    let (mut state, _) =
        save(&BindingState::default(), 0, unreadable.clone(), None).expect("unreadable stop rule");
    let (next, _) = save(&state, 1, stop_default(), None).expect("default stop rule");
    state = next;
    for index in 0..READABLE_AFTER_UNREADABLE {
        let (next, _) = save(&state, index, stop_rule(index), None).expect("stop rule");
        state = next;
    }
    (state, unreadable)
}

#[derive(Default)]
pub struct RowTable {
    rows: BTreeMap<String, String>,
}

impl RowTable {
    pub fn apply(&mut self, decision: &BindingDecision) {
        for change in &decision.read_model_changes {
            match change {
                ReadModelChange::Put {
                    kind,
                    key,
                    record_text,
                    ..
                } => {
                    assert_eq!(kind, BINDING_RULE_KIND);
                    self.rows.insert(key.clone(), record_text.clone());
                }
                ReadModelChange::Delete { kind, key } => {
                    assert_eq!(kind, BINDING_RULE_KIND);
                    self.rows.remove(key);
                }
            }
        }
    }

    pub fn keys(&self) -> Vec<String> {
        self.rows.keys().cloned().collect()
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn decoded_rules(&self) -> Vec<BindingRule> {
        self.rows
            .values()
            .map(|text| decode_saved_binding_rule(text).expect("decode saved rule row"))
            .collect()
    }
}
