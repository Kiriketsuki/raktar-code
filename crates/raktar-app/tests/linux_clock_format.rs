//! Tests for Linux system clock format detection. Spec 15 B19, B238 to B241, E29, A78 and A79.

use std::cell::Cell;
use std::time::Duration;

use raktar_app::local_time::ClockStyle;
use raktar_app::preferences::ClockFormat;
use raktar_app::system_clock::{
    CLOCK_FORMAT_LOG_EVENT, CLOCK_FORMAT_UNAVAILABLE_TAG, GNOME_READ_TIMEOUT, LANG_VAR, LC_ALL_VAR,
    LC_TIME_VAR, LINUX_FALLBACK_CLOCK_STYLE, LinuxClockSource, LocaleVarValue, SystemClockFormat,
    XDG_CURRENT_DESKTOP_VAR, is_gnome_desktop, linux_locale_clock_style, parse_gnome_clock_format,
    read_linux_clock_format,
};

const EXPECTED_CASE_COUNT: usize = 521;
const CASE_TABLE: &str = include_str!("linux_clock_cases.tsv");
const SECRET_BAD_LOCALE: &str = "not-a-valid-locale-secret-value";

#[derive(Default)]
struct FakeLinuxClock {
    desktop: Option<LocaleVarValue>,
    lc_all: Option<LocaleVarValue>,
    lc_time: Option<LocaleVarValue>,
    lang: Option<LocaleVarValue>,
    gnome_value: Option<String>,
    gnome_reads: Cell<usize>,
}

impl FakeLinuxClock {
    fn locale_only(lc_all: Option<&str>, lc_time: Option<&str>, lang: Option<&str>) -> Self {
        Self {
            lc_all: present(lc_all),
            lc_time: present(lc_time),
            lang: present(lang),
            ..Self::default()
        }
    }

    fn with_gnome(desktop: &str, gnome_value: Option<&str>, lc_all: Option<&str>) -> Self {
        Self {
            desktop: Some(LocaleVarValue::Present(desktop.to_string())),
            lc_all: present(lc_all),
            gnome_value: gnome_value.map(str::to_string),
            ..Self::default()
        }
    }
}

fn present(value: Option<&str>) -> Option<LocaleVarValue> {
    value.map(|text| LocaleVarValue::Present(text.to_string()))
}

impl LinuxClockSource for FakeLinuxClock {
    fn read_var(&self, name: &str) -> LocaleVarValue {
        let value = match name {
            XDG_CURRENT_DESKTOP_VAR => self.desktop.as_ref(),
            LC_ALL_VAR => self.lc_all.as_ref(),
            LC_TIME_VAR => self.lc_time.as_ref(),
            LANG_VAR => self.lang.as_ref(),
            _ => None,
        };
        value.cloned().unwrap_or(LocaleVarValue::Missing)
    }

    fn read_gnome_clock_format(&self) -> Option<String> {
        self.gnome_reads.set(self.gnome_reads.get() + 1);
        self.gnome_value.clone()
    }
}

fn expected_style(column: &str) -> Option<ClockStyle> {
    match column {
        "12" => Some(ClockStyle::TwelveHour),
        "24" => Some(ClockStyle::TwentyFourHour),
        "none" => None,
        other => panic!("unexpected hour form column: {other}"),
    }
}

#[test]
fn b19_b239_b240_linux_locale_table_matches_all_521_cases() {
    let mut count = 0;
    for (line_no, line) in CASE_TABLE.lines().enumerate().skip(1) {
        if line.trim().is_empty() {
            continue;
        }
        let (raw_value, expected_col) = line
            .split_once('\t')
            .unwrap_or_else(|| panic!("missing tab at line {}", line_no + 1));
        let value: String = serde_json::from_str(raw_value)
            .unwrap_or_else(|error| panic!("bad JSON value at line {}: {error}", line_no + 1));
        let expected = expected_style(expected_col.trim());
        let actual = linux_locale_clock_style(&value);
        assert_eq!(
            actual,
            expected,
            "mismatch at line {} for locale {value:?}",
            line_no + 1
        );
        count += 1;
    }
    assert_eq!(count, EXPECTED_CASE_COUNT);
}

#[test]
fn b238_a79_gnome_desktop_setting_takes_priority_over_locale() {
    assert_eq!(GNOME_READ_TIMEOUT, Duration::from_secs(2));
    assert!(is_gnome_desktop("GNOME"));
    assert!(is_gnome_desktop("ubuntu:GNOME"));
    assert!(is_gnome_desktop("ubuntu:gnome:wayland"));
    assert!(!is_gnome_desktop("KDE"));
    assert!(!is_gnome_desktop("GNOME-Flashback"));
    assert_eq!(
        parse_gnome_clock_format("'12h'\n"),
        Some(ClockStyle::TwelveHour)
    );
    assert_eq!(
        parse_gnome_clock_format("'24h'\n"),
        Some(ClockStyle::TwentyFourHour)
    );
    assert_eq!(parse_gnome_clock_format("'auto'"), None);

    let twelve = FakeLinuxClock::with_gnome("ubuntu:GNOME", Some("'12h'\n"), Some("de_DE.UTF-8"));
    let mut state = SystemClockFormat::new();
    assert!(
        state
            .refresh_with(|| read_linux_clock_format(&twelve))
            .is_none()
    );
    assert_eq!(
        state.style(ClockFormat::SystemDefault),
        ClockStyle::TwelveHour
    );
    assert_eq!(twelve.gnome_reads.get(), 1);

    let twenty_four = FakeLinuxClock::with_gnome("gnome", Some("'24h'"), Some("en_US.UTF-8"));
    assert!(
        state
            .refresh_with(|| read_linux_clock_format(&twenty_four))
            .is_none()
    );
    assert_eq!(
        state.style(ClockFormat::SystemDefault),
        ClockStyle::TwentyFourHour
    );
}

#[test]
fn b238_a79_gnome_timeout_bad_value_or_other_desktop_falls_back_to_locale() {
    let timed_out = FakeLinuxClock::with_gnome("ubuntu:GNOME", None, Some("de_DE.UTF-8"));
    let mut state = SystemClockFormat::new();
    assert!(
        state
            .refresh_with(|| read_linux_clock_format(&timed_out))
            .is_none()
    );
    assert_eq!(
        state.style(ClockFormat::SystemDefault),
        ClockStyle::TwentyFourHour
    );

    let bad_value = FakeLinuxClock::with_gnome("GNOME", Some("'auto'"), Some("en_US.UTF-8"));
    assert!(
        state
            .refresh_with(|| read_linux_clock_format(&bad_value))
            .is_none()
    );
    assert_eq!(
        state.style(ClockFormat::SystemDefault),
        ClockStyle::TwelveHour
    );

    let kde = FakeLinuxClock::with_gnome("KDE", Some("'12h'"), Some("de_DE.UTF-8"));
    assert!(
        state
            .refresh_with(|| read_linux_clock_format(&kde))
            .is_none()
    );
    assert_eq!(
        state.style(ClockFormat::SystemDefault),
        ClockStyle::TwentyFourHour
    );
    assert_eq!(kde.gnome_reads.get(), 0);
}

#[test]
fn b239_a78_locale_order_and_empty_fallthrough_decide_clock_style() {
    let lc_all_wins = FakeLinuxClock::locale_only(
        Some("en_US.UTF-8@euro"),
        Some("de_DE.UTF-8"),
        Some("fr_CA.UTF-8"),
    );
    let mut state = SystemClockFormat::new();
    assert!(
        state
            .refresh_with(|| read_linux_clock_format(&lc_all_wins))
            .is_none()
    );
    assert_eq!(
        state.style(ClockFormat::SystemDefault),
        ClockStyle::TwelveHour
    );

    let empty_lc_all =
        FakeLinuxClock::locale_only(Some(""), Some("de_DE.UTF-8"), Some("en_US.UTF-8"));
    assert!(
        state
            .refresh_with(|| read_linux_clock_format(&empty_lc_all))
            .is_none()
    );
    assert_eq!(
        state.style(ClockFormat::SystemDefault),
        ClockStyle::TwentyFourHour
    );

    let empty_first_two = FakeLinuxClock::locale_only(Some(""), Some(""), Some("en_SG.UTF-8"));
    assert!(
        state
            .refresh_with(|| read_linux_clock_format(&empty_first_two))
            .is_none()
    );
    assert_eq!(
        state.style(ClockFormat::SystemDefault),
        ClockStyle::TwelveHour
    );
}

#[test]
fn b240_a78_unknown_or_missing_territory_and_small_languages_work_without_log() {
    let mut state = SystemClockFormat::new();
    for (locale, expected) in [
        ("en", ClockStyle::TwelveHour),
        ("de", ClockStyle::TwentyFourHour),
        ("en_ZZ", ClockStyle::TwelveHour),
        ("de_ZZ", ClockStyle::TwentyFourHour),
        ("en_CA.UTF-8", ClockStyle::TwelveHour),
        ("en_SG.UTF-8", ClockStyle::TwelveHour),
        ("en_GB.UTF-8", ClockStyle::TwentyFourHour),
        ("fr_CA.UTF-8", ClockStyle::TwentyFourHour),
        ("wa_BE.UTF-8", ClockStyle::TwentyFourHour),
    ] {
        let source = FakeLinuxClock::locale_only(None, None, Some(locale));
        assert!(
            state
                .refresh_with(|| read_linux_clock_format(&source))
                .is_none(),
            "unexpected log for {locale}"
        );
        assert_eq!(
            state.style(ClockFormat::SystemDefault),
            expected,
            "wrong style for {locale}"
        );
    }
}

#[test]
fn b241_a78_c_posix_and_c_utf8_give_12_hours_except_lc_time_passes_to_lang() {
    let mut state = SystemClockFormat::new();
    for locale in ["C", "POSIX", "C.UTF-8"] {
        let in_lc_all = FakeLinuxClock::locale_only(Some(locale), Some("de_DE.UTF-8"), Some("de"));
        assert!(
            state
                .refresh_with(|| read_linux_clock_format(&in_lc_all))
                .is_none()
        );
        assert_eq!(
            state.style(ClockFormat::SystemDefault),
            ClockStyle::TwelveHour
        );

        let in_lang = FakeLinuxClock::locale_only(None, None, Some(locale));
        assert!(
            state
                .refresh_with(|| read_linux_clock_format(&in_lang))
                .is_none()
        );
        assert_eq!(
            state.style(ClockFormat::SystemDefault),
            ClockStyle::TwelveHour
        );

        let lc_time_to_lang =
            FakeLinuxClock::locale_only(Some(""), Some(locale), Some("de_DE.UTF-8"));
        assert!(
            state
                .refresh_with(|| read_linux_clock_format(&lc_time_to_lang))
                .is_none()
        );
        assert_eq!(
            state.style(ClockFormat::SystemDefault),
            ClockStyle::TwentyFourHour
        );

        let lc_time_no_lang = FakeLinuxClock::locale_only(None, Some(locale), None);
        assert!(
            state
                .refresh_with(|| read_linux_clock_format(&lc_time_no_lang))
                .is_none()
        );
        assert_eq!(
            state.style(ClockFormat::SystemDefault),
            ClockStyle::TwelveHour
        );
    }
}

#[test]
fn e29_a78_unreadable_value_stops_lookup_and_logs_variable_name_once() {
    let bad_lc_all = FakeLinuxClock::locale_only(
        Some(SECRET_BAD_LOCALE),
        Some("de_DE.UTF-8"),
        Some("fr_FR.UTF-8"),
    );
    let mut state = SystemClockFormat::new();
    let first_log = state
        .refresh_with(|| read_linux_clock_format(&bad_lc_all))
        .expect("one log line for unreadable LC_ALL");
    assert_eq!(
        first_log,
        format!("{CLOCK_FORMAT_LOG_EVENT} tag={CLOCK_FORMAT_UNAVAILABLE_TAG} var={LC_ALL_VAR}")
    );
    assert!(!first_log.contains(SECRET_BAD_LOCALE));
    assert_eq!(
        state.style(ClockFormat::SystemDefault),
        LINUX_FALLBACK_CLOCK_STYLE
    );
    assert!(
        state
            .refresh_with(|| read_linux_clock_format(&bad_lc_all))
            .is_none()
    );

    let spaces_lc_time = FakeLinuxClock::locale_only(None, Some("   "), Some("de_DE.UTF-8"));
    let mut spaces_state = SystemClockFormat::new();
    let spaces_log = spaces_state
        .refresh_with(|| read_linux_clock_format(&spaces_lc_time))
        .expect("one log line for spaces in LC_TIME");
    assert_eq!(
        spaces_log,
        format!("{CLOCK_FORMAT_LOG_EVENT} tag={CLOCK_FORMAT_UNAVAILABLE_TAG} var={LC_TIME_VAR}")
    );
    assert_eq!(
        spaces_state.style(ClockFormat::SystemDefault),
        LINUX_FALLBACK_CLOCK_STYLE
    );
}

#[test]
fn e29_a78_non_utf8_and_missing_values_use_fallback_and_log_once() {
    let non_utf8_lang = FakeLinuxClock {
        lc_time: Some(LocaleVarValue::Present("C".to_string())),
        lang: Some(LocaleVarValue::Unreadable),
        ..FakeLinuxClock::default()
    };
    let mut utf8_state = SystemClockFormat::new();
    let utf8_log = utf8_state
        .refresh_with(|| read_linux_clock_format(&non_utf8_lang))
        .expect("one log line for non-UTF-8 LANG");
    assert_eq!(
        utf8_log,
        format!("{CLOCK_FORMAT_LOG_EVENT} tag={CLOCK_FORMAT_UNAVAILABLE_TAG} var={LANG_VAR}")
    );
    assert_eq!(
        utf8_state.style(ClockFormat::SystemDefault),
        LINUX_FALLBACK_CLOCK_STYLE
    );

    let missing = FakeLinuxClock::locale_only(Some(""), Some(""), None);
    let mut missing_state = SystemClockFormat::new();
    let missing_log = missing_state
        .refresh_with(|| read_linux_clock_format(&missing))
        .expect("one log line when all locale variables are missing");
    assert_eq!(
        missing_log,
        format!("{CLOCK_FORMAT_LOG_EVENT} tag={CLOCK_FORMAT_UNAVAILABLE_TAG}")
    );
    assert_eq!(
        missing_state.style(ClockFormat::SystemDefault),
        LINUX_FALLBACK_CLOCK_STYLE
    );
    assert_eq!(LINUX_FALLBACK_CLOCK_STYLE, ClockStyle::TwelveHour);
    assert!(
        missing_state
            .refresh_with(|| read_linux_clock_format(&missing))
            .is_none()
    );
}
