#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )
)]

//! # Core decision logic
//!
//! This crate holds pure functions for the environment commands.
//! Time and identifiers enter as command inputs.
//! Every failure is a value.
//! The crate depends only on `raktar-messages`.

mod action_queue;

pub use action_queue::{
    ActionQueue, ActionQueueError, MAX_ACTION_ATTEMPTS, PROCESS_ENDED_REASON, QueueKinds,
    QueuedAction, RETRY_BASE_DELAY_MS, RETRY_MAX_DELAY_MS, cancel_action, claim, enqueue,
    fail_unknown_kind, next_eligible_action, record_failure, record_success, retry_delay_ms,
    startup_recovery, stop_exception,
};

use raktar_messages::{
    Event, FromValue, MessageError, ReadModelChange, VALUE_VERSION, Value, from_text, record_field,
    write,
};

pub const DISPLAY_NAME_SET_EVENT: &str = "environment.display_name_set";
pub const ENVIRONMENT_SETTING_KIND: &str = "environment_setting";
pub const DISPLAY_NAME_KEY: &str = "display_name";
pub const DISPLAY_NAME_LIMIT: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    DisplayNameTooLong { units: usize, limit: usize },
    StreamPositionOverflow,
    UnknownEventType(String),
    Message(MessageError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetDisplayName {
    pub command_id: String,
    pub event_id: String,
    pub stream: String,
    pub occurred_at: String,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    SetDisplayName(SetDisplayName),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub events: Vec<Event>,
    pub read_model_changes: Vec<ReadModelChange>,
    pub reply: Reply,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    DisplayNameSet { display_name: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DecisionState {
    display_name: Option<String>,
    environment_stream_position: u64,
}

impl DecisionState {
    pub fn display_name(&self) -> Option<&str> {
        self.display_name.as_deref()
    }

    pub fn environment_stream_position(&self) -> u64 {
        self.environment_stream_position
    }
}

pub fn decide(state: &DecisionState, command: &Command) -> Result<Decision, CoreError> {
    match command {
        Command::SetDisplayName(command) => decide_set_display_name(state, command),
    }
}

fn decide_set_display_name(
    state: &DecisionState,
    command: &SetDisplayName,
) -> Result<Decision, CoreError> {
    let display_name = normalize_display_name(&command.display_name)?;
    let stream_position = state
        .environment_stream_position
        .checked_add(1)
        .ok_or(CoreError::StreamPositionOverflow)?;
    let payload = display_name_record(&display_name);
    let event = Event {
        event_sequence: 0,
        event_id: command.event_id.clone(),
        command_id: Some(command.command_id.clone()),
        stream: command.stream.clone(),
        stream_position,
        event_type: DISPLAY_NAME_SET_EVENT.to_string(),
        occurred_at: command.occurred_at.clone(),
        run_id: None,
        turn_step_id: None,
        payload: payload.clone(),
    };
    let record_text = write(&payload, VALUE_VERSION)
        .map_err(|error| CoreError::Message(MessageError::Write(error)))?;
    let read_model_changes = vec![ReadModelChange::Put {
        kind: ENVIRONMENT_SETTING_KIND.to_string(),
        key: DISPLAY_NAME_KEY.to_string(),
        record_text,
    }];
    Ok(Decision {
        events: vec![event],
        read_model_changes,
        reply: Reply::DisplayNameSet { display_name },
    })
}

pub fn apply(state: DecisionState, event: &Event) -> Result<DecisionState, CoreError> {
    if event.event_type != DISPLAY_NAME_SET_EVENT {
        return Err(CoreError::UnknownEventType(event.event_type.clone()));
    }
    let display_name = normalize_display_name(&payload_display_name(&event.payload)?)?;
    let mut next_state = state;
    next_state.display_name = Some(display_name);
    next_state.environment_stream_position = event.stream_position;
    Ok(next_state)
}

pub fn rebuild(event_texts: &[String]) -> Result<DecisionState, CoreError> {
    let mut state = DecisionState::default();
    for text in event_texts {
        let event: Event = from_text(text).map_err(CoreError::Message)?;
        state = apply(state, &event)?;
    }
    Ok(state)
}

fn normalize_display_name(display_name: &str) -> Result<String, CoreError> {
    let trimmed = display_name.trim();
    let units = trimmed.encode_utf16().count();
    if units > DISPLAY_NAME_LIMIT {
        return Err(CoreError::DisplayNameTooLong {
            units,
            limit: DISPLAY_NAME_LIMIT,
        });
    }
    Ok(trimmed.to_string())
}

fn display_name_record(display_name: &str) -> Value {
    Value::Record(vec![(
        "display_name".to_string(),
        Value::Text(display_name.to_string()),
    )])
}

fn payload_display_name(payload: &Value) -> Result<String, CoreError> {
    let field = record_field(payload, "display_name")
        .map_err(|error| CoreError::Message(MessageError::Value(error)))?;
    String::from_value(field.clone())
        .map_err(|error| CoreError::Message(MessageError::Value(error)))
}
