use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, CoreError, DecisionState, DeliveryChoice, RunDecision, RunError,
    RunReply, SendMessage, StopThread, TurnEndState, TurnEnded, TurnStartFailed, TurnStarted,
    decide_activity_item_changed, decide_send_message, decide_stop_thread, decide_turn_ended,
    decide_turn_start_failed, decide_turn_started, read_activity_item_record, thread_stream,
};
use raktar_messages::{
    ActivityItemRecord, ErrorKind, FromValue, MessageError, VALUE_VERSION, Value, read,
    record_field, write,
};
use raktar_store::{CommandStatus as StoreCommandStatus, CommitRequest, CommitResult, TargetKind};

use super::super::provider_worker::{ProviderInput, ProviderTurnStatus};
use super::super::store_task::StoreTaskError;
use super::super::timestamp::ServerTime;
use super::commit::{
    apply_events, broadcast_live_events, convert_read_model_change, encode_event,
    hand_off_queued_actions, rejection_from_stored,
};
use super::provider_activity::{ActivityRequest, activity_update, namespaced_item_id};
use super::system::CommandContext;
use super::types::{CommandError, CommandTaskError, Rejection, RunCommandOutcome, RunCommandReply};

const TURN_STARTED_COMMAND_NAME: &str = "turn.started";
const ACTIVITY_ITEM_COMMAND_NAME: &str = "activity.item.changed";
const TURN_ENDED_COMMAND_NAME: &str = "turn.ended";
const TURN_START_FAILED_COMMAND_NAME: &str = "turn.start.failed";
const MESSAGE_SENT_REPLY_TAG: &str = "message_sent";
const THREAD_STOPPED_REPLY_TAG: &str = "thread_stopped";
const FIELD_THREAD_ID: &str = "thread_id";
const FIELD_MESSAGE_ID: &str = "message_id";
const FIELD_RUN_ID: &str = "run_id";
const INVALID_REQUEST_TAG: &str = "invalid-request";
const INVALID_REQUEST_MESSAGE: &str = "the message input is not valid";
const CONFLICT_TAG: &str = "conflict";
const MESSAGE_ID_CONFLICT_MESSAGE: &str = "the message id already exists";
const NOT_FOUND_TAG: &str = "not-found";
const RUN_NOT_FOUND_MESSAGE: &str = "the run was not found";
const CANCEL_ACTION_REASON: &str = "turn start cancelled";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RunAction {
    SendMessage {
        message_id: String,
        text: String,
        delivery: DeliveryChoice,
    },
    StopThread,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RunCommandRequest {
    pub(super) command_id: String,
    pub(super) command_name: String,
    pub(super) thread_id: String,
    pub(super) action: RunAction,
}

pub(super) async fn handle_run_command(
    state: DecisionState,
    context: &CommandContext,
    request: RunCommandRequest,
) -> Result<(DecisionState, Result<RunCommandReply, CommandError>), CommandTaskError> {
    let time = match context.clock.now() {
        Ok(time) => time,
        Err(error) => return Ok((state, Err(CommandError::Clock(error)))),
    };
    let decision = match decide_run_command(&state, &request, &time) {
        Ok(decision) => decision,
        Err(error) => {
            return submit_run_rejection(state, context, &request, &error, &time).await;
        }
    };
    commit_run_command(state, context, &request, decision, &time).await
}

fn decide_run_command(
    state: &DecisionState,
    request: &RunCommandRequest,
    time: &ServerTime,
) -> Result<RunDecision, CoreError> {
    match &request.action {
        RunAction::SendMessage {
            message_id,
            text,
            delivery,
        } => decide_send_message(
            state,
            &SendMessage {
                command_id: request.command_id.clone(),
                event_id: uuid::Uuid::new_v4().to_string(),
                occurred_at: time.timestamp.clone(),
                thread_id: request.thread_id.clone(),
                message_id: message_id.clone(),
                text: text.clone(),
                delivery: *delivery,
                run_id: uuid::Uuid::new_v4().to_string(),
                attempt_id: uuid::Uuid::new_v4().to_string(),
            },
        ),
        RunAction::StopThread => decide_stop_thread(
            state,
            &StopThread {
                command_id: request.command_id.clone(),
                event_id: uuid::Uuid::new_v4().to_string(),
                occurred_at: time.timestamp.clone(),
                thread_id: request.thread_id.clone(),
            },
        ),
    }
}

async fn commit_run_command(
    state: DecisionState,
    context: &CommandContext,
    request: &RunCommandRequest,
    decision: RunDecision,
    time: &ServerTime,
) -> Result<(DecisionState, Result<RunCommandReply, CommandError>), CommandTaskError> {
    let commit = match build_run_commit(
        &request.command_id,
        &request.command_name,
        &request.thread_id,
        &decision,
        time,
        true,
    ) {
        Ok(commit) => commit,
        Err(error) => return Ok((state, Err(error))),
    };
    let result = match context.store.commit(commit).await {
        Ok(result) => result,
        Err(error) => return Ok((state, Err(map_store_error(error)))),
    };
    if result.repeat {
        return Ok((state, repeat_run_reply(&result)));
    }
    let (next_state, broadcast_error) =
        finish_new_run_commit(state, context, &request.command_id, &decision, &result)?;
    if let Some(error) = broadcast_error {
        return Ok((next_state, Err(error)));
    }
    let reply = RunCommandReply {
        outcome: RunCommandOutcome::Accepted {
            reply: decision.reply,
            cursor: result.outcome_sequence,
        },
        repeat: false,
    };
    Ok((next_state, Ok(reply)))
}

async fn submit_run_rejection(
    state: DecisionState,
    context: &CommandContext,
    request: &RunCommandRequest,
    error: &CoreError,
    time: &ServerTime,
) -> Result<(DecisionState, Result<RunCommandReply, CommandError>), CommandTaskError> {
    let rejection = run_rejection(error);
    let commit = CommitRequest {
        command_id: request.command_id.clone(),
        target_kind: TargetKind::Thread,
        target: request.thread_id.clone(),
        target_stream: thread_stream(&request.thread_id),
        command_name: request.command_name.clone(),
        accepted_at: time.unix_seconds,
        status: StoreCommandStatus::Rejected,
        error: Some(rejection.tag.clone()),
        reply_text: None,
        events: Vec::new(),
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
    };
    let result = match context.store.commit(commit).await {
        Ok(result) => result,
        Err(error) => return Ok((state, Err(map_store_error(error)))),
    };
    if result.repeat {
        return Ok((state, repeat_run_reply(&result)));
    }
    Ok((
        state,
        Ok(RunCommandReply {
            outcome: RunCommandOutcome::Rejected {
                rejection,
                cursor: result.outcome_sequence,
            },
            repeat: false,
        }),
    ))
}

fn finish_new_run_commit(
    state: DecisionState,
    context: &CommandContext,
    command_id: &str,
    decision: &RunDecision,
    result: &CommitResult,
) -> Result<(DecisionState, Option<CommandError>), CommandTaskError> {
    hand_off_queued_actions(context, &result.queued_actions);
    let next_state = match apply_events(state, &decision.events) {
        Ok(next) => next,
        Err(error) => {
            return Err(CommandTaskError::StateApply {
                command_id: command_id.to_string(),
                error,
            });
        }
    };
    cancel_action_ids(context, &decision.cancelled_action_ids);
    let broadcast_error = broadcast_live_events(
        context,
        TargetKind::Thread,
        result.outcome_sequence,
        result,
        &decision.events,
    )
    .err();
    Ok((next_state, broadcast_error))
}

fn build_run_commit(
    command_id: &str,
    command_name: &str,
    thread_id: &str,
    decision: &RunDecision,
    time: &ServerTime,
    store_reply: bool,
) -> Result<CommitRequest, CommandError> {
    let mut events = Vec::with_capacity(decision.events.len());
    for event in &decision.events {
        events.push(encode_event(event, time.unix_seconds)?);
    }
    let read_model_changes = decision
        .read_model_changes
        .iter()
        .map(convert_read_model_change)
        .collect::<Result<Vec<_>, _>>()?;
    let reply_text = if store_reply {
        Some(encode_run_reply(&decision.reply)?)
    } else {
        None
    };
    let queued_actions =
        super::action_records::records_from_requests(&decision.queued_actions, time.unix_millis)?;
    Ok(CommitRequest {
        command_id: command_id.to_string(),
        target_kind: TargetKind::Thread,
        target: thread_id.to_string(),
        target_stream: thread_stream(thread_id),
        command_name: command_name.to_string(),
        accepted_at: time.unix_seconds,
        status: StoreCommandStatus::Accepted,
        error: None,
        reply_text,
        events,
        read_model_changes,
        queued_actions,
    })
}

fn cancel_action_ids(context: &CommandContext, action_ids: &[String]) {
    for action_id in action_ids {
        if let Err(error) = context.follow_up.cancel(action_id, CANCEL_ACTION_REASON) {
            tracing::warn!(
                component = super::super::logging::COMPONENT,
                event = "follow_up_cancel_failed",
                action_id = action_id.as_str(),
                error_tag = error.tag(),
                message = error.message()
            );
        }
    }
}

fn run_rejection(error: &CoreError) -> Rejection {
    match error {
        CoreError::Thread(thread_error) => {
            super::thread_commands::rejection_for_thread_error(thread_error)
        }
        CoreError::Run(RunError::MessageTooLong { .. }) => {
            Rejection::new(INVALID_REQUEST_TAG, INVALID_REQUEST_MESSAGE)
        }
        CoreError::Run(RunError::MessageIdExists) => {
            Rejection::new(CONFLICT_TAG, MESSAGE_ID_CONFLICT_MESSAGE)
        }
        CoreError::Run(
            RunError::RunNotFound | RunError::AttemptNotFound | RunError::MessageNotFound,
        ) => Rejection::new(NOT_FOUND_TAG, RUN_NOT_FOUND_MESSAGE),
        _ => super::commit::rejection_for_core(error),
    }
}

fn map_store_error(error: StoreTaskError) -> CommandError {
    match error {
        StoreTaskError::Store(store_error)
            if store_error.kind() == raktar_store::ErrorKind::Conflict =>
        {
            CommandError::Conflict
        }
        other => CommandError::Store(other),
    }
}

fn repeat_run_reply(result: &CommitResult) -> Result<RunCommandReply, CommandError> {
    let cursor = result.outcome_sequence;
    match result.command_record.status {
        StoreCommandStatus::Accepted => {
            let Some(text) = result.command_record.reply_text.as_deref() else {
                return Err(CommandError::MissingStoredReply);
            };
            Ok(RunCommandReply {
                outcome: RunCommandOutcome::Accepted {
                    reply: decode_run_reply(text)?,
                    cursor,
                },
                repeat: true,
            })
        }
        StoreCommandStatus::Rejected => {
            let tag = result
                .command_record
                .error
                .as_deref()
                .unwrap_or(super::DEFAULT_REJECTION_TAG);
            Ok(RunCommandReply {
                outcome: RunCommandOutcome::Rejected {
                    rejection: rejection_from_stored(tag),
                    cursor,
                },
                repeat: true,
            })
        }
    }
}

fn encode_run_reply(reply: &RunReply) -> Result<String, CommandError> {
    let value = match reply {
        RunReply::MessageSent {
            thread_id,
            message_id,
            run_id,
        } => Value::Variant {
            tag: MESSAGE_SENT_REPLY_TAG.to_string(),
            value: Box::new(Value::Record(vec![
                (FIELD_THREAD_ID.to_string(), Value::Text(thread_id.clone())),
                (
                    FIELD_MESSAGE_ID.to_string(),
                    Value::Text(message_id.clone()),
                ),
                (FIELD_RUN_ID.to_string(), Value::Text(run_id.clone())),
            ])),
        },
        RunReply::ThreadStopped { run_id } => {
            let mut fields = Vec::new();
            if let Some(run_id) = run_id {
                fields.push((FIELD_RUN_ID.to_string(), Value::Text(run_id.clone())));
            }
            Value::Variant {
                tag: THREAD_STOPPED_REPLY_TAG.to_string(),
                value: Box::new(Value::Record(fields)),
            }
        }
        _ => return Err(CommandError::UnknownStoredReply),
    };
    write(&value, VALUE_VERSION).map_err(|error| CommandError::Encode(MessageError::Write(error)))
}

fn decode_run_reply(text: &str) -> Result<RunReply, CommandError> {
    let decoded = read(text).map_err(|error| CommandError::Decode(MessageError::Read(error)))?;
    if decoded.value_version != VALUE_VERSION {
        return Err(CommandError::Decode(
            MessageError::UnsupportedValueVersion {
                found: decoded.value_version,
                expected: VALUE_VERSION,
            },
        ));
    }
    match &decoded.value {
        Value::Variant { tag, value } => match tag.as_str() {
            MESSAGE_SENT_REPLY_TAG => Ok(RunReply::MessageSent {
                thread_id: text_field(value, FIELD_THREAD_ID)?,
                message_id: text_field(value, FIELD_MESSAGE_ID)?,
                run_id: text_field(value, FIELD_RUN_ID)?,
            }),
            THREAD_STOPPED_REPLY_TAG => Ok(RunReply::ThreadStopped {
                run_id: optional_text_field(value, FIELD_RUN_ID)?,
            }),
            _ => Err(CommandError::UnknownStoredReply),
        },
        _ => Err(CommandError::UnknownStoredReply),
    }
}

fn text_field(value: &Value, name: &str) -> Result<String, CommandError> {
    let field = record_field(value, name)
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    String::from_value(field.clone())
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))
}

fn optional_text_field(value: &Value, name: &str) -> Result<Option<String>, CommandError> {
    match record_field(value, name) {
        Ok(field) => String::from_value(field.clone())
            .map(Some)
            .map_err(|error| CommandError::Decode(MessageError::Value(error))),
        Err(error) if error.kind == ErrorKind::MissingField => Ok(None),
        Err(error) => Err(CommandError::Decode(MessageError::Value(error))),
    }
}

pub(super) async fn handle_provider_input(
    state: DecisionState,
    context: &CommandContext,
    input: ProviderInput,
) -> Result<DecisionState, CommandTaskError> {
    match input {
        ProviderInput::TurnStarted {
            thread_id: _,
            run_id,
            attempt_id,
            provider_conversation_id,
        } => {
            handle_turn_started(state, context, run_id, attempt_id, provider_conversation_id).await
        }
        ProviderInput::Activity {
            thread_id,
            run_id,
            attempt_id: _,
            turn_id,
            item,
        } => handle_activity(state, context, thread_id, run_id, turn_id, item).await,
        ProviderInput::TurnEnded {
            thread_id: _,
            run_id,
            attempt_id,
            status,
        } => handle_turn_ended(state, context, run_id, attempt_id, status).await,
        ProviderInput::TurnStartFailed {
            run_id,
            attempt_id,
            error,
        } => handle_turn_start_failed(state, context, run_id, attempt_id, error).await,
    }
}

struct ProviderStamp {
    command_id: String,
    event_id: String,
    time: ServerTime,
}

fn stamp_provider_input(context: &CommandContext) -> Option<ProviderStamp> {
    match context.clock.now() {
        Ok(time) => Some(ProviderStamp {
            command_id: uuid::Uuid::new_v4().to_string(),
            event_id: uuid::Uuid::new_v4().to_string(),
            time,
        }),
        Err(error) => {
            log_provider_clock_error(error.tag());
            None
        }
    }
}

async fn handle_turn_started(
    state: DecisionState,
    context: &CommandContext,
    run_id: String,
    attempt_id: String,
    provider_conversation_id: String,
) -> Result<DecisionState, CommandTaskError> {
    let Some(stamp) = stamp_provider_input(context) else {
        return Ok(state);
    };
    let Some(thread_id) = run_thread(&state, &run_id) else {
        log_provider_skipped(TURN_STARTED_COMMAND_NAME);
        return Ok(state);
    };
    let result = decide_turn_started(
        &state,
        &TurnStarted {
            command_id: stamp.command_id.clone(),
            event_id: stamp.event_id.clone(),
            occurred_at: stamp.time.timestamp.clone(),
            run_id,
            attempt_id,
            provider_conversation_id: Some(provider_conversation_id),
        },
    );
    commit_provider_decision(
        state,
        context,
        &stamp.command_id,
        TURN_STARTED_COMMAND_NAME,
        &thread_id,
        result,
        &stamp.time,
    )
    .await
}

async fn handle_activity(
    state: DecisionState,
    context: &CommandContext,
    thread_id: String,
    run_id: String,
    turn_id: String,
    item: crate::provider_worker::ProviderActivityItem,
) -> Result<DecisionState, CommandTaskError> {
    let Some(stamp) = stamp_provider_input(context) else {
        return Ok(state);
    };
    let item_id = namespaced_item_id(&turn_id, &item.item_id);
    let previous = match previous_item(context, &item_id).await {
        Ok(previous) => previous,
        Err(error) => {
            log_provider_store_error(ACTIVITY_ITEM_COMMAND_NAME, error.tag());
            return Ok(state);
        }
    };
    let update = activity_update(&ActivityRequest {
        command_id: &stamp.command_id,
        event_id: &stamp.event_id,
        occurred_at: &stamp.time.timestamp,
        thread_id: &thread_id,
        run_id: &run_id,
        turn_id: &turn_id,
        previous: previous.as_ref(),
        change: &item,
    });
    let result = decide_activity_item_changed(&state, &update);
    commit_provider_decision(
        state,
        context,
        &stamp.command_id,
        ACTIVITY_ITEM_COMMAND_NAME,
        &thread_id,
        result,
        &stamp.time,
    )
    .await
}

async fn handle_turn_ended(
    state: DecisionState,
    context: &CommandContext,
    run_id: String,
    attempt_id: String,
    status: ProviderTurnStatus,
) -> Result<DecisionState, CommandTaskError> {
    let Some(stamp) = stamp_provider_input(context) else {
        return Ok(state);
    };
    let Some(end_state) = turn_end_state(status) else {
        log_provider_skipped(TURN_ENDED_COMMAND_NAME);
        return Ok(state);
    };
    let Some(thread_id) = run_thread(&state, &run_id) else {
        log_provider_skipped(TURN_ENDED_COMMAND_NAME);
        return Ok(state);
    };
    let result = decide_turn_ended(
        &state,
        &TurnEnded {
            command_id: stamp.command_id.clone(),
            event_id: stamp.event_id.clone(),
            occurred_at: stamp.time.timestamp.clone(),
            run_id,
            attempt_id,
            state: end_state,
        },
    );
    commit_provider_decision(
        state,
        context,
        &stamp.command_id,
        TURN_ENDED_COMMAND_NAME,
        &thread_id,
        result,
        &stamp.time,
    )
    .await
}

async fn handle_turn_start_failed(
    state: DecisionState,
    context: &CommandContext,
    run_id: String,
    attempt_id: String,
    error: raktar_messages::FailureItem,
) -> Result<DecisionState, CommandTaskError> {
    let Some(stamp) = stamp_provider_input(context) else {
        return Ok(state);
    };
    let Some(thread_id) = run_thread(&state, &run_id) else {
        log_provider_skipped(TURN_START_FAILED_COMMAND_NAME);
        return Ok(state);
    };
    let result = decide_turn_start_failed(
        &state,
        &TurnStartFailed {
            command_id: stamp.command_id.clone(),
            event_id: stamp.event_id.clone(),
            occurred_at: stamp.time.timestamp.clone(),
            run_id,
            attempt_id,
            error,
        },
    );
    commit_provider_decision(
        state,
        context,
        &stamp.command_id,
        TURN_START_FAILED_COMMAND_NAME,
        &thread_id,
        result,
        &stamp.time,
    )
    .await
}

async fn previous_item(
    context: &CommandContext,
    item_id: &str,
) -> Result<Option<ActivityItemRecord>, StoreTaskError> {
    let Some(text) = context
        .store
        .read_model_row(ACTIVITY_ITEM_RECORD_KIND, item_id)
        .await?
    else {
        return Ok(None);
    };
    match read_activity_item_record(&text) {
        Ok(item) => Ok(Some(item)),
        Err(_) => {
            tracing::warn!(
                component = super::super::logging::COMPONENT,
                event = "activity_item_previous_row_invalid",
                message = "the previous activity item row could not be read"
            );
            Ok(None)
        }
    }
}

async fn commit_provider_decision(
    state: DecisionState,
    context: &CommandContext,
    command_id: &str,
    command_name: &str,
    thread_id: &str,
    decision: Result<RunDecision, CoreError>,
    time: &ServerTime,
) -> Result<DecisionState, CommandTaskError> {
    let Ok(decision) = decision else {
        log_provider_skipped(command_name);
        return Ok(state);
    };
    let commit = match build_run_commit(command_id, command_name, thread_id, &decision, time, false)
    {
        Ok(commit) => commit,
        Err(error) => {
            log_provider_commit_error(command_name, error.tag());
            return Ok(state);
        }
    };
    let result = match context.store.commit(commit).await {
        Ok(result) => result,
        Err(error) => {
            log_provider_commit_error(command_name, error.tag());
            return Ok(state);
        }
    };
    if result.repeat {
        log_provider_skipped(command_name);
        return Ok(state);
    }
    let (next, broadcast_error) =
        finish_new_run_commit(state, context, command_id, &decision, &result)?;
    if let Some(error) = broadcast_error {
        log_provider_commit_error(command_name, error.tag());
    }
    Ok(next)
}

fn turn_end_state(status: ProviderTurnStatus) -> Option<TurnEndState> {
    match status {
        ProviderTurnStatus::Completed => Some(TurnEndState::Completed),
        ProviderTurnStatus::Failed => Some(TurnEndState::Failed),
        ProviderTurnStatus::Interrupted => Some(TurnEndState::Interrupted),
        ProviderTurnStatus::Cancelled => Some(TurnEndState::Cancelled),
        ProviderTurnStatus::Running => None,
    }
}

fn run_thread(state: &DecisionState, run_id: &str) -> Option<String> {
    state.run(run_id).map(|run| run.thread_id.clone())
}

fn log_provider_skipped(command_name: &str) {
    tracing::debug!(
        component = super::super::logging::COMPONENT,
        event = "provider_input_skipped",
        command_name = command_name,
        message = "the provider input did not match the current state"
    );
}

fn log_provider_clock_error(error_tag: &str) {
    tracing::warn!(
        component = super::super::logging::COMPONENT,
        event = "provider_input_clock_failed",
        error_tag = error_tag,
        message = "the clock could not stamp a provider input"
    );
}

fn log_provider_store_error(command_name: &str, error_tag: &str) {
    tracing::warn!(
        component = super::super::logging::COMPONENT,
        event = "provider_input_store_failed",
        command_name = command_name,
        error_tag = error_tag,
        message = "the previous activity item could not be read"
    );
}

fn log_provider_commit_error(command_name: &str, error_tag: &str) {
    tracing::warn!(
        component = super::super::logging::COMPONENT,
        event = "provider_input_commit_failed",
        command_name = command_name,
        error_tag = error_tag,
        message = "the provider input could not be committed"
    );
}
