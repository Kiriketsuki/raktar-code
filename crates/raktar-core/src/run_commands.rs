use crate::run_actions::{
    new_attempt, new_queued_run, new_user_message_item, start_turn_action, stop_turn_action,
    turn_start_action_id, turn_steer_action_id,
};
use crate::run_state::{
    RunBuilder, advance_queue, item_ordinal, latest_in_flight, next_run_ordinal, queued_runs,
    require_ids, require_new_user_message_id,
};
use crate::run_steer::{NewSteerRun, SteerMessage, apply_steer_to_in_flight};
use crate::run_types::*;
use crate::text::{trim_white_space, utf16_length};
use crate::thread::{THREAD_VISITED_EVENT, require_thread};
use crate::thread_visits::last_visit_before;
use crate::{CoreError, DecisionState};
use raktar_messages::{ActivityItemChanged, QueuedMessage, RunRecord, ThreadRecord, ToValue};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendMessage {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub message_id: String,
    pub text: String,
    pub delivery: DeliveryChoice,
    pub run_id: String,
    pub attempt_id: String,
    /// Set by the server when the activity item store already holds `message_id`.
    pub message_id_exists: bool,
    /// Open items of the thread. Steer restart closes items from the superseded attempt.
    pub open_items: Vec<raktar_messages::ActivityItemRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopThread {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
}

pub fn decide_send_message(
    state: &DecisionState,
    command: &SendMessage,
) -> Result<RunDecision, CoreError> {
    let (thread, ids) = validate_send_message(state, command)?;
    let (mut builder, in_flight) = prepare_send_builder(state, command, &thread, &ids)?;
    let reply_run_id = match in_flight {
        Some(ref run) if command.delivery == DeliveryChoice::Steer => {
            let new_run = NewSteerRun {
                run_id: &ids.run_id,
                attempt_id: &ids.attempt_id,
                message: SteerMessage {
                    message_id: &ids.message_id,
                    maker: MESSAGE_MAKER_USER,
                    text: &command.text,
                    created_at: &command.occurred_at,
                },
            };
            apply_steer_to_in_flight(&mut builder, &thread, &new_run, run, &command.open_items)?
        }
        Some(_) => {
            emit_new_message_run(&mut builder, command, &thread, &ids, true)?;
            ids.run_id.clone()
        }
        None => {
            emit_new_message_run(&mut builder, command, &thread, &ids, false)?;
            ids.run_id.clone()
        }
    };
    if thread.last_visited_at.is_none() {
        emit_first_message_visit(&mut builder, &ids.thread_id, &command.occurred_at)?;
    }
    builder.finish(RunReply::MessageSent {
        thread_id: ids.thread_id,
        message_id: ids.message_id,
        run_id: reply_run_id,
    })
}

struct SendMessageIds {
    thread_id: String,
    message_id: String,
    run_id: String,
    attempt_id: String,
}

fn validate_send_message(
    state: &DecisionState,
    command: &SendMessage,
) -> Result<(ThreadRecord, SendMessageIds), CoreError> {
    require_ids(&[
        &command.command_id,
        &command.thread_id,
        &command.message_id,
        &command.run_id,
        &command.attempt_id,
    ])?;
    let units = utf16_length(&command.text);
    if units > MESSAGE_TEXT_MAX_UTF16 {
        return Err(CoreError::Run(RunError::MessageTooLong {
            units,
            limit: MESSAGE_TEXT_MAX_UTF16,
        }));
    }
    let thread_id = trim_white_space(&command.thread_id).to_string();
    let message_id = trim_white_space(&command.message_id).to_string();
    let run_id = trim_white_space(&command.run_id).to_string();
    let attempt_id = trim_white_space(&command.attempt_id).to_string();
    let thread = require_thread(state, &thread_id)?.clone();
    if command.message_id_exists {
        return Err(CoreError::Run(RunError::MessageIdExists));
    }
    require_new_user_message_id(state, &message_id)?;
    if command.delivery == DeliveryChoice::Steer {
        crate::run_steer::validate_steer_against_in_flight(state, &thread_id)?;
    }
    let ids = SendMessageIds {
        thread_id,
        message_id,
        run_id,
        attempt_id,
    };
    Ok((thread, ids))
}

fn prepare_send_builder<'a>(
    state: &'a DecisionState,
    command: &SendMessage,
    thread: &ThreadRecord,
    ids: &SendMessageIds,
) -> Result<(RunBuilder<'a>, Option<RunRecord>), CoreError> {
    let mut builder = RunBuilder::new(
        state,
        &command.command_id,
        &command.event_id,
        &command.occurred_at,
    );
    if thread.retired {
        reactivate_thread(&mut builder, thread)?;
    }
    let had_held_queue = queued_runs(&builder.state, &ids.thread_id)
        .iter()
        .any(|run| run.on_hold);
    release_held_runs(&mut builder, &ids.thread_id)?;
    if !had_held_queue {
        advance_queue(&mut builder, &ids.thread_id)?;
    }
    let in_flight = latest_in_flight(&builder.state, &ids.thread_id);
    Ok((builder, in_flight))
}

fn emit_new_message_run(
    builder: &mut RunBuilder<'_>,
    command: &SendMessage,
    thread: &ThreadRecord,
    ids: &SendMessageIds,
    in_flight: bool,
) -> Result<(), CoreError> {
    let ordinal = next_run_ordinal(&builder.state, &ids.thread_id, None)?;
    if in_flight {
        emit_queued_message_run(builder, command, thread, ids, ordinal)
    } else {
        emit_starting_message_run(builder, command, thread, ids, ordinal)
    }
}

fn emit_queued_message_run(
    builder: &mut RunBuilder<'_>,
    command: &SendMessage,
    thread: &ThreadRecord,
    ids: &SendMessageIds,
    ordinal: u64,
) -> Result<(), CoreError> {
    let queued_message = QueuedMessage {
        message_id: ids.message_id.clone(),
        maker: MESSAGE_MAKER_USER.to_string(),
        text: command.text.clone(),
        created_at: command.occurred_at.clone(),
    };
    let run = new_queued_run(
        ids.run_id.clone(),
        thread,
        ordinal,
        ids.message_id.clone(),
        ids.attempt_id.clone(),
        &command.occurred_at,
        Some(queued_message),
    );
    let attempt = new_attempt(ids.attempt_id.clone(), ids.run_id.clone());
    builder.emit(
        RUN_CREATED_EVENT,
        &ids.thread_id,
        Some(&ids.run_id),
        run.to_value(),
    )?;
    builder.emit(
        ATTEMPT_CREATED_EVENT,
        &ids.thread_id,
        Some(&ids.run_id),
        attempt.to_value(),
    )?;
    Ok(())
}

fn emit_starting_message_run(
    builder: &mut RunBuilder<'_>,
    command: &SendMessage,
    thread: &ThreadRecord,
    ids: &SendMessageIds,
    ordinal: u64,
) -> Result<(), CoreError> {
    let mut run = new_queued_run(
        ids.run_id.clone(),
        thread,
        ordinal,
        ids.message_id.clone(),
        ids.attempt_id.clone(),
        &command.occurred_at,
        None,
    );
    run.status = THREAD_STATUS_STARTING.to_string();
    let attempt = new_attempt(ids.attempt_id.clone(), ids.run_id.clone());
    emit_starting_message_item(builder, command, ids, ordinal)?;
    builder.emit(
        RUN_CREATED_EVENT,
        &ids.thread_id,
        Some(&ids.run_id),
        run.to_value(),
    )?;
    builder.emit(
        ATTEMPT_CREATED_EVENT,
        &ids.thread_id,
        Some(&ids.run_id),
        attempt.to_value(),
    )?;
    queue_start_action(builder, &run, &attempt);
    Ok(())
}

fn emit_starting_message_item(
    builder: &mut RunBuilder<'_>,
    command: &SendMessage,
    ids: &SendMessageIds,
    ordinal: u64,
) -> Result<(), CoreError> {
    let message_ordinal = item_ordinal(ordinal, FIRST_ITEM_NUMBER)?;
    let message = new_user_message_item(
        ids.message_id.clone(),
        &ids.thread_id,
        &ids.run_id,
        command.text.clone(),
        message_ordinal,
        &command.occurred_at,
    );
    builder.emit(
        crate::thread::ACTIVITY_ITEM_CHANGED_EVENT,
        &ids.thread_id,
        Some(&ids.run_id),
        ActivityItemChanged {
            item: message,
            continues_from: None,
        }
        .to_value(),
    )
}

fn emit_first_message_visit(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    occurred_at: &str,
) -> Result<(), CoreError> {
    let current = builder
        .state
        .thread(thread_id)
        .cloned()
        .ok_or(CoreError::Thread(crate::ThreadError::ThreadNotFound))?;
    let record = ThreadRecord {
        last_visited_at: Some(last_visit_before(occurred_at)?),
        ..current
    };
    builder.emit(THREAD_VISITED_EVENT, thread_id, None, record.to_value())
}

fn reactivate_thread(builder: &mut RunBuilder<'_>, thread: &ThreadRecord) -> Result<(), CoreError> {
    let updated = ThreadRecord {
        retired: false,
        retired_at: None,
        updated_at: builder.occurred_at.clone(),
        ..thread.clone()
    };
    builder.emit(
        THREAD_REACTIVATED_EVENT,
        &thread.thread_id,
        None,
        updated.to_value(),
    )
}

fn release_held_runs(builder: &mut RunBuilder<'_>, thread_id: &str) -> Result<(), CoreError> {
    for mut run in queued_runs(&builder.state, thread_id) {
        if !run.on_hold {
            continue;
        }
        run.on_hold = false;
        builder.emit(
            RUN_UPDATED_EVENT,
            thread_id,
            Some(&run.run_id),
            run.to_value(),
        )?;
    }
    Ok(())
}

fn queue_start_action(
    builder: &mut RunBuilder<'_>,
    run: &raktar_messages::RunRecord,
    attempt: &raktar_messages::AttemptRecord,
) {
    let action = start_turn_action(&builder.command_id, &builder.occurred_at, run, attempt);
    builder.queued_actions.push(action);
}

pub fn decide_stop_thread(
    state: &DecisionState,
    command: &StopThread,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&command.command_id, &command.thread_id])?;
    let thread_id = trim_white_space(&command.thread_id).to_string();
    let thread = state
        .thread(&thread_id)
        .ok_or(CoreError::Thread(crate::ThreadError::ThreadNotFound))?;
    if thread.deleted_at.is_some() {
        return Ok(RunDecision {
            events: Vec::new(),
            read_model_changes: Vec::new(),
            queued_actions: Vec::new(),
            cancelled_action_ids: Vec::new(),
            reply: RunReply::ThreadStopped { run_id: None },
        });
    }
    let in_flight = latest_in_flight(state, &thread_id);
    let mut builder = RunBuilder::new(
        state,
        &command.command_id,
        &command.event_id,
        &command.occurred_at,
    );
    hold_queued_runs(&mut builder, &thread_id)?;
    crate::approval::cancel_pending_requests(
        &mut builder,
        &thread_id,
        crate::ApprovalRequestEndReason::Stop,
    )?;
    if let Some(run) = &in_flight {
        stop_in_flight(&mut builder, &thread_id, run)?;
    }
    builder.finish(RunReply::ThreadStopped {
        run_id: in_flight.map(|run| run.run_id),
    })
}

fn hold_queued_runs(builder: &mut RunBuilder<'_>, thread_id: &str) -> Result<(), CoreError> {
    for mut run in queued_runs(&builder.state, thread_id) {
        if run.on_hold && !run.steer_when_running {
            continue;
        }
        run.on_hold = true;
        run.steer_when_running = false;
        builder.emit(
            RUN_UPDATED_EVENT,
            thread_id,
            Some(&run.run_id),
            run.to_value(),
        )?;
    }
    Ok(())
}

fn stop_in_flight(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &raktar_messages::RunRecord,
) -> Result<(), CoreError> {
    match run.status.as_str() {
        THREAD_STATUS_RUNNING => stop_running_turn(builder, thread_id, run),
        THREAD_STATUS_PREPARING | THREAD_STATUS_STARTING => {
            stop_before_turn(builder, thread_id, run)
        }
        _ => Ok(()),
    }
}

fn stop_running_turn(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &raktar_messages::RunRecord,
) -> Result<(), CoreError> {
    let mut updated = run.clone();
    updated.stop_requested_at = Some(builder.occurred_at.clone());
    builder.emit(
        RUN_UPDATED_EVENT,
        thread_id,
        Some(&run.run_id),
        updated.to_value(),
    )?;
    let attempt_id = run
        .current_attempt
        .clone()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    builder.queued_actions.push(stop_turn_action(
        &builder.command_id,
        &builder.occurred_at,
        thread_id,
        &run.run_id,
        &attempt_id,
    ));
    Ok(())
}

fn stop_before_turn(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &RunRecord,
) -> Result<(), CoreError> {
    let updated = RunRecord {
        status: THREAD_STATUS_INTERRUPTED.to_string(),
        completed_at: Some(builder.occurred_at.clone()),
        ..run.clone()
    };
    builder.emit(
        RUN_UPDATED_EVENT,
        thread_id,
        Some(&run.run_id),
        updated.to_value(),
    )?;
    let (attempt_id, attempt_reason) = interrupt_run_attempt(builder, thread_id, run)?;
    if run.status == THREAD_STATUS_STARTING {
        record_starting_stop_actions(builder, thread_id, run, &attempt_id, &attempt_reason);
    }
    Ok(())
}

fn interrupt_run_attempt(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &RunRecord,
) -> Result<(String, String), CoreError> {
    let attempt_id = run
        .current_attempt
        .clone()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    let attempt = builder
        .state
        .attempt(&attempt_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    let updated = raktar_messages::AttemptRecord {
        status: ATTEMPT_STATUS_INTERRUPTED.to_string(),
        completed_at: Some(builder.occurred_at.clone()),
        ..attempt
    };
    builder.emit(
        ATTEMPT_UPDATED_EVENT,
        thread_id,
        Some(&run.run_id),
        updated.to_value(),
    )?;
    Ok((attempt_id, updated.reason))
}

fn record_starting_stop_actions(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &RunRecord,
    attempt_id: &str,
    attempt_reason: &str,
) {
    if attempt_reason == ATTEMPT_REASON_STEER_RESTART {
        builder
            .cancelled_action_ids
            .push(turn_steer_action_id(attempt_id));
        builder.queued_actions.push(stop_turn_action(
            &builder.command_id,
            &builder.occurred_at,
            thread_id,
            &run.run_id,
            attempt_id,
        ));
    } else {
        builder
            .cancelled_action_ids
            .push(turn_start_action_id(attempt_id, run.ordinal));
    }
}
