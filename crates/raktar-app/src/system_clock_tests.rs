//! Unit tests for system clock format detection. Spec 15 B19, B238, B240, A8 and A79.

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

#[test]
fn b240_cldr_tables_are_strictly_sorted_and_disjoint() {
    assert!(TERRITORIES_12H.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(TERRITORIES_24H.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(LANGUAGES_12H.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(LANGUAGES_24H.windows(2).all(|pair| pair[0] < pair[1]));
    for code in TERRITORIES_12H {
        assert!(TERRITORIES_24H.binary_search(&code).is_err());
    }
    for code in LANGUAGES_12H {
        assert!(LANGUAGES_24H.binary_search(&code).is_err());
    }
}

#[cfg(target_os = "linux")]
const SHORT_GNOME_TEST_TIMEOUT: Duration = Duration::from_millis(150);

#[cfg(target_os = "linux")]
struct SlowGnomeSource {
    timeout: Duration,
}

#[cfg(target_os = "linux")]
impl LinuxClockSource for SlowGnomeSource {
    fn read_var(&self, name: &str) -> LocaleVarValue {
        match name {
            XDG_CURRENT_DESKTOP_VAR => LocaleVarValue::Present("ubuntu:GNOME".to_string()),
            LC_ALL_VAR => LocaleVarValue::Present("de_DE.UTF-8".to_string()),
            _ => LocaleVarValue::Missing,
        }
    }

    fn read_gnome_clock_format(&self) -> Option<String> {
        read_gnome_command_output("sleep", &["30"], self.timeout)
    }
}

#[cfg(target_os = "linux")]
fn spawn_slow_test_child() -> Child {
    Command::new("sleep")
        .arg("30")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn slow test child")
}

#[cfg(target_os = "linux")]
#[test]
fn b238_a79_gnome_command_reads_output_and_handles_failures() {
    assert!(read_gsettings_clock_format(Duration::ZERO).is_none());
    let output =
        read_gnome_command_output("sh", &["-c", "printf \"'12h'\\n\""], GNOME_READ_TIMEOUT);
    assert_eq!(output.as_deref(), Some("'12h'\n"));
    assert_eq!(
        output.as_deref().and_then(parse_gnome_clock_format),
        Some(ClockStyle::TwelveHour)
    );
    assert!(read_gnome_command_output("sh", &["-c", "exit 1"], GNOME_READ_TIMEOUT).is_none());
    assert!(
        read_gnome_command_output("nonexistent-gnome-clock-helper", &[], GNOME_READ_TIMEOUT)
            .is_none()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn b238_a79_slow_gnome_child_times_out_kills_reaps_and_falls_back_to_locale() {
    let started = Instant::now();
    let source = SlowGnomeSource {
        timeout: SHORT_GNOME_TEST_TIMEOUT,
    };
    let mut state = SystemClockFormat::new();
    assert!(
        state
            .refresh_with(|| read_linux_clock_format(&source))
            .is_none()
    );
    assert!(started.elapsed() < GNOME_READ_TIMEOUT);
    assert_eq!(
        state.style(ClockFormat::SystemDefault),
        ClockStyle::TwentyFourHour
    );

    let wait_started = Instant::now();
    let mut timed_child = spawn_slow_test_child();
    assert!(wait_child_with_timeout(&mut timed_child, SHORT_GNOME_TEST_TIMEOUT).is_none());
    assert!(wait_started.elapsed() < GNOME_READ_TIMEOUT);
    assert!(
        timed_child
            .try_wait()
            .expect("check reaped child")
            .is_some()
    );

    let mut killed_child = spawn_slow_test_child();
    terminate_child(&mut killed_child);
    assert!(
        killed_child
            .try_wait()
            .expect("check reaped child")
            .is_some()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn b238_a79_grandchild_holding_stdout_cannot_block_past_timeout() {
    let started = Instant::now();
    let output =
        read_gnome_command_output("sh", &["-c", "sleep 5 & exit 0"], SHORT_GNOME_TEST_TIMEOUT);
    assert!(output.is_none());
    assert!(started.elapsed() < GNOME_READ_TIMEOUT);
}
