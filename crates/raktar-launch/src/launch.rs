use std::fmt;
use std::io::{BufRead, Write};
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::line::{LineReadError, MAX_LINE_BYTES, read_bounded_line};
use crate::token::is_valid_token_shape;

pub const MAX_LAUNCH_MESSAGE_BYTES: usize = MAX_LINE_BYTES;
pub const MIN_STARTUP_SECRET_LENGTH: usize = 32;
const MAX_HOME_PATH_LENGTH: usize = 4096;
const MAX_SECRET_LENGTH: usize = 1024;
const LOCALHOST_BIND_NAME: &str = "localhost";

#[derive(Clone, PartialEq, Eq)]
pub struct LaunchMessage {
    pub home_path: PathBuf,
    pub bind_host: IpAddr,
    pub port: u16,
    pub startup_secret: String,
    pub startup_token: String,
}

impl fmt::Debug for LaunchMessage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LaunchMessage")
            .field("home_path", &self.home_path)
            .field("bind_host", &self.bind_host)
            .field("port", &self.port)
            .field("startup_secret", &"<redacted>")
            .field("startup_token", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchInput {
    Message(LaunchMessage),
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchError {
    TooLarge,
    InvalidUtf8,
    Malformed,
    InvalidField(&'static str),
    NonLoopbackBindHost,
    StartupSecretTooShort,
    ReadFailed,
    EncodeFailed,
    WriteFailed,
}

impl LaunchError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::TooLarge => "launch-message-too-large",
            Self::ReadFailed => "launch-read-failed",
            Self::WriteFailed => "launch-write-failed",
            Self::NonLoopbackBindHost => "non-loopback-bind-host",
            Self::StartupSecretTooShort => "startup-secret-too-short",
            Self::EncodeFailed => "launch-encode-failed",
            Self::InvalidUtf8 | Self::Malformed | Self::InvalidField(_) => {
                "malformed-launch-message"
            }
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::TooLarge => "local launch message is too large",
            Self::InvalidUtf8 => "local launch message is not valid UTF-8",
            Self::Malformed => "local launch message is malformed",
            Self::InvalidField("home_path") => "local launch message field home_path is invalid",
            Self::InvalidField("bind_host") => "local launch message field bind_host is invalid",
            Self::InvalidField("port") => "local launch message field port is invalid",
            Self::InvalidField("startup_secret") => {
                "local launch message field startup_secret is invalid"
            }
            Self::InvalidField("startup_token") => {
                "local launch message field startup_token is invalid"
            }
            Self::InvalidField(_) => "local launch message has an invalid field",
            Self::NonLoopbackBindHost => {
                "local launch message bind_host must be a loopback address"
            }
            Self::StartupSecretTooShort => "local launch message startup_secret is too short",
            Self::ReadFailed => "local launch stream read failed",
            Self::EncodeFailed => "local launch message could not be encoded",
            Self::WriteFailed => "local launch stream write failed",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchFields {
    home_path: String,
    bind_host: String,
    port: u16,
    startup_secret: String,
    startup_token: String,
}

impl LaunchFields {
    fn from_message(message: &LaunchMessage) -> Result<Self, LaunchError> {
        let home_path = message
            .home_path
            .to_str()
            .ok_or(LaunchError::InvalidField("home_path"))?
            .to_string();
        Ok(Self {
            home_path,
            bind_host: message.bind_host.to_string(),
            port: message.port,
            startup_secret: message.startup_secret.clone(),
            startup_token: message.startup_token.clone(),
        })
    }
}

/// Read one local launch line from a private stream.
pub fn read_launch_message<R: BufRead>(mut reader: R) -> Result<LaunchInput, LaunchError> {
    let line =
        read_bounded_line(&mut reader, MAX_LAUNCH_MESSAGE_BYTES).map_err(launch_line_error)?;
    if line.is_empty() {
        return Ok(LaunchInput::Missing);
    }
    let text = std::str::from_utf8(&line).map_err(|_| LaunchError::InvalidUtf8)?;
    let text = text.trim_end_matches(['\n', '\r']);
    let fields: LaunchFields = serde_json::from_str(text).map_err(|_| LaunchError::Malformed)?;
    validate_fields(&fields).map(LaunchInput::Message)
}

/// Write one local launch line to a private stream.
pub fn write_launch_message<W: Write>(
    mut writer: W,
    message: &LaunchMessage,
) -> Result<(), LaunchError> {
    let fields = LaunchFields::from_message(message)?;
    validate_fields(&fields)?;
    let line = serde_json::to_string(&fields).map_err(|_| LaunchError::EncodeFailed)?;
    writer
        .write_all(line.as_bytes())
        .map_err(|_| LaunchError::WriteFailed)?;
    writer
        .write_all(b"\n")
        .map_err(|_| LaunchError::WriteFailed)?;
    writer.flush().map_err(|_| LaunchError::WriteFailed)?;
    Ok(())
}

/// Check the startup secret rules.
pub fn validate_startup_secret(text: &str) -> Result<(), LaunchError> {
    validate_secret(text)
}

fn launch_line_error(error: LineReadError) -> LaunchError {
    match error {
        LineReadError::TooLarge => LaunchError::TooLarge,
        LineReadError::ReadFailed => LaunchError::ReadFailed,
    }
}

fn validate_fields(fields: &LaunchFields) -> Result<LaunchMessage, LaunchError> {
    if !is_valid_home_path(&fields.home_path) {
        return Err(LaunchError::InvalidField("home_path"));
    }
    let bind_host = parse_bind_host(&fields.bind_host)?;
    if fields.port == 0 {
        return Err(LaunchError::InvalidField("port"));
    }
    validate_secret(&fields.startup_secret)?;
    if !is_valid_token_shape(&fields.startup_token) {
        return Err(LaunchError::InvalidField("startup_token"));
    }
    Ok(LaunchMessage {
        home_path: PathBuf::from(&fields.home_path),
        bind_host,
        port: fields.port,
        startup_secret: fields.startup_secret.clone(),
        startup_token: fields.startup_token.clone(),
    })
}

fn parse_bind_host(text: &str) -> Result<IpAddr, LaunchError> {
    if text == LOCALHOST_BIND_NAME {
        return Ok(IpAddr::V4(Ipv4Addr::LOCALHOST));
    }
    let address: IpAddr = text
        .parse()
        .map_err(|_| LaunchError::InvalidField("bind_host"))?;
    if !address.is_loopback() {
        return Err(LaunchError::NonLoopbackBindHost);
    }
    Ok(address)
}

fn is_valid_home_path(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= MAX_HOME_PATH_LENGTH && !text.contains('\0')
}

fn validate_secret(text: &str) -> Result<(), LaunchError> {
    if text.chars().count() < MIN_STARTUP_SECRET_LENGTH {
        return Err(LaunchError::StartupSecretTooShort);
    }
    if text.len() > MAX_SECRET_LENGTH || text.chars().any(char::is_control) {
        return Err(LaunchError::InvalidField("startup_secret"));
    }
    Ok(())
}
