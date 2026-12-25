//! Read the operating system clock preference. Spec 15 B19, B220, B238 to B241, E29, A8, A78 and A79.

#[cfg(target_os = "linux")]
use std::io::Read;
#[cfg(target_os = "linux")]
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
#[cfg(target_os = "linux")]
use std::sync::mpsc;
#[cfg(target_os = "linux")]
use std::thread;
use std::time::Duration;
#[cfg(target_os = "linux")]
use std::time::Instant;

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
pub const XDG_CURRENT_DESKTOP_VAR: &str = "XDG_CURRENT_DESKTOP";
pub const GNOME_DESKTOP_NAME: &str = "GNOME";
pub const GNOME_SETTINGS_PROGRAM: &str = "gsettings";
pub const GNOME_SETTINGS_GET_ARG: &str = "get";
pub const GNOME_INTERFACE_SCHEMA: &str = "org.gnome.desktop.interface";
pub const GNOME_CLOCK_FORMAT_KEY: &str = "clock-format";
pub const GNOME_TWELVE_HOUR_VALUE: &str = "12h";
pub const GNOME_TWENTY_FOUR_HOUR_VALUE: &str = "24h";
pub const GNOME_READ_TIMEOUT: Duration = Duration::from_secs(2);
pub const GNOME_POLL_STEP: Duration = Duration::from_millis(10);
pub const GNOME_OUTPUT_LIMIT_BYTES: u64 = 64;
pub const LC_ALL_VAR: &str = "LC_ALL";
pub const LC_TIME_VAR: &str = "LC_TIME";
pub const LANG_VAR: &str = "LANG";
pub const LINUX_LOCALE_VARS: [&str; 3] = [LC_ALL_VAR, LC_TIME_VAR, LANG_VAR];
pub const C_LOCALE: &str = "C";
pub const POSIX_LOCALE: &str = "POSIX";
pub const TWELVE_HOUR_PATTERN: &str = "h:mm tt";
pub const TWENTY_FOUR_HOUR_PATTERN: &str = "HH:mm";
pub const C_POSIX_CLOCK_STYLE: ClockStyle = ClockStyle::TwelveHour;
pub const LINUX_FALLBACK_CLOCK_STYLE: ClockStyle = ClockStyle::TwelveHour;
const LOG_TAG_FIELD: &str = "tag";
const LOG_VAR_FIELD: &str = "var";
const MIN_LANGUAGE_LEN: usize = 2;
const MAX_LANGUAGE_LEN: usize = 3;
const ALPHA_TERRITORY_LEN: usize = 2;
const NUMERIC_TERRITORY_LEN: usize = 3;
#[cfg(target_os = "linux")]
const GNOME_READER_THREAD_NAME: &str = "gnome-clock-stdout";
#[cfg(target_os = "linux")]
const GNOME_CLOCK_CHILD_STOP_EVENT: &str = "gnome-clock-child-stop-failed";
#[cfg(target_os = "linux")]
const GNOME_CLOCK_KILL_FAILED_TAG: &str = "gnome-clock-kill-failed";
#[cfg(target_os = "linux")]
const GNOME_CLOCK_WAIT_FAILED_TAG: &str = "gnome-clock-wait-failed";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClockPatternRead {
    Pattern(String),
    Unavailable,
    Fallback {
        pattern: String,
        variable: Option<&'static str>,
    },
}

/// Result of reading one locale variable from an environment source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocaleVarValue {
    Present(String),
    Missing,
    Unreadable,
}

/// Environment and desktop lookup behind a small interface so tests never touch the host.
pub trait LinuxClockSource {
    fn read_var(&self, name: &str) -> LocaleVarValue;
    fn read_gnome_clock_format(&self) -> Option<String>;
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
        let _ = state.refresh_with(read_short_time_format);
        state
    }

    pub fn refresh(&mut self) {
        #[cfg(not(target_os = "linux"))]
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
                self.issue_line(None)
            }
            ClockPatternRead::Fallback { pattern, variable } => {
                self.short_time = Some(pattern);
                self.issue_line(variable)
            }
        }
    }

    pub fn style(&self, format: ClockFormat) -> ClockStyle {
        resolve_style(format, self.short_time.as_deref())
    }

    pub fn short_time(&self) -> Option<&str> {
        self.short_time.as_deref()
    }

    fn issue_line(&mut self, variable: Option<&str>) -> Option<String> {
        if self.logged_issue {
            return None;
        }
        self.logged_issue = true;
        match variable {
            Some(name) => {
                crate::app_log_writer::log_event(
                    CLOCK_FORMAT_LOG_EVENT,
                    &[
                        (LOG_TAG_FIELD, CLOCK_FORMAT_UNAVAILABLE_TAG),
                        (LOG_VAR_FIELD, name),
                    ],
                );
                Some(clock_format_var_log_line(
                    CLOCK_FORMAT_UNAVAILABLE_TAG,
                    name,
                ))
            }
            None => {
                crate::app_log_writer::log_event(
                    CLOCK_FORMAT_LOG_EVENT,
                    &[(LOG_TAG_FIELD, CLOCK_FORMAT_UNAVAILABLE_TAG)],
                );
                Some(clock_format_log_line(CLOCK_FORMAT_UNAVAILABLE_TAG))
            }
        }
    }
}

pub fn clock_format_log_line(tag: &str) -> String {
    let event = CLOCK_FORMAT_LOG_EVENT;
    format!("{event} tag={tag}")
}

pub fn clock_format_var_log_line(tag: &str, variable: &str) -> String {
    let event = CLOCK_FORMAT_LOG_EVENT;
    format!("{event} tag={tag} var={variable}")
}

/// Check if an XDG_CURRENT_DESKTOP list names GNOME in any letter case. Spec 15 B238.
pub fn is_gnome_desktop(value: &str) -> bool {
    value
        .split(':')
        .any(|entry| entry.trim().eq_ignore_ascii_case(GNOME_DESKTOP_NAME))
}

/// Parse a GNOME clock-format setting value. Spec 15 B238.
pub fn parse_gnome_clock_format(value: &str) -> Option<ClockStyle> {
    let trimmed = value.trim();
    let unquoted = trimmed
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .or_else(|| {
            trimmed
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
        })
        .unwrap_or(trimmed);
    if unquoted.eq_ignore_ascii_case(GNOME_TWELVE_HOUR_VALUE) {
        Some(ClockStyle::TwelveHour)
    } else if unquoted.eq_ignore_ascii_case(GNOME_TWENTY_FOUR_HOUR_VALUE) {
        Some(ClockStyle::TwentyFourHour)
    } else {
        None
    }
}

/// Check if a locale value is C or POSIX with optional encoding or modifier. Spec 15 B241.
pub fn is_c_or_posix_locale(locale: &str) -> bool {
    matches!(stripped_locale_base(locale), C_LOCALE | POSIX_LOCALE)
}

/// Turn a Linux locale value into a 12-hour or 24-hour clock style. Spec 15 B19, B239, B240 and B241.
pub fn linux_locale_clock_style(locale: &str) -> Option<ClockStyle> {
    if is_c_or_posix_locale(locale) {
        return Some(C_POSIX_CLOCK_STYLE);
    }
    let (language, territory) = parse_locale_parts(stripped_locale_base(locale))?;
    if let Some(territory) = territory.as_deref() {
        if let Some(style) = pair_clock_style(&language, territory) {
            return Some(style);
        }
        if let Some(style) = territory_clock_style(territory) {
            return Some(style);
        }
    }
    language_clock_style(&language)
}

/// Read the Linux clock preference from a desktop and environment source. Spec 15 B238 to B241.
pub fn read_linux_clock_format(source: &impl LinuxClockSource) -> ClockPatternRead {
    if let Some(style) = read_gnome_style(source) {
        return ClockPatternRead::Pattern(pattern_for_style(style).to_string());
    }
    read_linux_locale_format(source)
}

fn read_gnome_style(source: &impl LinuxClockSource) -> Option<ClockStyle> {
    let LocaleVarValue::Present(desktop) = source.read_var(XDG_CURRENT_DESKTOP_VAR) else {
        return None;
    };
    if !is_gnome_desktop(&desktop) {
        return None;
    }
    let raw = source.read_gnome_clock_format()?;
    parse_gnome_clock_format(&raw)
}

fn read_linux_locale_format(source: &impl LinuxClockSource) -> ClockPatternRead {
    let mut deferred_c_posix = false;
    for name in LINUX_LOCALE_VARS {
        match source.read_var(name) {
            LocaleVarValue::Present(value) if value.is_empty() => {}
            LocaleVarValue::Present(value) => {
                if name == LC_TIME_VAR && is_c_or_posix_locale(&value) {
                    deferred_c_posix = true;
                    continue;
                }
                return resolve_locale_var(name, &value);
            }
            LocaleVarValue::Missing => {}
            LocaleVarValue::Unreadable => return linux_fallback(Some(name)),
        }
    }
    if deferred_c_posix {
        ClockPatternRead::Pattern(pattern_for_style(C_POSIX_CLOCK_STYLE).to_string())
    } else {
        linux_fallback(None)
    }
}

fn resolve_locale_var(name: &'static str, value: &str) -> ClockPatternRead {
    match linux_locale_clock_style(value) {
        Some(style) => ClockPatternRead::Pattern(pattern_for_style(style).to_string()),
        None => linux_fallback(Some(name)),
    }
}

fn linux_fallback(variable: Option<&'static str>) -> ClockPatternRead {
    ClockPatternRead::Fallback {
        pattern: pattern_for_style(LINUX_FALLBACK_CLOCK_STYLE).to_string(),
        variable,
    }
}

const fn pattern_for_style(style: ClockStyle) -> &'static str {
    match style {
        ClockStyle::TwelveHour => TWELVE_HOUR_PATTERN,
        ClockStyle::TwentyFourHour => TWENTY_FOUR_HOUR_PATTERN,
    }
}

fn stripped_locale_base(locale: &str) -> &str {
    let before_dot = locale.split('.').next().unwrap_or("");
    let before_at = before_dot.split('@').next().unwrap_or("");
    before_at.trim()
}

fn parse_locale_parts(base: &str) -> Option<(String, Option<String>)> {
    let (lang_raw, territory_raw) = match base.find(['_', '-']) {
        Some(sep) => (&base[..sep], Some(&base[sep + 1..])),
        None => (base, None),
    };
    if !is_valid_language(lang_raw) {
        return None;
    }
    let territory = match territory_raw {
        Some(raw) if is_valid_territory(raw) => Some(raw.to_ascii_uppercase()),
        Some(_) => return None,
        None => None,
    };
    Some((lang_raw.to_ascii_lowercase(), territory))
}

fn is_valid_language(value: &str) -> bool {
    matches!(value.len(), MIN_LANGUAGE_LEN..=MAX_LANGUAGE_LEN)
        && value.bytes().all(|byte| byte.is_ascii_alphabetic())
}

fn is_valid_territory(value: &str) -> bool {
    let two_letters =
        value.len() == ALPHA_TERRITORY_LEN && value.bytes().all(|byte| byte.is_ascii_alphabetic());
    let three_digits =
        value.len() == NUMERIC_TERRITORY_LEN && value.bytes().all(|byte| byte.is_ascii_digit());
    two_letters || three_digits
}

fn pair_clock_style(language: &str, territory: &str) -> Option<ClockStyle> {
    PAIR_OVERRIDES
        .iter()
        .find(|(pair_lang, pair_territory, _)| {
            *pair_lang == language && *pair_territory == territory
        })
        .map(|(_, _, style)| *style)
}

fn territory_clock_style(territory: &str) -> Option<ClockStyle> {
    if TERRITORIES_12H.binary_search(&territory).is_ok() {
        Some(ClockStyle::TwelveHour)
    } else if TERRITORIES_24H.binary_search(&territory).is_ok() {
        Some(ClockStyle::TwentyFourHour)
    } else {
        None
    }
}

fn language_clock_style(language: &str) -> Option<ClockStyle> {
    if LANGUAGES_12H.binary_search(&language).is_ok() {
        Some(ClockStyle::TwelveHour)
    } else if LANGUAGES_24H.binary_search(&language).is_ok() {
        Some(ClockStyle::TwentyFourHour)
    } else {
        None
    }
}

// Locale hour tables from Unicode CLDR version 49.
// Source: https://github.com/unicode-org/cldr-json (`timeData.json` and `likelySubtags.json`
// in `cldr-json/cldr-core/supplemental`).
// License: Unicode-3.0.
const PAIR_OVERRIDES: [(&str, &str, ClockStyle); 4] = [
    ("ar", "001", ClockStyle::TwelveHour),
    ("en", "001", ClockStyle::TwelveHour),
    ("fr", "CA", ClockStyle::TwentyFourHour),
    ("ku", "SY", ClockStyle::TwentyFourHour),
];

const TERRITORIES_12H: [&str; 100] = [
    "419", "AE", "AG", "AL", "AS", "AU", "BB", "BD", "BH", "BM", "BN", "BO", "BS", "BT", "CA",
    "CO", "CR", "CU", "CY", "DJ", "DM", "DO", "DZ", "EC", "EG", "EH", "ER", "ET", "FJ", "FM", "GD",
    "GH", "GM", "GR", "GT", "GU", "GY", "HK", "HN", "IN", "IQ", "JM", "JO", "KH", "KI", "KN", "KP",
    "KR", "KW", "KY", "LB", "LC", "LR", "LS", "LY", "MH", "MO", "MP", "MR", "MW", "MX", "MY", "NA",
    "NI", "NZ", "OM", "PA", "PE", "PG", "PH", "PK", "PR", "PS", "PW", "QA", "SA", "SB", "SD", "SG",
    "SL", "SO", "SS", "SV", "SY", "SZ", "TC", "TD", "TN", "TO", "TT", "TW", "UM", "US", "VC", "VE",
    "VG", "VI", "VU", "WS", "YE",
];

const TERRITORIES_24H: [&str; 153] = [
    "001", "AC", "AD", "AF", "AI", "AM", "AO", "AR", "AT", "AW", "AX", "AZ", "BA", "BE", "BF",
    "BG", "BI", "BJ", "BL", "BQ", "BR", "BW", "BY", "BZ", "CC", "CD", "CF", "CG", "CH", "CI", "CK",
    "CL", "CM", "CN", "CP", "CV", "CW", "CX", "CZ", "DE", "DG", "DK", "EA", "EE", "ES", "FI", "FK",
    "FO", "FR", "GA", "GB", "GE", "GF", "GG", "GI", "GL", "GN", "GP", "GQ", "GS", "GW", "HR", "HT",
    "HU", "IC", "ID", "IE", "IL", "IM", "IO", "IR", "IS", "IT", "JE", "JP", "KE", "KG", "KM", "KZ",
    "LA", "LI", "LK", "LT", "LU", "LV", "MA", "MC", "MD", "ME", "MF", "MG", "MK", "ML", "MM", "MN",
    "MQ", "MS", "MT", "MU", "MV", "MZ", "NC", "NE", "NF", "NG", "NL", "NO", "NP", "NR", "NU", "PF",
    "PL", "PM", "PN", "PT", "PY", "RE", "RO", "RS", "RU", "RW", "SC", "SE", "SH", "SI", "SJ", "SK",
    "SM", "SN", "SR", "ST", "SX", "TA", "TF", "TG", "TH", "TJ", "TL", "TM", "TR", "TZ", "UA", "UG",
    "UY", "UZ", "VA", "VN", "WF", "XK", "YT", "ZA", "ZM", "ZW",
];

const LANGUAGES_12H: [&str; 86] = [
    "aa", "agr", "ak", "am", "anp", "ar", "as", "ay", "ayc", "bhb", "bho", "bi", "bn", "brx",
    "byn", "ch", "chr", "ckb", "cr", "doi", "dz", "ee", "el", "en", "fil", "fj", "gbm", "gez",
    "gu", "hi", "hif", "hne", "ho", "hz", "ik", "iu", "kab", "kj", "km", "kn", "ko", "kok", "ks",
    "mag", "mai", "mh", "mi", "miq", "mjw", "ml", "mni", "mr", "ms", "ng", "nhn", "nv", "ny", "oj",
    "om", "or", "pa", "qu", "raj", "sa", "sat", "sd", "shs", "sid", "sm", "so", "sq", "ssy", "syr",
    "ta", "tcy", "te", "ti", "tig", "tl", "to", "tpi", "unm", "ur", "wal", "yue", "yuw",
];

const LANGUAGES_24H: [&str; 166] = [
    "ab", "ae", "af", "an", "ast", "av", "az", "ba", "be", "bem", "bg", "bm", "bo", "br", "bs",
    "ca", "ce", "co", "crh", "cs", "csb", "cu", "cv", "cy", "da", "de", "dsb", "dv", "eo", "es",
    "et", "eu", "fa", "ff", "fi", "fo", "fr", "fur", "fy", "ga", "gd", "gl", "gn", "gv", "ha",
    "hak", "he", "hr", "hsb", "ht", "hu", "hy", "ia", "id", "ie", "ig", "ii", "in", "io", "is",
    "it", "iw", "ja", "ji", "jv", "jw", "ka", "kg", "ki", "kk", "kl", "kr", "ku", "kv", "kw", "ky",
    "la", "lb", "lg", "li", "lij", "ln", "lo", "lt", "ltg", "lu", "lv", "lzh", "mdf", "mfe", "mg",
    "mk", "mn", "mnw", "mo", "mt", "my", "na", "nan", "nb", "nd", "nds", "ne", "niu", "nl", "nn",
    "no", "nr", "nso", "oc", "os", "pap", "pi", "pl", "ps", "pt", "rif", "rm", "rn", "ro", "ru",
    "rw", "sah", "sc", "scn", "se", "sg", "sgs", "shn", "si", "sk", "sl", "sn", "sr", "ss", "st",
    "su", "sv", "sw", "szl", "tg", "th", "the", "tk", "tn", "tok", "tr", "ts", "tt", "ty", "ug",
    "uk", "uz", "ve", "vi", "vo", "wa", "wae", "wo", "xh", "yi", "yo", "za", "zgh", "zh", "zu",
];

#[cfg(target_os = "linux")]
struct ProcessLinuxClockSource;

#[cfg(target_os = "linux")]
impl LinuxClockSource for ProcessLinuxClockSource {
    fn read_var(&self, name: &str) -> LocaleVarValue {
        match std::env::var(name) {
            Ok(value) => LocaleVarValue::Present(value),
            Err(std::env::VarError::NotPresent) => LocaleVarValue::Missing,
            Err(std::env::VarError::NotUnicode(_)) => LocaleVarValue::Unreadable,
        }
    }

    fn read_gnome_clock_format(&self) -> Option<String> {
        read_gsettings_clock_format(GNOME_READ_TIMEOUT)
    }
}

#[cfg(target_os = "linux")]
fn read_gsettings_clock_format(timeout: Duration) -> Option<String> {
    read_gnome_command_output(
        GNOME_SETTINGS_PROGRAM,
        &[
            GNOME_SETTINGS_GET_ARG,
            GNOME_INTERFACE_SCHEMA,
            GNOME_CLOCK_FORMAT_KEY,
        ],
        timeout,
    )
}

#[cfg(target_os = "linux")]
fn read_gnome_command_output(program: &str, args: &[&str], timeout: Duration) -> Option<String> {
    if timeout.is_zero() {
        return None;
    }
    let started = Instant::now();
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let Some(stdout) = child.stdout.take() else {
        terminate_child(&mut child);
        return None;
    };
    let Ok(output_rx) = spawn_gnome_stdout_reader(stdout) else {
        terminate_child(&mut child);
        return None;
    };
    let wait_budget = timeout.saturating_sub(started.elapsed());
    let status = wait_child_with_timeout(&mut child, wait_budget)?;
    if !status.success() {
        return None;
    }
    let remaining = timeout.saturating_sub(started.elapsed());
    collect_gnome_stdout(output_rx, remaining)
}

#[cfg(target_os = "linux")]
fn spawn_gnome_stdout_reader(stdout: ChildStdout) -> std::io::Result<mpsc::Receiver<Vec<u8>>> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name(GNOME_READER_THREAD_NAME.to_string())
        .spawn(move || {
            let mut buffer = Vec::new();
            let mut reader = stdout.take(GNOME_OUTPUT_LIMIT_BYTES);
            if reader.read_to_end(&mut buffer).is_ok() && sender.send(buffer).is_err() {
                // The caller already stopped waiting after a timeout.
            }
        })?;
    Ok(receiver)
}

#[cfg(target_os = "linux")]
fn collect_gnome_stdout(output_rx: mpsc::Receiver<Vec<u8>>, remaining: Duration) -> Option<String> {
    let bytes = if remaining.is_zero() {
        output_rx.try_recv().ok()?
    } else {
        output_rx.recv_timeout(remaining).ok()?
    };
    String::from_utf8(bytes).ok()
}

#[cfg(target_os = "linux")]
fn wait_child_with_timeout(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    terminate_child(child);
                    return None;
                }
                thread::sleep(remaining.min(GNOME_POLL_STEP));
            }
            Err(_) => {
                terminate_child(child);
                return None;
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn terminate_child(child: &mut Child) {
    if child.kill().is_err() {
        // The process already exited or refused the signal before wait.
        crate::app_log_writer::log_event(
            GNOME_CLOCK_CHILD_STOP_EVENT,
            &[(LOG_TAG_FIELD, GNOME_CLOCK_KILL_FAILED_TAG)],
        );
    }
    if child.wait().is_err() {
        // Wait failed after kill. The app falls back to the locale.
        crate::app_log_writer::log_event(
            GNOME_CLOCK_CHILD_STOP_EVENT,
            &[(LOG_TAG_FIELD, GNOME_CLOCK_WAIT_FAILED_TAG)],
        );
    }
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

#[cfg(target_os = "linux")]
fn read_short_time_format() -> ClockPatternRead {
    read_linux_clock_format(&ProcessLinuxClockSource)
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn read_short_time_format() -> ClockPatternRead {
    // macOS shows 24 hours for the system default until issue #706.
    ClockPatternRead::Pattern(TWENTY_FOUR_HOUR_PATTERN.to_string())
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
}
