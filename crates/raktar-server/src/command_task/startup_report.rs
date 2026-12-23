//! Command task writes of the startup report record.

use raktar_core::{
    CoreError, DecisionState, RecordStartupReport as CoreRecordStartupReport,
    StartupReportDecision, StartupReportRecord,
    record_startup_report as core_record_startup_report,
};
use raktar_messages::{Event, MessageError};
use raktar_store::{
    CommandStatus as StoreCommandStatus, CommitRequest, CommitResult, ErrorKind as StoreErrorKind,
    TargetKind,
};

use super::super::logging::COMPONENT;
use super::super::store_task::StoreTaskError;
use super::commit::{apply_events, convert_read_model_change, encode_event};
use super::live::live_events_for;
use super::system::CommandContext;
use super::task_loop::environment_stream;
use super::types::{CommandError, CommandTaskError};

const STARTUP_REPORT_COMMAND_NAME: &str = "environment-startup-report";
const COMMAND_TARGET_KIND: TargetKind = TargetKind::Project;

pub(super) async fn record_startup_report(
    state: DecisionState,
    context: &CommandContext,
    report: StartupReportRecord,
) -> Result<(DecisionState, Result<StartupReportRecord, CommandError>), CommandTaskError> {
    let time = match context.clock.now() {
        Ok(time) => time,
        Err(error) => return Ok((state, Err(CommandError::Clock(error)))),
    };
    let command = CoreRecordStartupReport {
        command_id: uuid::Uuid::new_v4().to_string(),
        event_id: uuid::Uuid::new_v4().to_string(),
        stream: environment_stream(&context.environment_id),
        occurred_at: time.timestamp.clone(),
        report,
    };
    let decision = match core_record_startup_report(&state, &command) {
        Ok(decision) => decision,
        Err(error) => return Ok((state, Err(core_error_to_command(error)))),
    };
    let commit = match build_commit(context, &command.command_id, time.unix_seconds, &decision) {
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
    let next_state = match apply_events(state, std::slice::from_ref(&decision.event)) {
        Ok(next) => next,
        Err(error) => {
            return Err(CommandTaskError::StateApply {
                command_id: command.command_id.clone(),
                error,
            });
        }
    };
    if let Err(error) = broadcast_live(context, result.outcome_sequence, &result, &decision.event) {
        return Ok((next_state, Err(error)));
    }
    Ok((next_state, Ok(command.report)))
}

fn build_commit(
    context: &CommandContext,
    command_id: &str,
    occurred_at: i64,
    decision: &StartupReportDecision,
) -> Result<CommitRequest, CommandError> {
    let event = encode_event(&decision.event, occurred_at)?;
    let change = convert_read_model_change(&decision.read_model_change)?;
    Ok(CommitRequest {
        command_id: command_id.to_string(),
        target_kind: COMMAND_TARGET_KIND,
        target: context.environment_id.clone(),
        target_stream: environment_stream(&context.environment_id),
        command_name: STARTUP_REPORT_COMMAND_NAME.to_string(),
        accepted_at: occurred_at,
        status: StoreCommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: vec![event],
        read_model_changes: vec![change],
        queued_actions: Vec::new(),
    })
}

fn broadcast_live(
    context: &CommandContext,
    outcome_sequence: i64,
    result: &CommitResult,
    event: &Event,
) -> Result<(), CommandError> {
    let live_events = live_events_for(
        COMMAND_TARGET_KIND,
        outcome_sequence,
        &result.events,
        std::slice::from_ref(event),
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
