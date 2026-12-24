use super::super::store_task::StoreTaskError;
use super::super::timestamp::ServerTime;
#[cfg(feature = "test-support")]
use super::TEST_QUEUE_ACTIONS_COMMAND_NAME;
use super::live::{catalog_row_refs, live_events_for, record_catalog_hints};
use super::system::CommandContext;
use super::task_loop::environment_stream;
use super::types::{
    CommandError, CommandOutcome, CommandReply, CommandRequest, CommandTaskError, Rejection,
};
use super::{
    BINDING_LIST_FULL_MESSAGE, BINDING_LIST_FULL_TAG, BINDING_PROBLEM_FIELD_KIND,
    BINDING_PROBLEM_FIELD_MESSAGE, BINDING_PROBLEM_FIELD_PLACE, BINDING_RULE_EFFECTIVE_FIELD,
    BINDING_RULE_FIELD_ACTION, BINDING_RULE_FIELD_CHORD, BINDING_RULE_FIELD_CONDITION,
    BINDING_RULE_INVALID_MESSAGE, BINDING_RULE_INVALID_TAG, BINDING_RULE_PROBLEMS_FIELD,
    BINDING_RULE_RESET_REPLY_TAG, BINDING_RULE_SAVED_REPLY_TAG, CORE_REJECTION_TAG,
    DEFAULT_REJECTION_MESSAGE, DEFAULT_REJECTION_TAG, DISPLAY_NAME_FIELD,
    DISPLAY_NAME_TOO_LONG_MESSAGE, DISPLAY_NAME_TOO_LONG_TAG, PROJECT_CREATED_REPLY_TAG,
    RETIRE_BLOCKED_APPROVAL_MESSAGE, RETIRE_BLOCKED_IN_FLIGHT_MESSAGE,
    RETIRE_BLOCKED_QUEUED_MESSAGE, RETIRE_BLOCKED_TAG, SERVER_SETTINGS_SAVED_REPLY_TAG,
    SETTINGS_FILE_NOT_REJECTED_MESSAGE, SETTINGS_FILE_NOT_REJECTED_TAG,
    SETTINGS_FILE_REJECTED_MESSAGE, SETTINGS_FILE_REJECTED_TAG, THREAD_CREATED_REPLY_TAG,
    THREAD_DELETED_REPLY_TAG, THREAD_MARKED_UNREAD_REPLY_TAG, THREAD_PERMISSION_MODE_SET_REPLY_TAG,
    THREAD_RENAMED_REPLY_TAG, THREAD_RETIRED_REPLY_TAG, THREAD_VISITED_REPLY_TAG,
};
use raktar_core::binding_rules::{BindingProblem, BindingRule, BindingRuleError};
use raktar_core::{
    CoreError, Decision, DecisionState, Reply, RetireBlocker, RunError, apply, thread_stream,
};
use raktar_messages::{
    ErrorKind, Event, FromValue, MessageError, ProjectRecord,
    ReadModelChange as MessageReadModelChange, ThreadRecord, ToValue, VALUE_VERSION, Value, read,
    record_field, to_text, write,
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
    mut decision: Decision,
    time: &ServerTime,
) -> Result<(DecisionState, Result<CommandReply, CommandError>), CommandTaskError> {
    if super::reset::is_reset_decision(&decision)
        && let Err(error) = super::reset::add_reset_read_model_changes(context, &mut decision).await
    {
        return Ok((state, Err(error)));
    }
    let commit =
        match build_accepted_commit(request, &decision, time.unix_seconds, time.unix_millis) {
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

pub(super) fn map_store_error(error: StoreTaskError) -> CommandError {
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
                outcome: CommandOutcome::Accepted {
                    reply: Box::new(reply),
                    cursor,
                },
                repeat: true,
            })
        }
        StoreCommandStatus::Rejected => {
            let record = &result.command_record;
            let tag = record.error.as_deref().unwrap_or(DEFAULT_REJECTION_TAG);
            let rejection =
                rejection_from_stored(&record.command_name, tag, record.reply_text.as_deref());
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
    super::run_commands::cancel_action_ids(context, &decision.cancelled_action_ids);
    log_decision_warnings(&decision);
    if super::reset::is_reset_decision(&decision) {
        super::reset::finish_accepted_reset(context);
    }
    if let Err(error) = broadcast_live_events(
        context,
        request.target_kind,
        result.outcome_sequence,
        &result,
        &decision.events,
        &decision.read_model_changes,
    ) {
        return Ok((next_state, Err(error)));
    }
    let reply = CommandReply {
        outcome: CommandOutcome::Accepted {
            reply: Box::new(decision.reply),
            cursor: result.outcome_sequence,
        },
        repeat: false,
    };
    Ok((next_state, Ok(reply)))
}

pub(super) fn broadcast_live_events(
    context: &CommandContext,
    target_kind: raktar_store::TargetKind,
    outcome_sequence: i64,
    result: &CommitResult,
    decision_events: &[Event],
    read_model_changes: &[raktar_messages::ReadModelChange],
) -> Result<(), CommandError> {
    let live_events = live_events_for(
        target_kind,
        outcome_sequence,
        &result.events,
        decision_events,
    )?;
    let refs = catalog_row_refs(read_model_changes);
    record_catalog_hints(context.catalog_hints.as_ref(), &live_events, &refs);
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
    Ok(())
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

pub(super) fn hand_off_queued_actions(context: &CommandContext, actions: &[ActionRecord]) {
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

pub(super) fn apply_events(
    state: DecisionState,
    events: &[Event],
) -> Result<DecisionState, CoreError> {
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
    created_at_ms: i64,
) -> Result<CommitRequest, CommandError> {
    let mut events = Vec::with_capacity(decision.events.len());
    for event in &decision.events {
        events.push(encode_event(event, occurred_at)?);
    }
    Ok(CommitRequest {
        command_id: request.command_id.clone(),
        target_kind: request.target_kind,
        target: request.target.clone(),
        target_stream: target_stream_for(request),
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
            .collect::<Result<Vec<_>, _>>()?,
        queued_actions: super::action_records::records_from_requests(
            &decision.queued_actions,
            created_at_ms,
        )?,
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
        target_stream: target_stream_for(request),
        command_name: request.command_name.clone(),
        accepted_at: occurred_at,
        status: StoreCommandStatus::Rejected,
        error: Some(rejection.tag.clone()),
        reply_text: Some(rejection.message.clone()),
        events: Vec::new(),
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
    }
}

fn target_stream_for(request: &CommandRequest) -> String {
    if request.target_kind == raktar_store::TargetKind::Thread {
        thread_stream(&request.target)
    } else {
        environment_stream(&request.target)
    }
}

pub(super) fn encode_event(event: &Event, occurred_at: i64) -> Result<NewEvent, CommandError> {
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

pub(super) fn convert_read_model_change(
    change: &MessageReadModelChange,
) -> Result<StoreReadModelChange, CommandError> {
    match change {
        MessageReadModelChange::Put {
            kind,
            key,
            record_text,
            thread_id,
            place,
        } => {
            let place = (*place)
                .map(i64::try_from)
                .transpose()
                .map_err(|_| CommandError::NumberRange)?;
            Ok(StoreReadModelChange::Put {
                kind: kind.clone(),
                key: key.clone(),
                record_text: record_text.clone(),
                thread_id: thread_id.clone(),
                place,
            })
        }
        MessageReadModelChange::Delete { kind, key } => Ok(StoreReadModelChange::Delete {
            kind: kind.clone(),
            key: key.clone(),
        }),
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
        Reply::BindingRuleSaved {
            effective,
            problems,
        } => Value::Variant {
            tag: BINDING_RULE_SAVED_REPLY_TAG.to_string(),
            value: Box::new(encode_binding_lists(effective, problems)),
        },
        Reply::BindingRuleReset {
            effective,
            problems,
        } => Value::Variant {
            tag: BINDING_RULE_RESET_REPLY_TAG.to_string(),
            value: Box::new(encode_binding_lists(effective, problems)),
        },
        Reply::ProjectCreated { project } => Value::Variant {
            tag: PROJECT_CREATED_REPLY_TAG.to_string(),
            value: Box::new(project.to_value()),
        },
        Reply::ThreadCreated { thread } => Value::Variant {
            tag: THREAD_CREATED_REPLY_TAG.to_string(),
            value: Box::new(thread.to_value()),
        },
        Reply::ThreadRenamed => empty_thread_reply(THREAD_RENAMED_REPLY_TAG),
        Reply::ThreadPermissionModeSet => empty_thread_reply(THREAD_PERMISSION_MODE_SET_REPLY_TAG),
        Reply::ThreadVisited => empty_thread_reply(THREAD_VISITED_REPLY_TAG),
        Reply::ThreadMarkedUnread => empty_thread_reply(THREAD_MARKED_UNREAD_REPLY_TAG),
        Reply::ThreadDeleted => empty_thread_reply(THREAD_DELETED_REPLY_TAG),
        Reply::ThreadRetired => empty_thread_reply(THREAD_RETIRED_REPLY_TAG),
    };
    write(&value, VALUE_VERSION).map_err(|error| CommandError::Encode(MessageError::Write(error)))
}

fn empty_thread_reply(tag: &str) -> Value {
    Value::Variant {
        tag: tag.to_string(),
        value: Box::new(Value::Record(Vec::new())),
    }
}

fn encode_binding_lists(effective: &[BindingRule], problems: &[BindingProblem]) -> Value {
    let rules = effective.iter().map(encode_binding_rule).collect();
    let problems = problems.iter().map(encode_binding_problem).collect();
    Value::Record(vec![
        (BINDING_RULE_EFFECTIVE_FIELD.to_string(), Value::List(rules)),
        (
            BINDING_RULE_PROBLEMS_FIELD.to_string(),
            Value::List(problems),
        ),
    ])
}

fn encode_binding_rule(binding: &BindingRule) -> Value {
    let mut fields = vec![
        (
            BINDING_RULE_FIELD_ACTION.to_string(),
            Value::Text(binding.action.clone()),
        ),
        (
            BINDING_RULE_FIELD_CHORD.to_string(),
            Value::Text(binding.chord.clone()),
        ),
    ];
    if let Some(condition) = &binding.condition {
        fields.push((
            BINDING_RULE_FIELD_CONDITION.to_string(),
            Value::Text(condition.clone()),
        ));
    }
    Value::Record(fields)
}

fn encode_binding_problem(problem: &BindingProblem) -> Value {
    let place = u64::try_from(problem.place).unwrap_or(u64::MAX);
    Value::Record(vec![
        (
            BINDING_PROBLEM_FIELD_KIND.to_string(),
            Value::Text(problem.kind.clone()),
        ),
        (BINDING_PROBLEM_FIELD_PLACE.to_string(), Value::U64(place)),
        (
            BINDING_PROBLEM_FIELD_MESSAGE.to_string(),
            Value::Text(problem.message.clone()),
        ),
    ])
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
    match &decoded.value {
        Value::Variant { tag, value } => match tag.as_str() {
            SERVER_SETTINGS_SAVED_REPLY_TAG => decode_server_settings_reply(value),
            BINDING_RULE_SAVED_REPLY_TAG => decode_binding_reply(value, false),
            BINDING_RULE_RESET_REPLY_TAG => decode_binding_reply(value, true),
            PROJECT_CREATED_REPLY_TAG => decode_project_reply(value),
            THREAD_CREATED_REPLY_TAG => decode_thread_created_reply(value),
            THREAD_RENAMED_REPLY_TAG => Ok(Reply::ThreadRenamed),
            THREAD_PERMISSION_MODE_SET_REPLY_TAG => Ok(Reply::ThreadPermissionModeSet),
            THREAD_VISITED_REPLY_TAG => Ok(Reply::ThreadVisited),
            THREAD_MARKED_UNREAD_REPLY_TAG => Ok(Reply::ThreadMarkedUnread),
            THREAD_DELETED_REPLY_TAG => Ok(Reply::ThreadDeleted),
            THREAD_RETIRED_REPLY_TAG => Ok(Reply::ThreadRetired),
            _ => Err(CommandError::UnknownStoredReply),
        },
        _ => Err(CommandError::UnknownStoredReply),
    }
}

fn decode_server_settings_reply(payload: &Value) -> Result<Reply, CommandError> {
    let field = record_field(payload, DISPLAY_NAME_FIELD)
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    let display_name = String::from_value(field.clone())
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    Ok(Reply::ServerSettingsSaved { display_name })
}

fn decode_project_reply(payload: &Value) -> Result<Reply, CommandError> {
    let project = ProjectRecord::from_value(payload.clone())
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    Ok(Reply::ProjectCreated { project })
}

fn decode_thread_created_reply(payload: &Value) -> Result<Reply, CommandError> {
    let thread = ThreadRecord::from_value(payload.clone())
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    Ok(Reply::ThreadCreated { thread })
}

fn decode_binding_reply(payload: &Value, is_reset: bool) -> Result<Reply, CommandError> {
    let effective = decode_list_field(payload, BINDING_RULE_EFFECTIVE_FIELD)?;
    let problems = decode_list_field(payload, BINDING_RULE_PROBLEMS_FIELD)?;
    let mut rules = Vec::with_capacity(effective.len());
    for item in effective {
        rules.push(decode_binding_rule(item)?);
    }
    let mut decoded_problems = Vec::with_capacity(problems.len());
    for item in problems {
        decoded_problems.push(decode_binding_problem(item)?);
    }
    if is_reset {
        Ok(Reply::BindingRuleReset {
            effective: rules,
            problems: decoded_problems,
        })
    } else {
        Ok(Reply::BindingRuleSaved {
            effective: rules,
            problems: decoded_problems,
        })
    }
}

fn decode_list_field<'a>(payload: &'a Value, field: &str) -> Result<&'a [Value], CommandError> {
    match record_field(payload, field) {
        Ok(Value::List(items)) => Ok(items.as_slice()),
        Ok(_) => Err(CommandError::UnknownStoredReply),
        Err(error) => Err(CommandError::Decode(MessageError::Value(error))),
    }
}

fn decode_binding_problem(payload: &Value) -> Result<BindingProblem, CommandError> {
    let kind = decode_text_field(payload, BINDING_PROBLEM_FIELD_KIND)?;
    let place_field = record_field(payload, BINDING_PROBLEM_FIELD_PLACE)
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    let place_u64 = u64::from_value(place_field.clone())
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    let place = usize::try_from(place_u64).map_err(|_| CommandError::NumberRange)?;
    let message = decode_text_field(payload, BINDING_PROBLEM_FIELD_MESSAGE)?;
    Ok(BindingProblem {
        kind,
        place,
        message,
    })
}

fn decode_text_field(payload: &Value, field: &str) -> Result<String, CommandError> {
    let value = record_field(payload, field)
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    String::from_value(value.clone())
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))
}

fn decode_binding_rule(payload: &Value) -> Result<BindingRule, CommandError> {
    let action_field = record_field(payload, BINDING_RULE_FIELD_ACTION)
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    let action = String::from_value(action_field.clone())
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    let chord_field = record_field(payload, BINDING_RULE_FIELD_CHORD)
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    let chord = String::from_value(chord_field.clone())
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    let condition = match record_field(payload, BINDING_RULE_FIELD_CONDITION) {
        Ok(field) => Some(
            String::from_value(field.clone())
                .map_err(|error| CommandError::Decode(MessageError::Value(error)))?,
        ),
        Err(error) if error.kind == ErrorKind::MissingField => None,
        Err(error) => return Err(CommandError::Decode(MessageError::Value(error))),
    };
    Ok(BindingRule {
        action,
        chord,
        condition,
    })
}

fn log_decision_warnings(decision: &Decision) {
    if decision.dropped_rule_count > 0 {
        tracing::warn!(
            component = super::super::logging::COMPONENT,
            event = "binding_rule_dropped",
            dropped_rule_count = decision.dropped_rule_count,
            message = "keyboard binding save dropped the oldest saved rules"
        );
    }
    match &decision.reply {
        Reply::BindingRuleSaved { problems, .. } | Reply::BindingRuleReset { problems, .. } => {
            for problem in problems {
                tracing::warn!(
                    component = super::super::logging::COMPONENT,
                    event = "binding_rule_unreadable",
                    kind = problem.kind.as_str(),
                    place = problem.place,
                    message = problem.message.as_str()
                );
            }
        }
        Reply::ServerSettingsSaved { .. }
        | Reply::ProjectCreated { .. }
        | Reply::ThreadCreated { .. }
        | Reply::ThreadRenamed
        | Reply::ThreadPermissionModeSet
        | Reply::ThreadVisited
        | Reply::ThreadMarkedUnread
        | Reply::ThreadDeleted
        | Reply::ThreadRetired => {}
    }
}

pub(super) fn rejection_for_core(error: &CoreError) -> Rejection {
    if let CoreError::Project(error) = error {
        return super::project_create::rejection_for_project_error(error);
    }
    if let CoreError::Thread(error) = error {
        return super::thread_commands::rejection_for_thread_error(error);
    }
    let (tag, message) = match error {
        CoreError::DisplayNameTooLong { .. } => {
            (DISPLAY_NAME_TOO_LONG_TAG, DISPLAY_NAME_TOO_LONG_MESSAGE)
        }
        CoreError::SettingsFileRejected(_) => {
            (SETTINGS_FILE_REJECTED_TAG, SETTINGS_FILE_REJECTED_MESSAGE)
        }
        CoreError::SettingsFileNotRejected => (
            SETTINGS_FILE_NOT_REJECTED_TAG,
            SETTINGS_FILE_NOT_REJECTED_MESSAGE,
        ),
        CoreError::BindingRule(error) => binding_rejection(error),
        CoreError::Run(RunError::RetireBlocked { blocker }) => retire_blocked_rejection(*blocker),
        _ => (CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE),
    };
    Rejection::new(tag, message)
}

fn retire_blocked_rejection(blocker: RetireBlocker) -> (&'static str, &'static str) {
    let message = match blocker {
        RetireBlocker::InFlightRun => RETIRE_BLOCKED_IN_FLIGHT_MESSAGE,
        RetireBlocker::QueuedMessage => RETIRE_BLOCKED_QUEUED_MESSAGE,
        RetireBlocker::PendingApprovalRequest => RETIRE_BLOCKED_APPROVAL_MESSAGE,
    };
    (RETIRE_BLOCKED_TAG, message)
}

fn binding_rejection(error: &BindingRuleError) -> (&'static str, &'static str) {
    match error {
        BindingRuleError::BindingListFull => (BINDING_LIST_FULL_TAG, BINDING_LIST_FULL_MESSAGE),
        BindingRuleError::ChordOutOfRange { .. }
        | BindingRuleError::ConditionOutOfRange { .. }
        | BindingRuleError::UnknownAction { .. } => {
            (BINDING_RULE_INVALID_TAG, BINDING_RULE_INVALID_MESSAGE)
        }
        _ => (CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE),
    }
}

pub(super) fn rejection_from_stored(
    command_name: &str,
    tag: &str,
    stored_message: Option<&str>,
) -> Rejection {
    if let Some(message) = stored_message {
        return Rejection::new(tag, message);
    }
    let command_rejection = match command_name {
        raktar_wire::PROJECT_CREATE => super::project_create::rejection_from_tag(tag),
        raktar_wire::CREATE_THREAD
        | raktar_wire::RENAME_THREAD
        | raktar_wire::SET_THREAD_PERMISSION_MODE
        | raktar_wire::DELETE_THREAD
        | raktar_wire::RETIRE_THREAD
        | raktar_wire::VISIT_THREAD
        | raktar_wire::MARK_THREAD_UNREAD => super::thread_commands::rejection_from_tag(tag),
        raktar_wire::SEND_MESSAGE
        | raktar_wire::EDIT_QUEUED_MESSAGE
        | raktar_wire::REMOVE_QUEUED_MESSAGE
        | raktar_wire::STOP_THREAD
        | raktar_wire::EMERGENCY_STOP => super::run_commands::rejection_from_tag(tag)
            .or_else(|| super::thread_commands::rejection_from_tag(tag)),
        _ => None,
    };
    command_rejection.unwrap_or_else(|| generic_rejection_from_tag(tag))
}

fn generic_rejection_from_tag(tag: &str) -> Rejection {
    match tag {
        DISPLAY_NAME_TOO_LONG_TAG => Rejection::new(tag, DISPLAY_NAME_TOO_LONG_MESSAGE),
        SETTINGS_FILE_REJECTED_TAG => Rejection::new(tag, SETTINGS_FILE_REJECTED_MESSAGE),
        SETTINGS_FILE_NOT_REJECTED_TAG => Rejection::new(tag, SETTINGS_FILE_NOT_REJECTED_MESSAGE),
        BINDING_RULE_INVALID_TAG => Rejection::new(tag, BINDING_RULE_INVALID_MESSAGE),
        BINDING_LIST_FULL_TAG => Rejection::new(tag, BINDING_LIST_FULL_MESSAGE),
        other => Rejection::new(other, DEFAULT_REJECTION_MESSAGE),
    }
}
