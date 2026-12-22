use super::chord::{BindingPlatform, canonical_chord, parse_chord};
use super::condition::parse_condition;
use super::{
    BINDING_ACTIONS as ACTIONS, BINDING_LIST_LIMIT as LIST_LIMIT,
    BINDING_PROBLEM_UNREADABLE_RULE_KIND as PROBLEM_KIND, BindingAction as Action,
    BindingProblem as Problem, BindingRule as Rule, BindingRuleError as Error,
    CHORD_LENGTH_LIMIT as CHORD_LIMIT, CONDITION_LENGTH_LIMIT as CONDITION_LIMIT,
    DefaultBinding as Default, EffectiveBindings as Effective,
};
use crate::text::{trim_white_space, utf16_length};

const PART_ACTION: &str = "action";
const PART_CHORD: &str = "chord";
const PART_CONDITION: &str = "condition";

pub(crate) struct SavePlan {
    pub(crate) next_saved: Vec<Rule>,
    pub(crate) added_defaults: Vec<Rule>,
    pub(crate) dropped_rule_count: usize,
}

pub fn normalize_binding_rule(rule: &Rule) -> Result<Rule, Error> {
    let normalized = trim_and_check_lengths(rule)?;
    if !action_is_known(&normalized.action, ACTIONS) {
        return Err(Error::UnknownAction {
            action: normalized.action,
        });
    }
    Ok(normalized)
}

pub(crate) fn normalize_stored_rule(rule: &Rule) -> Result<Rule, Error> {
    trim_and_check_lengths(rule)
}

fn trim_and_check_lengths(rule: &Rule) -> Result<Rule, Error> {
    let chord = trim_white_space(&rule.chord).to_string();
    let condition = rule
        .condition
        .as_deref()
        .map(|text| trim_white_space(text).to_string());
    let chord_units = utf16_length(&chord);
    if chord_units == 0 || chord_units > CHORD_LIMIT {
        return Err(Error::ChordOutOfRange {
            units: chord_units,
            limit: CHORD_LIMIT,
        });
    }
    if let Some(condition) = &condition {
        let units = utf16_length(condition);
        if units == 0 || units > CONDITION_LIMIT {
            return Err(Error::ConditionOutOfRange {
                units,
                limit: CONDITION_LIMIT,
            });
        }
    }
    Ok(Rule {
        action: rule.action.clone(),
        chord,
        condition,
    })
}

pub(crate) fn action_is_known(action: &str, actions: &[Action]) -> bool {
    action_definition(actions, action).is_some()
}

fn action_definition<'a>(actions: &'a [Action], action: &str) -> Option<&'a Action> {
    actions.iter().find(|definition| definition.name == action)
}

pub(crate) fn default_bindings_for_action_in(
    actions: &[Action],
    action: &str,
) -> Option<Vec<Rule>> {
    action_definition(actions, action).map(default_rules_for_action)
}

pub(crate) fn all_default_bindings(actions: &[Action]) -> Vec<Rule> {
    actions.iter().flat_map(default_rules_for_action).collect()
}

fn default_rules_for_action(action: &Action) -> Vec<Rule> {
    action
        .defaults
        .iter()
        .map(|binding: &Default| Rule {
            action: action.name.to_string(),
            chord: binding.chord.to_string(),
            condition: binding.condition.map(str::to_string),
        })
        .collect()
}

fn rule_is_readable_with(rule: &Rule, actions: &[Action]) -> bool {
    action_is_known(&rule.action, actions)
        && parse_chord(&rule.chord).is_some()
        && condition_is_readable(rule.condition.as_deref())
}

fn condition_is_readable(condition: Option<&str>) -> bool {
    condition.is_none_or(|text| parse_condition(text).is_some())
}

pub(crate) fn rules_equal(left: &Rule, right: &Rule) -> bool {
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

fn conditions_equal(left: Option<&str>, right: Option<&str>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => match (parse_condition(left), parse_condition(right)) {
            (Some(left), Some(right)) => left == right,
            _ => false,
        },
        _ => false,
    }
}

pub fn effective_bindings(saved: &[Rule]) -> Effective {
    effective_bindings_with_actions(saved, ACTIONS)
}

pub fn effective_bindings_with_actions(saved: &[Rule], actions: &[Action]) -> Effective {
    let mut problems = Vec::new();
    let mut readable = Vec::new();
    let mut saved_actions = Vec::new();
    for (place, rule) in saved.iter().enumerate() {
        if rule_is_readable_with(rule, actions) {
            saved_actions.push(rule.action.as_str());
            readable.push(rule.clone());
        } else {
            problems.push(unreadable_problem(place, rule, actions));
        }
    }
    let mut bindings = Vec::new();
    for action in actions {
        if !saved_actions.contains(&action.name) {
            bindings.extend(default_rules_for_action(action));
        }
    }
    bindings.extend(readable);
    let excess = bindings.len().saturating_sub(LIST_LIMIT);
    if excess > 0 {
        bindings = bindings.into_iter().skip(excess).collect();
    }
    Effective { bindings, problems }
}

fn unreadable_problem(place: usize, rule: &Rule, actions: &[Action]) -> Problem {
    let mut parts = Vec::new();
    if !action_is_known(&rule.action, actions) {
        parts.push(PART_ACTION);
    }
    if parse_chord(&rule.chord).is_none() {
        parts.push(PART_CHORD);
    }
    if let Some(condition) = rule.condition.as_deref()
        && parse_condition(condition).is_none()
    {
        parts.push(PART_CONDITION);
    }
    let action = rule.action.as_str();
    let chord = rule.chord.as_str();
    let unreadable = parts.join(" and ");
    let message = format!(
        "binding rule for action {action:?} with chord {chord:?} is not readable: {unreadable}."
    );
    Problem {
        kind: PROBLEM_KIND.to_string(),
        place,
        message,
    }
}

pub fn reset_default_binding(action: &str, effective: &[Rule]) -> Option<Rule> {
    let defaults = default_bindings_for_action_in(ACTIONS, action)?;
    let missing = defaults.iter().find(|default| {
        !effective
            .iter()
            .any(|binding| rules_equal(binding, default))
    });
    match missing {
        Some(default) => Some(default.clone()),
        None => defaults.first().cloned(),
    }
}

pub fn binding_for_chord<'a>(
    effective: &'a [Rule],
    chord: &str,
    platform: BindingPlatform,
    condition_is_true: impl Fn(Option<&str>) -> bool,
) -> Option<&'a Rule> {
    let target = canonical_chord(chord, platform)?;
    effective.iter().rev().find(|binding| {
        canonical_chord(&binding.chord, platform).as_deref() == Some(target.as_str())
            && condition_is_true(binding.condition.as_deref())
    })
}

/// Return the readable candidates for one chord in effective list order.
pub fn binding_candidates_for_chord<'a>(
    effective: &'a [Rule],
    chord: &str,
    platform: BindingPlatform,
) -> Vec<&'a Rule> {
    let Some(target) = canonical_chord(chord, platform) else {
        return Vec::new();
    };
    effective
        .iter()
        .filter(|binding| {
            canonical_chord(&binding.chord, platform).as_deref() == Some(target.as_str())
        })
        .collect()
}

pub(crate) fn plan_save(
    current: &[Rule],
    new_rule: &Rule,
    replaced: Option<&Rule>,
) -> Result<SavePlan, Error> {
    let added_defaults = defaults_to_add(current, new_rule, replaced);
    let (next_saved, dropped_rule_count) =
        apply_save_plan(current, new_rule, replaced, &added_defaults)?;
    Ok(SavePlan {
        next_saved,
        added_defaults,
        dropped_rule_count,
    })
}

fn defaults_to_add(current: &[Rule], new_rule: &Rule, replaced: Option<&Rule>) -> Vec<Rule> {
    if !rule_is_readable_with(new_rule, ACTIONS) {
        return Vec::new();
    }
    let already_saved = current
        .iter()
        .any(|rule| rule_is_readable_with(rule, ACTIONS) && rule.action == new_rule.action);
    if already_saved {
        return Vec::new();
    }
    let Some(defaults) = default_bindings_for_action_in(ACTIONS, &new_rule.action) else {
        return Vec::new();
    };
    let effective_before = effective_bindings(current).bindings;
    defaults
        .into_iter()
        .filter(|default| {
            let present = effective_before
                .iter()
                .any(|binding| rules_equal(binding, default));
            let replaced_matches = replaced.is_some_and(|rule| rules_equal(rule, default));
            let new_matches = rules_equal(new_rule, default);
            present && !replaced_matches && !new_matches
        })
        .collect()
}

fn is_removed(entry: &Rule, new_rule: &Rule, replaced: Option<&Rule>) -> bool {
    if !rule_is_readable_with(entry, ACTIONS) {
        return false;
    }
    let equal_new = rule_is_readable_with(new_rule, ACTIONS) && rules_equal(entry, new_rule);
    let equal_replaced = replaced
        .is_some_and(|rule| rule_is_readable_with(rule, ACTIONS) && rules_equal(entry, rule));
    equal_new || equal_replaced
}

pub(crate) fn apply_save_plan(
    current: &[Rule],
    new_rule: &Rule,
    replaced: Option<&Rule>,
    added_defaults: &[Rule],
) -> Result<(Vec<Rule>, usize), Error> {
    let remaining: Vec<Rule> = current
        .iter()
        .filter(|entry| !is_removed(entry, new_rule, replaced))
        .cloned()
        .collect();
    let mut next = Vec::new();
    next.extend(added_defaults.iter().cloned());
    next.extend(remaining);
    next.push(new_rule.clone());
    if !added_defaults.is_empty() {
        if next.len() > LIST_LIMIT {
            return Err(Error::BindingListFull);
        }
        return Ok((next, 0));
    }
    let dropped = next.len().saturating_sub(LIST_LIMIT);
    if dropped > 0 {
        Ok((next.into_iter().skip(dropped).collect(), dropped))
    } else {
        Ok((next, 0))
    }
}
