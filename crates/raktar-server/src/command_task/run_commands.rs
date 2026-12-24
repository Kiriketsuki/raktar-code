use std::fmt;

use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, AnswerApprovalRequest, CoreError, DecisionState, DeliveryChoice,
    EditQueuedMessage, EmergencyStop, EmergencyStopOutcome, RemoveQueuedMessage, RunDecision,
    RunError, RunReply, SendMessage, StopThread, THREAD_STATUS_RUNNING,
    decide_answer_approval_request, decide_edit_queued_message, decide_emergency_stop,
    decide_remove_queued_message, decide_send_message, decide_stop_thread, thread_stream,
    trim_white_space,
};
use raktar_messages::{
    ActivityItemRecord, ApprovalDecision, ErrorKind, FromValue, MessageError, VALUE_VERSION, Value,
    read, record_field, write,
};
use raktar_store::{CommandStatus as StoreCommandStatus, CommitRequest, CommitResult, TargetKind};

use super::super::store_task::StoreTaskError;
use super::super::timestamp::ServerTime;
use super::commit::{
    apply_events, broadcast_live_events, convert_read_model_change, encode_event,
    hand_off_queued_actions, rejection_from_stored,
};
use super::system::CommandContext;
use super::types::{CommandError, CommandTaskError, Rejection, RunCommandOutcome, RunCommandReply};

const MESSAGE_SENT_REPLY_TAG: &str = "message_sent";
const QUEUED_MESSAGE_EDITED_REPLY_TAG: &str = "queued_message_edited";
const QUEUED_MESSAGE_REMOVED_REPLY_TAG: &str = "queued_message_removed";
const THREAD_STOPPED_REPLY_TAG: &str = "thread_stopped";
const EMERGENCY_STOPPED_REPLY_TAG: &str = "emergency_stopped";
const APPROVAL_REQUEST_ANSWERED_REPLY_TAG: &str = "approval_request_answered";
const FIELD_THREAD_ID: &str = "thread_id";
const FIELD_MESSAGE_ID: &str = "message_id";
const FIELD_RUN_ID: &str = "run_id";
const FIELD_REQUEST_ID: &str = "request_id";
const FIELD_OUTCOME: &str = "outcome";
const REDACTED_DEBUG: &str = "[redacted]";
const INVALID_REQUEST_TAG: &str = "invalid-request";
const INVALID_REQUEST_MESSAGE: &str = "the message input is not valid";
const BLANK_EDIT_TEXT_MESSAGE: &str = "the edited message text cannot be blank";
const CONFLICT_TAG: &str = "conflict";
const MESSAGE_ID_CONFLICT_MESSAGE: &str = "the message id already exists";
const STEER_STOP_REACHED_MESSAGE: &str = "the run is stopping and cannot be steered";
const STEER_UNAVAILABLE_MESSAGE: &str = "the provider cannot steer this run";
const RUN_NOT_QUEUED_TAG: &str = "run-not-queued";
const RUN_NOT_QUEUED_MESSAGE: &str = "the run is not queued";
const NOT_FOUND_TAG: &str = "not-found";
const RUN_NOT_FOUND_MESSAGE: &str = "the run was not found";
const UNKNOWN_REQUEST_TAG: &str = "unknown-request";
const UNKNOWN_REQUEST_MESSAGE: &str = "the approval request was not found";
const REQUEST_ENDED_TAG: &str = "request-ended";
const REQUEST_ENDED_MESSAGE: &str = "the approval request has ended";
const REQUEST_UNAVAILABLE_TAG: &str = "request-unavailable";
const REQUEST_UNAVAILABLE_MESSAGE: &str = "the approval request has no live answer path";
const CANCEL_ACTION_REASON: &str = "turn start cancelled";
const SUPERSEDED_TAG: &str = "superseded";
const SUPERSEDED_MESSAGE: &str = "the emergency stop run is superseded";

#[derive(Clone, PartialEq, Eq)]
pub(super) struct EditQueuedMessageAction {
    pub(super) run_id: String,
    pub(super) text: String,
}

impl fmt::Debug for EditQueuedMessageAction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EditQueuedMessageAction")
            .field("run_id", &self.run_id)
            .field("text", &REDACTED_DEBUG)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RunAction {
    SendMessage {
        message_id: String,
        text: String,
        delivery: DeliveryChoice,
    },
    EditQueuedMessage(EditQueuedMessageAction),
    RemoveQueuedMessage {
        run_id: String,
    },
    StopThread,
    EmergencyStop {
        run_id: Option<String>,
    },
    AnswerApprovalRequest {
        request_id: String,
        decision: ApprovalDecision,
    },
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
    let exists = match &request.action {
        RunAction::SendMessage { message_id, .. } => {
            match message_id_exists(context, message_id).await {
                Ok(exists) => exists,
                Err(error) => return Ok((state, Err(error))),
            }
        }
        _ => false,
    };
    let open_items = match load_steer_open_items(&state, context, &request).await {
        Ok(items) => items,
        Err(error) => return Ok((state, Err(error))),
    };
    let decision = match decide_run_command(&state, &request, &time, exists, open_items) {
        Ok(decision) => decision,
        Err(error) => {
            return submit_run_rejection(state, context, &request, &error, &time).await;
        }
    };
    commit_run_command(state, context, &request, decision, &time).await
}

async fn load_steer_open_items(
    state: &DecisionState,
    context: &CommandContext,
    request: &RunCommandRequest,
) -> Result<Vec<ActivityItemRecord>, CommandError> {
    let steering = matches!(
        request.action,
        RunAction::SendMessage {
            delivery: DeliveryChoice::Steer,
            ..
        }
    );
    let has_running = steering
        && state
            .thread_runs(&request.thread_id)
            .iter()
            .any(|run| run.status == THREAD_STATUS_RUNNING);
    if !has_running {
        return Ok(Vec::new());
    }
    super::open_items::load_thread_open_items(&context.store, &request.thread_id)
        .await
        .map_err(map_store_error)
}

pub(super) async fn message_id_exists(
    context: &CommandContext,
    message_id: &str,
) -> Result<bool, CommandError> {
    let trimmed = trim_white_space(message_id);
    if trimmed.is_empty() {
        return Ok(false);
    }
    context
        .store
        .read_model_row(ACTIVITY_ITEM_RECORD_KIND, trimmed)
        .await
        .map(|row| row.is_some())
        .map_err(map_store_error)
}

fn decide_run_command(
    state: &DecisionState,
    request: &RunCommandRequest,
    time: &ServerTime,
    message_id_exists: bool,
    open_items: Vec<ActivityItemRecord>,
) -> Result<RunDecision, CoreError> {
    let event_id = uuid::Uuid::new_v4().to_string();
    match &request.action {
        RunAction::SendMessage { .. } => decide_send_action(
            state,
            request,
            time,
            event_id,
            message_id_exists,
            open_items,
        ),
        RunAction::EditQueuedMessage(action) => decide_edit_queued_message(
            state,
            &EditQueuedMessage {
                command_id: request.command_id.clone(),
                event_id,
                occurred_at: time.timestamp.clone(),
                thread_id: request.thread_id.clone(),
                run_id: action.run_id.clone(),
                text: action.text.clone(),
            },
        ),
        RunAction::RemoveQueuedMessage { run_id } => decide_remove_queued_message(
            state,
            &RemoveQueuedMessage {
                command_id: request.command_id.clone(),
                event_id,
                occurred_at: time.timestamp.clone(),
                thread_id: request.thread_id.clone(),
                run_id: run_id.clone(),
            },
        ),
        _ => decide_control_command(state, request, time, event_id),
    }
}

fn decide_send_action(
    state: &DecisionState,
    request: &RunCommandRequest,
    time: &ServerTime,
    event_id: String,
    message_id_exists: bool,
    open_items: Vec<ActivityItemRecord>,
) -> Result<RunDecision, CoreError> {
    let RunAction::SendMessage {
        message_id,
        text,
        delivery,
    } = &request.action
    else {
        return Err(CoreError::Run(RunError::MalformedStartAction));
    };
    decide_send_message(
        state,
        &SendMessage {
            command_id: request.command_id.clone(),
            event_id,
            occurred_at: time.timestamp.clone(),
            thread_id: request.thread_id.clone(),
            message_id: message_id.clone(),
            text: text.clone(),
            delivery: *delivery,
            run_id: uuid::Uuid::new_v4().to_string(),
            attempt_id: uuid::Uuid::new_v4().to_string(),
            message_id_exists,
            open_items,
        },
    )
}

fn decide_control_command(
    state: &DecisionState,
    request: &RunCommandRequest,
    time: &ServerTime,
    event_id: String,
) -> Result<RunDecision, CoreError> {
    match &request.action {
        RunAction::StopThread => decide_stop_thread(
            state,
            &StopThread {
                command_id: request.command_id.clone(),
                event_id,
                occurred_at: time.timestamp.clone(),
                thread_id: request.thread_id.clone(),
            },
        ),
        RunAction::EmergencyStop { run_id } => decide_emergency_stop(
            state,
            &EmergencyStop {
                command_id: request.command_id.clone(),
                event_id,
                occurred_at: time.timestamp.clone(),
                thread_id: request.thread_id.clone(),
                run_id: run_id.clone(),
            },
        ),
        RunAction::AnswerApprovalRequest {
            request_id,
            decision,
        } => decide_answer_approval_request(
            state,
            &AnswerApprovalRequest {
                command_id: request.command_id.clone(),
                event_id,
                occurred_at: time.timestamp.clone(),
                thread_id: request.thread_id.clone(),
                request_id: request_id.clone(),
                decision: *decision,
            },
        ),
        RunAction::SendMessage { .. }
        | RunAction::EditQueuedMessage(_)
        | RunAction::RemoveQueuedMessage { .. } => {
            Err(CoreError::Run(RunError::MalformedStartAction))
        }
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
        reply_text: Some(rejection.message.clone()),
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

pub(super) fn finish_new_run_commit(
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
        &decision.read_model_changes,
    )
    .err();
    Ok((next_state, broadcast_error))
}

pub(super) fn build_run_commit(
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

pub(super) fn cancel_action_ids(context: &CommandContext, action_ids: &[String]) {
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

pub(super) fn run_rejection(error: &CoreError) -> Rejection {
    match error {
        CoreError::Thread(thread_error) => {
            super::thread_commands::rejection_for_thread_error(thread_error)
        }
        CoreError::Run(RunError::MessageTooLong { .. }) => {
            Rejection::new(INVALID_REQUEST_TAG, INVALID_REQUEST_MESSAGE)
        }
        CoreError::Run(RunError::BlankEditText) => {
            Rejection::new(INVALID_REQUEST_TAG, BLANK_EDIT_TEXT_MESSAGE)
        }
        CoreError::Run(RunError::InvalidRunState { .. }) => {
            Rejection::new(RUN_NOT_QUEUED_TAG, RUN_NOT_QUEUED_MESSAGE)
        }
        CoreError::Run(RunError::MessageIdExists) => {
            Rejection::new(CONFLICT_TAG, MESSAGE_ID_CONFLICT_MESSAGE)
        }
        CoreError::Run(RunError::SteerStopReached) => {
            Rejection::new(CONFLICT_TAG, STEER_STOP_REACHED_MESSAGE)
        }
        CoreError::Run(RunError::SteerUnavailable) => {
            Rejection::new(CONFLICT_TAG, STEER_UNAVAILABLE_MESSAGE)
        }
        CoreError::Run(RunError::RequestNotFound) => {
            Rejection::new(UNKNOWN_REQUEST_TAG, UNKNOWN_REQUEST_MESSAGE)
        }
        CoreError::Run(RunError::RequestEnded) => {
            Rejection::new(REQUEST_ENDED_TAG, REQUEST_ENDED_MESSAGE)
        }
        CoreError::Run(RunError::RequestUnavailable) => {
            Rejection::new(REQUEST_UNAVAILABLE_TAG, REQUEST_UNAVAILABLE_MESSAGE)
        }
        CoreError::Run(RunError::Superseded) => Rejection::new(SUPERSEDED_TAG, SUPERSEDED_MESSAGE),
        CoreError::Run(
            RunError::RunNotFound | RunError::AttemptNotFound | RunError::MessageNotFound,
        ) => Rejection::new(NOT_FOUND_TAG, RUN_NOT_FOUND_MESSAGE),
        _ => super::commit::rejection_for_core(error),
    }
}

pub(super) fn rejection_from_tag(tag: &str) -> Option<Rejection> {
    match tag {
        CONFLICT_TAG => Some(Rejection::new(CONFLICT_TAG, MESSAGE_ID_CONFLICT_MESSAGE)),
        RUN_NOT_QUEUED_TAG => Some(Rejection::new(RUN_NOT_QUEUED_TAG, RUN_NOT_QUEUED_MESSAGE)),
        INVALID_REQUEST_TAG => Some(Rejection::new(INVALID_REQUEST_TAG, INVALID_REQUEST_MESSAGE)),
        NOT_FOUND_TAG => Some(Rejection::new(NOT_FOUND_TAG, RUN_NOT_FOUND_MESSAGE)),
        UNKNOWN_REQUEST_TAG => Some(Rejection::new(UNKNOWN_REQUEST_TAG, UNKNOWN_REQUEST_MESSAGE)),
        REQUEST_ENDED_TAG => Some(Rejection::new(REQUEST_ENDED_TAG, REQUEST_ENDED_MESSAGE)),
        REQUEST_UNAVAILABLE_TAG => Some(Rejection::new(
            REQUEST_UNAVAILABLE_TAG,
            REQUEST_UNAVAILABLE_MESSAGE,
        )),
        SUPERSEDED_TAG => Some(Rejection::new(SUPERSEDED_TAG, SUPERSEDED_MESSAGE)),
        _ => None,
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
            let record = &result.command_record;
            let tag = record
                .error
                .as_deref()
                .unwrap_or(super::DEFAULT_REJECTION_TAG);
            Ok(RunCommandReply {
                outcome: RunCommandOutcome::Rejected {
                    rejection: rejection_from_stored(
                        &record.command_name,
                        tag,
                        record.reply_text.as_deref(),
                    ),
                    cursor,
                },
                repeat: true,
            })
        }
    }
}

fn reply_variant(tag: &str, fields: Vec<(&str, String)>) -> Value {
    let entries = fields
        .into_iter()
        .map(|(name, value)| (name.to_string(), Value::Text(value)))
        .collect();
    Value::Variant {
        tag: tag.to_string(),
        value: Box::new(Value::Record(entries)),
    }
}

fn encode_run_reply(reply: &RunReply) -> Result<String, CommandError> {
    let value = match reply {
        RunReply::MessageSent {
            thread_id,
            message_id,
            run_id,
        } => reply_variant(
            MESSAGE_SENT_REPLY_TAG,
            vec![
                (FIELD_THREAD_ID, thread_id.clone()),
                (FIELD_MESSAGE_ID, message_id.clone()),
                (FIELD_RUN_ID, run_id.clone()),
            ],
        ),
        RunReply::QueuedMessageEdited { thread_id, run_id } => reply_variant(
            QUEUED_MESSAGE_EDITED_REPLY_TAG,
            vec![
                (FIELD_THREAD_ID, thread_id.clone()),
                (FIELD_RUN_ID, run_id.clone()),
            ],
        ),
        RunReply::QueuedMessageRemoved { thread_id, run_id } => reply_variant(
            QUEUED_MESSAGE_REMOVED_REPLY_TAG,
            vec![
                (FIELD_THREAD_ID, thread_id.clone()),
                (FIELD_RUN_ID, run_id.clone()),
            ],
        ),
        RunReply::ThreadStopped { run_id } => {
            let fields = run_id
                .as_ref()
                .map(|id| vec![(FIELD_RUN_ID, id.clone())])
                .unwrap_or_default();
            reply_variant(THREAD_STOPPED_REPLY_TAG, fields)
        }
        RunReply::ThreadEmergencyStopped { outcome } => reply_variant(
            EMERGENCY_STOPPED_REPLY_TAG,
            vec![(FIELD_OUTCOME, outcome.as_str().to_string())],
        ),
        RunReply::ApprovalRequestAnswered { request_id } => reply_variant(
            APPROVAL_REQUEST_ANSWERED_REPLY_TAG,
            vec![(FIELD_REQUEST_ID, request_id.clone())],
        ),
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
            QUEUED_MESSAGE_EDITED_REPLY_TAG => Ok(RunReply::QueuedMessageEdited {
                thread_id: text_field(value, FIELD_THREAD_ID)?,
                run_id: text_field(value, FIELD_RUN_ID)?,
            }),
            QUEUED_MESSAGE_REMOVED_REPLY_TAG => Ok(RunReply::QueuedMessageRemoved {
                thread_id: text_field(value, FIELD_THREAD_ID)?,
                run_id: text_field(value, FIELD_RUN_ID)?,
            }),
            THREAD_STOPPED_REPLY_TAG => Ok(RunReply::ThreadStopped {
                run_id: optional_text_field(value, FIELD_RUN_ID)?,
            }),
            EMERGENCY_STOPPED_REPLY_TAG => Ok(RunReply::ThreadEmergencyStopped {
                outcome: emergency_stop_outcome(&text_field(value, FIELD_OUTCOME)?)?,
            }),
            APPROVAL_REQUEST_ANSWERED_REPLY_TAG => Ok(RunReply::ApprovalRequestAnswered {
                request_id: text_field(value, FIELD_REQUEST_ID)?,
            }),
            _ => Err(CommandError::UnknownStoredReply),
        },
        _ => Err(CommandError::UnknownStoredReply),
    }
}

pub(super) fn encode_emergency_stop_reply(
    outcome: EmergencyStopOutcome,
) -> Result<String, CommandError> {
    encode_run_reply(&RunReply::ThreadEmergencyStopped { outcome })
}

fn emergency_stop_outcome(text: &str) -> Result<EmergencyStopOutcome, CommandError> {
    EmergencyStopOutcome::from_wire(text).ok_or(CommandError::UnknownStoredReply)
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
