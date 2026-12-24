//! Pure rules for steer delivery and waiting steer messages.
//!
//! Rules: spec 04 B19 to B22, B34, B35, E7, A6 and spec 05 B3 to B5.

use crate::run_actions::{
    active_steer_action, active_steer_action_id, new_attempt, new_message_item, new_queued_run,
    new_steer_attempt, steer_restart_action,
};
use crate::run_activity::stored_activity_item_id;
use crate::run_state::{RunBuilder, latest_in_flight, next_run_ordinal, queued_runs, require_ids};
use crate::run_types::*;
use crate::text::trim_white_space;
use crate::thread::{ACTIVITY_ITEM_CHANGED_EVENT, cancel_run_and_attempt};
use crate::{CoreError, DecisionState};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, CapabilityReport, QueuedMessage, RunRecord,
    ThreadRecord, ToValue,
};

const STEER_ATTEMPT_PREFIX: &str = "steer-attempt:";

pub(crate) struct SteerMessage<'a> {
    pub(crate) message_id: &'a str,
    pub(crate) maker: &'a str,
    pub(crate) text: &'a str,
    pub(crate) created_at: &'a str,
}

pub(crate) struct NewSteerRun<'a> {
    pub(crate) run_id: &'a str,
    pub(crate) attempt_id: &'a str,
    pub(crate) message: SteerMessage<'a>,
}

fn can_steer_with_caps(caps: &CapabilityReport) -> bool {
    caps.turns.active_steering
        || (caps.turns.steer_by_interrupt_and_restart && caps.turns.interrupt)
}

/// Validate a steer send against any current in-flight run before emitting events.
pub(crate) fn validate_steer_against_in_flight(
    state: &DecisionState,
    thread_id: &str,
) -> Result<(), CoreError> {
    let Some(run) = latest_in_flight(state, thread_id) else {
        return Ok(());
    };
    if run.stop_requested_at.is_some() {
        return Err(CoreError::Run(RunError::SteerStopReached));
    }
    let caps = state.thread_capability_report(thread_id);
    let can_steer = can_steer_with_caps(&caps);
    if run.status == THREAD_STATUS_RUNNING {
        if !can_steer && !caps.turns.queued_messages {
            return Err(CoreError::Run(RunError::SteerUnavailable));
        }
    } else if !can_steer {
        return Err(CoreError::Run(RunError::SteerUnavailable));
    }
    Ok(())
}

pub(crate) fn apply_steer_to_in_flight(
    builder: &mut RunBuilder<'_>,
    thread: &ThreadRecord,
    new_run: &NewSteerRun<'_>,
    in_flight: &RunRecord,
    open_items: &[ActivityItemRecord],
) -> Result<String, CoreError> {
    validate_steer_against_in_flight(&builder.state, &thread.thread_id)?;
    let caps = builder.state.thread_capability_report(&thread.thread_id);
    if in_flight.status == THREAD_STATUS_RUNNING {
        apply_steer_to_running(builder, thread, new_run, in_flight, &caps, open_items)
    } else {
        emit_steer_queued_run(builder, thread, new_run, true)?;
        Ok(new_run.run_id.to_string())
    }
}

fn apply_steer_to_running(
    builder: &mut RunBuilder<'_>,
    thread: &ThreadRecord,
    new_run: &NewSteerRun<'_>,
    in_flight: &RunRecord,
    caps: &CapabilityReport,
    open_items: &[ActivityItemRecord],
) -> Result<String, CoreError> {
    if caps.turns.active_steering {
        send_active_steer(builder, in_flight, &new_run.message, None)?;
        return Ok(in_flight.run_id.clone());
    }
    if caps.turns.steer_by_interrupt_and_restart && caps.turns.interrupt {
        steer_restart_running_run(
            builder,
            in_flight,
            new_run.attempt_id,
            &new_run.message,
            open_items,
        )?;
        return Ok(in_flight.run_id.clone());
    }
    if caps.turns.queued_messages {
        emit_steer_queued_run(builder, thread, new_run, false)?;
        return Ok(new_run.run_id.to_string());
    }
    Err(CoreError::Run(RunError::SteerUnavailable))
}

fn emit_steer_queued_run(
    builder: &mut RunBuilder<'_>,
    thread: &ThreadRecord,
    new_run: &NewSteerRun<'_>,
    steer_when_running: bool,
) -> Result<(), CoreError> {
    let ordinal = next_run_ordinal(&builder.state, &thread.thread_id, None)?;
    let queued_message = QueuedMessage {
        message_id: new_run.message.message_id.to_string(),
        maker: new_run.message.maker.to_string(),
        text: new_run.message.text.to_string(),
        created_at: new_run.message.created_at.to_string(),
    };
    let mut run = new_queued_run(
        new_run.run_id.to_string(),
        thread,
        ordinal,
        new_run.message.message_id.to_string(),
        new_run.attempt_id.to_string(),
        &builder.occurred_at,
        Some(queued_message),
    );
    run.steer_when_running = steer_when_running;
    let attempt = new_attempt(new_run.attempt_id.to_string(), new_run.run_id.to_string());
    builder.emit(
        RUN_CREATED_EVENT,
        &thread.thread_id,
        Some(new_run.run_id),
        run.to_value(),
    )?;
    builder.emit(
        ATTEMPT_CREATED_EVENT,
        &thread.thread_id,
        Some(new_run.run_id),
        attempt.to_value(),
    )
}

fn send_active_steer(
    builder: &mut RunBuilder<'_>,
    run: &RunRecord,
    message: &SteerMessage<'_>,
    action_index: Option<usize>,
) -> Result<(), CoreError> {
    let attempt_id = run
        .current_attempt
        .clone()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    let attempt = builder
        .state
        .attempt(&attempt_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    emit_steer_message_item(builder, run, message)?;
    let mut action = active_steer_action(
        &builder.command_id,
        &builder.occurred_at,
        run,
        &attempt,
        message.message_id,
    );
    // Multiple waiting steers can join in one turn-started command.
    if let Some(index) = action_index.filter(|value| *value > 0) {
        let number = index
            .checked_add(1)
            .ok_or(CoreError::Run(RunError::OrdinalOverflow))?;
        let key = format!("{}:{number}", builder.command_id);
        action.action_id = active_steer_action_id(&key, &attempt.attempt_id);
    }
    builder.queued_actions.push(action);
    Ok(())
}

pub(crate) fn steer_restart_running_run(
    builder: &mut RunBuilder<'_>,
    run: &RunRecord,
    new_attempt_id: &str,
    message: &SteerMessage<'_>,
    open_items: &[ActivityItemRecord],
) -> Result<(), CoreError> {
    crate::approval::cancel_pending_requests(
        builder,
        &run.thread_id,
        crate::ApprovalRequestEndReason::SteerRestart,
    )?;
    let old_attempt = supersede_current_attempt(builder, run)?;
    close_superseded_open_items(
        builder,
        &run.thread_id,
        &run.run_id,
        &old_attempt.attempt_id,
        open_items,
    )?;
    let next_ordinal = next_attempt_ordinal(&builder.state, &run.run_id, old_attempt.ordinal)?;
    let new_attempt =
        new_steer_attempt(new_attempt_id.to_string(), run.run_id.clone(), next_ordinal);
    builder.emit(
        ATTEMPT_CREATED_EVENT,
        &run.thread_id,
        Some(&run.run_id),
        new_attempt.to_value(),
    )?;
    emit_steer_message_item(builder, run, message)?;
    let mut updated_run = run.clone();
    updated_run.status = THREAD_STATUS_STARTING.to_string();
    updated_run.current_attempt = Some(new_attempt.attempt_id.clone());
    builder.emit(
        RUN_UPDATED_EVENT,
        &run.thread_id,
        Some(&run.run_id),
        updated_run.to_value(),
    )?;
    builder.queued_actions.push(steer_restart_action(
        &builder.command_id,
        &builder.occurred_at,
        &updated_run,
        &new_attempt,
        message.message_id,
    ));
    Ok(())
}

fn close_superseded_open_items(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run_id: &str,
    old_attempt_id: &str,
    open_items: &[ActivityItemRecord],
) -> Result<(), CoreError> {
    for item in open_items {
        if item.run_id.as_deref() != Some(run_id)
            || item.attempt_id.as_deref() != Some(old_attempt_id)
            || item.item_type == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST
            || !crate::run_recovery::is_open_item_status(&item.status)
        {
            continue;
        }
        let mut updated = item.clone();
        updated.status = ACTIVITY_ITEM_STATUS_CANCELLED.to_string();
        updated.updated_at = builder.occurred_at.clone();
        emit_item(builder, thread_id, run_id, updated)?;
    }
    Ok(())
}

fn supersede_current_attempt(
    builder: &mut RunBuilder<'_>,
    run: &RunRecord,
) -> Result<raktar_messages::AttemptRecord, CoreError> {
    let attempt_id = run
        .current_attempt
        .clone()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    let mut attempt = builder
        .state
        .attempt(&attempt_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    attempt.status = ATTEMPT_STATUS_SUPERSEDED.to_string();
    attempt.completed_at = Some(builder.occurred_at.clone());
    builder.emit(
        ATTEMPT_UPDATED_EVENT,
        &run.thread_id,
        Some(&run.run_id),
        attempt.to_value(),
    )?;
    Ok(attempt)
}

fn next_attempt_ordinal(
    state: &DecisionState,
    run_id: &str,
    fallback: u64,
) -> Result<u64, CoreError> {
    let highest = state
        .run_attempts(run_id)
        .iter()
        .map(|attempt| attempt.ordinal)
        .max()
        .unwrap_or(fallback);
    highest
        .checked_add(1)
        .ok_or(CoreError::Run(RunError::OrdinalOverflow))
}

fn emit_steer_message_item(
    builder: &mut RunBuilder<'_>,
    run: &RunRecord,
    message: &SteerMessage<'_>,
) -> Result<(), CoreError> {
    let ordinal = builder.state.next_item_ordinal(&run.run_id)?;
    let item = new_message_item(
        message.message_id.to_string(),
        &run.thread_id,
        &run.run_id,
        ordinal,
        message.maker,
        message.text.to_string(),
        message.created_at,
    );
    emit_item(builder, &run.thread_id, &run.run_id, item)
}

fn emit_item(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run_id: &str,
    item: ActivityItemRecord,
) -> Result<(), CoreError> {
    builder.emit(
        ACTIVITY_ITEM_CHANGED_EVENT,
        thread_id,
        Some(run_id),
        ActivityItemChanged {
            item,
            continues_from: None,
        }
        .to_value(),
    )
}

pub(crate) fn join_waiting_steers(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &RunRecord,
    steer_attempt_id: Option<&str>,
    open_items: &[ActivityItemRecord],
) -> Result<(), CoreError> {
    if run.stop_requested_at.is_some() {
        return Ok(());
    }
    let waiting: Vec<RunRecord> = queued_runs(&builder.state, thread_id)
        .into_iter()
        .filter(|queued| queued.steer_when_running && !queued.on_hold)
        .collect();
    if waiting.is_empty() {
        return Ok(());
    }
    let caps = builder.state.thread_capability_report(thread_id);
    if caps.turns.active_steering {
        join_waiting_active(builder, thread_id, run, waiting)
    } else if caps.turns.steer_by_interrupt_and_restart && caps.turns.interrupt {
        join_waiting_restart(
            builder,
            thread_id,
            run,
            waiting,
            steer_attempt_id,
            open_items,
        )
    } else {
        release_or_cancel_waiting(builder, thread_id, waiting, caps.turns.queued_messages)
    }
}

fn join_waiting_active(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &RunRecord,
    waiting: Vec<RunRecord>,
) -> Result<(), CoreError> {
    let mut joined = 0usize;
    for queued in &waiting {
        let message = queued
            .queued_message
            .clone()
            .ok_or(CoreError::Run(RunError::MessageNotFound))?;
        if fail_if_overlong_waiting_steer(builder, thread_id, queued, &message)? {
            continue;
        }
        let steer_message = SteerMessage {
            message_id: &message.message_id,
            maker: &message.maker,
            text: &message.text,
            created_at: &message.created_at,
        };
        send_active_steer(builder, run, &steer_message, Some(joined))?;
        joined = joined
            .checked_add(1)
            .ok_or(CoreError::Run(RunError::OrdinalOverflow))?;
        cancel_run_and_attempt(builder, thread_id, queued, true)?;
    }
    Ok(())
}

fn join_waiting_restart(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &RunRecord,
    waiting: Vec<RunRecord>,
    steer_attempt_id: Option<&str>,
    open_items: &[ActivityItemRecord],
) -> Result<(), CoreError> {
    for queued in waiting {
        let message = queued
            .queued_message
            .clone()
            .ok_or(CoreError::Run(RunError::MessageNotFound))?;
        if fail_if_overlong_waiting_steer(builder, thread_id, &queued, &message)? {
            continue;
        }
        let new_attempt_id = match steer_attempt_id {
            Some(id) => {
                require_ids(&[id])?;
                trim_white_space(id).to_string()
            }
            None => stored_activity_item_id(&format!("{STEER_ATTEMPT_PREFIX}{}", queued.run_id)),
        };
        let steer_message = SteerMessage {
            message_id: &message.message_id,
            maker: &message.maker,
            text: &message.text,
            created_at: &message.created_at,
        };
        steer_restart_running_run(builder, run, &new_attempt_id, &steer_message, open_items)?;
        return cancel_run_and_attempt(builder, thread_id, &queued, true);
    }
    Ok(())
}

fn fail_if_overlong_waiting_steer(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    queued: &RunRecord,
    message: &QueuedMessage,
) -> Result<bool, CoreError> {
    if crate::text::utf16_length(&message.text) <= MESSAGE_TEXT_MAX_UTF16 {
        return Ok(false);
    }
    let attempt_id = queued
        .current_attempt
        .clone()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    let attempt = builder
        .state
        .attempt(&attempt_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    crate::run_state::fail_overlong_queued_run(
        builder,
        thread_id,
        queued.clone(),
        attempt,
        message,
    )?;
    Ok(true)
}

fn release_or_cancel_waiting(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    waiting: Vec<RunRecord>,
    keep_as_queued: bool,
) -> Result<(), CoreError> {
    for mut queued in waiting {
        if keep_as_queued {
            queued.steer_when_running = false;
            builder.emit(
                RUN_UPDATED_EVENT,
                thread_id,
                Some(&queued.run_id),
                queued.to_value(),
            )?;
        } else {
            cancel_run_and_attempt(builder, thread_id, &queued, true)?;
        }
    }
    Ok(())
}
