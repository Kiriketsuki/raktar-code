use super::super::store_task::StoreTaskError;
use super::super::timestamp::ServerTime;
#[cfg(feature = "test-support")]
use super::TEST_QUEUE_ACTIONS_COMMAND_NAME;
use super::live::live_events_for;
use super::system::CommandContext;
use super::task_loop::environment_stream;
use super::types::{
    CommandError, CommandOutcome, CommandReply, CommandRequest, CommandTaskError, Rejection,
};
use super::{
    CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE, DEFAULT_REJECTION_TAG, DISPLAY_NAME_FIELD,
    DISPLAY_NAME_TOO_LONG_MESSAGE, DISPLAY_NAME_TOO_LONG_TAG, KEYBOARD_BINDING_FIELD_ACTION,
    KEYBOARD_BINDING_FIELD_CHORD, KEYBOARD_BINDING_FIELD_CONDITION,
    KEYBOARD_BINDING_INVALID_MESSAGE, KEYBOARD_BINDING_INVALID_TAG,
    KEYBOARD_BINDING_RESET_REPLY_TAG, KEYBOARD_BINDING_SAVED_REPLY_TAG,
    SERVER_SETTINGS_SAVED_REPLY_TAG,
};
use raktar_core::{CoreError, Decision, DecisionState, KeyboardBindingRule, Reply, apply};
use raktar_messages::{
    ErrorKind, Event, FromValue, MessageError, ReadModelChange as MessageReadModelChange,
    VALUE_VERSION, Value, read, record_field, to_text, variant_payload, write,
};
#[cfg(feature = "test-support")]
use raktar_store::TargetKind;
use raktar_store::{
    ActionRecord, CommandStatus as StoreCommandStatus, CommitRequest, CommitResult,
    ErrorKind as StoreErrorKind, NewEvent, ReadModelChange as StoreReadModelChange,
};

pub(super) async fn commit_decision(
    state: DecisionState,
    context: &CommandContext,
    request: &CommandRequest,
    decision: Decision,
    time: &ServerTime,
) -> Result<(DecisionState, Result<CommandReply, CommandError>), CommandTaskError> {
    let commit = match build_accepted_commit(request, &decision, time.unix_seconds) {
        Ok(commit) => commit,
        Err(error) => return Ok((state, Err(error))),
    };
    let result = match context.store.commit(commit).await {
        Ok(result) => result,
        Err(error) => return Ok((state, Err(map_store_error(error)))),
    };
    if result.repeat {
        return Ok((state, finish_repeat(&result)));
    }
    finish_new_commit(state, context, request, decision, result)
}

fn map_store_error(error: StoreTaskError) -> CommandError {
    match error {
        StoreTaskError::Store(store_error) if store_error.kind() == StoreErrorKind::Conflict => {
            CommandError::Conflict
        }
        other => CommandError::Store(other),
    }
}

fn finish_repeat(result: &CommitResult) -> Result<CommandReply, CommandError> {
    let cursor = result.outcome_sequence;
    match result.command_record.status {
        StoreCommandStatus::Accepted => {
            let Some(text) = result.command_record.reply_text.as_deref() else {
                return Err(CommandError::MissingStoredReply);
            };
            let reply = decode_reply(text)?;
            Ok(CommandReply {
                outcome: CommandOutcome::Accepted { reply, cursor },
                repeat: true,
            })
        }
        StoreCommandStatus::Rejected => {
            let tag = result
                .command_record
                .error
                .as_deref()
                .unwrap_or(DEFAULT_REJECTION_TAG);
            let rejection = rejection_from_stored(tag);
            Ok(CommandReply {
                outcome: CommandOutcome::Rejected { rejection, cursor },
                repeat: true,
            })
        }
    }
}

fn finish_new_commit(
    state: DecisionState,
    context: &CommandContext,
    request: &CommandRequest,
    decision: Decision,
    result: CommitResult,
) -> Result<(DecisionState, Result<CommandReply, CommandError>), CommandTaskError> {
    hand_off_queued_actions(context, &result.queued_actions);
    let next_state = match apply_events(state, &decision.events) {
        Ok(next) => next,
        Err(error) => {
            // Decision state and the store now disagree, so the command task must stop.
            return Err(CommandTaskError::StateApply {
                command_id: request.command_id.clone(),
                error,
            });
        }
    };
    let live_events = match live_events_for(
        request.target_kind,
        result.outcome_sequence,
        &result.events,
        &decision.events,
    ) {
        Ok(events) => events,
        Err(error) => return Ok((next_state, Err(error))),
    };
    for live_event in live_events {
        if context.live.send(live_event).is_err() {
            // No live subscriber is connected, so a failed send is expected.
            tracing::debug!(
                component = super::super::logging::COMPONENT,
                event = "live_event_dropped",
                message = "no live subscriber received the committed event"
            );
        }
    }
    let reply = CommandReply {
        outcome: CommandOutcome::Accepted {
            reply: decision.reply,
            cursor: result.outcome_sequence,
        },
        repeat: false,
    };
    Ok((next_state, Ok(reply)))
}

#[cfg(feature = "test-support")]
pub(super) async fn commit_test_action_batch(
    context: &CommandContext,
    command_id: String,
    thread_id: String,
    actions: Vec<ActionRecord>,
) -> Result<CommitResult, CommandError> {
    let time = context.clock.now().map_err(CommandError::Clock)?;
    let commit = CommitRequest {
        command_id,
        target_kind: TargetKind::Thread,
        target: thread_id.clone(),
        target_stream: thread_id,
        command_name: TEST_QUEUE_ACTIONS_COMMAND_NAME.to_string(),
        accepted_at: time.unix_seconds,
        status: StoreCommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: Vec::new(),
        read_model_changes: Vec::new(),
        queued_actions: actions,
    };
    let result = context
        .store
        .commit(commit)
        .await
        .map_err(map_store_error)?;
    if !result.repeat {
        hand_off_queued_actions(context, &result.queued_actions);
    }
    Ok(result)
}

fn hand_off_queued_actions(context: &CommandContext, actions: &[ActionRecord]) {
    if actions.is_empty() {
        return;
    }
    if let Err(error) = context.follow_up.enqueue_actions(actions.to_vec()) {
        tracing::warn!(
            component = super::super::logging::COMPONENT,
            event = "follow_up_handoff_failed",
            error_tag = error.tag(),
            message = error.message()
        );
    }
}

fn apply_events(state: DecisionState, events: &[Event]) -> Result<DecisionState, CoreError> {
    let mut current = state;
    for event in events {
        current = apply(current, event)?;
    }
    Ok(current)
}

pub(super) async fn submit_rejection(
    state: DecisionState,
    context: &CommandContext,
    request: &CommandRequest,
    rejection: Rejection,
    occurred_at: i64,
) -> (DecisionState, Result<CommandReply, CommandError>) {
    let commit = build_rejected_commit(request, &rejection, occurred_at);
    let result = match context.store.commit(commit).await {
        Ok(result) => result,
        Err(error) => return (state, Err(map_store_error(error))),
    };
    if result.repeat {
        return (state, finish_repeat(&result));
    }
    let reply = CommandReply {
        outcome: CommandOutcome::Rejected {
            rejection,
            cursor: result.outcome_sequence,
        },
        repeat: false,
    };
    (state, Ok(reply))
}

fn build_accepted_commit(
    request: &CommandRequest,
    decision: &Decision,
    occurred_at: i64,
) -> Result<CommitRequest, CommandError> {
    let mut events = Vec::with_capacity(decision.events.len());
    for event in &decision.events {
        events.push(encode_event(event, occurred_at)?);
    }
    Ok(CommitRequest {
        command_id: request.command_id.clone(),
        target_kind: request.target_kind,
        target: request.target.clone(),
        target_stream: environment_stream(&request.target),
        command_name: request.command_name.clone(),
        accepted_at: occurred_at,
        status: StoreCommandStatus::Accepted,
        error: None,
        reply_text: Some(encode_reply(&decision.reply)?),
        events,
        read_model_changes: decision
            .read_model_changes
            .iter()
            .map(convert_read_model_change)
            .collect(),
        queued_actions: Vec::new(),
    })
}

fn build_rejected_commit(
    request: &CommandRequest,
    rejection: &Rejection,
    occurred_at: i64,
) -> CommitRequest {
    CommitRequest {
        command_id: request.command_id.clone(),
        target_kind: request.target_kind,
        target: request.target.clone(),
        target_stream: environment_stream(&request.target),
        command_name: request.command_name.clone(),
        accepted_at: occurred_at,
        status: StoreCommandStatus::Rejected,
        error: Some(rejection.tag.clone()),
        reply_text: None,
        events: Vec::new(),
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
    }
}

fn encode_event(event: &Event, occurred_at: i64) -> Result<NewEvent, CommandError> {
    let payload =
        to_text(event).map_err(|error| CommandError::Encode(MessageError::Write(error)))?;
    let stream_position =
        i64::try_from(event.stream_position).map_err(|_| CommandError::NumberRange)?;
    let schema_version = i64::try_from(VALUE_VERSION).map_err(|_| CommandError::NumberRange)?;
    Ok(NewEvent {
        event_id: event.event_id.clone(),
        stream: event.stream.clone(),
        stream_position,
        event_type: event.event_type.clone(),
        occurred_at,
        run_id: event.run_id.clone(),
        turn_step_id: event.turn_step_id.clone(),
        payload,
        schema_version,
    })
}

fn convert_read_model_change(change: &MessageReadModelChange) -> StoreReadModelChange {
    match change {
        MessageReadModelChange::Put {
            kind,
            key,
            record_text,
        } => StoreReadModelChange::Put {
            kind: kind.clone(),
            key: key.clone(),
            record_text: record_text.clone(),
        },
        MessageReadModelChange::Delete { kind, key } => StoreReadModelChange::Delete {
            kind: kind.clone(),
            key: key.clone(),
        },
    }
}

fn encode_reply(reply: &Reply) -> Result<String, CommandError> {
    let value = match reply {
        Reply::ServerSettingsSaved { display_name } => Value::Variant {
            tag: SERVER_SETTINGS_SAVED_REPLY_TAG.to_string(),
            value: Box::new(Value::Record(vec![(
                DISPLAY_NAME_FIELD.to_string(),
                Value::Text(display_name.clone()),
            )])),
        },
        Reply::KeyboardBindingSaved { binding } => Value::Variant {
            tag: KEYBOARD_BINDING_SAVED_REPLY_TAG.to_string(),
            value: Box::new(encode_binding_rule(binding)),
        },
        Reply::KeyboardBindingReset { binding } => Value::Variant {
            tag: KEYBOARD_BINDING_RESET_REPLY_TAG.to_string(),
            value: Box::new(encode_binding_rule(binding)),
        },
    };
    write(&value, VALUE_VERSION).map_err(|error| CommandError::Encode(MessageError::Write(error)))
}

fn encode_binding_rule(binding: &KeyboardBindingRule) -> Value {
    let mut fields = vec![
        (
            KEYBOARD_BINDING_FIELD_ACTION.to_string(),
            Value::Text(binding.action.clone()),
        ),
        (
            KEYBOARD_BINDING_FIELD_CHORD.to_string(),
            Value::Text(binding.chord.clone()),
        ),
    ];
    if let Some(condition) = &binding.condition {
        fields.push((
            KEYBOARD_BINDING_FIELD_CONDITION.to_string(),
            Value::Text(condition.clone()),
        ));
    }
    Value::Record(fields)
}

fn decode_reply(text: &str) -> Result<Reply, CommandError> {
    let decoded = read(text).map_err(|error| CommandError::Decode(MessageError::Read(error)))?;
    if decoded.value_version != VALUE_VERSION {
        return Err(CommandError::Decode(
            MessageError::UnsupportedValueVersion {
                found: decoded.value_version,
                expected: VALUE_VERSION,
            },
        ));
    }
    if let Ok(payload) = variant_payload(&decoded.value, SERVER_SETTINGS_SAVED_REPLY_TAG) {
        return decode_server_settings_reply(payload);
    }
    if let Ok(payload) = variant_payload(&decoded.value, KEYBOARD_BINDING_SAVED_REPLY_TAG) {
        return Ok(Reply::KeyboardBindingSaved {
            binding: decode_binding_rule(payload)?,
        });
    }
    if let Ok(payload) = variant_payload(&decoded.value, KEYBOARD_BINDING_RESET_REPLY_TAG) {
        return Ok(Reply::KeyboardBindingReset {
            binding: decode_binding_rule(payload)?,
        });
    }
    let error = match variant_payload(&decoded.value, "") {
        Err(error) => error,
        Ok(_) => return Err(CommandError::MissingStoredReply),
    };
    Err(CommandError::Decode(MessageError::Value(error)))
}

fn decode_server_settings_reply(payload: &Value) -> Result<Reply, CommandError> {
    let field = record_field(payload, DISPLAY_NAME_FIELD)
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    let display_name = String::from_value(field.clone())
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    Ok(Reply::ServerSettingsSaved { display_name })
}

fn decode_binding_rule(payload: &Value) -> Result<KeyboardBindingRule, CommandError> {
    let action_field = record_field(payload, KEYBOARD_BINDING_FIELD_ACTION)
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    let action = String::from_value(action_field.clone())
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    let chord_field = record_field(payload, KEYBOARD_BINDING_FIELD_CHORD)
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    let chord = String::from_value(chord_field.clone())
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    let condition = match record_field(payload, KEYBOARD_BINDING_FIELD_CONDITION) {
        Ok(field) => Some(
            String::from_value(field.clone())
                .map_err(|error| CommandError::Decode(MessageError::Value(error)))?,
        ),
        Err(error) if error.kind == ErrorKind::MissingField => None,
        Err(error) => return Err(CommandError::Decode(MessageError::Value(error))),
    };
    Ok(KeyboardBindingRule {
        action,
        chord,
        condition,
    })
}

pub(super) fn rejection_for_core(error: &CoreError) -> Rejection {
    let (tag, message) = match error {
        CoreError::DisplayNameTooLong { .. } => {
            (DISPLAY_NAME_TOO_LONG_TAG, DISPLAY_NAME_TOO_LONG_MESSAGE)
        }
        CoreError::KeyboardBindingActionEmpty | CoreError::KeyboardBindingChordEmpty => (
            KEYBOARD_BINDING_INVALID_TAG,
            KEYBOARD_BINDING_INVALID_MESSAGE,
        ),
        _ => (CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE),
    };
    Rejection::new(tag, message)
}

fn rejection_from_stored(tag: &str) -> Rejection {
    match tag {
        DISPLAY_NAME_TOO_LONG_TAG => Rejection::new(tag, DISPLAY_NAME_TOO_LONG_MESSAGE),
        KEYBOARD_BINDING_INVALID_TAG => Rejection::new(tag, KEYBOARD_BINDING_INVALID_MESSAGE),
        other => Rejection::new(other, DEFAULT_REJECTION_MESSAGE),
    }
}
