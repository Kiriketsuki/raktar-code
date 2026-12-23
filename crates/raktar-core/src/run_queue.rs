use crate::run_state::{RunBuilder, require_ids};
use crate::run_types::*;
use crate::text::trim_white_space;
use crate::thread::require_thread;
use crate::{CoreError, DecisionState};
use raktar_messages::{AttemptRecord, RunRecord, ToValue};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditQueuedMessage {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub run_id: String,
    pub text: String,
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
    let updated = RunRecord {
        queued_message: Some(queued),
        ..run
    };
    let mut builder = RunBuilder::new(
        state,
        &command.command_id,
        &command.event_id,
        &command.occurred_at,
    );
    builder.emit(
        RUN_UPDATED_EVENT,
        &thread_id,
        Some(&run_id),
        updated.to_value(),
    )?;
    builder.finish(RunReply::QueuedMessageEdited { thread_id, run_id })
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
    let attempt_id = run
        .current_attempt
        .clone()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    let attempt = state
        .attempt(&attempt_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    let mut builder = RunBuilder::new(
        state,
        &command.command_id,
        &command.event_id,
        &command.occurred_at,
    );
    let cancelled_run = RunRecord {
        status: THREAD_STATUS_CANCELLED.to_string(),
        completed_at: Some(command.occurred_at.clone()),
        queued_message: None,
        ..run
    };
    builder.emit(
        RUN_UPDATED_EVENT,
        &thread_id,
        Some(&run_id),
        cancelled_run.to_value(),
    )?;
    let cancelled_attempt = AttemptRecord {
        status: ATTEMPT_STATUS_CANCELLED.to_string(),
        completed_at: Some(command.occurred_at.clone()),
        ..attempt
    };
    builder.emit(
        ATTEMPT_UPDATED_EVENT,
        &thread_id,
        Some(&run_id),
        cancelled_attempt.to_value(),
    )?;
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
