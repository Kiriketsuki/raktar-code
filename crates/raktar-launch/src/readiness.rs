use std::io::{BufRead, Write};

use serde::{Deserialize, Serialize};

use crate::line::{LineReadError, MAX_LINE_BYTES, read_bounded_line};

pub const MAX_READINESS_REPORT_BYTES: usize = MAX_LINE_BYTES;
pub const READY_STATE: &str = "ready";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadinessReport {
    pub protocol_version: u32,
    pub state: String,
    pub address: String,
}

impl ReadinessReport {
    pub fn ready(protocol_version: u32, address: impl Into<String>) -> Self {
        Self {
            protocol_version,
            state: READY_STATE.to_string(),
            address: address.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadinessError {
    TooLarge,
    InvalidUtf8,
    Malformed,
    InvalidField(&'static str),
    ReadFailed,
    EncodeFailed,
    WriteFailed,
}

impl ReadinessError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::TooLarge => "readiness-report-too-large",
            Self::ReadFailed => "readiness-read-failed",
            Self::EncodeFailed => "readiness-encode-failed",
            Self::WriteFailed => "readiness-write-failed",
            Self::InvalidUtf8 | Self::Malformed | Self::InvalidField(_) => {
                "malformed-readiness-report"
            }
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::TooLarge => "readiness report is too large",
            Self::InvalidUtf8 => "readiness report is not valid UTF-8",
            Self::Malformed => "readiness report is malformed",
            Self::InvalidField("protocol_version") => {
                "readiness report field protocol_version is invalid"
            }
            Self::InvalidField("state") => "readiness report field state is invalid",
            Self::InvalidField("address") => "readiness report field address is invalid",
            Self::InvalidField(_) => "readiness report has an invalid field",
            Self::ReadFailed => "readiness stream read failed",
            Self::EncodeFailed => "could not encode the readiness report",
            Self::WriteFailed => "could not write the readiness report",
        }
    }
}

/// Read one readiness report line from a private stream.
pub fn read_readiness_report<R: BufRead>(mut reader: R) -> Result<ReadinessReport, ReadinessError> {
    let line =
        read_bounded_line(&mut reader, MAX_READINESS_REPORT_BYTES).map_err(readiness_line_error)?;
    if line.is_empty() {
        return Err(ReadinessError::Malformed);
    }
    let text = std::str::from_utf8(&line).map_err(|_| ReadinessError::InvalidUtf8)?;
    let text = text.trim_end_matches(['\n', '\r']);
    let report: ReadinessReport =
        serde_json::from_str(text).map_err(|_| ReadinessError::Malformed)?;
    validate_report(&report)?;
    Ok(report)
}

/// Write one readiness report line to a private stream.
pub fn write_readiness_report<W: Write>(
    mut writer: W,
    report: &ReadinessReport,
) -> Result<(), ReadinessError> {
    validate_report(report)?;
    let line = serde_json::to_string(report).map_err(|_| ReadinessError::EncodeFailed)?;
    writer
        .write_all(line.as_bytes())
        .map_err(|_| ReadinessError::WriteFailed)?;
    writer
        .write_all(b"\n")
        .map_err(|_| ReadinessError::WriteFailed)?;
    writer.flush().map_err(|_| ReadinessError::WriteFailed)?;
    Ok(())
}

fn readiness_line_error(error: LineReadError) -> ReadinessError {
    match error {
        LineReadError::TooLarge => ReadinessError::TooLarge,
        LineReadError::ReadFailed => ReadinessError::ReadFailed,
    }
}

fn validate_report(report: &ReadinessReport) -> Result<(), ReadinessError> {
    if report.state != READY_STATE {
        return Err(ReadinessError::InvalidField("state"));
    }
    if report.address.is_empty() || report.address.chars().any(char::is_control) {
        return Err(ReadinessError::InvalidField("address"));
    }
    Ok(())
}
