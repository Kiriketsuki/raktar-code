use std::io::BufRead;

use serde::Deserialize;

use crate::line::{LineReadError, MAX_LINE_BYTES, read_bounded_line};
use crate::migration_report::{
    MIGRATION_FINISH_STATE, MIGRATION_START_STATE, MIGRATION_STEP_STATE, MigrationFinishReport,
    MigrationReportError, MigrationStartReport, MigrationStepReport, validate_step_report,
};
use crate::readiness::{READY_STATE, ReadinessReport};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerReport {
    Readiness(ReadinessReport),
    MigrationStart(MigrationStartReport),
    MigrationStep(MigrationStepReport),
    MigrationFinish(MigrationFinishReport),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerReportError {
    TooLarge,
    InvalidUtf8,
    Malformed,
    InvalidField(&'static str),
    ReadFailed,
}

impl ServerReportError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::TooLarge => "server-report-too-large",
            Self::ReadFailed => "server-report-read-failed",
            Self::InvalidUtf8 | Self::Malformed | Self::InvalidField(_) => {
                "malformed-server-report"
            }
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::TooLarge => "server report is too large",
            Self::InvalidUtf8 => "server report is not valid UTF-8",
            Self::Malformed => "server report is malformed",
            Self::InvalidField("state") => "server report field state is invalid",
            Self::InvalidField("step_number") => "server report field step_number is invalid",
            Self::InvalidField("step_count") => "server report field step_count is invalid",
            Self::InvalidField(_) => "server report has an invalid field",
            Self::ReadFailed => "server report stream read failed",
        }
    }
}

#[derive(Deserialize)]
struct ReportHeader {
    state: String,
}

/// Read the next readiness or migration report from the private report stream.
pub fn read_server_report<R: BufRead>(
    mut reader: R,
) -> Result<Option<ServerReport>, ServerReportError> {
    let line = read_bounded_line(&mut reader, MAX_LINE_BYTES).map_err(stream_line_error)?;
    if line.is_empty() {
        return Ok(None);
    }
    let text = std::str::from_utf8(&line).map_err(|_| ServerReportError::InvalidUtf8)?;
    let text = text.trim_end_matches(['\n', '\r']);
    let header: ReportHeader =
        serde_json::from_str(text).map_err(|_| ServerReportError::Malformed)?;
    match header.state.as_str() {
        READY_STATE => parse_ready_report(text),
        MIGRATION_START_STATE => parse_start_report(text),
        MIGRATION_STEP_STATE => parse_step_report(text),
        MIGRATION_FINISH_STATE => parse_finish_report(text),
        _ => Err(ServerReportError::InvalidField("state")),
    }
}

fn parse_ready_report(text: &str) -> Result<Option<ServerReport>, ServerReportError> {
    let report: ReadinessReport =
        serde_json::from_str(text).map_err(|_| ServerReportError::Malformed)?;
    Ok(Some(ServerReport::Readiness(report)))
}

fn parse_start_report(text: &str) -> Result<Option<ServerReport>, ServerReportError> {
    let report: MigrationStartReport =
        serde_json::from_str(text).map_err(|_| ServerReportError::Malformed)?;
    Ok(Some(ServerReport::MigrationStart(report)))
}

fn parse_step_report(text: &str) -> Result<Option<ServerReport>, ServerReportError> {
    let report: MigrationStepReport =
        serde_json::from_str(text).map_err(|_| ServerReportError::Malformed)?;
    validate_step_report(&report).map_err(field_error)?;
    Ok(Some(ServerReport::MigrationStep(report)))
}

fn parse_finish_report(text: &str) -> Result<Option<ServerReport>, ServerReportError> {
    let report: MigrationFinishReport =
        serde_json::from_str(text).map_err(|_| ServerReportError::Malformed)?;
    Ok(Some(ServerReport::MigrationFinish(report)))
}

fn field_error(error: MigrationReportError) -> ServerReportError {
    match error {
        MigrationReportError::InvalidField(field) => ServerReportError::InvalidField(field),
        _ => ServerReportError::Malformed,
    }
}

fn stream_line_error(error: LineReadError) -> ServerReportError {
    match error {
        LineReadError::TooLarge => ServerReportError::TooLarge,
        LineReadError::ReadFailed => ServerReportError::ReadFailed,
    }
}
