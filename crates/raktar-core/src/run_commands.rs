use crate::run_actions::{
    new_attempt, new_queued_run, new_user_message, start_turn_action, stop_turn_action,
    turn_start_action_id,
};
use crate::run_state::{RunBuilder, advance_queue, latest_in_flight, queued_runs, require_ids};
use crate::run_types::*;
use crate::text::{trim_white_space, utf16_length};
use crate::thread::{
    THREAD_CREATED_EVENT, require_active_project, require_thread, validate_model,
    validate_permission_mode, validate_provider_available, validate_provider_id_text,
    validate_work_style, validated_title,
};
use crate::{CoreError, DecisionState};
use raktar_messages::{
    ApprovalRequestEnd, ApprovalRequestOutcome, PendingRequestSummary, ThreadRecord, ToValue,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateThreadWithFirstMessage {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub project_id: String,
    pub title: String,
    pub provider: String,
    pub model: String,
    pub permission_mode: String,
    pub work_style: String,
    pub message_id: String,
    pub message_text: String,
    pub run_id: String,
    pub attempt_id: String,
}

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

pub fn decide_create_thread_with_first_message(
    state: &DecisionState,
    command: &CreateThreadWithFirstMessage,
) -> Result<RunDecision, CoreError> {
    require_ids(&[
        &command.command_id,
        &command.thread_id,
        &command.project_id,
        &command.message_id,
        &command.run_id,
        &command.attempt_id,
    ])?;
    validate_provider_id_text(&command.provider)?;
    validate_model(&command.model)?;
    validate_permission_mode(&command.permission_mode)?;
    validate_work_style(&command.work_style)?;
    let title = validated_title(&command.title)?;
    let project_id = trim_white_space(&command.project_id).to_string();
    let thread_id = trim_white_space(&command.thread_id).to_string();
    let message_id = trim_white_space(&command.message_id).to_string();
    let run_id = trim_white_space(&command.run_id).to_string();
    let attempt_id = trim_white_space(&command.attempt_id).to_string();
    require_active_project(state, &project_id)?;
    if state.thread(&thread_id).is_some() {
        return Err(CoreError::Thread(crate::ThreadError::ThreadExists));
    }
    let provider = validate_provider_available(state, &command.provider)?;
    let thread_record =
        first_message_thread_record(command, &thread_id, &project_id, title, provider);
    let mut run = new_queued_run(
        run_id.clone(),
        &thread_record,
        FIRST_RUN_ORDINAL,
        message_id.clone(),
        attempt_id.clone(),
        &command.occurred_at,
    );
    run.status = THREAD_STATUS_PREPARING.to_string();
    let attempt = new_attempt(attempt_id.clone(), run_id.clone());
    let message = new_user_message(message_id, &thread_id, command.message_text.clone());
    let mut builder = RunBuilder::new(
        state,
        &command.command_id,
        &command.event_id,
        &command.occurred_at,
    );
    builder.emit(
        THREAD_CREATED_EVENT,
        &thread_id,
        None,
        thread_record.to_value(),
    )?;
    builder.emit(
        MESSAGE_SENT_EVENT,
        &thread_id,
        Some(&run_id),
        message.to_value(),
    )?;
    builder.emit(RUN_CREATED_EVENT, &thread_id, Some(&run_id), run.to_value())?;
    builder.emit(
        ATTEMPT_CREATED_EVENT,
        &thread_id,
        Some(&run_id),
        attempt.to_value(),
    )?;
    let thread = builder
        .state
        .thread(&thread_id)
        .cloned()
        .ok_or(CoreError::Thread(crate::ThreadError::ThreadNotFound))?;
    let stored_run = builder
        .state
        .run(&run_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::RunNotFound))?;
    let stored_attempt = builder
        .state
        .attempt(&attempt_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    builder.finish(RunReply::ThreadCreatedWithFirstMessage {
        thread: Box::new(thread),
        run: Box::new(stored_run),
        attempt: Box::new(stored_attempt),
    })
}

fn first_message_thread_record(
    command: &CreateThreadWithFirstMessage,
    thread_id: &str,
    project_id: &str,
    title: String,
    provider: String,
) -> ThreadRecord {
    ThreadRecord {
        thread_id: thread_id.to_string(),
        project_id: project_id.to_string(),
        title,
        status: THREAD_STATUS_IDLE.to_string(),
        provider,
        model: trim_white_space(&command.model).to_string(),
        permission_mode: trim_white_space(&command.permission_mode).to_string(),
        work_style: trim_white_space(&command.work_style).to_string(),
        retired: false,
        retired_at: None,
        created_at: command.occurred_at.clone(),
        updated_at: command.occurred_at.clone(),
        deleted_at: None,
    }
}

pub fn decide_send_message(
    state: &DecisionState,
    command: &SendMessage,
) -> Result<RunDecision, CoreError> {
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
    let mut builder = RunBuilder::new(
        state,
        &command.command_id,
        &command.event_id,
        &command.occurred_at,
    );
    if thread.retired {
        reactivate_thread(&mut builder, &thread)?;
    }
    release_held_runs(&mut builder, &thread_id)?;
    advance_queue(&mut builder, &thread_id)?;
    let in_flight = latest_in_flight(&builder.state, &thread_id).is_some();
    let ordinal = next_run_ordinal(&builder.state, &thread_id)?;
    let mut run = new_queued_run(
        run_id.clone(),
        &thread,
        ordinal,
        message_id.clone(),
        attempt_id.clone(),
        &command.occurred_at,
    );
    if !in_flight {
        run.status = THREAD_STATUS_STARTING.to_string();
    }
    let attempt = new_attempt(attempt_id.clone(), run_id.clone());
    let message = new_user_message(message_id.clone(), &thread_id, command.text.clone());
    builder.emit(
        MESSAGE_SENT_EVENT,
        &thread_id,
        Some(&run_id),
        message.to_value(),
    )?;
    builder.emit(RUN_CREATED_EVENT, &thread_id, Some(&run_id), run.to_value())?;
    builder.emit(
        ATTEMPT_CREATED_EVENT,
        &thread_id,
        Some(&run_id),
        attempt.to_value(),
    )?;
    if !in_flight {
        queue_start_action(&mut builder, &thread_id, &run, &attempt)?;
    }
    builder.finish(RunReply::MessageSent {
        thread_id,
        message_id,
        run_id,
    })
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

fn next_run_ordinal(state: &DecisionState, thread_id: &str) -> Result<u64, CoreError> {
    let highest = state
        .runs()
        .filter(|run| run.thread_id == thread_id)
        .map(|run| run.ordinal)
        .max();
    match highest {
        None => Ok(FIRST_RUN_ORDINAL),
        Some(value) => value
            .checked_add(1)
            .ok_or(CoreError::StreamPositionOverflow),
    }
}

pub fn decide_stop_thread(
    state: &DecisionState,
    command: &StopThread,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&command.command_id, &command.thread_id])?;
    let thread_id = trim_white_space(&command.thread_id).to_string();
    require_thread(state, &thread_id)?;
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
    if run.stop_requested_at.is_none() {
        let mut updated = run.clone();
        updated.stop_requested_at = Some(builder.occurred_at.clone());
        builder.emit(
            RUN_UPDATED_EVENT,
            thread_id,
            Some(&run.run_id),
            updated.to_value(),
        )?;
    }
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
    attempt.status = THREAD_STATUS_INTERRUPTED.to_string();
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
