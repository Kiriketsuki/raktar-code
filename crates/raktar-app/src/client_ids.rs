//! App chosen ids for commands, messages and new threads. Spec 14 B167 and spec 02 B189.

use std::fmt;

pub const ID_RANDOM_BYTES: usize = 16;
pub const MAX_CLIENT_ID_CHARS: usize = 256;
const HEX_DIGITS_PER_BYTE: usize = 2;
const HEX_RADIX: u32 = 16;
const HEX_HIGH_SHIFT: u8 = 4;
const HEX_LOW_MASK: u8 = 0x0f;
const MESSAGE_ID_PREFIX: &str = "message-";
const THREAD_ID_PREFIX: &str = "thread-";
const PROJECT_ID_PREFIX: &str = "project-";
const COMMAND_ID_PREFIX: &str = "command-";
const DRAFT_ID_PREFIX: &str = "draft-";

/// Error from making one app chosen id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdError {
    RandomSourceFailed,
    TooLong,
}

impl IdError {
    pub fn tag(self) -> &'static str {
        match self {
            Self::RandomSourceFailed => "id-random-failed",
            Self::TooLong => "id-too-long",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::RandomSourceFailed => "could not read OS random bytes for a new id",
            Self::TooLong => "the new id exceeds the client id limit",
        }
    }
}

impl fmt::Display for IdError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.tag(), self.message())
    }
}

impl std::error::Error for IdError {}

/// The OS random source for app chosen ids. Tests can supply another source.
pub fn random_id_source() -> Result<String, IdError> {
    let mut bytes = [0_u8; ID_RANDOM_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| IdError::RandomSourceFailed)?;
    encode_hex(&bytes)
}

pub fn new_message_id(source: impl FnMut() -> Result<String, IdError>) -> Result<String, IdError> {
    build_id(MESSAGE_ID_PREFIX, source)
}

pub fn new_thread_id(source: impl FnMut() -> Result<String, IdError>) -> Result<String, IdError> {
    build_id(THREAD_ID_PREFIX, source)
}

pub fn new_project_id(source: impl FnMut() -> Result<String, IdError>) -> Result<String, IdError> {
    build_id(PROJECT_ID_PREFIX, source)
}

pub fn new_command_id(source: impl FnMut() -> Result<String, IdError>) -> Result<String, IdError> {
    build_id(COMMAND_ID_PREFIX, source)
}

pub fn new_draft_id(source: impl FnMut() -> Result<String, IdError>) -> Result<String, IdError> {
    build_id(DRAFT_ID_PREFIX, source)
}

fn build_id(
    prefix: &str,
    mut source: impl FnMut() -> Result<String, IdError>,
) -> Result<String, IdError> {
    let id = format!("{prefix}{}", source()?);
    if id.encode_utf16().count() > MAX_CLIENT_ID_CHARS {
        return Err(IdError::TooLong);
    }
    Ok(id)
}

fn encode_hex(bytes: &[u8]) -> Result<String, IdError> {
    let mut text = String::with_capacity(bytes.len() * HEX_DIGITS_PER_BYTE);
    for byte in bytes {
        for nibble in [byte >> HEX_HIGH_SHIFT, byte & HEX_LOW_MASK] {
            let digit = char::from_digit(u32::from(nibble), HEX_RADIX)
                .ok_or(IdError::RandomSourceFailed)?;
            text.push(digit);
        }
    }
    Ok(text)
}
