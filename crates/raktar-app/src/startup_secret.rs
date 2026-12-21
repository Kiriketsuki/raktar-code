use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use raktar_launch::{
    MIN_STARTUP_SECRET_LENGTH, STARTUP_WINDOW_SECONDS, TokenError, derive_startup_token,
    validate_startup_secret,
};

const RANDOM_BYTES: usize = 32;
const HEX_RADIX: u32 = 16;
const HEX_DIGITS_PER_BYTE: usize = 2;
const HEX_HIGH_SHIFT: u8 = 4;
const HEX_LOW_MASK: u8 = 0x0f;

/// Error from making or checking the startup secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretError {
    RandomSourceFailed,
    InvalidShape,
}

impl SecretError {
    pub fn tag(self) -> &'static str {
        match self {
            Self::RandomSourceFailed => "secret-random-failed",
            Self::InvalidShape => "secret-invalid",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::RandomSourceFailed => "could not read OS random bytes for the startup secret",
            Self::InvalidShape => "the startup secret does not match the launch rules",
        }
    }
}

/// Error from reading the clock for the startup window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockError {
    BeforeEpoch,
}

impl ClockError {
    pub fn tag(self) -> &'static str {
        match self {
            Self::BeforeEpoch => "clock-before-epoch",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::BeforeEpoch => "the system clock is before the Unix epoch",
        }
    }
}

/// The random secret for one app run. It lives only in memory.
#[derive(Clone, PartialEq, Eq)]
pub struct StartupSecret(String);

impl StartupSecret {
    pub fn generate() -> Result<Self, SecretError> {
        let mut bytes = [0_u8; RANDOM_BYTES];
        getrandom::fill(&mut bytes).map_err(|_| SecretError::RandomSourceFailed)?;
        Self::from_bytes(&bytes)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn startup_token(&self, window_number: u64) -> Result<String, TokenError> {
        derive_startup_token(self.as_str(), window_number)
    }

    fn from_bytes(bytes: &[u8]) -> Result<Self, SecretError> {
        let text = encode_hex(bytes)?;
        validate_startup_secret(&text).map_err(|_| SecretError::InvalidShape)?;
        Ok(Self(text))
    }
}

impl fmt::Debug for StartupSecret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StartupSecret")
            .field("secret", &"<redacted>")
            .finish()
    }
}

/// Check the startup secret boundary rules from the launch protocol.
pub fn is_valid_secret_shape(text: &str) -> bool {
    validate_startup_secret(text).is_ok() && text.chars().count() >= MIN_STARTUP_SECRET_LENGTH
}

/// Read the current twelve-hour startup window number.
pub fn current_window_number(clock: SystemTime) -> Result<u64, ClockError> {
    let elapsed = clock
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ClockError::BeforeEpoch)?;
    Ok(elapsed.as_secs() / STARTUP_WINDOW_SECONDS)
}

fn encode_hex(bytes: &[u8]) -> Result<String, SecretError> {
    let mut text = String::with_capacity(bytes.len() * HEX_DIGITS_PER_BYTE);
    for byte in bytes {
        for nibble in [byte >> HEX_HIGH_SHIFT, byte & HEX_LOW_MASK] {
            let digit =
                char::from_digit(u32::from(nibble), HEX_RADIX).ok_or(SecretError::InvalidShape)?;
            text.push(digit);
        }
    }
    Ok(text)
}
