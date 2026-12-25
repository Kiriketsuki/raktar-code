//! Pure rules for the app log files of spec 08 B56 and issue #451.

use std::path::{Path, PathBuf};

/// Issue #451: one log file holds at most 5 MiB.
pub const MAX_LOG_FILE_BYTES: u64 = 5 * 1024 * 1024;
/// Issue #451: the logs folder holds at most 10 files of all app starts.
pub const MAX_LOG_FILES: usize = 10;
/// Issue #451: the bounded queue between line producers and the writer.
pub const MAX_PENDING_LOG_LINES: usize = 1024;
pub const LOG_FOLDER_NAME: &str = "logs";
const LOG_FILE_PREFIX: &str = "server-log";
const LOG_FILE_SUFFIX: &str = ".log";
const QUOTE_CHARS: [char; 3] = ['"', '\'', '`'];
const UNIX_EPOCH_LOG_TIME: &str = "1970-01-01T00:00:00.000000Z";

pub fn log_folder(state_home: &Path) -> PathBuf {
    state_home.join(LOG_FOLDER_NAME)
}

pub fn header_line(version: &str, os: &str) -> String {
    format!("Raktar Code log version={version} os={os}")
}

pub fn log_file_name(created_millis: u64, pid: u32, part: u32) -> String {
    format!("{LOG_FILE_PREFIX}-{created_millis:020}-{pid:010}-{part:04}{LOG_FILE_SUFFIX}")
}

pub fn is_log_file_name(name: &str) -> bool {
    name.starts_with(LOG_FILE_PREFIX) && name.ends_with(LOG_FILE_SUFFIX)
}

pub fn oldest_log_files_to_remove(files: &[String], max_files: usize) -> Vec<String> {
    let mut log_files: Vec<String> = files
        .iter()
        .filter(|name| is_log_file_name(name))
        .cloned()
        .collect();
    log_files.sort();
    let keep_existing = max_files.saturating_sub(1);
    let remove_count = log_files.len().saturating_sub(keep_existing);
    log_files.into_iter().take(remove_count).collect()
}

pub fn needs_new_file(current_bytes: u64, next_line_bytes: u64) -> bool {
    current_bytes > 0 && current_bytes.saturating_add(next_line_bytes) > MAX_LOG_FILE_BYTES
}

pub fn fit_line_to_limit(line: &str, remaining_bytes: u64) -> String {
    let Some(content_limit) = remaining_bytes
        .checked_sub(1)
        .and_then(|bytes| usize::try_from(bytes).ok())
    else {
        return String::new();
    };
    if line.len() <= content_limit {
        return line.to_string();
    }
    let mut end = content_limit;
    while end > 0 && !line.is_char_boundary(end) {
        end -= 1;
    }
    match line.get(..end) {
        Some(prefix) => prefix.to_string(),
        None => String::new(),
    }
}

pub fn single_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

pub fn panic_text_prefix(text: &str) -> &str {
    let Some(index) = text.find(|ch| QUOTE_CHARS.contains(&ch)) else {
        return text;
    };
    text.get(..index).unwrap_or_default()
}

pub fn panic_log_line(location: &str, text: &str) -> String {
    let prefix = panic_text_prefix(text);
    format!("panic location={location} text={}", single_line(prefix))
}

pub fn dropped_lines_line(count: u64) -> String {
    format!("log dropped {count} lines")
}

pub fn format_event_line(event: &str, fields: &[(&str, &str)]) -> String {
    let mut line = format!("event={}", single_line(event));
    for (name, value) in fields {
        line.push(' ');
        line.push_str(&single_line(name));
        line.push('=');
        line.push_str(&single_line(value));
    }
    line
}

pub fn timestamp_text(timestamp: &jiff::Timestamp) -> String {
    format!("{timestamp:.6}")
}

pub fn now_timestamp_text() -> String {
    match jiff::Timestamp::try_from(std::time::SystemTime::now()) {
        Ok(timestamp) => timestamp_text(&timestamp),
        Err(_) => String::from(UNIX_EPOCH_LOG_TIME),
    }
}

pub fn timed_line(timestamp: &str, line: &str) -> String {
    format!("{timestamp} {line}")
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_LOG_FILE_BYTES, MAX_LOG_FILES, dropped_lines_line, fit_line_to_limit,
        format_event_line, header_line, log_file_name, log_folder, needs_new_file,
        now_timestamp_text, oldest_log_files_to_remove, panic_log_line, panic_text_prefix,
        timed_line, timestamp_text,
    };
    use std::path::Path;

    #[test]
    fn b56_log_folder_is_named_logs() {
        let state_home = Path::new("state");
        assert_eq!(log_folder(state_home), state_home.join("logs"));
    }

    #[test]
    fn b56_header_names_version_and_system() {
        let version = env!("CARGO_PKG_VERSION");
        let line = header_line(version, "macos");
        assert!(line.contains(version));
        assert!(line.contains("macos"));
    }

    #[test]
    fn b56_log_file_names_keep_two_starts_apart() {
        let first = log_file_name(1_700_000_000_000, 100, 0);
        let second = log_file_name(1_700_000_000_000, 101, 0);
        let next_part = log_file_name(1_700_000_000_000, 100, 1);
        assert_ne!(first, second);
        assert_ne!(first, next_part);
    }

    #[test]
    fn b56_oldest_log_files_leave_when_the_limit_is_full() {
        let names: Vec<String> = (0..MAX_LOG_FILES)
            .map(|index| log_file_name(1_700_000_000_000 + index as u64, 100, 0))
            .collect();
        let removed = oldest_log_files_to_remove(&names, MAX_LOG_FILES);
        assert_eq!(removed, vec![names[0].clone()]);
        let extra = vec![names[0].clone(), "notes.txt".to_string()];
        assert!(oldest_log_files_to_remove(&extra, MAX_LOG_FILES).is_empty());
    }

    #[test]
    fn b56_file_rotation_starts_at_the_size_limit() {
        assert!(!needs_new_file(0, MAX_LOG_FILE_BYTES));
        assert!(!needs_new_file(MAX_LOG_FILE_BYTES - 1, 1));
        assert!(needs_new_file(MAX_LOG_FILE_BYTES, 1));
        assert_eq!(fit_line_to_limit("abcdef", 2), "a");
        assert_eq!(fit_line_to_limit("héllo", 2), "h");
    }

    #[test]
    fn b56_panic_text_stops_at_the_first_quote() {
        assert_eq!(panic_text_prefix("bad \"private\" tail"), "bad ");
        assert_eq!(panic_text_prefix("bad 'private' tail"), "bad ");
        assert_eq!(panic_text_prefix("bad `private` tail"), "bad ");
        assert_eq!(panic_text_prefix("plain failure"), "plain failure");
        let line = panic_log_line("src/main.rs:10:2", "oops \"secret\"");
        assert!(line.contains("src/main.rs:10:2"));
        assert!(line.contains("oops"));
        assert!(!line.contains("secret"));
    }

    #[test]
    fn b56_dropped_line_names_the_count() {
        assert_eq!(dropped_lines_line(7), "log dropped 7 lines");
    }

    #[test]
    fn b56_event_line_holds_only_plain_fields() {
        let line = format_event_line("connection_closed", &[("environment_id", "env-1")]);
        assert!(line.contains("connection_closed"));
        assert!(line.contains("environment_id=env-1"));
        assert!(!line.contains('\n'));
    }

    #[test]
    fn b56_500_timed_line_starts_with_utc_time_in_server_form() {
        let timestamp: jiff::Timestamp = "2026-12-23T22:15:00.123456Z".parse().expect("timestamp");
        assert_eq!(timestamp_text(&timestamp), "2026-12-23T22:15:00.123456Z");
        assert_eq!(
            timed_line(&timestamp_text(&timestamp), "event=sample"),
            "2026-12-23T22:15:00.123456Z event=sample"
        );
    }

    #[test]
    fn b56_500_now_timestamp_text_has_six_fraction_digits_and_zulu() {
        let text = now_timestamp_text();
        let timestamp: jiff::Timestamp = text.parse().expect("current timestamp");
        assert_eq!(timestamp_text(&timestamp), text);
        assert!(text.ends_with('Z'));
        assert_eq!(text.len(), 27);
    }
}
