use crate::run_actions::start_turn_action;
use crate::run_state::{RunBuilder, advance_queue, require_ids};
use crate::run_types::*;
use crate::text::trim_white_space;
use crate::{CoreError, DecisionState};
use raktar_messages::{
    ActivityItemChanged, AttemptRecord, FailureItem, RunRecord, ThreadRecord, ToValue,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceReady {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub run_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnStarted {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub run_id: String,
    pub attempt_id: String,
    pub provider_conversation_id: Option<String>,
    pub steer_attempt_id: Option<String>,
    /// Open items of the thread. Steer restart closes items from the superseded attempt.
    pub open_items: Vec<raktar_messages::ActivityItemRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnEnded {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub run_id: String,
    pub attempt_id: String,
    pub state: TurnEndState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnStartFailed {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub run_id: String,
    pub attempt_id: String,
    pub error: FailureItem,
}

pub fn decide_workspace_ready(
    state: &DecisionState,
    input: &WorkspaceReady,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&input.command_id, &input.run_id])?;
    let run_id = trim_white_space(&input.run_id).to_string();
    let run = require_run(state, &run_id)?;
    let thread = require_active_thread(state, &run.thread_id)?;
    require_status(&run, THREAD_STATUS_PREPARING)?;
    let attempt_id = run
        .current_attempt
        .clone()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    let attempt = require_attempt(state, &attempt_id)?;
    let mut builder = RunBuilder::new(
        state,
        &input.command_id,
        &input.event_id,
        &input.occurred_at,
    );
    let mut updated = run;
    updated.status = THREAD_STATUS_STARTING.to_string();
    builder.emit(
        RUN_UPDATED_EVENT,
        &thread.thread_id,
        Some(&updated.run_id),
        updated.to_value(),
    )?;
    let action = start_turn_action(
        &builder.command_id,
        &builder.occurred_at,
        &updated,
        &attempt,
    );
    builder.queued_actions.push(action);
    builder.finish(RunReply::RunReady {
        run_id: updated.run_id,
    })
}

pub fn decide_turn_started(
    state: &DecisionState,
    input: &TurnStarted,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&input.command_id, &input.run_id, &input.attempt_id])?;
    let run_id = trim_white_space(&input.run_id).to_string();
    let attempt_id = trim_white_space(&input.attempt_id).to_string();
    let run = require_run(state, &run_id)?;
    let thread = require_active_thread(state, &run.thread_id)?;
    let attempt = require_active_attempt(state, &run, &attempt_id)?;
    require_status(&run, THREAD_STATUS_STARTING)?;
    if attempt.status != ATTEMPT_STATUS_PENDING {
        return Err(CoreError::Run(RunError::AttemptNotActive));
    }
    let mut builder = RunBuilder::new(
        state,
        &input.command_id,
        &input.event_id,
        &input.occurred_at,
    );
    let updated_run = emit_turn_started(&mut builder, &thread.thread_id, run, attempt, input)?;
    crate::run_steer::join_waiting_steers(
        &mut builder,
        &thread.thread_id,
        &updated_run,
        input.steer_attempt_id.as_deref(),
        &input.open_items,
    )?;
    builder.finish(RunReply::TurnStarted { run_id, attempt_id })
}

fn emit_turn_started(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    mut run: RunRecord,
    mut attempt: AttemptRecord,
    input: &TurnStarted,
) -> Result<RunRecord, CoreError> {
    run.status = THREAD_STATUS_RUNNING.to_string();
    if run.started_at.is_none() {
        run.started_at = Some(input.occurred_at.clone());
    }
    builder.emit(
        RUN_UPDATED_EVENT,
        thread_id,
        Some(&run.run_id),
        run.to_value(),
    )?;
    attempt.status = ATTEMPT_STATUS_RUNNING.to_string();
    attempt.started_at = Some(input.occurred_at.clone());
    if let Some(conversation_id) = &input.provider_conversation_id {
        attempt.provider_conversation_id = conversation_id.clone();
    }
    builder.emit(
        ATTEMPT_UPDATED_EVENT,
        thread_id,
        Some(&run.run_id),
        attempt.to_value(),
    )?;
    Ok(run)
}

pub fn decide_turn_ended(
    state: &DecisionState,
    input: &TurnEnded,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&input.command_id, &input.run_id, &input.attempt_id])?;
    let run_id = trim_white_space(&input.run_id).to_string();
    let attempt_id = trim_white_space(&input.attempt_id).to_string();
    let run = require_run(state, &run_id)?;
    let thread = require_active_thread(state, &run.thread_id)?;
    let attempt = require_active_attempt(state, &run, &attempt_id)?;
    require_status(&run, THREAD_STATUS_RUNNING)?;
    if attempt.status != ATTEMPT_STATUS_RUNNING {
        return Err(CoreError::Run(RunError::AttemptNotActive));
    }
    let mut builder = RunBuilder::new(
        state,
        &input.command_id,
        &input.event_id,
        &input.occurred_at,
    );
    crate::approval::cancel_pending_requests(
        &mut builder,
        &thread.thread_id,
        crate::ApprovalRequestEndReason::AgentExit,
    )?;
    let end_status = input.state.as_str().to_string();
    let mut updated_run = run;
    updated_run.status = end_status.clone();
    updated_run.completed_at = Some(input.occurred_at.clone());
    builder.emit(
        RUN_UPDATED_EVENT,
        &thread.thread_id,
        Some(&updated_run.run_id),
        updated_run.to_value(),
    )?;
    let mut updated_attempt = attempt;
    updated_attempt.status = input.state.attempt_status().to_string();
    updated_attempt.completed_at = Some(input.occurred_at.clone());
    builder.emit(
        ATTEMPT_UPDATED_EVENT,
        &thread.thread_id,
        Some(&updated_run.run_id),
        updated_attempt.to_value(),
    )?;
    advance_queue(&mut builder, &thread.thread_id)?;
    builder.finish(RunReply::TurnEnded {
        run_id,
        attempt_id,
        status: end_status,
    })
}

pub fn decide_turn_start_failed(
    state: &DecisionState,
    input: &TurnStartFailed,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&input.command_id, &input.run_id, &input.attempt_id])?;
    let run_id = trim_white_space(&input.run_id).to_string();
    let attempt_id = trim_white_space(&input.attempt_id).to_string();
    let run = require_run(state, &run_id)?;
    let thread = require_active_thread(state, &run.thread_id)?;
    let attempt = require_active_attempt(state, &run, &attempt_id)?;
    require_status(&run, THREAD_STATUS_STARTING)?;
    if attempt.status != ATTEMPT_STATUS_PENDING {
        return Err(CoreError::Run(RunError::AttemptNotActive));
    }
    let mut builder = RunBuilder::new(
        state,
        &input.command_id,
        &input.event_id,
        &input.occurred_at,
    );
    emit_start_failure_item(
        &mut builder,
        state,
        input,
        &thread.thread_id,
        &run_id,
        &attempt_id,
    )?;
    let mut updated_run = run;
    updated_run.status = THREAD_STATUS_FAILED.to_string();
    updated_run.completed_at = Some(input.occurred_at.clone());
    builder.emit(
        RUN_UPDATED_EVENT,
        &thread.thread_id,
        Some(&updated_run.run_id),
        updated_run.to_value(),
    )?;
    let mut updated_attempt = attempt;
    updated_attempt.status = ATTEMPT_STATUS_FAILED.to_string();
    updated_attempt.completed_at = Some(input.occurred_at.clone());
    builder.emit(
        ATTEMPT_UPDATED_EVENT,
        &thread.thread_id,
        Some(&updated_run.run_id),
        updated_attempt.to_value(),
    )?;
    advance_queue(&mut builder, &thread.thread_id)?;
    builder.finish(RunReply::TurnStartFailed { run_id, attempt_id })
}

fn emit_start_failure_item(
    builder: &mut RunBuilder<'_>,
    state: &DecisionState,
    input: &TurnStartFailed,
    thread_id: &str,
    run_id: &str,
    attempt_id: &str,
) -> Result<(), CoreError> {
    let item = crate::run_activity::failed_start_item(
        attempt_id,
        thread_id,
        run_id,
        state.next_item_ordinal(run_id)?,
        &input.occurred_at,
        &input.error,
    );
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

fn require_run(state: &DecisionState, run_id: &str) -> Result<RunRecord, CoreError> {
    state
        .run(run_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::RunNotFound))
}

fn require_attempt(state: &DecisionState, attempt_id: &str) -> Result<AttemptRecord, CoreError> {
    state
        .attempt(attempt_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))
}

fn require_active_attempt(
    state: &DecisionState,
    run: &RunRecord,
    attempt_id: &str,
) -> Result<AttemptRecord, CoreError> {
    if run.current_attempt.as_deref() != Some(attempt_id) {
        return Err(CoreError::Run(RunError::AttemptNotActive));
    }
    let attempt = require_attempt(state, attempt_id)?;
    if attempt.run_id != run.run_id {
        return Err(CoreError::Run(RunError::AttemptNotActive));
    }
    Ok(attempt)
}

fn require_active_thread(
    state: &DecisionState,
    thread_id: &str,
) -> Result<ThreadRecord, CoreError> {
    match state.thread(thread_id) {
        Some(thread) if thread.deleted_at.is_none() => Ok(thread.clone()),
        _ => Err(CoreError::Thread(crate::ThreadError::ThreadNotFound)),
    }
}

fn require_status(run: &RunRecord, expected: &str) -> Result<(), CoreError> {
    if run.status != expected {
        return Err(CoreError::Run(RunError::InvalidRunState {
            status: run.status.clone(),
        }));
    }
    Ok(())
}
