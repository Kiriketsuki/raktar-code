//! RFC 3339 UTC timestamp text with a checked constructor.

use serde::{Deserialize, Deserializer, Serialize};

const DATE_TIME_LENGTH: usize = 19;
const SEPARATORS: [(usize, u8); 5] = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
const MIN_MONTH: u32 = 1;
const MAX_MONTH: u32 = 12;
const MIN_DAY: u32 = 1;
const MAX_DAY: u32 = 31;
const MIN_HOUR: u32 = 0;
const MAX_HOUR: u32 = 23;
const MIN_MINUTE: u32 = 0;
const MAX_MINUTE: u32 = 59;
const MIN_SECOND: u32 = 0;
const MAX_SECOND: u32 = 60;
const INVALID_TIMESTAMP: &str = "invalid RFC 3339 UTC timestamp";

/// RFC 3339 UTC timestamp with a trailing `Z`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Timestamp(String);

/// Error value for timestamp text with a bad form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimestampError;

impl Timestamp {
    /// Build a timestamp after checking its RFC 3339 UTC form.
    pub fn new(value: impl Into<String>) -> Result<Self, TimestampError> {
        let value = value.into();
        if is_valid_rfc3339_utc(&value) {
            Ok(Self(value))
        } else {
            Err(TimestampError)
        }
    }

    /// Borrow the timestamp text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::new(raw).map_err(|_| serde::de::Error::custom(INVALID_TIMESTAMP))
    }
}

fn is_valid_rfc3339_utc(text: &str) -> bool {
    let bytes = text.as_bytes();
    if !has_fixed_layout(bytes) {
        return false;
    }
    let Some(date_time) = text.get(..DATE_TIME_LENGTH) else {
        return false;
    };
    let Some(suffix) = bytes.get(DATE_TIME_LENGTH..) else {
        return false;
    };
    suffix_is_valid(suffix) && fields_are_in_range(date_time)
}

fn has_fixed_layout(bytes: &[u8]) -> bool {
    if bytes.len() < DATE_TIME_LENGTH {
        return false;
    }
    let separators_match = SEPARATORS
        .iter()
        .all(|(index, separator)| bytes.get(*index) == Some(separator));
    if !separators_match {
        return false;
    }
    bytes
        .iter()
        .take(DATE_TIME_LENGTH)
        .enumerate()
        .all(|(index, byte)| {
            SEPARATORS.iter().any(|(sep_index, _)| *sep_index == index) || byte.is_ascii_digit()
        })
}

fn suffix_is_valid(suffix: &[u8]) -> bool {
    if suffix == b"Z" {
        return true;
    }
    let Some(fraction) = suffix.strip_prefix(b".") else {
        return false;
    };
    let Some(digits) = fraction.strip_suffix(b"Z") else {
        return false;
    };
    !digits.is_empty() && digits.iter().all(|byte| byte.is_ascii_digit())
}

fn fields_are_in_range(date_time: &str) -> bool {
    let parts: Vec<&str> = date_time.split(['-', 'T', ':']).collect();
    let [year, month, day, hour, minute, second] = parts.as_slice() else {
        return false;
    };
    let (Ok(_), Ok(month), Ok(day), Ok(hour), Ok(minute), Ok(second)) = (
        year.parse::<u32>(),
        month.parse::<u32>(),
        day.parse::<u32>(),
        hour.parse::<u32>(),
        minute.parse::<u32>(),
        second.parse::<u32>(),
    ) else {
        return false;
    };
    (MIN_MONTH..=MAX_MONTH).contains(&month)
        && (MIN_DAY..=MAX_DAY).contains(&day)
        && (MIN_HOUR..=MAX_HOUR).contains(&hour)
        && (MIN_MINUTE..=MAX_MINUTE).contains(&minute)
        && (MIN_SECOND..=MAX_SECOND).contains(&second)
}
