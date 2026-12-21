use std::io::{BufRead, Write};

use serde::{Deserialize, Serialize};

use crate::line::{LineReadError, MAX_LINE_BYTES, read_bounded_line};
use crate::readiness::{READY_STATE, ReadinessReport};

pub const MAX_MIGRATION_PROGRESS_REPORT_BYTES: usize = MAX_LINE_BYTES;
pub const MIGRATING_STATE: &str = "migrating";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MigrationProgressReport {
    pub protocol_version: u32,
    pub state: String,
}

impl MigrationProgressReport {
    pub fn migrating(protocol_version: u32) -> Self {
        Self {
            protocol_version,
            state: MIGRATING_STATE.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgressError {
    TooLarge,
    InvalidUtf8,
    Malformed,
    InvalidField(&'static str),
    ReadFailed,
    EncodeFailed,
    WriteFailed,
}

impl ProgressError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::TooLarge => "migration-progress-too-large",
            Self::ReadFailed => "migration-progress-read-failed",
            Self::EncodeFailed => "migration-progress-encode-failed",
            Self::WriteFailed => "migration-progress-write-failed",
            Self::InvalidUtf8 | Self::Malformed | Self::InvalidField(_) => {
                "malformed-migration-progress-report"
            }
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::TooLarge => "migration progress report is too large",
            Self::InvalidUtf8 => "migration progress report is not valid UTF-8",
            Self::Malformed => "migration progress report is malformed",
            Self::InvalidField("state") => "migration progress report field state is invalid",
            Self::InvalidField(_) => "migration progress report has an invalid field",
            Self::ReadFailed => "migration progress stream read failed",
            Self::EncodeFailed => "could not encode the migration progress report",
            Self::WriteFailed => "could not write the migration progress report",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerReport {
    Readiness(ReadinessReport),
    MigrationProgress(MigrationProgressReport),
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
            Self::InvalidField(_) => "server report has an invalid field",
            Self::ReadFailed => "server report stream read failed",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportFields {
    protocol_version: u32,
    state: String,
}

/// Read one migration progress report line from the private report stream.
pub fn read_migration_progress_report<R: BufRead>(
    mut reader: R,
) -> Result<MigrationProgressReport, ProgressError> {
    let line = read_bounded_line(&mut reader, MAX_MIGRATION_PROGRESS_REPORT_BYTES)
        .map_err(progress_line_error)?;
    if line.is_empty() {
        return Err(ProgressError::Malformed);
    }
    let text = std::str::from_utf8(&line).map_err(|_| ProgressError::InvalidUtf8)?;
    let text = text.trim_end_matches(['\n', '\r']);
    let report: MigrationProgressReport =
        serde_json::from_str(text).map_err(|_| ProgressError::Malformed)?;
    validate_progress(&report)?;
    Ok(report)
}

/// Write one migration progress report line to the private report stream.
pub fn write_migration_progress_report<W: Write>(
    mut writer: W,
    report: &MigrationProgressReport,
) -> Result<(), ProgressError> {
    validate_progress(report)?;
    let line = serde_json::to_string(report).map_err(|_| ProgressError::EncodeFailed)?;
    writer
        .write_all(line.as_bytes())
        .map_err(|_| ProgressError::WriteFailed)?;
    writer
        .write_all(b"\n")
        .map_err(|_| ProgressError::WriteFailed)?;
    writer.flush().map_err(|_| ProgressError::WriteFailed)?;
    Ok(())
}

/// Read the next readiness or migration progress report from the private report stream.
pub fn read_server_report<R: BufRead>(
    mut reader: R,
) -> Result<Option<ServerReport>, ServerReportError> {
    let line = read_bounded_line(&mut reader, MAX_LINE_BYTES).map_err(stream_line_error)?;
    if line.is_empty() {
        return Ok(None);
    }
    let text = std::str::from_utf8(&line).map_err(|_| ServerReportError::InvalidUtf8)?;
    let text = text.trim_end_matches(['\n', '\r']);
    let fields: ReportFields =
        serde_json::from_str(text).map_err(|_| ServerReportError::Malformed)?;
    match fields.state.as_str() {
        READY_STATE => Ok(Some(ServerReport::Readiness(ReadinessReport {
            protocol_version: fields.protocol_version,
            state: fields.state,
        }))),
        MIGRATING_STATE => Ok(Some(ServerReport::MigrationProgress(
            MigrationProgressReport {
                protocol_version: fields.protocol_version,
                state: fields.state,
            },
        ))),
        _ => Err(ServerReportError::InvalidField("state")),
    }
}

fn validate_progress(report: &MigrationProgressReport) -> Result<(), ProgressError> {
    if report.state != MIGRATING_STATE {
        return Err(ProgressError::InvalidField("state"));
    }
    Ok(())
}

fn progress_line_error(error: LineReadError) -> ProgressError {
    match error {
        LineReadError::TooLarge => ProgressError::TooLarge,
        LineReadError::ReadFailed => ProgressError::ReadFailed,
    }
}

fn stream_line_error(error: LineReadError) -> ServerReportError {
    match error {
        LineReadError::TooLarge => ServerReportError::TooLarge,
        LineReadError::ReadFailed => ServerReportError::ReadFailed,
    }
}
