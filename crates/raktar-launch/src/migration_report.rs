use std::io::{BufRead, Write};

use serde::{Deserialize, Serialize};

use crate::line::{LineReadError, MAX_LINE_BYTES, read_bounded_line};

pub const MAX_MIGRATION_REPORT_BYTES: usize = MAX_LINE_BYTES;
pub const MIGRATION_START_STATE: &str = "migration-start";
pub const MIGRATION_STEP_STATE: &str = "migration-step";
pub const MIGRATION_FINISH_STATE: &str = "migration-finish";
const MIN_STEP_NUMBER: u32 = 1;
const MIN_STEP_COUNT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MigrationStartReport {
    pub protocol_version: u32,
    pub state: String,
}

impl MigrationStartReport {
    pub fn start(protocol_version: u32) -> Self {
        Self {
            protocol_version,
            state: MIGRATION_START_STATE.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MigrationStepReport {
    pub protocol_version: u32,
    pub state: String,
    pub step_number: u32,
    pub step_count: u32,
    pub long_step: bool,
}

impl MigrationStepReport {
    pub fn step(protocol_version: u32, step_number: u32, step_count: u32, long_step: bool) -> Self {
        Self {
            protocol_version,
            state: MIGRATION_STEP_STATE.to_string(),
            step_number,
            step_count,
            long_step,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MigrationFinishReport {
    pub protocol_version: u32,
    pub state: String,
}

impl MigrationFinishReport {
    pub fn finish(protocol_version: u32) -> Self {
        Self {
            protocol_version,
            state: MIGRATION_FINISH_STATE.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationReportError {
    TooLarge,
    InvalidUtf8,
    Malformed,
    InvalidField(&'static str),
    ReadFailed,
    EncodeFailed,
    WriteFailed,
}

impl MigrationReportError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::TooLarge => "migration-report-too-large",
            Self::ReadFailed => "migration-report-read-failed",
            Self::EncodeFailed => "migration-report-encode-failed",
            Self::WriteFailed => "migration-report-write-failed",
            Self::InvalidUtf8 | Self::Malformed | Self::InvalidField(_) => {
                "malformed-migration-report"
            }
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::TooLarge => "migration report is too large",
            Self::InvalidUtf8 => "migration report is not valid UTF-8",
            Self::Malformed => "migration report is malformed",
            Self::InvalidField("state") => "migration report field state is invalid",
            Self::InvalidField("step_number") => "migration report field step_number is invalid",
            Self::InvalidField("step_count") => "migration report field step_count is invalid",
            Self::InvalidField(_) => "migration report has an invalid field",
            Self::ReadFailed => "migration report stream read failed",
            Self::EncodeFailed => "could not encode the migration report",
            Self::WriteFailed => "could not write the migration report",
        }
    }
}

/// Read one migration start report line from the private report stream.
pub fn read_migration_start_report<R: BufRead>(
    reader: R,
) -> Result<MigrationStartReport, MigrationReportError> {
    let text = read_report_line(reader)?;
    let report: MigrationStartReport =
        serde_json::from_str(&text).map_err(|_| MigrationReportError::Malformed)?;
    validate_start_report(&report)?;
    Ok(report)
}

/// Write one migration start report line to the private report stream.
pub fn write_migration_start_report<W: Write>(
    writer: W,
    report: &MigrationStartReport,
) -> Result<(), MigrationReportError> {
    validate_start_report(report)?;
    write_report_line(writer, report)
}

/// Read one migration step report line from the private report stream.
pub fn read_migration_step_report<R: BufRead>(
    reader: R,
) -> Result<MigrationStepReport, MigrationReportError> {
    let text = read_report_line(reader)?;
    let report: MigrationStepReport =
        serde_json::from_str(&text).map_err(|_| MigrationReportError::Malformed)?;
    validate_step_report(&report)?;
    Ok(report)
}

/// Write one migration step report line to the private report stream.
pub fn write_migration_step_report<W: Write>(
    writer: W,
    report: &MigrationStepReport,
) -> Result<(), MigrationReportError> {
    validate_step_report(report)?;
    write_report_line(writer, report)
}

/// Read one migration finish report line from the private report stream.
pub fn read_migration_finish_report<R: BufRead>(
    reader: R,
) -> Result<MigrationFinishReport, MigrationReportError> {
    let text = read_report_line(reader)?;
    let report: MigrationFinishReport =
        serde_json::from_str(&text).map_err(|_| MigrationReportError::Malformed)?;
    validate_finish_report(&report)?;
    Ok(report)
}

/// Write one migration finish report line to the private report stream.
pub fn write_migration_finish_report<W: Write>(
    writer: W,
    report: &MigrationFinishReport,
) -> Result<(), MigrationReportError> {
    validate_finish_report(report)?;
    write_report_line(writer, report)
}

pub(crate) fn validate_step_report(
    report: &MigrationStepReport,
) -> Result<(), MigrationReportError> {
    if report.state != MIGRATION_STEP_STATE {
        return Err(MigrationReportError::InvalidField("state"));
    }
    if report.step_count < MIN_STEP_COUNT {
        return Err(MigrationReportError::InvalidField("step_count"));
    }
    if report.step_number < MIN_STEP_NUMBER || report.step_number > report.step_count {
        return Err(MigrationReportError::InvalidField("step_number"));
    }
    Ok(())
}

fn validate_start_report(report: &MigrationStartReport) -> Result<(), MigrationReportError> {
    if report.state != MIGRATION_START_STATE {
        return Err(MigrationReportError::InvalidField("state"));
    }
    Ok(())
}

fn validate_finish_report(report: &MigrationFinishReport) -> Result<(), MigrationReportError> {
    if report.state != MIGRATION_FINISH_STATE {
        return Err(MigrationReportError::InvalidField("state"));
    }
    Ok(())
}

fn read_report_line<R: BufRead>(mut reader: R) -> Result<String, MigrationReportError> {
    let line = read_bounded_line(&mut reader, MAX_MIGRATION_REPORT_BYTES).map_err(line_error)?;
    if line.is_empty() {
        return Err(MigrationReportError::Malformed);
    }
    let text = std::str::from_utf8(&line).map_err(|_| MigrationReportError::InvalidUtf8)?;
    Ok(text.trim_end_matches(['\n', '\r']).to_string())
}

fn write_report_line<W: Write, T: Serialize>(
    mut writer: W,
    report: &T,
) -> Result<(), MigrationReportError> {
    let line = serde_json::to_string(report).map_err(|_| MigrationReportError::EncodeFailed)?;
    writer
        .write_all(line.as_bytes())
        .map_err(|_| MigrationReportError::WriteFailed)?;
    writer
        .write_all(b"\n")
        .map_err(|_| MigrationReportError::WriteFailed)?;
    writer
        .flush()
        .map_err(|_| MigrationReportError::WriteFailed)?;
    Ok(())
}

fn line_error(error: LineReadError) -> MigrationReportError {
    match error {
        LineReadError::TooLarge => MigrationReportError::TooLarge,
        LineReadError::ReadFailed => MigrationReportError::ReadFailed,
    }
}
