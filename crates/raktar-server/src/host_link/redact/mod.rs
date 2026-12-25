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
const TRAILING_SEPARATORS: [char; 6] = [':', '=', ',', '"', '\'', '\\'];
const LEADING_WRAP_CHARS: [char; 6] = ['"', '\'', '(', '[', '{', ','];
const SENSITIVE_AUTH_SCHEMES: [&str; 2] = ["bearer", "basic"];
const SENSITIVE_TOKEN_PREFIXES: [&str; 5] = ["http://", "https://", "sk-", "ghp_", "xox"];
const DEBUG_STRUCT_NAME: &str = "ScrubConfig";
const DEBUG_EXACT_COUNT_FIELD: &str = "exact_value_count";
const DEBUG_HOME_COUNT_FIELD: &str = "home_path_count";

/// Carried redaction state when a raw front trim cuts an open secret span.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum CarryMask {
    #[default]
    None,
    UntilNewline,
    UntilHeaderEnd,
    UntilPlainQuote {
        quote: u8,
        escaped: bool,
    },
    UntilEscapedQuote {
        quote: u8,
        backslashes: usize,
    },
    UntilTokenEnd {
        pending_ws: bool,
    },
    UntilUrlEnd,
}

impl CarryMask {
    pub(crate) fn priority(self) -> u8 {
        match self {
            Self::None => 0,
            Self::UntilTokenEnd { .. } => 1,
            Self::UntilUrlEnd => 2,
            Self::UntilPlainQuote { .. } | Self::UntilEscapedQuote { .. } => 3,
            Self::UntilHeaderEnd => 4,
            Self::UntilNewline => 5,
        }
    }

    pub(crate) fn stronger(self, other: Self) -> Self {
        if other.priority() > self.priority() {
            other
        } else {
            self
        }
    }
}

/// Result of planning a context-aware raw front trim before dropping bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TrimPlan {
    pub(crate) drop_bytes: usize,
    pub(crate) carry: CarryMask,
    pub(crate) dropped_secret: bool,
    pub(crate) leading_partial_line: bool,
}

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
    pub(super) trigger_start: usize,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) trim_end: usize,
    pub(super) kind: ReplacementKind,
    pub(super) open_carry: CarryMask,
}

impl Replacement {
    fn plain(start: usize, end: usize, kind: ReplacementKind) -> Self {
        Self {
            trigger_start: start,
            start,
            end,
            trim_end: end,
            kind,
            open_carry: CarryMask::None,
        }
    }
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
        let mut exact_values: Vec<String> = environment
            .iter()
            .filter(|v| (v.sensitive || name_looks_sensitive(&v.name)) && !v.value.is_empty())
            .map(|v| v.value.clone())
            .collect();
        collect_argument_values(arguments, &mut exact_values);
        sort_and_dedup_longest_first(&mut exact_values);
        Self {
            exact_values,
            home_paths: collect_home_paths(home),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_extra_exact_value(&mut self, value: &str) {
        if !value.is_empty() {
            self.exact_values.push(value.to_string());
            sort_and_dedup_longest_first(&mut self.exact_values);
        }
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
        self.scrub_trimmed(raw, false, false)
    }

    fn collect_all_ranges(&self, raw: &str, out: &mut Vec<Replacement>) {
        collect_exact_ranges(raw, &self.exact_values, out);
        patterns::collect_pattern_ranges(raw, out);
        collect_home_path_ranges(raw, &self.home_paths, out);
    }

    /// Scrub all secret ranges against the original input in one pass.
    pub(crate) fn scrub_trimmed(
        &self,
        raw: &str,
        front_was_trimmed: bool,
        leading_partial_line: bool,
    ) -> String {
        let mut ranges = Vec::new();
        self.collect_all_ranges(raw, &mut ranges);
        if front_was_trimmed {
            collect_leading_trimmed_ranges(
                raw,
                &self.exact_values,
                leading_partial_line,
                &mut ranges,
            );
        }
        let merged = merge_ranges(ranges, raw.len());
        apply_replacements(raw, &merged)
    }

    /// Plan a context-aware raw front trim before dropping leading bytes.
    pub(crate) fn plan_raw_front_trim(&self, raw: &str, keep_chars: usize) -> TrimPlan {
        let mut drop = tail_start_byte(raw, keep_chars);
        if drop == 0 {
            return trim_plan(0, CarryMask::None, false);
        }
        let mut ranges = Vec::new();
        self.collect_all_ranges(raw, &mut ranges);
        let mut dropped_secret = false;
        advance_drop_past_ranges(&ranges, raw.len(), &mut drop, &mut dropped_secret);
        if drop == raw.len() {
            return eof_trim_plan(raw.len(), &ranges, dropped_secret);
        }
        let prev_is_break = raw
            .as_bytes()
            .get(drop.saturating_sub(1))
            .is_some_and(|&byte| byte == b'\n' || byte == b'\r');
        if !prev_is_break && !line_prefix_is_provably_safe(raw, drop, &ranges) {
            let Some(rel) = raw
                .as_bytes()
                .get(drop..)
                .and_then(|t| t.iter().position(|&b| b == b'\n' || b == b'\r'))
            else {
                return trim_plan(raw.len(), CarryMask::UntilNewline, true);
            };
            drop = drop.saturating_add(rel);
            dropped_secret = true;
            advance_drop_past_ranges(&ranges, raw.len(), &mut drop, &mut dropped_secret);
            if drop == raw.len() {
                return eof_trim_plan(raw.len(), &ranges, dropped_secret);
            }
        }
        trim_plan(drop, CarryMask::None, dropped_secret)
    }
}

pub(crate) fn tail_start_byte(text: &str, max_chars: usize) -> usize {
    if max_chars == 0 {
        return text.len();
    }
    let skip = text.chars().count().saturating_sub(max_chars);
    if skip == 0 {
        return 0;
    }
    text.char_indices()
        .nth(skip)
        .map_or(text.len(), |(index, _)| index)
}

fn trim_plan(drop_bytes: usize, carry: CarryMask, dropped_secret: bool) -> TrimPlan {
    TrimPlan {
        drop_bytes,
        carry,
        dropped_secret,
        leading_partial_line: false,
    }
}

fn eof_trim_plan(raw_len: usize, ranges: &[Replacement], dropped_secret: bool) -> TrimPlan {
    let carry = ranges
        .iter()
        .filter(|r| r.trigger_start < raw_len && r.trim_end == raw_len)
        .fold(CarryMask::None, |acc, r| acc.stronger(r.open_carry));
    trim_plan(raw_len, carry, dropped_secret || carry != CarryMask::None)
}

fn advance_drop_past_ranges(
    ranges: &[Replacement],
    raw_len: usize,
    drop: &mut usize,
    dropped_secret: &mut bool,
) {
    while let Some(next_drop) = ranges
        .iter()
        .filter(|r| r.trigger_start < *drop && *drop < r.trim_end)
        .map(|r| r.trim_end.min(raw_len))
        .max()
        .filter(|&end| end > *drop)
    {
        *drop = next_drop;
        *dropped_secret = true;
    }
}

fn line_prefix_is_provably_safe(raw: &str, drop: usize, ranges: &[Replacement]) -> bool {
    let line_start = raw
        .as_bytes()
        .get(..drop)
        .and_then(|p| p.iter().rposition(|&b| b == b'\n' || b == b'\r'))
        .map_or(0, |pos| pos.saturating_add(1));
    let mut masked: Vec<(usize, usize)> = ranges
        .iter()
        .filter(|r| r.end <= drop && r.end > line_start && r.start < drop)
        .map(|r| (r.start.max(line_start), r.end.min(drop)))
        .collect();
    masked.sort_unstable();
    let mut counts = QuoteCounts::default();
    let mut cursor = line_start;
    for (start, end) in masked {
        if start > cursor
            && let Some(gap) = raw.get(cursor..start)
        {
            scan_quotes(gap, cursor, &mut counts);
        }
        cursor = cursor.max(end);
    }
    let Some(tail) = raw.get(cursor..drop) else {
        return false;
    };
    scan_quotes(tail, cursor, &mut counts);
    !counts.has_odd() && !trailing_gap_has_sensitive_trigger(tail)
}

fn trailing_gap_has_sensitive_trigger(gap: &str) -> bool {
    let trimmed =
        gap.trim_end_matches(|ch: char| ch.is_whitespace() || TRAILING_SEPARATORS.contains(&ch));
    let Some(token) = trimmed
        .split_whitespace()
        .next_back()
        .map(|t| t.trim_start_matches(LEADING_WRAP_CHARS))
        .filter(|t| !t.is_empty())
    else {
        return false;
    };
    let lower = token.to_ascii_lowercase();
    name_looks_sensitive(token)
        || SENSITIVE_AUTH_SCHEMES
            .iter()
            .any(|scheme| lower.ends_with(scheme))
        || SENSITIVE_TOKEN_PREFIXES
            .iter()
            .any(|p| lower.starts_with(p))
}

/// Return true when a variable or flag name indicates sensitive content.
pub(crate) fn name_looks_sensitive(name: &str) -> bool {
    name.trim_start_matches(FLAG_PREFIX_CHAR)
        .to_ascii_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .any(|w| {
            w == SENSITIVE_EXACT_WORD
                || SENSITIVE_SUBSTRINGS.iter().any(|needle| w.contains(needle))
        })
}

fn collect_argument_values(arguments: &[String], out: &mut Vec<String>) {
    for (index, arg) in arguments.iter().enumerate() {
        let mut inline_matched = false;
        if let Some((left, right)) = split_inline_argument(arg)
            && name_looks_sensitive(left)
        {
            inline_matched = true;
            if !right.is_empty() {
                out.push(right.to_string());
            }
        }
        if !inline_matched
            && arg.starts_with(FLAG_PREFIX_CHAR)
            && name_looks_sensitive(arg)
            && let Some(next) = arguments.get(index.saturating_add(1))
            && !next.is_empty()
        {
            out.push(next.clone());
        }
    }
}

fn split_inline_argument(arg: &str) -> Option<(&str, &str)> {
    let sep = if arg.starts_with(FLAG_PREFIX_CHAR) {
        arg.find([ARG_ASSIGN_CHAR, ARG_COLON_CHAR])?
    } else {
        arg.find(ARG_ASSIGN_CHAR)?
    };
    Some((arg.get(..sep)?, arg.get(sep.saturating_add(1)..)?))
}

fn sort_and_dedup_longest_first(values: &mut Vec<String>) {
    values.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
    values.dedup();
}

fn collect_home_paths(home: Option<&str>) -> Vec<String> {
    let trimmed = home.unwrap_or("").trim_end_matches(PATH_SEPARATORS);
    if is_empty_or_root_path(trimmed) {
        return Vec::new();
    }
    let mut paths = vec![trimmed.to_string()];
    let forward = trimmed.replace('\\', "/");
    if forward != trimmed && !is_empty_or_root_path(&forward) {
        paths.push(forward);
    }
    sort_and_dedup_longest_first(&mut paths);
    paths
}

fn is_empty_or_root_path(path: &str) -> bool {
    let mut chars = path.chars();
    path.is_empty()
        || path == "/"
        || path == "\\"
        || matches!((chars.next(), chars.next()), (Some(d), Some(':'))
            if path.len() == WINDOWS_DRIVE_PREFIX_LEN && d.is_ascii_alphabetic())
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
            out.push(Replacement::plain(start, end, ReplacementKind::Secret));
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

fn collect_home_path_ranges(raw: &str, home_paths: &[String], out: &mut Vec<Replacement>) {
    for home in home_paths.iter().filter(|h| !h.is_empty()) {
        let mut offset = 0usize;
        while let Some(end) = offset.checked_add(home.len()).filter(|&e| e <= raw.len()) {
            let matched = raw.get(offset..end).is_some_and(|s| {
                if cfg!(windows) {
                    s.eq_ignore_ascii_case(home)
                } else {
                    s == home
                }
            });
            if matched {
                out.push(Replacement::plain(offset, end, ReplacementKind::HomePath));
                offset = end;
            } else {
                offset = offset.saturating_add(next_char_len(raw, offset));
            }
        }
    }
}

fn collect_leading_trimmed_ranges(
    raw: &str,
    exact_values: &[String],
    leading_partial_line: bool,
    out: &mut Vec<Replacement>,
) {
    for secret in exact_values {
        if let Some(s) = secret
            .char_indices()
            .skip(1)
            .filter_map(|(i, _)| secret.get(i..))
            .find(|s| !s.is_empty() && raw.starts_with(s))
        {
            out.push(Replacement::plain(0, s.len(), ReplacementKind::Secret));
        }
    }
    if raw.chars().next().is_some_and(|ch| !ch.is_whitespace()) {
        let end = raw.find(char::is_whitespace).unwrap_or(raw.len());
        out.push(Replacement::plain(0, end, ReplacementKind::Secret));
    }
    let line_end = raw.find(LINE_BREAKS).unwrap_or(raw.len());
    if let Some(first_line) = raw.get(..line_end) {
        let mut counts = QuoteCounts::default();
        scan_quotes(first_line, 0, &mut counts);
        counts.push_odd_ranges(out);
    }
    if leading_partial_line && line_end > 0 {
        out.push(Replacement::plain(0, line_end, ReplacementKind::Secret));
    }
}

#[derive(Default)]
struct QuoteCounts {
    double: (usize, Option<usize>),
    single: (usize, Option<usize>),
    esc_double: (usize, Option<usize>),
}

impl QuoteCounts {
    fn bump(slot: &mut (usize, Option<usize>), pos: usize) {
        slot.0 = slot.0.saturating_add(1);
        slot.1.get_or_insert(pos);
    }

    fn has_odd(&self) -> bool {
        self.double.0 % 2 == 1 || self.single.0 % 2 == 1 || self.esc_double.0 % 2 == 1
    }

    fn push_odd_ranges(&self, out: &mut Vec<Replacement>) {
        for (count, first) in [self.double, self.single, self.esc_double] {
            if count % 2 == 1
                && let Some(end) = first
                && end > 0
            {
                out.push(Replacement::plain(0, end, ReplacementKind::Secret));
            }
        }
    }
}

fn scan_quotes(text: &str, base_offset: usize, counts: &mut QuoteCounts) {
    let mut backslashes = 0usize;
    for (rel_idx, ch) in text.char_indices() {
        if ch == ESCAPE_CHAR {
            backslashes = backslashes.saturating_add(1);
            continue;
        }
        let escaped = backslashes % 2 == 1;
        backslashes = 0;
        let pos = base_offset.saturating_add(rel_idx);
        match (ch, escaped) {
            (DOUBLE_QUOTE, true) => {
                QuoteCounts::bump(&mut counts.esc_double, pos.saturating_sub(1));
            }
            (DOUBLE_QUOTE, false) => QuoteCounts::bump(&mut counts.double, pos),
            (SINGLE_QUOTE, false) => QuoteCounts::bump(&mut counts.single, pos),
            _ => {}
        }
    }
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
            Some(last)
                if next.start < last.end
                    || (next.start == last.end
                        && last.kind == ReplacementKind::Secret
                        && next.kind == ReplacementKind::Secret) =>
            {
                last.end = last.end.max(next.end);
                last.kind = last.kind.min(next.kind);
            }
            _ => merged.push(next),
        }
    }
    merged
}

fn apply_replacements(raw: &str, ranges: &[Replacement]) -> String {
    let mut output = String::with_capacity(raw.len());
    let mut copied = 0usize;
    for range in ranges {
        if let Some(gap) = raw.get(copied..range.start) {
            output.extend(gap.chars().map(sanitize_char));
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
        output.extend(tail.chars().map(sanitize_char));
    }
    output
}

fn sanitize_char(ch: char) -> char {
    if ch.is_control() && ch != '\t' && ch != '\n' && ch != '\r' {
        CONTROL_REPLACEMENT
    } else {
        ch
    }
}
