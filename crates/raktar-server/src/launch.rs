use std::fmt;
use std::io::BufRead;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

use serde::Deserialize;

pub const MAX_LAUNCH_MESSAGE_BYTES: usize = 8 * 1024;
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
}

impl LaunchError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::TooLarge => "launch-message-too-large",
            Self::ReadFailed => "launch-read-failed",
            Self::NonLoopbackBindHost => "non-loopback-bind-host",
            Self::StartupSecretTooShort => "startup-secret-too-short",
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
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchFields {
    home_path: String,
    bind_host: String,
    port: u16,
    startup_secret: String,
    startup_token: String,
}

/// Read one local launch line from a private stream.
pub fn read_launch_message<R: BufRead>(mut reader: R) -> Result<LaunchInput, LaunchError> {
    let line = read_bounded_line(&mut reader)?;
    if line.is_empty() {
        return Ok(LaunchInput::Missing);
    }
    let text = std::str::from_utf8(&line).map_err(|_| LaunchError::InvalidUtf8)?;
    let text = text.trim_end_matches(['\n', '\r']);
    let fields: LaunchFields = serde_json::from_str(text).map_err(|_| LaunchError::Malformed)?;
    validate_fields(fields).map(LaunchInput::Message)
}

fn read_bounded_line<R: BufRead>(reader: &mut R) -> Result<Vec<u8>, LaunchError> {
    let mut line = Vec::new();
    loop {
        let available = reader.fill_buf().map_err(|_| LaunchError::ReadFailed)?;
        if available.is_empty() {
            break;
        }
        if let Some(newline) = available.iter().position(|byte| *byte == b'\n') {
            let take = newline + 1;
            if line.len().saturating_add(take) > MAX_LAUNCH_MESSAGE_BYTES {
                return Err(LaunchError::TooLarge);
            }
            let piece = available
                .get(..take)
                .ok_or(LaunchError::Malformed)?
                .to_vec();
            reader.consume(take);
            line.extend_from_slice(&piece);
            break;
        }
        let take = available.len();
        if line.len().saturating_add(take) > MAX_LAUNCH_MESSAGE_BYTES {
            return Err(LaunchError::TooLarge);
        }
        let piece = available.to_vec();
        reader.consume(take);
        line.extend_from_slice(&piece);
    }
    Ok(line)
}

fn validate_fields(fields: LaunchFields) -> Result<LaunchMessage, LaunchError> {
    if !is_valid_home_path(&fields.home_path) {
        return Err(LaunchError::InvalidField("home_path"));
    }
    let bind_host = parse_bind_host(&fields.bind_host)?;
    if fields.port == 0 {
        return Err(LaunchError::InvalidField("port"));
    }
    validate_secret(&fields.startup_secret)?;
    if !crate::token::is_valid_token_shape(&fields.startup_token) {
        return Err(LaunchError::InvalidField("startup_token"));
    }
    Ok(LaunchMessage {
        home_path: PathBuf::from(fields.home_path),
        bind_host,
        port: fields.port,
        startup_secret: fields.startup_secret,
        startup_token: fields.startup_token,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Read};

    const SECRET: &str = "launch-test-secret-0123456789abcdef";
    const TOKEN: &str = "2fcb892719894cb7d30cc29c27b8a8e164f76cc9dca377d275b468ae63f5a158";

    fn valid_line() -> String {
        format!(
            "{{\"home_path\":\"C:/state\",\"bind_host\":\"127.0.0.1\",\"port\":48211,\"startup_secret\":\"{SECRET}\",\"startup_token\":\"{TOKEN}\"}}\n"
        )
    }

    fn parse(text: &str) -> Result<LaunchInput, LaunchError> {
        read_launch_message(io::Cursor::new(text.as_bytes()))
    }

    #[test]
    fn launch_parses_valid_message_and_redacts_debug() {
        let input = parse(&valid_line()).expect("parse");
        let LaunchInput::Message(message) = input else {
            panic!("expected message");
        };
        assert_eq!(message.home_path, PathBuf::from("C:/state"));
        assert_eq!(message.port, 48211);
        assert_eq!(message.startup_secret, SECRET);
        assert_eq!(message.startup_token, TOKEN);
        let debug = format!("{message:?}");
        assert!(!debug.contains(SECRET));
        assert!(!debug.contains(TOKEN));
    }

    #[test]
    fn launch_missing_and_empty_stream_are_distinct() {
        assert_eq!(parse("").expect("missing"), LaunchInput::Missing);
        assert_eq!(parse("\n"), Err(LaunchError::Malformed));
    }

    #[test]
    fn launch_rejects_each_invalid_field() {
        let cases = [
            (
                valid_line().replace("C:/state", ""),
                LaunchError::InvalidField("home_path"),
            ),
            (
                valid_line().replace("127.0.0.1", "bad host"),
                LaunchError::InvalidField("bind_host"),
            ),
            (
                valid_line().replace("48211", "0"),
                LaunchError::InvalidField("port"),
            ),
            (
                valid_line().replace(SECRET, ""),
                LaunchError::StartupSecretTooShort,
            ),
            (
                valid_line().replace(SECRET, &"s".repeat(MIN_STARTUP_SECRET_LENGTH - 1)),
                LaunchError::StartupSecretTooShort,
            ),
            (
                valid_line().replace(TOKEN, "short"),
                LaunchError::InvalidField("startup_token"),
            ),
            (
                valid_line().replace("\"port\":48211,", ""),
                LaunchError::Malformed,
            ),
            (
                valid_line().replace("}", ",\"extra\":1}"),
                LaunchError::Malformed,
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(parse(&text), Err(expected), "{text}");
        }
    }

    #[test]
    fn a20_launch_accepts_only_loopback_bind_hosts() {
        let cases = [
            ("127.0.0.1", "127.0.0.1"),
            ("127.0.0.2", "127.0.0.2"),
            ("::1", "::1"),
            ("localhost", "127.0.0.1"),
        ];
        for (host, expected) in cases {
            let text = valid_line().replace("127.0.0.1", host);
            let input = parse(&text).expect("loopback host");
            let LaunchInput::Message(message) = input else {
                panic!("expected message");
            };
            assert_eq!(message.bind_host.to_string(), expected);
        }
        for host in ["0.0.0.0", "192.168.1.10", "::"] {
            let text = valid_line().replace("127.0.0.1", host);
            assert_eq!(
                parse(&text),
                Err(LaunchError::NonLoopbackBindHost),
                "{host}"
            );
        }
    }

    #[test]
    fn launch_accepts_secret_at_named_minimum_length() {
        let secret = "s".repeat(MIN_STARTUP_SECRET_LENGTH);
        let text = valid_line().replace(SECRET, &secret);
        let input = parse(&text).expect("minimum secret");
        let LaunchInput::Message(message) = input else {
            panic!("expected message");
        };
        assert_eq!(message.startup_secret, secret);
    }

    #[test]
    fn launch_enforces_size_limit() {
        let text = format!("{}\n", "x".repeat(MAX_LAUNCH_MESSAGE_BYTES));
        assert_eq!(parse(&text), Err(LaunchError::TooLarge));
        let long_without_newline = "x".repeat(MAX_LAUNCH_MESSAGE_BYTES + 1);
        assert_eq!(parse(&long_without_newline), Err(LaunchError::TooLarge));
    }

    #[test]
    fn launch_reports_read_failure() {
        struct FailingReader;
        impl Read for FailingReader {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("read failed"))
            }
        }
        let result = read_launch_message(io::BufReader::new(FailingReader));
        assert_eq!(result, Err(LaunchError::ReadFailed));
    }
}
