use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const SECONDS_PER_MINUTE: u64 = 60;
const SECONDS_PER_HOUR: u64 = 3_600;
const SECONDS_PER_DAY: u64 = 86_400;
const EPOCH_OFFSET_DAYS: i64 = 719_468;
const ERA_DAYS: i64 = 146_097;
const ERA_YEARS: i64 = 400;
const DAYS_PER_YEAR: i64 = 365;
const FOUR_YEAR_TERM_DAYS: i64 = 1_460;
const CENTURY_TERM_DAYS: i64 = 36_524;
const ERA_TERM_DAYS: i64 = 146_096;
const LEAP_DIVISOR: i64 = 4;
const CENTURY_DIVISOR: i64 = 100;
const MONTH_SHIFT_FACTOR: i64 = 5;
const MONTH_SHIFT_OFFSET: i64 = 2;
const MONTH_STEP_DIVISOR: i64 = 153;
const MARCH_SHIFT: i64 = 3;
const LAST_SHIFTED_MONTH: i64 = 9;
const MARCH_BOUNDARY: i64 = 10;
const FIRST_TWO_MONTHS: i64 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerTime {
    pub unix_seconds: i64,
    pub unix_millis: i64,
    pub timestamp: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockError;

impl ClockError {
    pub fn tag(&self) -> &'static str {
        "clock-error"
    }

    pub fn message(&self) -> &'static str {
        "system time is before the unix epoch or out of range"
    }
}

pub fn now() -> Result<ServerTime, ClockError> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ClockError)?;
    let seconds = elapsed.as_secs();
    let unix_seconds = i64::try_from(seconds).map_err(|_| ClockError)?;
    let unix_millis = i64::try_from(elapsed.as_millis()).map_err(|_| ClockError)?;
    Ok(ServerTime {
        unix_seconds,
        unix_millis,
        timestamp: format_utc(seconds)?,
    })
}

pub(crate) fn format_unix_seconds(seconds: i64) -> Result<String, ClockError> {
    let seconds = u64::try_from(seconds).map_err(|_| ClockError)?;
    format_utc(seconds)
}

static MONOTONIC_ORIGIN: OnceLock<Instant> = OnceLock::new();

pub fn monotonic_now_ms() -> u64 {
    let origin = *MONOTONIC_ORIGIN.get_or_init(Instant::now);
    let millis = Instant::now().saturating_duration_since(origin).as_millis();
    u64::try_from(millis).unwrap_or(u64::MAX)
}

pub trait Clock: Send + Sync {
    fn now(&self) -> Result<ServerTime, ClockError>;

    /// Monotonic time in milliseconds that never goes back.
    fn monotonic_ms(&self) -> u64 {
        monotonic_now_ms()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        now()
    }
}

fn format_utc(seconds: u64) -> Result<String, ClockError> {
    i64::try_from(seconds).map_err(|_| ClockError)?;
    let days_u64 = seconds / SECONDS_PER_DAY;
    let days = i64::try_from(days_u64).map_err(|_| ClockError)?;
    let seconds_of_day = seconds % SECONDS_PER_DAY;
    let hour = seconds_of_day / SECONDS_PER_HOUR;
    let minute = (seconds_of_day % SECONDS_PER_HOUR) / SECONDS_PER_MINUTE;
    let second = seconds_of_day % SECONDS_PER_MINUTE;
    let (year, month, day) = civil_from_days(days);
    Ok(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
    ))
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + EPOCH_OFFSET_DAYS;
    let era = shifted.div_euclid(ERA_DAYS);
    let day_of_era = shifted - era * ERA_DAYS;
    let year_of_era = (day_of_era - day_of_era / FOUR_YEAR_TERM_DAYS
        + day_of_era / CENTURY_TERM_DAYS
        - day_of_era / ERA_TERM_DAYS)
        / DAYS_PER_YEAR;
    let year_base = year_of_era + era * ERA_YEARS;
    let day_of_year = day_of_era
        - (DAYS_PER_YEAR * year_of_era + year_of_era / LEAP_DIVISOR
            - year_of_era / CENTURY_DIVISOR);
    let month_index = (MONTH_SHIFT_FACTOR * day_of_year + MONTH_SHIFT_OFFSET) / MONTH_STEP_DIVISOR;
    let day = day_of_year
        - (MONTH_STEP_DIVISOR * month_index + MONTH_SHIFT_OFFSET) / MONTH_SHIFT_FACTOR
        + 1;
    let month = if month_index < MARCH_BOUNDARY {
        month_index + MARCH_SHIFT
    } else {
        month_index - LAST_SHIFTED_MONTH
    };
    let year = if month <= FIRST_TWO_MONTHS {
        year_base + 1
    } else {
        year_base
    };
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::{Clock, ClockError, SystemClock, format_utc};

    #[test]
    fn system_clock_monotonic_ms_never_decreases() {
        let clock = SystemClock;
        let first = clock.monotonic_ms();
        let second = clock.monotonic_ms();
        assert!(second >= first);
    }

    #[test]
    fn format_utc_matches_known_timestamps() {
        let cases = [
            (0, "1970-01-01T00:00:00Z"),
            (86_400, "1970-01-02T00:00:00Z"),
            (1_000_000_000, "2001-09-09T01:46:40Z"),
        ];
        for (seconds, expected) in cases {
            assert_eq!(format_utc(seconds).expect("timestamp"), expected);
        }
    }

    #[test]
    fn format_utc_handles_leap_days_century_and_year_boundary() {
        let cases = [
            (951_782_400, "2000-02-29T00:00:00Z"),
            (4_107_542_399, "2100-02-28T23:59:59Z"),
            (4_107_542_400, "2100-03-01T00:00:00Z"),
            (1_798_761_599, "2026-12-31T23:59:59Z"),
            (1_798_761_600, "2027-01-01T00:00:00Z"),
        ];
        for (seconds, expected) in cases {
            assert_eq!(format_utc(seconds).expect("timestamp"), expected);
        }
        assert_eq!(format_utc(u64::MAX), Err(ClockError));
    }
}
