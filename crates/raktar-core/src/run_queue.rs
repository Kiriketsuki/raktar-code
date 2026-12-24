use crate::run_actions::queued_message_item;
use crate::run_state::{RunBuilder, item_ordinal, require_ids};
use crate::run_types::*;
use crate::text::trim_white_space;
use crate::thread::{cancel_run_and_attempt, require_thread};
use crate::{CoreError, DecisionState};
use raktar_messages::{ActivityItemChanged, RunRecord, ToValue};

const REDACTED_DEBUG: &str = "[redacted]";

#[derive(Clone, PartialEq, Eq)]
pub struct EditQueuedMessage {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub run_id: String,
    pub text: String,
}

impl std::fmt::Debug for EditQueuedMessage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EditQueuedMessage")
            .field("command_id", &self.command_id)
            .field("event_id", &self.event_id)
            .field("occurred_at", &self.occurred_at)
            .field("thread_id", &self.thread_id)
            .field("run_id", &self.run_id)
            .field("text", &REDACTED_DEBUG)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveQueuedMessage {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub run_id: String,
}

pub fn decide_edit_queued_message(
    state: &DecisionState,
    command: &EditQueuedMessage,
) -> Result<RunDecision, CoreError> {
    let (thread_id, run_id) = validate_queue_command(
        state,
        &command.command_id,
        &command.thread_id,
        &command.run_id,
    )?;
    if trim_white_space(&command.text).is_empty() {
        return Err(CoreError::Run(RunError::BlankEditText));
    }
    let run = require_queued_run(state, &thread_id, &run_id)?;
    let mut queued = run
        .queued_message
        .clone()
        .ok_or(CoreError::Run(RunError::MessageNotFound))?;
    queued.text = command.text.clone();
    let run_ordinal = run.ordinal;
    let has_item = state.highest_item_number(&run_id).is_some();
    let updated = RunRecord {
        queued_message: Some(queued.clone()),
        ..run
    };
    let mut builder = RunBuilder::new(
        state,
        &command.command_id,
        &command.event_id,
        &command.occurred_at,
    );
    if has_item {
        emit_edited_item(
            &mut builder,
            &thread_id,
            &run_id,
            run_ordinal,
            &queued,
            &command.occurred_at,
        )?;
    }
    builder.emit(
        RUN_UPDATED_EVENT,
        &thread_id,
        Some(&run_id),
        updated.to_value(),
    )?;
    builder.finish(RunReply::QueuedMessageEdited { thread_id, run_id })
}

fn emit_edited_item(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run_id: &str,
    run_ordinal: u64,
    queued: &raktar_messages::QueuedMessage,
    occurred_at: &str,
) -> Result<(), CoreError> {
    let ordinal = item_ordinal(run_ordinal, FIRST_ITEM_NUMBER)?;
    let mut item = queued_message_item(thread_id, run_id, ordinal, queued);
    item.updated_at = occurred_at.to_string();
    builder.emit(
        crate::thread::ACTIVITY_ITEM_CHANGED_EVENT,
        thread_id,
        Some(run_id),
        ActivityItemChanged {
            item,
            continues_from: None,
        }
        .to_value(),
    )
}

pub fn decide_remove_queued_message(
    state: &DecisionState,
    command: &RemoveQueuedMessage,
) -> Result<RunDecision, CoreError> {
    let (thread_id, run_id) = validate_queue_command(
        state,
        &command.command_id,
        &command.thread_id,
        &command.run_id,
    )?;
    let run = require_queued_run(state, &thread_id, &run_id)?;
    let mut builder = RunBuilder::new(
        state,
        &command.command_id,
        &command.event_id,
        &command.occurred_at,
    );
    cancel_run_and_attempt(&mut builder, &thread_id, &run, true)?;
    builder.finish(RunReply::QueuedMessageRemoved { thread_id, run_id })
}

fn validate_queue_command(
    state: &DecisionState,
    command_id: &str,
    raw_thread_id: &str,
    raw_run_id: &str,
) -> Result<(String, String), CoreError> {
    require_ids(&[command_id, raw_thread_id, raw_run_id])?;
    let thread_id = trim_white_space(raw_thread_id).to_string();
    let run_id = trim_white_space(raw_run_id).to_string();
    require_thread(state, &thread_id)?;
    Ok((thread_id, run_id))
}

fn require_queued_run(
    state: &DecisionState,
    thread_id: &str,
    run_id: &str,
) -> Result<RunRecord, CoreError> {
    let run = state
        .run(run_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::RunNotFound))?;
    if run.thread_id != thread_id {
        return Err(CoreError::Run(RunError::RunNotFound));
    }
    if run.status != THREAD_STATUS_QUEUED {
        return Err(CoreError::Run(RunError::InvalidRunState {
            status: run.status,
        }));
    }
    Ok(run)
}
