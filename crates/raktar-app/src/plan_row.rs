//! Pure plan row summary and detail of spec 11 B63.

use serde_json::Value;

use crate::thread_status::{STATUS_COMPLETED, STATUS_RUNNING};
use crate::tool_row_texts as texts;

const FIELD_BODY: &str = "body";
const FIELD_STEPS: &str = "steps";
const FIELD_TEXT: &str = "text";
const FIELD_STATE: &str = "state";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanStepState {
    Pending,
    Running,
    Completed,
}

impl PlanStepState {
    pub fn from_wire(value: &str) -> Self {
        match value {
            STATUS_RUNNING => Self::Running,
            STATUS_COMPLETED => Self::Completed,
            _ => Self::Pending,
        }
    }

    pub const fn word(self) -> &'static str {
        match self {
            Self::Pending => texts::STEP_PENDING_WORD,
            Self::Running => texts::STEP_RUNNING_WORD,
            Self::Completed => texts::STEP_COMPLETED_WORD,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanSummary {
    pub done: usize,
    pub total: usize,
    pub current: Option<String>,
}

pub fn plan_summary(item: &Value) -> Option<PlanSummary> {
    let steps = step_values(item)?;
    let total = steps.len();
    let mut done = 0usize;
    let mut running: Option<&str> = None;
    let mut pending: Option<&str> = None;
    for step in steps {
        let state = step_state(step);
        let text = step_text(step);
        if state == PlanStepState::Completed {
            done = done.saturating_add(1);
        } else if state == PlanStepState::Running {
            running = running.or(text);
        } else {
            pending = pending.or(text);
        }
    }
    let current = if done == total {
        None
    } else {
        running.or(pending).map(str::to_string)
    };
    Some(PlanSummary {
        done,
        total,
        current,
    })
}

pub fn plan_has_detail(item: &Value) -> bool {
    step_values(item).is_some_and(|steps| steps.iter().any(|step| step_text(step).is_some()))
}

pub fn plan_detail(item: &Value) -> Option<String> {
    let steps = step_values(item)?;
    if steps.is_empty() {
        return None;
    }
    let lines: Vec<String> = steps
        .iter()
        .filter_map(|step| {
            let text = step_text(step)?;
            Some(texts::step_line(step_state(step).word(), text))
        })
        .collect();
    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

fn step_values(item: &Value) -> Option<&Vec<Value>> {
    item.get(FIELD_BODY)?.get(FIELD_STEPS)?.as_array()
}

fn step_state(step: &Value) -> PlanStepState {
    PlanStepState::from_wire(step.get(FIELD_STATE).and_then(Value::as_str).unwrap_or(""))
}

fn step_text(step: &Value) -> Option<&str> {
    step.get(FIELD_TEXT).and_then(Value::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn plan(steps: Vec<Value>) -> Value {
        json!({"body": {"steps": steps}})
    }

    fn step(text: &str, state: &str) -> Value {
        json!({"text": text, "state": state})
    }

    #[test]
    fn b63_a18_plan_gives_counts_current_step_and_steps_when_open() {
        let item = plan(vec![
            step("one", "completed"),
            step("two", "running"),
            step("three", "pending"),
            step("four", "pending"),
        ]);
        let summary = plan_summary(&item).expect("summary");
        assert_eq!((summary.done, summary.total), (1, 4));
        assert_eq!(summary.current.as_deref(), Some("two"));
        let detail = plan_detail(&item).expect("detail");
        assert!(detail.contains("Completed: one"));
        assert!(detail.contains("Running: two"));
        assert!(detail.contains("Pending: three"));
    }

    #[test]
    fn b63_all_done_gives_two_numbers_only_and_empty_steps_give_zero_of_zero() {
        let item = plan(vec![step("a", "completed"), step("b", "completed")]);
        let summary = plan_summary(&item).expect("summary");
        assert_eq!((summary.done, summary.total), (2, 2));
        assert_eq!(summary.current, None);
        assert!(plan_has_detail(&item));
        let empty = plan(Vec::new());
        let empty_summary = plan_summary(&empty).expect("zero of zero summary");
        assert_eq!((empty_summary.done, empty_summary.total), (0, 0));
        assert_eq!(empty_summary.current, None);
        assert!(!plan_has_detail(&empty));
        assert!(plan_detail(&empty).is_none());
    }

    #[test]
    fn b63_no_running_step_uses_the_first_pending_step() {
        let item = plan(vec![
            step("one", "completed"),
            step("two", "pending"),
            step("three", "pending"),
        ]);
        let summary = plan_summary(&item).expect("summary");
        assert_eq!(summary.current.as_deref(), Some("two"));
    }
}
