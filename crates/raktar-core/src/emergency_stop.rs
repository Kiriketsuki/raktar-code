//! Emergency stop decision rules of spec 13 B23 to B27 and B51.

use crate::approval::cancel_pending_requests;
use crate::run_actions::{emergency_stop_action, turn_start_action_id, turn_steer_action_id};
use crate::run_state::{RunBuilder, is_in_flight_status, latest_in_flight, require_ids};
use crate::run_types::*;
use crate::text::trim_white_space;
use crate::{ApprovalRequestEndReason, CoreError, DecisionState};
use raktar_messages::{RunRecord, ToValue};

/// The emergency stop command of spec 13 B23.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmergencyStop {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub run_id: Option<String>,
}

/// Decide one emergency stop command.
pub fn decide_emergency_stop(
    state: &DecisionState,
    command: &EmergencyStop,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&command.command_id, &command.thread_id])?;
    if let Some(run_id) = &command.run_id {
        require_ids(&[run_id])?;
    }
    let thread_id = trim_white_space(&command.thread_id).to_string();
    let thread = state
        .thread(&thread_id)
        .ok_or(CoreError::Thread(crate::ThreadError::ThreadNotFound))?
        .clone();
    let target = if thread.deleted_at.is_some() {
        None
    } else {
        emergency_stop_target(state, &thread_id, command.run_id.as_deref())?
    };
    let mut builder = RunBuilder::new(
        state,
        &command.command_id,
        &command.event_id,
        &command.occurred_at,
    );
    if let Some(run) = target
        .as_ref()
        .filter(|run| is_in_flight_status(&run.status))
    {
        interrupt_run(&mut builder, &thread_id, run)?;
        cancel_pending_requests(&mut builder, &thread_id, ApprovalRequestEndReason::Stop)?;
    }
    builder.queued_actions.push(emergency_stop_action(
        &command.command_id,
        &command.occurred_at,
        &thread,
        target.as_ref(),
    ));
    // Placeholder value because the server chooses released or releasing after the close wait.
    builder.finish(RunReply::ThreadEmergencyStopped {
        outcome: EmergencyStopOutcome::Released,
    })
}

fn emergency_stop_target(
    state: &DecisionState,
    thread_id: &str,
    requested_run_id: Option<&str>,
) -> Result<Option<RunRecord>, CoreError> {
    let target = latest_in_flight(state, thread_id).or_else(|| newest_not_queued(state, thread_id));
    if let Some(requested) = requested_run_id {
        let requested = trim_white_space(requested);
        if target.as_ref().map(|run| run.run_id.as_str()) != Some(requested) {
            return Err(CoreError::Run(RunError::Superseded));
        }
    }
    Ok(target)
}

fn newest_not_queued(state: &DecisionState, thread_id: &str) -> Option<RunRecord> {
    state
        .runs
        .values()
        .filter(|run| run.thread_id == thread_id && run.status != THREAD_STATUS_QUEUED)
        .max_by_key(|run| run.ordinal)
        .cloned()
}

fn interrupt_run(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &RunRecord,
) -> Result<(), CoreError> {
    let mut updated_run = run.clone();
    updated_run.status = THREAD_STATUS_INTERRUPTED.to_string();
    updated_run.completed_at = Some(builder.occurred_at.clone());
    builder.emit(
        RUN_UPDATED_EVENT,
        thread_id,
        Some(&run.run_id),
        updated_run.to_value(),
    )?;
    let attempt_id = run
        .current_attempt
        .clone()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    let mut attempt = builder
        .state
        .attempt(&attempt_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    attempt.status = ATTEMPT_STATUS_INTERRUPTED.to_string();
    attempt.completed_at = Some(builder.occurred_at.clone());
    builder.emit(
        ATTEMPT_UPDATED_EVENT,
        thread_id,
        Some(&run.run_id),
        attempt.to_value(),
    )?;
    if run.status == THREAD_STATUS_STARTING {
        let action_id = if attempt.reason == ATTEMPT_REASON_STEER_RESTART {
            turn_steer_action_id(&attempt_id)
        } else {
            turn_start_action_id(&attempt_id, run.ordinal)
        };
        builder.cancelled_action_ids.push(action_id);
    }
    Ok(())
}
