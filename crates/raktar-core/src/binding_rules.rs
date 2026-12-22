//! Pure rules for keyboard bindings of one environment.

mod chord;
mod codec;
mod condition;
mod rules;

pub use chord::BindingPlatform;
pub use codec::decode_saved_binding_rule;
pub use rules::{
    binding_for_chord, effective_bindings, effective_bindings_with_actions, normalize_binding_rule,
    reset_default_binding,
};

use codec::{
    binding_read_model_changes, parse_reset_payload, parse_saved_payload, reset_event_payload,
    saved_event_payload,
};
use raktar_messages::{Event, MessageError, ReadModelChange, Value, from_text};
use rules::{
    SavePlan, all_default_bindings, apply_save_plan, default_bindings_for_action_in,
    normalize_stored_rule, plan_save,
};

pub const BINDING_RULE_SAVED_EVENT: &str = "environment.binding_rule_saved";
pub const BINDING_RULE_RESET_EVENT: &str = "environment.binding_rule_reset";
pub const BINDING_RULE_KIND: &str = "binding_rule";
pub const BINDING_PROBLEM_UNREADABLE_RULE_KIND: &str = "unreadable-rule";
pub const BINDING_LIST_FULL_REASON: &str = "binding-list-full";

pub const CHORD_LENGTH_LIMIT: usize = 64;
pub const CONDITION_LENGTH_LIMIT: usize = 256;
pub const BINDING_LIST_LIMIT: usize = 256;
pub const CONDITION_MAX_BRACKET_DEPTH: usize = 64;
pub const CONDITION_MAX_NOT_RUN: usize = 64;

pub const SIDEBAR_SHOW_HIDE_ACTION: &str = "sidebar_show_hide";
pub const WORK_PANEL_SHOW_HIDE_ACTION: &str = "work_panel_show_hide";
pub const CLOSE_PANEL_TAB_ACTION: &str = "close_panel_tab";
pub const STOP_WORK_ACTION: &str = "stop_work";
pub const NEW_THREAD_ACTION: &str = "new_thread";

pub const SIDEBAR_SHOW_HIDE_DEFAULT_CHORD: &str = "primary+b";
pub const WORK_PANEL_SHOW_HIDE_DEFAULT_CHORD: &str = "primary+alt+b";
pub const CLOSE_PANEL_TAB_DEFAULT_CHORD: &str = "primary+w";
pub const STOP_WORK_DEFAULT_CHORD: &str = "escape";
pub const NEW_THREAD_PRIMARY_CHORD: &str = "primary+n";
pub const NEW_THREAD_SECONDARY_CHORD: &str = "primary+shift+o";

// The condition text form is a build choice of Raktar Code.
pub const NEW_THREAD_DEFAULT_CONDITION: &str = "terminal_not_focused";
pub const STOP_WORK_DEFAULT_CONDITION: &str = "terminal_not_focused and preview_not_focused and (not editable_field_focused or empty_composer_focused)";

pub const SLICE_ONE_EDITABLE_ACTIONS: &[&str] = &[NEW_THREAD_ACTION];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultBinding {
    pub chord: &'static str,
    pub condition: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BindingAction {
    pub name: &'static str,
    pub defaults: &'static [DefaultBinding],
}

const fn binding(chord: &'static str, condition: Option<&'static str>) -> DefaultBinding {
    DefaultBinding { chord, condition }
}

pub const BINDING_ACTIONS: &[BindingAction] = &[
    BindingAction {
        name: SIDEBAR_SHOW_HIDE_ACTION,
        defaults: &[binding(SIDEBAR_SHOW_HIDE_DEFAULT_CHORD, None)],
    },
    BindingAction {
        name: WORK_PANEL_SHOW_HIDE_ACTION,
        defaults: &[binding(WORK_PANEL_SHOW_HIDE_DEFAULT_CHORD, None)],
    },
    BindingAction {
        name: CLOSE_PANEL_TAB_ACTION,
        defaults: &[binding(
            CLOSE_PANEL_TAB_DEFAULT_CHORD,
            Some(NEW_THREAD_DEFAULT_CONDITION),
        )],
    },
    BindingAction {
        name: STOP_WORK_ACTION,
        defaults: &[binding(
            STOP_WORK_DEFAULT_CHORD,
            Some(STOP_WORK_DEFAULT_CONDITION),
        )],
    },
    BindingAction {
        name: NEW_THREAD_ACTION,
        defaults: &[
            binding(NEW_THREAD_PRIMARY_CHORD, Some(NEW_THREAD_DEFAULT_CONDITION)),
            binding(
                NEW_THREAD_SECONDARY_CHORD,
                Some(NEW_THREAD_DEFAULT_CONDITION),
            ),
        ],
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingRule {
    pub action: String,
    pub chord: String,
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingProblem {
    pub kind: String,
    pub place: usize,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveBindings {
    pub bindings: Vec<BindingRule>,
    pub problems: Vec<BindingProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingRuleError {
    ChordOutOfRange { units: usize, limit: usize },
    ConditionOutOfRange { units: usize, limit: usize },
    UnknownAction { action: String },
    BindingListFull,
    StreamPositionOverflow,
    UnknownEventType(String),
    MalformedEventPayload,
    Message(MessageError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveBindingRule {
    pub command_id: String,
    pub event_id: String,
    pub stream: String,
    pub occurred_at: String,
    pub binding: BindingRule,
    pub replaced_binding: Option<BindingRule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetBindingRule {
    pub command_id: String,
    pub event_id: String,
    pub stream: String,
    pub occurred_at: String,
    pub default_binding: BindingRule,
    pub replaced_binding: BindingRule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingCommand {
    Save(SaveBindingRule),
    Reset(ResetBindingRule),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingReply {
    Saved {
        effective: Vec<BindingRule>,
        problems: Vec<BindingProblem>,
    },
    Reset {
        effective: Vec<BindingRule>,
        problems: Vec<BindingProblem>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingDecision {
    pub events: Vec<Event>,
    pub read_model_changes: Vec<ReadModelChange>,
    pub reply: BindingReply,
    pub dropped_rule_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BindingState {
    saved: Vec<BindingRule>,
    environment_stream_position: u64,
}

impl BindingState {
    pub fn saved(&self) -> &[BindingRule] {
        &self.saved
    }

    pub fn environment_stream_position(&self) -> u64 {
        self.environment_stream_position
    }
}

pub fn default_bindings() -> Vec<BindingRule> {
    all_default_bindings(BINDING_ACTIONS)
}

pub fn default_bindings_for_action(action: &str) -> Option<Vec<BindingRule>> {
    default_bindings_for_action_in(BINDING_ACTIONS, action)
}

pub fn decide(
    state: &BindingState,
    command: &BindingCommand,
) -> Result<BindingDecision, BindingRuleError> {
    match command {
        BindingCommand::Save(command) => decide_save(state, command),
        BindingCommand::Reset(command) => decide_reset(state, command),
    }
}

fn decide_save(
    state: &BindingState,
    command: &SaveBindingRule,
) -> Result<BindingDecision, BindingRuleError> {
    let binding = normalize_binding_rule(&command.binding)?;
    let replaced = command
        .replaced_binding
        .as_ref()
        .map(normalize_binding_rule)
        .transpose()?;
    let stream_position = next_stream_position(state)?;
    let plan = plan_save(state.saved(), &binding, replaced.as_ref())?;
    let payload = saved_event_payload(&binding, replaced.as_ref(), &plan.added_defaults);
    let ids = EventIds {
        command_id: &command.command_id,
        event_id: &command.event_id,
        stream: &command.stream,
        occurred_at: &command.occurred_at,
    };
    finish_decision(
        state,
        ids,
        stream_position,
        plan,
        BINDING_RULE_SAVED_EVENT,
        payload,
        false,
    )
}

fn decide_reset(
    state: &BindingState,
    command: &ResetBindingRule,
) -> Result<BindingDecision, BindingRuleError> {
    let default_binding = normalize_binding_rule(&command.default_binding)?;
    let replaced = normalize_binding_rule(&command.replaced_binding)?;
    let stream_position = next_stream_position(state)?;
    let plan = plan_save(state.saved(), &default_binding, Some(&replaced))?;
    let payload = reset_event_payload(&default_binding, &replaced, &plan.added_defaults);
    let ids = EventIds {
        command_id: &command.command_id,
        event_id: &command.event_id,
        stream: &command.stream,
        occurred_at: &command.occurred_at,
    };
    finish_decision(
        state,
        ids,
        stream_position,
        plan,
        BINDING_RULE_RESET_EVENT,
        payload,
        true,
    )
}

struct EventIds<'a> {
    command_id: &'a str,
    event_id: &'a str,
    stream: &'a str,
    occurred_at: &'a str,
}

fn next_stream_position(state: &BindingState) -> Result<u64, BindingRuleError> {
    state
        .environment_stream_position
        .checked_add(1)
        .ok_or(BindingRuleError::StreamPositionOverflow)
}

fn finish_decision(
    state: &BindingState,
    ids: EventIds<'_>,
    stream_position: u64,
    plan: SavePlan,
    event_type: &str,
    payload: Value,
    is_reset: bool,
) -> Result<BindingDecision, BindingRuleError> {
    let event = build_event(ids, stream_position, event_type, payload);
    let effective = effective_bindings(&plan.next_saved);
    let read_model_changes = binding_read_model_changes(state.saved(), &plan.next_saved)?;
    let reply = if is_reset {
        BindingReply::Reset {
            effective: effective.bindings,
            problems: effective.problems,
        }
    } else {
        BindingReply::Saved {
            effective: effective.bindings,
            problems: effective.problems,
        }
    };
    Ok(BindingDecision {
        events: vec![event],
        read_model_changes,
        reply,
        dropped_rule_count: plan.dropped_rule_count,
    })
}

fn build_event(ids: EventIds<'_>, stream_position: u64, event_type: &str, payload: Value) -> Event {
    Event {
        event_sequence: 0,
        event_id: ids.event_id.to_string(),
        command_id: Some(ids.command_id.to_string()),
        stream: ids.stream.to_string(),
        stream_position,
        event_type: event_type.to_string(),
        occurred_at: ids.occurred_at.to_string(),
        run_id: None,
        turn_step_id: None,
        payload,
    }
}

pub fn apply(state: BindingState, event: &Event) -> Result<BindingState, BindingRuleError> {
    let change = match event.event_type.as_str() {
        BINDING_RULE_SAVED_EVENT => parse_saved_payload(&event.payload)?,
        BINDING_RULE_RESET_EVENT => parse_reset_payload(&event.payload)?,
        other => return Err(BindingRuleError::UnknownEventType(other.to_string())),
    };
    let rule = normalize_stored_rule(&change.rule)?;
    let replaced = change
        .replaced
        .as_ref()
        .map(normalize_stored_rule)
        .transpose()?;
    let mut added_defaults = Vec::with_capacity(change.added_defaults.len());
    for default in &change.added_defaults {
        added_defaults.push(normalize_stored_rule(default)?);
    }
    let (next_saved, _) =
        apply_save_plan(state.saved(), &rule, replaced.as_ref(), &added_defaults)?;
    let mut next = state;
    next.saved = next_saved;
    next.environment_stream_position = event.stream_position;
    Ok(next)
}

pub fn rebuild(event_texts: &[String]) -> Result<BindingState, BindingRuleError> {
    let mut state = BindingState::default();
    for text in event_texts {
        let event: Event = from_text(text).map_err(BindingRuleError::Message)?;
        state = apply(state, &event)?;
    }
    Ok(state)
}
