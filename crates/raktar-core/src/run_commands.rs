use crate::run_actions::{
    new_attempt, new_queued_run, new_user_message_item, start_turn_action, stop_turn_action,
    turn_start_action_id,
};
use crate::run_state::{
    RunBuilder, advance_queue, item_ordinal, latest_in_flight, next_run_ordinal, queued_runs,
    require_ids, require_new_user_message_id,
};
use crate::run_types::*;
use crate::text::{trim_white_space, utf16_length};
use crate::thread::require_thread;
use crate::{CoreError, DecisionState};
use raktar_messages::{
    ActivityItemChanged, ApprovalRequestEnd, ApprovalRequestOutcome, PendingRequestSummary,
    QueuedMessage, ThreadRecord, ToValue,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendMessage {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub message_id: String,
    pub text: String,
    /// The steer delivery joins in issue 103.
    pub delivery: DeliveryChoice,
    pub run_id: String,
    pub attempt_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopThread {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequestPending {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub run_id: String,
    pub request_id: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequestEnded {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub request_id: String,
    pub outcome: ApprovalRequestOutcome,
}

pub fn decide_send_message(
    state: &DecisionState,
    command: &SendMessage,
) -> Result<RunDecision, CoreError> {
    let (thread, ids) = validate_send_message(state, command)?;
    let (mut builder, in_flight) = prepare_send_builder(state, command, &thread, &ids)?;
    emit_new_message_run(&mut builder, command, &thread, &ids, in_flight)?;
    builder.finish(RunReply::MessageSent {
        thread_id: ids.thread_id,
        message_id: ids.message_id,
        run_id: ids.run_id,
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
    require_new_user_message_id(state, &message_id)?;
    let ids = SendMessageIds {
        thread_id,
        message_id,
        run_id,
        attempt_id,
    };
    Ok((thread, ids))
}

fn prepare_send_builder(
    state: &DecisionState,
    command: &SendMessage,
    thread: &ThreadRecord,
    ids: &SendMessageIds,
) -> Result<(RunBuilder, bool), CoreError> {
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
    let in_flight = latest_in_flight(&builder.state, &ids.thread_id).is_some();
    Ok((builder, in_flight))
}

fn emit_new_message_run(
    builder: &mut RunBuilder,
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
    builder: &mut RunBuilder,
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
    builder: &mut RunBuilder,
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
    queue_start_action(builder, &ids.thread_id, &run, &attempt)
}

fn emit_starting_message_item(
    builder: &mut RunBuilder,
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

fn reactivate_thread(builder: &mut RunBuilder, thread: &ThreadRecord) -> Result<(), CoreError> {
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

fn release_held_runs(builder: &mut RunBuilder, thread_id: &str) -> Result<(), CoreError> {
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
    builder: &mut RunBuilder,
    thread_id: &str,
    run: &raktar_messages::RunRecord,
    attempt: &raktar_messages::AttemptRecord,
) -> Result<(), CoreError> {
    let thread = builder
        .state
        .thread(thread_id)
        .cloned()
        .ok_or(CoreError::Thread(crate::ThreadError::ThreadNotFound))?;
    let action = start_turn_action(
        &builder.state,
        &builder.command_id,
        &builder.occurred_at,
        &thread,
        run,
        attempt,
    )?;
    builder.queued_actions.push(action);
    Ok(())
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
    cancel_pending_requests(&mut builder, &thread_id)?;
    if let Some(run) = &in_flight {
        stop_in_flight(&mut builder, &thread_id, run)?;
    }
    builder.finish(RunReply::ThreadStopped {
        run_id: in_flight.map(|run| run.run_id),
    })
}

fn hold_queued_runs(builder: &mut RunBuilder, thread_id: &str) -> Result<(), CoreError> {
    for mut run in queued_runs(&builder.state, thread_id) {
        if run.on_hold {
            continue;
        }
        run.on_hold = true;
        builder.emit(
            RUN_UPDATED_EVENT,
            thread_id,
            Some(&run.run_id),
            run.to_value(),
        )?;
    }
    Ok(())
}

fn cancel_pending_requests(builder: &mut RunBuilder, thread_id: &str) -> Result<(), CoreError> {
    let pending = builder.state.pending_requests_for(thread_id);
    for (request_id, run_id) in pending {
        let run_ref = (!run_id.is_empty()).then_some(run_id.as_str());
        let payload = ApprovalRequestEnd {
            request_id,
            outcome: ApprovalRequestOutcome::Cancelled,
        };
        builder.emit(
            APPROVAL_REQUEST_ENDED_EVENT,
            thread_id,
            run_ref,
            payload.to_value(),
        )?;
    }
    Ok(())
}

fn stop_in_flight(
    builder: &mut RunBuilder,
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
    builder: &mut RunBuilder,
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
    builder: &mut RunBuilder,
    thread_id: &str,
    run: &raktar_messages::RunRecord,
) -> Result<(), CoreError> {
    let mut updated = run.clone();
    updated.status = THREAD_STATUS_INTERRUPTED.to_string();
    updated.completed_at = Some(builder.occurred_at.clone());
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
        builder
            .cancelled_action_ids
            .push(turn_start_action_id(&attempt_id));
    }
    Ok(())
}

pub fn decide_approval_request_pending(
    state: &DecisionState,
    input: &ApprovalRequestPending,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&input.command_id, &input.run_id, &input.request_id])?;
    let run_id = trim_white_space(&input.run_id).to_string();
    let request_id = trim_white_space(&input.request_id).to_string();
    let run = state
        .run(&run_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::RunNotFound))?;
    let thread = require_thread(state, &run.thread_id)?;
    if thread.deleted_at.is_some() {
        return Err(CoreError::Thread(crate::ThreadError::ThreadNotFound));
    }
    if run.status != THREAD_STATUS_RUNNING {
        return Err(CoreError::Run(RunError::InvalidRunState {
            status: run.status.clone(),
        }));
    }
    let mut builder = RunBuilder::new(
        state,
        &input.command_id,
        &input.event_id,
        &input.occurred_at,
    );
    let summary = PendingRequestSummary {
        request_id: request_id.clone(),
        kind: input.kind.clone(),
        created_at: input.occurred_at.clone(),
    };
    builder.emit(
        APPROVAL_REQUEST_PENDING_EVENT,
        &run.thread_id,
        Some(&run.run_id),
        summary.to_value(),
    )?;
    builder.finish(RunReply::ApprovalRequestPending { request_id })
}

pub fn decide_approval_request_ended(
    state: &DecisionState,
    input: &ApprovalRequestEnded,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&input.command_id, &input.thread_id, &input.request_id])?;
    let thread_id = trim_white_space(&input.thread_id).to_string();
    let request_id = trim_white_space(&input.request_id).to_string();
    require_thread(state, &thread_id)?;
    let run_id = state
        .pending_request_run_id(&thread_id, &request_id)
        .ok_or(CoreError::Run(RunError::RequestNotFound))?;
    let mut builder = RunBuilder::new(
        state,
        &input.command_id,
        &input.event_id,
        &input.occurred_at,
    );
    let payload = ApprovalRequestEnd {
        request_id: request_id.clone(),
        outcome: input.outcome,
    };
    let run_ref = (!run_id.is_empty()).then_some(run_id.as_str());
    builder.emit(
        APPROVAL_REQUEST_ENDED_EVENT,
        &thread_id,
        run_ref,
        payload.to_value(),
    )?;
    builder.finish(RunReply::ApprovalRequestEnded { request_id })
}
