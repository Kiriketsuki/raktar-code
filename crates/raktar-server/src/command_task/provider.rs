use super::super::logging::COMPONENT;
use super::super::store_task::StoreTaskError;
use super::super::timestamp::ServerTime;
use super::commit::{apply_events, convert_read_model_change, encode_event};
use super::live::live_events_for;
use super::sensitive_edits::build_sensitive_edits;
use super::system::CommandContext;
use super::task_loop::environment_stream;
use super::types::{CommandError, CommandTaskError, Rejection, SettingsSaveOutcome};
use super::{LOCAL_AGENT_SETTINGS_COMMAND_NAME, LOCAL_AGENT_SETTINGS_REPLY_TAG};
use crate::provider_worker::ProviderCloseWaiter;
use crate::value_records::{PreparedValueChanges, prepare_value_changes};
use raktar_core::{
    CoreError, DecisionState, LocalAgentSettingsDecision, RecordProviderCheck,
    decide_save_local_agent_settings, local_agent_worker_settings_changed,
    record_provider_check as core_record_provider_check,
};
use raktar_messages::{
    Event, FromValue, LocalAgentSettings, MessageError, ProviderRecord, ToValue, VALUE_VERSION,
    Value, read, write,
};
use raktar_store::{
    CommandStatus as StoreCommandStatus, CommitRequest, CommitResult, ErrorKind as StoreErrorKind,
    ReadModelChange as StoreReadModelChange, StoredEdit, TargetKind,
};

const COMMAND_TARGET_KIND: TargetKind = TargetKind::Project;
const PROVIDER_RECORD_CHECK_COMMAND_NAME: &str = "provider-record-check";
const INVALID_LOCAL_AGENT_SETTINGS_REASON: &str = "invalid-local-agent-settings";
const INVALID_LOCAL_AGENT_SETTINGS_MESSAGE: &str = "local agent settings are invalid";
const INVALID_PROVIDER_ID_REASON: &str = "invalid-provider-id";
const INVALID_PROVIDER_ID_MESSAGE: &str = "provider id is invalid";

pub(super) async fn save_local_agent_settings(
    state: DecisionState,
    context: &CommandContext,
    command_id: String,
    provider_id: String,
    settings: LocalAgentSettings,
) -> Result<(DecisionState, Result<SettingsSaveReply, CommandError>), CommandTaskError> {
    let time = match context.clock.now() {
        Ok(time) => time,
        Err(error) => return Ok((state, Err(CommandError::Clock(error)))),
    };
    let provider_id_for_edits = provider_id.clone();
    let command = raktar_core::SaveLocalAgentSettings {
        command_id: command_id.clone(),
        event_id: uuid::Uuid::new_v4().to_string(),
        stream: environment_stream(&context.environment_id),
        occurred_at: time.timestamp.clone(),
        provider_id,
        settings,
    };
    match decide_save_local_agent_settings(&state, &command) {
        Ok(decision) => {
            commit_local_agent_decision(
                state,
                context,
                &command_id,
                &provider_id_for_edits,
                decision,
                &time,
            )
            .await
        }
        Err(error) => Ok((
            state,
            Ok(LocalAgentSettingsCommit {
                outcome: SettingsSaveOutcome::Rejected(rejection_for_core(&error)),
                cursor: None,
                close_waiter: None,
            }),
        )),
    }
}

pub(super) struct LocalAgentSettingsCommit {
    pub(super) outcome: SettingsSaveOutcome,
    pub(super) cursor: Option<i64>,
    pub(super) close_waiter: Option<ProviderCloseWaiter>,
}

pub(super) type SettingsSaveReply = LocalAgentSettingsCommit;

struct PreparedLocalAgentCommit {
    commit: CommitRequest,
    edits: Vec<StoredEdit>,
    prepared: PreparedValueChanges,
    close_workers: bool,
}

struct NewLocalAgentCommit<'a> {
    command_id: &'a str,
    provider_id: &'a str,
    decision: LocalAgentSettingsDecision,
    prepared: PreparedValueChanges,
    result: CommitResult,
    had_edits: bool,
    close_workers: bool,
}

async fn commit_local_agent_decision(
    state: DecisionState,
    context: &CommandContext,
    command_id: &str,
    provider_id: &str,
    decision: LocalAgentSettingsDecision,
    time: &ServerTime,
) -> Result<(DecisionState, Result<SettingsSaveReply, CommandError>), CommandTaskError> {
    let plan =
        match prepare_local_agent_commit(&state, context, command_id, provider_id, &decision, time)
            .await
        {
            Ok(plan) => plan,
            Err(error) => return Ok((state, Err(error))),
        };
    let had_edits = !plan.edits.is_empty();
    let result = match context
        .store
        .commit_with_edits(plan.commit, plan.edits)
        .await
    {
        Ok(result) => result,
        Err(error) => return Ok((state, Err(rollback_after_store_error(plan.prepared, error)))),
    };
    if result.repeat {
        return Ok((
            state,
            finish_repeat_local_agent_commit(plan.prepared, &result),
        ));
    }
    let new_commit = NewLocalAgentCommit {
        command_id,
        provider_id,
        decision,
        prepared: plan.prepared,
        result,
        had_edits,
        close_workers: plan.close_workers,
    };
    finish_new_local_agent_commit(state, context, new_commit).await
}

async fn prepare_local_agent_commit(
    state: &DecisionState,
    context: &CommandContext,
    command_id: &str,
    provider_id: &str,
    decision: &LocalAgentSettingsDecision,
    time: &ServerTime,
) -> Result<PreparedLocalAgentCommit, CommandError> {
    let settings_changed = local_agent_worker_settings_changed(
        state.local_agent_settings(provider_id),
        &decision.settings,
    );
    let reply_text = encode_local_agent_reply(&decision.settings)?;
    let edits =
        build_sensitive_edits(&context.store, state, provider_id, &decision.settings).await?;
    let commit = build_commit(
        context,
        command_id,
        LOCAL_AGENT_SETTINGS_COMMAND_NAME,
        time.unix_seconds,
        Some(reply_text),
        std::slice::from_ref(&decision.event),
        std::slice::from_ref(&decision.read_model_change),
    )?;
    let prepared =
        prepare_value_changes(context.store.state_home(), &decision.value_record_changes)
            .map_err(CommandError::ValueRecord)?;
    let close_workers = settings_changed || prepared.value_changed();
    Ok(PreparedLocalAgentCommit {
        commit,
        edits,
        prepared,
        close_workers,
    })
}

fn rollback_after_store_error(
    prepared: PreparedValueChanges,
    error: StoreTaskError,
) -> CommandError {
    if let Err(rollback_error) = prepared.rollback() {
        tracing::warn!(
            component = COMPONENT,
            event = "value_record_rollback_failed",
            error_tag = rollback_error.tag(),
            message = rollback_error.message()
        );
        return CommandError::ValueRecord(rollback_error);
    }
    map_store_error(error)
}

fn finish_repeat_local_agent_commit(
    prepared: PreparedValueChanges,
    result: &CommitResult,
) -> Result<SettingsSaveReply, CommandError> {
    if let Err(error) = prepared.rollback() {
        tracing::warn!(
            component = COMPONENT,
            event = "value_record_rollback_failed",
            error_tag = error.tag(),
            message = error.message()
        );
        return Err(CommandError::ValueRecord(error));
    }
    let settings = stored_reply(result)?;
    Ok(LocalAgentSettingsCommit {
        outcome: SettingsSaveOutcome::Saved(settings),
        cursor: Some(result.outcome_sequence),
        close_waiter: None,
    })
}

async fn finish_new_local_agent_commit(
    state: DecisionState,
    context: &CommandContext,
    commit: NewLocalAgentCommit<'_>,
) -> Result<(DecisionState, Result<SettingsSaveReply, CommandError>), CommandTaskError> {
    apply_prepared_after_commit(commit.prepared);
    let next_state = apply_decision_events(
        state,
        commit.command_id,
        std::slice::from_ref(&commit.decision.event),
    )?;
    if commit.had_edits {
        scrub_sensitive_edits(context).await;
    }
    // Start closing live workers before broadcast so later turns see the new generation.
    let close_waiter =
        begin_close_if_needed(context, commit.provider_id, commit.close_workers).await;
    if let Err(error) = broadcast_live(
        context,
        commit.result.outcome_sequence,
        &commit.result,
        &[commit.decision.event],
    ) {
        return Ok((next_state, Err(error)));
    }
    Ok((
        next_state,
        Ok(LocalAgentSettingsCommit {
            outcome: SettingsSaveOutcome::Saved(commit.decision.settings),
            cursor: Some(commit.result.outcome_sequence),
            close_waiter,
        }),
    ))
}

fn apply_prepared_after_commit(prepared: PreparedValueChanges) {
    if let Err(error) = prepared.apply_after_commit() {
        tracing::warn!(
            component = COMPONENT,
            event = "value_record_apply_failed",
            error_tag = error.tag(),
            message = error.message()
        );
    }
}

async fn scrub_sensitive_edits(context: &CommandContext) {
    if let Err(error) = context
        .store
        .scrub_with_pending(crate::sensitive_migration::SCRUB_PENDING_MARKER)
        .await
    {
        tracing::warn!(
            component = COMPONENT,
            event = "value_record_scrub_failed",
            error_tag = error.tag(),
            message = error.message()
        );
    }
}

async fn begin_close_if_needed(
    context: &CommandContext,
    provider_id: &str,
    close_workers: bool,
) -> Option<ProviderCloseWaiter> {
    if !close_workers {
        return None;
    }
    match context.provider_slot.handle() {
        Some(provider) => Some(provider.begin_close_provider_workers(provider_id).await),
        None => None,
    }
}

pub(super) async fn record_provider_check(
    state: DecisionState,
    context: &CommandContext,
    input: RecordProviderCheck,
) -> Result<(DecisionState, Result<ProviderRecord, CommandError>), CommandTaskError> {
    let time = match context.clock.now() {
        Ok(time) => time,
        Err(error) => return Ok((state, Err(CommandError::Clock(error)))),
    };
    let decision = match core_record_provider_check(&state, &input) {
        Ok(decision) => decision,
        Err(error) => return Ok((state, Err(core_error_to_command(error)))),
    };
    let command_id = input.command_id.clone();
    let commit = match build_commit(
        context,
        &command_id,
        PROVIDER_RECORD_CHECK_COMMAND_NAME,
        time.unix_seconds,
        None,
        std::slice::from_ref(&decision.event),
        std::slice::from_ref(&decision.read_model_change),
    ) {
        Ok(commit) => commit,
        Err(error) => return Ok((state, Err(error))),
    };
    let result = match context.store.commit(commit).await {
        Ok(result) => result,
        Err(error) => return Ok((state, Err(map_store_error(error)))),
    };
    if result.repeat {
        return Ok((state, Err(CommandError::MissingStoredReply)));
    }
    let next_state =
        apply_decision_events(state, &command_id, std::slice::from_ref(&decision.event))?;
    if let Err(error) = broadcast_live(
        context,
        result.outcome_sequence,
        &result,
        std::slice::from_ref(&decision.event),
    ) {
        return Ok((next_state, Err(error)));
    }
    Ok((next_state, Ok(decision.record)))
}

fn build_commit(
    context: &CommandContext,
    command_id: &str,
    command_name: &str,
    occurred_at: i64,
    reply_text: Option<String>,
    events: &[Event],
    changes: &[raktar_messages::ReadModelChange],
) -> Result<CommitRequest, CommandError> {
    let mut stored_events = Vec::with_capacity(events.len());
    for event in events {
        stored_events.push(encode_event(event, occurred_at)?);
    }
    let stored_changes: Vec<StoreReadModelChange> = changes
        .iter()
        .map(convert_read_model_change)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(CommitRequest {
        command_id: command_id.to_string(),
        target_kind: COMMAND_TARGET_KIND,
        target: context.environment_id.clone(),
        target_stream: environment_stream(&context.environment_id),
        command_name: command_name.to_string(),
        accepted_at: occurred_at,
        status: StoreCommandStatus::Accepted,
        error: None,
        reply_text,
        events: stored_events,
        read_model_changes: stored_changes,
        queued_actions: Vec::new(),
    })
}

fn apply_decision_events(
    state: DecisionState,
    command_id: &str,
    events: &[Event],
) -> Result<DecisionState, CommandTaskError> {
    apply_events(state, events).map_err(|error| CommandTaskError::StateApply {
        command_id: command_id.to_string(),
        error,
    })
}

fn broadcast_live(
    context: &CommandContext,
    outcome_sequence: i64,
    result: &CommitResult,
    decision_events: &[Event],
) -> Result<(), CommandError> {
    let live_events = live_events_for(
        COMMAND_TARGET_KIND,
        outcome_sequence,
        &result.events,
        decision_events,
    )?;
    for live_event in live_events {
        if context.live.send(live_event).is_err() {
            tracing::debug!(
                component = COMPONENT,
                event = "live_event_dropped",
                message = "no live subscriber received the committed event"
            );
        }
    }
    Ok(())
}

fn map_store_error(error: StoreTaskError) -> CommandError {
    match error {
        StoreTaskError::Store(store_error) if store_error.kind() == StoreErrorKind::Conflict => {
            CommandError::Conflict
        }
        other => CommandError::Store(other),
    }
}

fn core_error_to_command(error: CoreError) -> CommandError {
    match error {
        CoreError::Message(MessageError::Write(write_error)) => {
            CommandError::Encode(MessageError::Write(write_error))
        }
        CoreError::Message(message_error) => CommandError::Decode(message_error),
        _ => CommandError::NumberRange,
    }
}

fn rejection_for_core(error: &CoreError) -> Rejection {
    match error {
        CoreError::SettingsFileRejected(_) => Rejection::new(
            raktar_wire::SETTINGS_FILE_REJECTED,
            crate::settings_file::SETTINGS_FILE_REJECTED_MESSAGE,
        ),
        CoreError::InvalidLocalAgentSettings => Rejection::new(
            INVALID_LOCAL_AGENT_SETTINGS_REASON,
            INVALID_LOCAL_AGENT_SETTINGS_MESSAGE,
        ),
        CoreError::InvalidProviderId => {
            Rejection::new(INVALID_PROVIDER_ID_REASON, INVALID_PROVIDER_ID_MESSAGE)
        }
        _ => Rejection::new(super::CORE_REJECTION_TAG, "command failed a core check"),
    }
}

fn encode_local_agent_reply(settings: &LocalAgentSettings) -> Result<String, CommandError> {
    let value = Value::Variant {
        tag: LOCAL_AGENT_SETTINGS_REPLY_TAG.to_string(),
        value: Box::new(settings.to_value()),
    };
    write(&value, VALUE_VERSION).map_err(|error| CommandError::Encode(MessageError::Write(error)))
}

fn stored_reply(result: &CommitResult) -> Result<LocalAgentSettings, CommandError> {
    let Some(text) = result.command_record.reply_text.as_deref() else {
        return Err(CommandError::MissingStoredReply);
    };
    let decoded = read(text).map_err(|error| CommandError::Decode(MessageError::Read(error)))?;
    if decoded.value_version != VALUE_VERSION {
        return Err(CommandError::Decode(
            MessageError::UnsupportedValueVersion {
                found: decoded.value_version,
                expected: VALUE_VERSION,
            },
        ));
    }
    match decoded.value {
        Value::Variant { tag, value } if tag == LOCAL_AGENT_SETTINGS_REPLY_TAG => {
            LocalAgentSettings::from_value(*value)
                .map_err(|error| CommandError::Decode(MessageError::Value(error)))
        }
        _ => Err(CommandError::UnknownStoredReply),
    }
}
