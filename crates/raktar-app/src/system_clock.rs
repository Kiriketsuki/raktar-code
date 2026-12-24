//! Read the operating system clock preference. Spec 15 B19, B220 and A8.

use gpui::{App, Global};
use jiff::Timestamp;

use crate::local_time::{ClockStyle, PresentTime, resolve_style};
use crate::preferences::ClockFormat;

/// Optional fixed wall clock for deterministic window tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppClock(pub PresentTime);

impl Global for AppClock {}

pub fn current_present_time(cx: &App) -> Option<PresentTime> {
    cx.try_global::<AppClock>()
        .map(|clock| clock.0)
        .or_else(PresentTime::now)
}

pub fn current_timestamp(cx: &App) -> Timestamp {
    cx.try_global::<AppClock>()
        .and_then(|clock| Timestamp::from_second(clock.0.unix_seconds()).ok())
        .unwrap_or_else(Timestamp::now)
}

pub const SHORT_TIME_KEY: &str = "Control Panel\\International";
pub const SHORT_TIME_VALUE: &str = "sShortTime";
pub const CLOCK_FORMAT_UNAVAILABLE_TAG: &str = "clock-format-unavailable";
pub const CLOCK_FORMAT_LOG_EVENT: &str = "clock-format-read-failed";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClockPatternRead {
    Pattern(String),
    Unavailable,
}

/// System short time pattern and the one log rule of each app start.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SystemClockFormat {
    short_time: Option<String>,
    logged_issue: bool,
}

impl Global for SystemClockFormat {}

impl SystemClockFormat {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn load() -> Self {
        let mut state = Self::new();
        state.refresh();
        state
    }

    pub fn refresh(&mut self) {
        let _ = self.refresh_with(read_short_time_format);
    }

    pub fn refresh_with<R: FnOnce() -> ClockPatternRead>(&mut self, read: R) -> Option<String> {
        self.apply(read())
    }

    pub fn apply(&mut self, read: ClockPatternRead) -> Option<String> {
        match read {
            ClockPatternRead::Pattern(pattern) => {
                self.short_time = Some(pattern);
                None
            }
            ClockPatternRead::Unavailable => {
                self.short_time = None;
                self.issue_line()
            }
        }
    }

    pub fn style(&self, format: ClockFormat) -> ClockStyle {
        resolve_style(format, self.short_time.as_deref())
    }

    pub fn short_time(&self) -> Option<&str> {
        self.short_time.as_deref()
    }

    fn issue_line(&mut self) -> Option<String> {
        if self.logged_issue {
            return None;
        }
        self.logged_issue = true;
        crate::app_log_writer::log_event(
            CLOCK_FORMAT_LOG_EVENT,
            &[("tag", CLOCK_FORMAT_UNAVAILABLE_TAG)],
        );
        Some(clock_format_log_line(CLOCK_FORMAT_UNAVAILABLE_TAG))
    }
}

pub fn clock_format_log_line(tag: &str) -> String {
    let event = CLOCK_FORMAT_LOG_EVENT;
    format!("{event} tag={tag}")
}

#[cfg(target_os = "windows")]
fn read_short_time_format() -> ClockPatternRead {
    let Ok(key) = windows_registry::CURRENT_USER.open(SHORT_TIME_KEY) else {
        return ClockPatternRead::Unavailable;
    };
    match key.get_string(SHORT_TIME_VALUE) {
        Ok(value) if !value.trim().is_empty() => ClockPatternRead::Pattern(value),
        Ok(_) | Err(_) => ClockPatternRead::Unavailable,
    }
}

#[cfg(not(target_os = "windows"))]
fn read_short_time_format() -> ClockPatternRead {
    // macOS and Linux show 24 hours for the system default until issue #425.
    ClockPatternRead::Pattern("HH:mm".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b19_a8_missing_registry_value_falls_back_to_24_hours_once_per_start() {
        let mut state = SystemClockFormat::new();
        let first = state.apply(ClockPatternRead::Unavailable);
        assert_eq!(
            first.as_deref(),
            Some("clock-format-read-failed tag=clock-format-unavailable")
        );
        assert_eq!(
            state.style(ClockFormat::SystemDefault),
            ClockStyle::TwentyFourHour
        );
        assert!(state.apply(ClockPatternRead::Unavailable).is_none());
        let _ = state.apply(ClockPatternRead::Pattern("HH:mm".to_string()));
        assert!(state.apply(ClockPatternRead::Unavailable).is_none());
    }

    #[test]
    fn b19_a8_short_time_pattern_comes_from_the_registry_read() {
        let mut state = SystemClockFormat::new();
        let log = state.apply(ClockPatternRead::Pattern("h:mm tt".to_string()));
        assert!(log.is_none());
        assert_eq!(state.short_time(), Some("h:mm tt"));
        assert_eq!(
            state.style(ClockFormat::SystemDefault),
            ClockStyle::TwelveHour
        );
    }

    #[test]
    fn b19_a8_log_line_holds_the_tag_and_no_personal_data() {
        let line = clock_format_log_line(CLOCK_FORMAT_UNAVAILABLE_TAG);
        assert_eq!(
            line,
            "clock-format-read-failed tag=clock-format-unavailable"
        );
        assert!(!line.contains("\\\\"));
        assert!(!line.contains('/'));
    }
}
