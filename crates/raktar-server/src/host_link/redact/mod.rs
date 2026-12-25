//! Launch secret scrubbing with single-pass merged range replacement.

use std::cmp::Reverse;
use std::fmt;

use raktar_messages::LocalAgentEnvironmentVariable;

use crate::provider_worker::{SECRET_MARK, UNREADABLE_URL_MARK};

mod patterns;
#[cfg(test)]
mod tests;

const HOME_PATH_MARK: &str = "~";
const CONTROL_REPLACEMENT: char = ' ';
const FLAG_PREFIX_CHAR: char = '-';
const ARG_ASSIGN_CHAR: char = '=';
const ARG_COLON_CHAR: char = ':';
const PATH_SEPARATORS: [char; 2] = ['/', '\\'];
const LINE_BREAKS: [char; 2] = ['\n', '\r'];
const DOUBLE_QUOTE: char = '"';
const SINGLE_QUOTE: char = '\'';
const ESCAPE_CHAR: char = '\\';
const WINDOWS_DRIVE_PREFIX_LEN: usize = 2;
const SENSITIVE_EXACT_WORD: &str = "key";
const SENSITIVE_SUBSTRINGS: [&str; 6] = [
    "token",
    "secret",
    "password",
    "credential",
    "authorization",
    "apikey",
];
const DEBUG_STRUCT_NAME: &str = "ScrubConfig";
const DEBUG_EXACT_COUNT_FIELD: &str = "exact_value_count";
const DEBUG_HOME_COUNT_FIELD: &str = "home_path_count";

/// Replacement priority ordered from strongest mask to weakest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ReplacementKind {
    Secret,
    UnreadableUrl,
    Strip,
    HomePath,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Replacement {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) kind: ReplacementKind,
}

#[derive(Clone, Default)]
pub(crate) struct ScrubConfig {
    exact_values: Vec<String>,
    home_paths: Vec<String>,
}

impl fmt::Debug for ScrubConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct(DEBUG_STRUCT_NAME)
            .field(DEBUG_EXACT_COUNT_FIELD, &self.exact_values.len())
            .field(DEBUG_HOME_COUNT_FIELD, &self.home_paths.len())
            .finish()
    }
}

impl ScrubConfig {
    /// Collect sensitive launch values and normalized home paths.
    pub(crate) fn from_launch(
        environment: &[LocalAgentEnvironmentVariable],
        arguments: &[String],
        home: Option<&str>,
    ) -> Self {
        let mut exact_values = Vec::new();
        for variable in environment {
            if (variable.sensitive || name_looks_sensitive(&variable.name))
                && !variable.value.is_empty()
            {
                exact_values.push(variable.value.clone());
            }
        }
        collect_argument_values(arguments, &mut exact_values);
        sort_and_dedup_longest_first(&mut exact_values);
        let home_paths = collect_home_paths(home);
        Self {
            exact_values,
            home_paths,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_extra_exact_value(&mut self, value: &str) {
        if value.is_empty() {
            return;
        }
        self.exact_values.push(value.to_string());
        sort_and_dedup_longest_first(&mut self.exact_values);
    }

    pub(crate) fn max_exact_chars(&self) -> usize {
        self.exact_values
            .iter()
            .chain(self.home_paths.iter())
            .map(|value| value.chars().count())
            .max()
            .unwrap_or(0)
    }

    #[cfg(test)]
    pub(crate) fn scrub(&self, raw: &str) -> String {
        self.scrub_trimmed(raw, false)
    }

    /// Scrub all secret ranges against the original input in one pass.
    pub(crate) fn scrub_trimmed(&self, raw: &str, front_was_trimmed: bool) -> String {
        let mut ranges = Vec::new();
        collect_exact_ranges(raw, &self.exact_values, &mut ranges);
        patterns::collect_pattern_ranges(raw, &mut ranges);
        collect_home_path_ranges(raw, &self.home_paths, &mut ranges);
        if front_was_trimmed {
            collect_leading_trimmed_ranges(raw, &self.exact_values, &mut ranges);
        }
        let merged = merge_ranges(ranges, raw.len());
        apply_replacements(raw, &merged)
    }
}

/// Return true when a variable or flag name indicates sensitive content.
pub(crate) fn name_looks_sensitive(name: &str) -> bool {
    let trimmed = name.trim_start_matches(FLAG_PREFIX_CHAR);
    let lower = trimmed.to_ascii_lowercase();
    lower
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .any(word_looks_sensitive)
}

fn word_looks_sensitive(word: &str) -> bool {
    word == SENSITIVE_EXACT_WORD
        || SENSITIVE_SUBSTRINGS
            .iter()
            .any(|needle| word.contains(needle))
}

fn collect_argument_values(arguments: &[String], out: &mut Vec<String>) {
    let mut index = 0usize;
    while let Some(arg) = arguments.get(index) {
        if let Some((left, right)) = split_inline_argument(arg) {
            if name_looks_sensitive(left) && !right.is_empty() {
                out.push(right.to_string());
            }
            index = index.saturating_add(1);
            continue;
        }
        if arg.starts_with(FLAG_PREFIX_CHAR) && name_looks_sensitive(arg) {
            if let Some(next) = arguments.get(index.saturating_add(1)) {
                if !next.is_empty() {
                    out.push(next.clone());
                }
                index = index.saturating_add(2);
                continue;
            }
            break;
        }
        index = index.saturating_add(1);
    }
}

fn split_inline_argument(arg: &str) -> Option<(&str, &str)> {
    if let Some(pair) = arg.split_once(ARG_ASSIGN_CHAR) {
        return Some(pair);
    }
    if arg.starts_with(FLAG_PREFIX_CHAR) {
        return arg.split_once(ARG_COLON_CHAR);
    }
    None
}

fn sort_and_dedup_longest_first(values: &mut Vec<String>) {
    values.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
    values.dedup();
}

fn collect_home_paths(home: Option<&str>) -> Vec<String> {
    let Some(raw_home) = home else {
        return Vec::new();
    };
    let trimmed = raw_home.trim_end_matches(PATH_SEPARATORS);
    if is_empty_or_root_path(trimmed) {
        return Vec::new();
    }
    let mut paths = vec![trimmed.to_string()];
    if trimmed.contains('\\') {
        let forward = trimmed.replace('\\', "/");
        if !is_empty_or_root_path(&forward) && forward != trimmed {
            paths.push(forward);
        }
    }
    sort_and_dedup_longest_first(&mut paths);
    paths
}

fn is_empty_or_root_path(path: &str) -> bool {
    path.is_empty() || path == "/" || path == "\\" || is_windows_drive_root(path)
}

fn is_windows_drive_root(path: &str) -> bool {
    let mut chars = path.chars();
    let Some(drive) = chars.next() else {
        return false;
    };
    let Some(colon) = chars.next() else {
        return false;
    };
    path.len() == WINDOWS_DRIVE_PREFIX_LEN && drive.is_ascii_alphabetic() && colon == ':'
}

fn collect_exact_ranges(raw: &str, values: &[String], out: &mut Vec<Replacement>) {
    for value in values {
        if value.is_empty() {
            continue;
        }
        let mut offset = 0usize;
        while let Some(tail) = raw.get(offset..) {
            let Some(rel_pos) = tail.find(value.as_str()) else {
                break;
            };
            let start = offset.saturating_add(rel_pos);
            let end = start.saturating_add(value.len());
            out.push(Replacement {
                start,
                end,
                kind: ReplacementKind::Secret,
            });
            // Advance by one char so overlapping secret matches stay covered.
            offset = start.saturating_add(next_char_len(raw, start));
        }
    }
}

fn next_char_len(text: &str, index: usize) -> usize {
    text.get(index..)
        .and_then(|rest| rest.chars().next())
        .map_or(1, char::len_utf8)
}

#[cfg(windows)]
fn collect_home_path_ranges(raw: &str, home_paths: &[String], out: &mut Vec<Replacement>) {
    if home_paths.is_empty() || raw.is_empty() {
        return;
    }
    let raw_lower: Vec<u8> = raw.bytes().map(|byte| byte.to_ascii_lowercase()).collect();
    for home in home_paths {
        if home.is_empty() {
            continue;
        }
        let needle_lower: Vec<u8> = home.bytes().map(|byte| byte.to_ascii_lowercase()).collect();
        collect_ascii_fold_matches(&raw_lower, &needle_lower, raw, out);
    }
}

#[cfg(windows)]
fn collect_ascii_fold_matches(
    haystack: &[u8],
    needle: &[u8],
    raw: &str,
    out: &mut Vec<Replacement>,
) {
    let mut offset = 0usize;
    while let Some(end) = offset.checked_add(needle.len()) {
        if end > haystack.len() {
            break;
        }
        if haystack.get(offset..end) == Some(needle)
            && raw.is_char_boundary(offset)
            && raw.is_char_boundary(end)
        {
            out.push(Replacement {
                start: offset,
                end,
                kind: ReplacementKind::HomePath,
            });
            offset = end;
        } else {
            offset = offset.saturating_add(1);
        }
    }
}

#[cfg(not(windows))]
fn collect_home_path_ranges(raw: &str, home_paths: &[String], out: &mut Vec<Replacement>) {
    for home in home_paths {
        if home.is_empty() {
            continue;
        }
        let mut offset = 0usize;
        while let Some(tail) = raw.get(offset..) {
            let Some(rel_pos) = tail.find(home.as_str()) else {
                break;
            };
            let start = offset.saturating_add(rel_pos);
            let end = start.saturating_add(home.len());
            out.push(Replacement {
                start,
                end,
                kind: ReplacementKind::HomePath,
            });
            offset = end;
        }
    }
}

fn collect_leading_trimmed_ranges(raw: &str, exact_values: &[String], out: &mut Vec<Replacement>) {
    collect_leading_secret_suffixes(raw, exact_values, out);
    collect_leading_broken_token(raw, out);
    collect_leading_odd_quote_ranges(raw, out);
}

fn collect_leading_secret_suffixes(raw: &str, exact_values: &[String], out: &mut Vec<Replacement>) {
    for secret in exact_values {
        for (byte_idx, _) in secret.char_indices().skip(1) {
            let Some(suffix) = secret.get(byte_idx..) else {
                continue;
            };
            if !suffix.is_empty() && raw.starts_with(suffix) {
                out.push(Replacement {
                    start: 0,
                    end: suffix.len(),
                    kind: ReplacementKind::Secret,
                });
                break;
            }
        }
    }
}

fn collect_leading_broken_token(raw: &str, out: &mut Vec<Replacement>) {
    let Some(first) = raw.chars().next() else {
        return;
    };
    if first.is_whitespace() {
        return;
    }
    let token_end = raw.find(char::is_whitespace).unwrap_or(raw.len());
    out.push(Replacement {
        start: 0,
        end: token_end,
        kind: ReplacementKind::Secret,
    });
}

#[derive(Default)]
struct QuoteCounts {
    plain_double_count: usize,
    plain_double_first: Option<usize>,
    plain_single_count: usize,
    plain_single_first: Option<usize>,
    escaped_double_count: usize,
    escaped_double_first: Option<usize>,
}

impl QuoteCounts {
    fn push_odd_ranges(&self, out: &mut Vec<Replacement>) {
        push_if_odd(self.plain_double_count, self.plain_double_first, out);
        push_if_odd(self.plain_single_count, self.plain_single_first, out);
        push_if_odd(self.escaped_double_count, self.escaped_double_first, out);
    }
}

fn push_if_odd(count: usize, first: Option<usize>, out: &mut Vec<Replacement>) {
    if count % 2 == 1
        && let Some(end) = first
        && end > 0
    {
        out.push(Replacement {
            start: 0,
            end,
            kind: ReplacementKind::Secret,
        });
    }
}

fn collect_leading_odd_quote_ranges(raw: &str, out: &mut Vec<Replacement>) {
    let line_end = raw.find(LINE_BREAKS).unwrap_or(raw.len());
    let Some(first_line) = raw.get(..line_end) else {
        return;
    };
    let mut counts = QuoteCounts::default();
    let mut backslashes = 0usize;
    for (byte_idx, ch) in first_line.char_indices() {
        if ch == ESCAPE_CHAR {
            backslashes = backslashes.saturating_add(1);
            continue;
        }
        let escaped = backslashes % 2 == 1;
        backslashes = 0;
        if ch == DOUBLE_QUOTE {
            if escaped {
                counts.escaped_double_count = counts.escaped_double_count.saturating_add(1);
                let quote_start = byte_idx.saturating_sub(1);
                counts.escaped_double_first.get_or_insert(quote_start);
            } else {
                counts.plain_double_count = counts.plain_double_count.saturating_add(1);
                counts.plain_double_first.get_or_insert(byte_idx);
            }
        } else if ch == SINGLE_QUOTE && !escaped {
            counts.plain_single_count = counts.plain_single_count.saturating_add(1);
            counts.plain_single_first.get_or_insert(byte_idx);
        }
    }
    counts.push_odd_ranges(out);
}

fn merge_ranges(ranges: Vec<Replacement>, text_len: usize) -> Vec<Replacement> {
    let mut valid: Vec<Replacement> = ranges
        .into_iter()
        .filter(|item| item.start < item.end && item.end <= text_len)
        .collect();
    valid.sort_by_key(|item| (item.start, Reverse(item.end), item.kind));
    let mut merged: Vec<Replacement> = Vec::with_capacity(valid.len());
    for next in valid {
        match merged.last_mut() {
            Some(last) if should_merge(last, &next) => {
                last.end = last.end.max(next.end);
                last.kind = last.kind.min(next.kind);
            }
            _ => merged.push(next),
        }
    }
    merged
}

fn should_merge(last: &Replacement, next: &Replacement) -> bool {
    next.start < last.end
        || (next.start == last.end
            && last.kind == ReplacementKind::Secret
            && next.kind == ReplacementKind::Secret)
}

fn apply_replacements(raw: &str, ranges: &[Replacement]) -> String {
    let mut output = String::with_capacity(raw.len());
    let mut copied = 0usize;
    for range in ranges {
        if let Some(gap) = raw.get(copied..range.start) {
            push_sanitized_gap(&mut output, gap);
        }
        match range.kind {
            ReplacementKind::Secret => output.push_str(SECRET_MARK),
            ReplacementKind::UnreadableUrl => output.push_str(UNREADABLE_URL_MARK),
            ReplacementKind::Strip => {}
            ReplacementKind::HomePath => output.push_str(HOME_PATH_MARK),
        }
        copied = range.end;
    }
    if let Some(tail) = raw.get(copied..) {
        push_sanitized_gap(&mut output, tail);
    }
    output
}

fn push_sanitized_gap(output: &mut String, text: &str) {
    for ch in text.chars() {
        if ch.is_control() && ch != '\t' && ch != '\n' && ch != '\r' {
            output.push(CONTROL_REPLACEMENT);
        } else {
            output.push(ch);
        }
    }
}
