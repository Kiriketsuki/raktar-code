//! Conflict detection for keyboard binding drafts of spec 15 B37, B38 and E4.

use crate::binding_condition::conditions_equal;
use crate::binding_dispatch::canonical_conflict_chord;
use crate::environment_bindings::KeyboardBindingRule;
use crate::keyboard_bindings_texts;
use crate::shortcuts::Platform;

/// Another active binding that overlaps a draft chord and condition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingConflict {
    pub action: String,
    pub chord: String,
    pub condition: Option<String>,
}

impl BindingConflict {
    /// Format the warning text naming the conflicting action and chord.
    pub fn warning_text(&self, platform: Platform) -> String {
        let action_name = keyboard_bindings_texts::action_label(&self.action);
        let chord_label = keyboard_bindings_texts::chord_display_label(&self.chord, platform);
        keyboard_bindings_texts::conflict_warning(action_name, &chord_label)
    }
}

/// Return true when two binding conditions can apply at the same time.
pub fn conditions_overlap(left: Option<&str>, right: Option<&str>) -> bool {
    if left.is_none() || right.is_none() {
        return true;
    }
    conditions_equal(left, right)
}

/// Find the active other binding (last in effective order per B150) that conflicts with the draft.
pub fn find_binding_conflict(
    effective: &[KeyboardBindingRule],
    self_index: Option<usize>,
    draft_chord: &str,
    draft_condition: Option<&str>,
    platform: Platform,
) -> Option<BindingConflict> {
    let target = canonical_conflict_chord(draft_chord, platform)?;
    for (index, rule) in effective.iter().enumerate().rev() {
        if Some(index) == self_index {
            continue;
        }
        let rule_matches =
            canonical_conflict_chord(&rule.chord, platform).as_deref() == Some(target.as_str());
        if rule_matches && conditions_overlap(draft_condition, rule.condition.as_deref()) {
            return Some(BindingConflict {
                action: rule.action.clone(),
                chord: rule.chord.clone(),
                condition: rule.condition.clone(),
            });
        }
    }
    None
}
