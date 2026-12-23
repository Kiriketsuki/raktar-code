//! Pure rules for the startup report record and its event.

use crate::{CoreError, DecisionState};
use raktar_messages::{
    Event, FromValue, MessageError, ReadModelChange, StartupReportRecord, ToValue, from_text,
    to_text,
};

/// Spec 02 B166 and issue #127 interface: the startup report change event.
pub const STARTUP_REPORT_CHANGED_EVENT: &str = "environment.startup_report_changed";
/// Spec 02 B166 and issue #127 interface: the startup report read model kind.
pub const STARTUP_REPORT_KIND: &str = "startup_report";
/// Issue #127 interface: the one current startup report row key.
pub const STARTUP_REPORT_KEY: &str = "current";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordStartupReport {
    pub command_id: String,
    pub event_id: String,
    pub stream: String,
    pub occurred_at: String,
    pub report: StartupReportRecord,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupReportDecision {
    pub event: Event,
    pub read_model_change: ReadModelChange,
}

/// Build the committed event and read model row of one startup report.
pub fn record_startup_report(
    state: &DecisionState,
    input: &RecordStartupReport,
) -> Result<StartupReportDecision, CoreError> {
    let stream_position = state
        .environment_stream_position()
        .checked_add(1)
        .ok_or(CoreError::StreamPositionOverflow)?;
    let event = Event {
        event_sequence: 0,
        event_id: input.event_id.clone(),
        command_id: Some(input.command_id.clone()),
        stream: input.stream.clone(),
        stream_position,
        event_type: STARTUP_REPORT_CHANGED_EVENT.to_string(),
        occurred_at: input.occurred_at.clone(),
        run_id: None,
        turn_step_id: None,
        payload: input.report.to_value(),
    };
    let record_text =
        to_text(&input.report).map_err(|error| CoreError::Message(MessageError::Write(error)))?;
    let read_model_change = ReadModelChange::Put {
        kind: STARTUP_REPORT_KIND.to_string(),
        key: STARTUP_REPORT_KEY.to_string(),
        record_text,
        thread_id: None,
        place: None,
    };
    Ok(StartupReportDecision {
        event,
        read_model_change,
    })
}

pub(crate) fn apply_startup_report_changed(
    state: DecisionState,
    event: &Event,
) -> Result<DecisionState, CoreError> {
    let report = StartupReportRecord::from_value(event.payload.clone())
        .map_err(|error| CoreError::Message(MessageError::Value(error)))?;
    Ok(state.replace_startup_report(report, event.stream_position))
}

/// Read one stored startup report row text.
pub fn read_startup_report_record(record_text: &str) -> Result<StartupReportRecord, CoreError> {
    from_text(record_text).map_err(CoreError::Message)
}
