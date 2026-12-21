use std::io::{BufRead, Write};

use serde::{Deserialize, Serialize};

use crate::line::{LineReadError, MAX_LINE_BYTES, read_bounded_line};

pub const MAX_STOP_REQUEST_BYTES: usize = MAX_LINE_BYTES;
const STOP_REQUEST_VALUE: &str = "stop";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopInput {
    Stop,
    EndOfFile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopError {
    TooLarge,
    InvalidUtf8,
    Malformed,
    InvalidField(&'static str),
    ReadFailed,
    EncodeFailed,
    WriteFailed,
}

impl StopError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::TooLarge => "stop-request-too-large",
            Self::ReadFailed => "stop-request-read-failed",
            Self::EncodeFailed => "stop-request-encode-failed",
            Self::WriteFailed => "stop-request-write-failed",
            Self::InvalidUtf8 | Self::Malformed | Self::InvalidField(_) => "malformed-stop-request",
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::TooLarge => "stop request is too large",
            Self::InvalidUtf8 => "stop request is not valid UTF-8",
            Self::Malformed => "stop request is malformed",
            Self::InvalidField("request") => "stop request field request is invalid",
            Self::InvalidField(_) => "stop request has an invalid field",
            Self::ReadFailed => "stop stream read failed",
            Self::EncodeFailed => "could not encode the stop request",
            Self::WriteFailed => "could not write the stop request",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StopFields {
    request: String,
}

/// Read one stop request line from the private launch stream.
pub fn read_stop_request<R: BufRead>(mut reader: R) -> Result<StopInput, StopError> {
    let line = read_bounded_line(&mut reader, MAX_STOP_REQUEST_BYTES).map_err(line_error)?;
    if line.is_empty() {
        return Ok(StopInput::EndOfFile);
    }
    let text = std::str::from_utf8(&line).map_err(|_| StopError::InvalidUtf8)?;
    let text = text.trim_end_matches(['\n', '\r']);
    let fields: StopFields = serde_json::from_str(text).map_err(|_| StopError::Malformed)?;
    if fields.request != STOP_REQUEST_VALUE {
        return Err(StopError::InvalidField("request"));
    }
    Ok(StopInput::Stop)
}

/// Write one stop request line to the private launch stream.
pub fn write_stop_request<W: Write>(mut writer: W) -> Result<(), StopError> {
    let fields = StopFields {
        request: STOP_REQUEST_VALUE.to_string(),
    };
    let line = serde_json::to_string(&fields).map_err(|_| StopError::EncodeFailed)?;
    writer
        .write_all(line.as_bytes())
        .map_err(|_| StopError::WriteFailed)?;
    writer
        .write_all(b"\n")
        .map_err(|_| StopError::WriteFailed)?;
    writer.flush().map_err(|_| StopError::WriteFailed)?;
    Ok(())
}

fn line_error(error: LineReadError) -> StopError {
    match error {
        LineReadError::TooLarge => StopError::TooLarge,
        LineReadError::ReadFailed => StopError::ReadFailed,
    }
}
