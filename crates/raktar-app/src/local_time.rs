//! Local time formatting for timeline rows of spec 15 B17, B19, B220 and A69.

use std::time::{SystemTime, UNIX_EPOCH};

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::preferences::ClockFormat;
use crate::texts::{TIMELINE_TODAY, TIMELINE_YESTERDAY, timeline_time_hint};

/// How the shown time writes its hour. Spec 15 B17 to B19.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockStyle {
    TwelveHour,
    TwentyFourHour,
}

/// One clock value for the present time. The tests pass a fixed value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresentTime(i64);

impl PresentTime {
    pub const fn from_unix_seconds(seconds: i64) -> Self {
        Self(seconds)
    }

    pub const fn unix_seconds(self) -> i64 {
        self.0
    }

    pub fn now() -> Option<Self> {
        let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        i64::try_from(elapsed.as_secs()).ok().map(Self)
    }
}

/// One local zone. The tests pass a fixed zone.
#[derive(Debug, Clone)]
pub struct LocalZone(TimeZone);

impl LocalZone {
    pub fn system() -> Self {
        Self(TimeZone::system())
    }

    pub fn named(name: &str) -> Option<Self> {
        TimeZone::get(name).ok().map(Self)
    }

    fn zone_value(&self) -> TimeZone {
        self.0.clone()
    }
}

/// Shown time text and its hint text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeDisplay {
    pub time: String,
    pub hint: String,
}

/// One conversion from a server timestamp to shown text.
pub type ServerTimeText = fn(&str, &LocalZone, PresentTime, ClockStyle) -> Option<TimeDisplay>;

/// One immutable time formatting setup for the frames of a screen.
#[derive(Debug, Clone)]
pub struct ClockConfig {
    pub zone: LocalZone,
    pub present: PresentTime,
    pub style: ClockStyle,
    pub time_text: ServerTimeText,
}

impl ClockConfig {
    pub fn display(&self, server_time: &str) -> Option<TimeDisplay> {
        (self.time_text)(server_time, &self.zone, self.present, self.style)
    }
}

/// Convert one server timestamp to local shown text.
pub fn format_server_time(
    value: &str,
    zone: &LocalZone,
    now: PresentTime,
    style: ClockStyle,
) -> Option<TimeDisplay> {
    let timestamp = value.parse::<Timestamp>().ok()?;
    let local = timestamp.to_zoned(zone.zone_value());
    let present = Timestamp::from_second(now.0)
        .ok()?
        .to_zoned(zone.zone_value());
    let clock = clock_text(local.time().hour(), local.time().minute(), style);
    let day = day_text(local.date(), present.date());
    Some(TimeDisplay {
        time: clock.clone(),
        hint: timeline_time_hint(&day, &clock),
    })
}

pub fn resolve_style(format: ClockFormat, short_time: Option<&str>) -> ClockStyle {
    match format {
        ClockFormat::TwelveHour => ClockStyle::TwelveHour,
        ClockFormat::TwentyFourHour => ClockStyle::TwentyFourHour,
        ClockFormat::SystemDefault => match short_time {
            Some(pattern) if !short_time_is_twenty_four_hour(pattern) => ClockStyle::TwelveHour,
            Some(_) | None => ClockStyle::TwentyFourHour,
        },
    }
}

/// Read the hour form from a Windows short time pattern. Spec 15 B19.
pub fn short_time_is_twenty_four_hour(pattern: &str) -> bool {
    let mut quote: Option<char> = None;
    for ch in pattern.chars() {
        match quote {
            Some(open) => {
                if ch == open {
                    quote = None;
                }
            }
            None => match ch {
                '\'' | '"' => quote = Some(ch),
                'H' => return true,
                'h' => return false,
                _ => {}
            },
        }
    }
    true
}

fn clock_text(hour: i8, minute: i8, style: ClockStyle) -> String {
    match style {
        ClockStyle::TwentyFourHour => format!("{hour:02}:{minute:02}"),
        ClockStyle::TwelveHour => {
            let suffix = if hour < 12 { "AM" } else { "PM" };
            let hour = hour % 12;
            let hour = if hour == 0 { 12 } else { hour };
            format!("{hour}:{minute:02} {suffix}")
        }
    }
}

fn day_text(date: Date, today: Date) -> String {
    if date == today {
        TIMELINE_TODAY.to_string()
    } else if today.yesterday().ok() == Some(date) {
        TIMELINE_YESTERDAY.to_string()
    } else {
        format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZONE: &str = "America/New_York";
    const NOW: i64 = 1_768_478_400; // 2026-01-15T12:00:00Z

    fn zone() -> LocalZone {
        LocalZone::named(ZONE).expect("fixed test zone")
    }

    #[test]
    fn b17_b19_b220_a69_clock_styles_follow_device_preference() {
        assert_eq!(
            resolve_style(ClockFormat::TwelveHour, Some("HH:mm")),
            ClockStyle::TwelveHour
        );
        assert_eq!(
            resolve_style(ClockFormat::TwentyFourHour, Some("h:mm tt")),
            ClockStyle::TwentyFourHour
        );
        assert_eq!(
            resolve_style(ClockFormat::SystemDefault, Some("HH:mm")),
            ClockStyle::TwentyFourHour
        );
        assert_eq!(
            resolve_style(ClockFormat::SystemDefault, Some("h:mm tt")),
            ClockStyle::TwelveHour
        );
        assert_eq!(
            resolve_style(ClockFormat::SystemDefault, None),
            ClockStyle::TwentyFourHour
        );
    }

    #[test]
    fn b19_short_time_pattern_reads_hour_form_outside_quotes() {
        assert!(!short_time_is_twenty_four_hour("h:mm tt"));
        assert!(short_time_is_twenty_four_hour("HH:mm"));
        assert!(short_time_is_twenty_four_hour("HH'h' mm"));
        assert!(!short_time_is_twenty_four_hour("hh 'H' mm"));
        assert!(short_time_is_twenty_four_hour(""));
    }

    #[test]
    fn b220_a69_noon_and_midnight_use_the_clock_format() {
        let zone = zone();
        // 2026-01-15T17:05:00Z is 2026-01-15 12:05 in New York.
        let noon = format_server_time(
            "2026-01-15T17:05:00Z",
            &zone,
            PresentTime::from_unix_seconds(NOW),
            ClockStyle::TwentyFourHour,
        )
        .expect("noon time");
        assert_eq!(noon.time, "12:05");
        assert_eq!(noon.hint, "Today at 12:05");
        let noon_twelve = format_server_time(
            "2026-01-15T17:05:00Z",
            &zone,
            PresentTime::from_unix_seconds(NOW),
            ClockStyle::TwelveHour,
        )
        .expect("noon twelve");
        assert_eq!(noon_twelve.time, "12:05 PM");
        let midnight = format_server_time(
            "2026-01-15T05:05:00Z",
            &zone,
            PresentTime::from_unix_seconds(NOW),
            ClockStyle::TwelveHour,
        )
        .expect("midnight time");
        assert_eq!(midnight.time, "12:05 AM");
        let midnight_24 = format_server_time(
            "2026-01-15T05:05:00Z",
            &zone,
            PresentTime::from_unix_seconds(NOW),
            ClockStyle::TwentyFourHour,
        )
        .expect("midnight time");
        assert_eq!(midnight_24.time, "00:05");
    }

    #[test]
    fn b220_a69_message_from_yesterday_near_midnight_keeps_the_local_day() {
        let zone = zone();
        // 2026-01-15T04:55:00Z is 2026-01-14 23:55 in New York.
        let display = format_server_time(
            "2026-01-15T04:55:00Z",
            &zone,
            PresentTime::from_unix_seconds(NOW),
            ClockStyle::TwentyFourHour,
        )
        .expect("yesterday time");
        assert_eq!(display.time, "23:55");
        assert_eq!(display.hint, "Yesterday at 23:55");
        let twelve = format_server_time(
            "2026-01-15T04:55:00Z",
            &zone,
            PresentTime::from_unix_seconds(NOW),
            ClockStyle::TwelveHour,
        )
        .expect("yesterday twelve");
        assert_eq!(twelve.time, "11:55 PM");
        assert_eq!(twelve.hint, "Yesterday at 11:55 PM");
    }

    #[test]
    fn b220_message_across_summer_time_uses_the_local_offset() {
        let zone = zone();
        // New York moves to summer time on 2026-03-08 at 02:00.
        let before = format_server_time(
            "2026-03-08T06:30:00Z",
            &zone,
            PresentTime::from_unix_seconds(1_772_971_200),
            ClockStyle::TwentyFourHour,
        )
        .expect("before change");
        let after = format_server_time(
            "2026-03-08T07:30:00Z",
            &zone,
            PresentTime::from_unix_seconds(1_772_971_200),
            ClockStyle::TwentyFourHour,
        )
        .expect("after change");
        assert_eq!(before.time, "01:30");
        assert_eq!(after.time, "03:30");
    }

    #[test]
    fn b220_bad_timestamp_gives_no_display() {
        assert!(
            format_server_time(
                "not a time",
                &zone(),
                PresentTime::from_unix_seconds(NOW),
                ClockStyle::TwentyFourHour,
            )
            .is_none()
        );
    }
}
