//! Pure parsing rules for web links, inert addresses and path references.

pub use crate::message_text_link_lists::{
    KNOWN_FILE_ENDINGS, KNOWN_FILE_NAMES, KNOWN_HOST_TLDS, KNOWN_TOP_FOLDERS, is_unsafe_link_char,
};
use crate::message_text_link_lists::{has_known_host_tld, is_known_file_name, is_known_top_folder};

pub const WEB_SCHEMES: &[&str] = &["http:", "https:"];
pub const INERT_SCHEMES: &[&str] = &["mailto:", "irc:", "ircs:", "xmpp:"];
pub const FILE_SCHEME: &str = "file:";

pub const BARE_RELATIVE_DISALLOWED_CHARS: &[char] = &['&', '\'', ',', '!', '%', '='];
pub const ELLIPSIS_SEGMENT: &str = "...";

const WEB_URL_PREFIXES: &[&str] = &["http://", "https://"];
const RELATIVE_OR_HOME_PREFIXES: &[&str] = &["./", "../", ".\\", "..\\", "~/", "~\\"];
const ROOT_ONLY_VALUES: &[&str] = &[
    "/", "\\", ".", "./", ".\\", "..", "../", "..\\", "~", "~/", "~\\",
];
const TRAILING_PUNCT_CHARS: &[char] = &['.', ',', ';', ':', '!', '?', '\'', '"'];
const PLAIN_TEXT_OPEN_CHARS: &[char] = &['(', '[', '{', '"', '\'', '<', ',', ';', '='];
const LOCALHOST: &str = "localhost";
const LOCALHOST_SLASH: &str = "localhost/";
const MAX_COLON_CANDIDATES: usize = 3;
const IPV4_PART_COUNT: usize = 4;
const DOUBLE_SLASH_LEN: usize = 2;
const WINDOWS_DRIVE_LEN: usize = 2;
const WINDOWS_DRIVE_ROOT_LEN: usize = 3;
const HEX_RADIX_SHIFT: u8 = 4;
const HEX_DIGIT_COUNT: usize = 2;
const MIN_VERSION_PARTS: usize = 2;

/// Options that control host-dependent link and path parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkParseOptions {
    pub allow_windows_drives: bool,
}

// On Linux cfg!(windows) is false, while on Windows it is true.
#[allow(clippy::derivable_impls)]
impl Default for LinkParseOptions {
    fn default() -> Self {
        Self {
            allow_windows_drives: cfg!(windows),
        }
    }
}

/// Parsed file path target with an optional first line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathTarget {
    pub path: String,
    pub line: Option<u32>,
    pub line_suffix: String,
    pub hint: String,
}

/// Result of classifying a Markdown link destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkClassification {
    Web { url: String },
    Inert { address: String },
    Path(PathTarget),
    PlainText,
}

/// Segment emitted while scanning plain message text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlainTextPiece {
    Text(String),
    WebLink(String),
    Path(PathTarget),
}

/// Splits a trailing B57 line suffix from a path candidate.
pub fn split_line_target(input: &str) -> (&str, Option<u32>, &str) {
    if let Some(hash_index) = input.rfind('#')
        && hash_index > 0
        && let Some((prefix, suffix)) = input.split_at_checked(hash_index)
        && let Some(rest) = suffix.strip_prefix("#L")
        && let Some(line) = parse_line_range(rest, "-L", 'C')
    {
        return (prefix, Some(line), suffix);
    }
    split_colon_line_target(input)
}

/// Classifies a Markdown link destination under B50, B52, B53, B56 and B57.
pub fn classify_markdown_link(destination: &str, options: LinkParseOptions) -> LinkClassification {
    if destination.chars().any(is_unsafe_link_char) {
        return LinkClassification::PlainText;
    }
    let trimmed =
        destination.trim_matches(|ch: char| ch.is_whitespace() || is_unsafe_link_char(ch));
    if trimmed.is_empty() {
        return LinkClassification::Inert {
            address: String::new(),
        };
    }
    if has_obfuscated_scheme(trimmed) {
        return LinkClassification::PlainText;
    }
    if starts_with_any_ci(trimmed, WEB_SCHEMES) {
        if !is_valid_web_destination(trimmed) {
            return LinkClassification::PlainText;
        }
        return LinkClassification::Web {
            url: trimmed.to_owned(),
        };
    }
    if starts_with_ci(trimmed, FILE_SCHEME) {
        return classify_file_uri(trimmed);
    }
    if starts_with_any_ci(trimmed, INERT_SCHEMES) {
        return LinkClassification::Inert {
            address: trimmed.to_owned(),
        };
    }
    let is_win_drive = options.allow_windows_drives && has_windows_drive(trimmed);
    if !is_win_drive && starts_with_disallowed_scheme(trimmed) {
        return LinkClassification::PlainText;
    }
    if let Some(target) = parse_markdown_link_path(trimmed, options) {
        return LinkClassification::Path(target);
    }
    LinkClassification::Inert {
        address: trimmed.to_owned(),
    }
}

/// Parses inline code as a path target under B53, B54, B55 and B57.
pub fn parse_inline_code_path(code: &str, options: LinkParseOptions) -> Option<PathTarget> {
    if code.is_empty()
        || code
            .chars()
            .any(|ch| ch.is_whitespace() || is_unsafe_link_char(ch))
    {
        return None;
    }
    if starts_with_host_name(code) || starts_with_env_var(code) {
        return None;
    }
    let is_win_drive = options.allow_windows_drives && has_windows_drive(code);
    if !is_win_drive && starts_with_disallowed_scheme(code) {
        return None;
    }
    let (path, line, line_suffix) = split_line_target(code);
    if is_rejected_path_body(path) {
        return None;
    }
    let has_explicit_prefix =
        starts_with_relative_or_home(path) || is_win_drive || path.starts_with('/');
    if !has_explicit_prefix && violates_bare_relative_rule(path) {
        return None;
    }
    if !matches_b54_path(path, line, options) {
        return None;
    }
    Some(build_path_target(path, line, line_suffix))
}

/// Scans plain text for bare web URLs and absolute paths with file names.
pub fn scan_plain_text(text: &str, options: LinkParseOptions) -> Vec<PlainTextPiece> {
    let mut pieces = Vec::new();
    let mut cursor = 0;
    let mut plain_start = 0;
    let mut prev_char: Option<char> = None;

    while cursor < text.len() {
        let Some(rest) = text.get(cursor..) else {
            break;
        };
        if let Some((piece, consumed)) = match_plain_token(rest, prev_char, options) {
            if plain_start < cursor
                && let Some(prefix) = text.get(plain_start..cursor)
            {
                push_plain_text(&mut pieces, prefix);
            }
            pieces.push(piece);
            prev_char = rest.get(..consumed).and_then(|s| s.chars().next_back());
            cursor = cursor.saturating_add(consumed);
            plain_start = cursor;
            continue;
        }
        let Some(ch) = rest.chars().next() else {
            break;
        };
        prev_char = Some(ch);
        cursor = cursor.saturating_add(ch.len_utf8());
    }
    if plain_start < text.len()
        && let Some(tail) = text.get(plain_start..)
    {
        push_plain_text(&mut pieces, tail);
    }
    pieces
}

/// Returns true when the visible words of a link look like a path.
pub fn words_look_like_path(words: &str, options: LinkParseOptions) -> bool {
    let trimmed = words.trim();
    if trimmed.is_empty()
        || trimmed
            .chars()
            .any(|ch| ch.is_whitespace() || is_unsafe_link_char(ch))
    {
        return false;
    }
    if parse_inline_code_path(trimmed, options).is_some() {
        return true;
    }
    let (path, _line, _suffix) = split_line_target(trimmed);
    !has_path_separator(path)
        && !is_rejected_path_body(path)
        && !starts_with_env_var(path)
        && !starts_with_host_name(path)
        && is_known_file_name(path)
}

fn classify_file_uri(raw: &str) -> LinkClassification {
    let Some(decoded) = strip_file_scheme(raw) else {
        return LinkClassification::Inert {
            address: raw.to_owned(),
        };
    };
    if decoded.chars().any(is_unsafe_link_char) {
        return LinkClassification::PlainText;
    }
    let (path, line, line_suffix) = split_line_target(&decoded);
    if path.is_empty() {
        return LinkClassification::Inert {
            address: raw.to_owned(),
        };
    }
    LinkClassification::Path(build_path_target(path, line, line_suffix))
}

fn parse_markdown_link_path(trimmed: &str, options: LinkParseOptions) -> Option<PathTarget> {
    if trimmed.starts_with('#') || starts_with_host_name(trimmed) || starts_with_env_var(trimmed) {
        return None;
    }
    let (path, line, line_suffix) = split_line_target(trimmed);
    if is_rejected_path_body(path) {
        return None;
    }
    let is_b54 = matches_b54_path(path, line, options);
    let is_file_alone = is_known_file_name(trailing_segment_exact(path));
    let is_relative_with_sep =
        !path.starts_with('/') && !path.starts_with('\\') && has_path_separator(path);
    if is_b54 || is_file_alone || is_relative_with_sep {
        return Some(build_path_target(path, line, line_suffix));
    }
    None
}

fn matches_b54_path(path: &str, line: Option<u32>, options: LinkParseOptions) -> bool {
    if starts_with_relative_or_home(path) {
        return true;
    }
    if options.allow_windows_drives && has_windows_drive(path) {
        return true;
    }
    let trailing = trailing_segment_exact(path);
    let is_file = is_known_file_name(trailing);
    if path.starts_with('/') {
        let known_top = first_path_segment(path).is_some_and(is_known_top_folder);
        return known_top || line.is_some() || is_file;
    }
    (has_path_separator(path) || line.is_some()) && is_file
}

fn is_rejected_path_body(path: &str) -> bool {
    path.is_empty()
        || is_root_only(path)
        || path.contains('#')
        || path.contains('?')
        || has_ellipsis_segment(path)
        || last_non_empty_segment(path).is_some_and(is_version_number)
}

fn violates_bare_relative_rule(path: &str) -> bool {
    path.ends_with('/')
        || path.ends_with('\\')
        || path
            .chars()
            .any(|ch| BARE_RELATIVE_DISALLOWED_CHARS.contains(&ch))
}

fn build_path_target(path: &str, line: Option<u32>, line_suffix: &str) -> PathTarget {
    PathTarget {
        path: path.to_owned(),
        line,
        line_suffix: line_suffix.to_owned(),
        hint: format!("{path}{line_suffix}"),
    }
}

fn match_plain_token(
    rest: &str,
    prev_char: Option<char>,
    options: LinkParseOptions,
) -> Option<(PlainTextPiece, usize)> {
    let url_boundary = prev_char.is_none()
        || prev_char.is_some_and(|ch| is_plain_text_open_boundary(ch) || ch == ':');
    if url_boundary && let Some(len) = match_bare_web_url(rest) {
        let url = rest.get(..len)?;
        return Some((PlainTextPiece::WebLink(url.to_owned()), len));
    }
    let path_boundary = prev_char.is_none() || prev_char.is_some_and(is_plain_text_open_boundary);
    if path_boundary && let Some((target, len)) = match_plain_text_path(rest, options) {
        return Some((PlainTextPiece::Path(target), len));
    }
    None
}

fn is_plain_text_open_boundary(ch: char) -> bool {
    ch.is_whitespace() || PLAIN_TEXT_OPEN_CHARS.contains(&ch)
}

fn match_bare_web_url(rest: &str) -> Option<usize> {
    let prefix = WEB_URL_PREFIXES
        .iter()
        .copied()
        .find(|candidate| starts_with_ci(rest, candidate))?;
    let end = rest
        .find(|ch: char| ch.is_whitespace() || is_unsafe_link_char(ch))
        .unwrap_or(rest.len());
    let raw = rest.get(..end)?;
    let trimmed = strip_trailing_punctuation(raw);
    if trimmed.len() <= prefix.len() {
        return None;
    }
    Some(trimmed.len())
}

fn match_plain_text_path(rest: &str, options: LinkParseOptions) -> Option<(PathTarget, usize)> {
    let is_win_drive = options.allow_windows_drives && has_windows_drive(rest);
    let is_abs_slash = rest.starts_with('/') && !rest.starts_with("//");
    if !is_win_drive && !is_abs_slash {
        return None;
    }
    let end = rest
        .find(|ch: char| ch.is_whitespace() || is_unsafe_link_char(ch))
        .unwrap_or(rest.len());
    let raw = rest.get(..end)?;
    let trimmed = strip_trailing_punctuation(raw);
    let (path, line, line_suffix) = split_line_target(trimmed);
    if is_rejected_path_body(path) || !is_known_file_name(trailing_segment_exact(path)) {
        return None;
    }
    if !is_win_drive && !first_path_segment(path).is_some_and(is_known_top_folder) {
        return None;
    }
    Some((build_path_target(path, line, line_suffix), trimmed.len()))
}

fn strip_trailing_punctuation(token: &str) -> &str {
    let mut current = token;
    while let Some(last) = current.chars().next_back() {
        let should_strip = TRAILING_PUNCT_CHARS.contains(&last)
            || is_unmatched_close(current, last, '(', ')')
            || is_unmatched_close(current, last, '[', ']')
            || is_unmatched_close(current, last, '{', '}')
            || is_unmatched_close(current, last, '<', '>');
        if !should_strip {
            break;
        }
        let next_len = current.len().saturating_sub(last.len_utf8());
        let Some(shorter) = current.get(..next_len) else {
            break;
        };
        current = shorter;
    }
    current
}

fn is_unmatched_close(text: &str, last: char, open: char, close: char) -> bool {
    if last != close {
        return false;
    }
    let opens = text.chars().filter(|&ch| ch == open).count();
    let closes = text.chars().filter(|&ch| ch == close).count();
    closes > opens
}

fn push_plain_text(pieces: &mut Vec<PlainTextPiece>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(PlainTextPiece::Text(existing)) = pieces.last_mut() {
        existing.push_str(text);
        return;
    }
    pieces.push(PlainTextPiece::Text(text.to_owned()));
}

fn split_colon_line_target(input: &str) -> (&str, Option<u32>, &str) {
    let mut positions = [0usize; MAX_COLON_CANDIDATES];
    let mut count = 0usize;
    for (index, _) in input.rmatch_indices(':') {
        if count >= MAX_COLON_CANDIDATES {
            break;
        }
        if let Some(slot) = positions.get_mut(count) {
            *slot = index;
            count += 1;
        }
    }
    for &index in positions.iter().take(count).rev() {
        let Some((prefix, suffix)) = input.split_at_checked(index) else {
            continue;
        };
        if !is_valid_colon_prefix(prefix) {
            continue;
        }
        if has_colon_line_shape(suffix) {
            if let Some(rest) = suffix.strip_prefix(':')
                && let Some(line) = parse_line_range(rest, "-", ':')
            {
                return (prefix, Some(line), suffix);
            }
            return (input, None, "");
        }
    }
    (input, None, "")
}

fn is_valid_colon_prefix(prefix: &str) -> bool {
    if prefix.is_empty() || prefix.ends_with(':') {
        return false;
    }
    // Single-letter prefixes match Windows drive-relative paths like C:12.
    let is_single_letter = prefix.len() == 1
        && prefix
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic);
    !is_single_letter
}

fn parse_line_range(rest: &str, range_sep: &str, col_sep: char) -> Option<u32> {
    let (left, right) = rest
        .split_once(range_sep)
        .map_or((rest, None), |(a, b)| (a, Some(b)));
    let line = parse_line_col_part(left, col_sep).filter(|&value| value > 0)?;
    if let Some(end_part) = right {
        let _end_line = parse_line_col_part(end_part, col_sep)?;
    }
    Some(line)
}

fn parse_line_col_part(part: &str, col_sep: char) -> Option<u32> {
    let (line_digits, col_digits) = part
        .split_once(col_sep)
        .map_or((part, None), |(l, c)| (l, Some(c)));
    let line = parse_u32_digits(line_digits)?;
    if let Some(digits) = col_digits {
        let _col = parse_u32_digits(digits)?;
    }
    Some(line)
}

fn has_colon_line_shape(suffix: &str) -> bool {
    let Some(rest) = suffix.strip_prefix(':') else {
        return false;
    };
    let is_part = |part: &str| match part.split_once(':') {
        Some((line, col)) => is_ascii_digits(line) && is_ascii_digits(col),
        None => is_ascii_digits(part),
    };
    match rest.split_once('-') {
        Some((left, right)) => is_part(left) && is_part(right),
        None => is_part(rest),
    }
}

fn is_ascii_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn parse_u32_digits(text: &str) -> Option<u32> {
    if !is_ascii_digits(text) {
        return None;
    }
    text.parse::<u32>().ok()
}

fn strip_file_scheme(raw: &str) -> Option<String> {
    let after_scheme = raw.get(FILE_SCHEME.len()..)?;
    let decoded = percent_decode_utf8(after_scheme);
    let normalized = if let Some(triple) = decoded.strip_prefix("///") {
        if has_windows_drive(triple) {
            triple
        } else {
            decoded.get(DOUBLE_SLASH_LEN..)?
        }
    } else if let Some(after_slashes) = decoded.strip_prefix("//") {
        if starts_with_ci(after_slashes, LOCALHOST_SLASH) {
            after_slashes.get(LOCALHOST.len()..)?
        } else if after_slashes.is_empty() {
            return None;
        } else {
            &decoded
        }
    } else {
        &decoded
    };
    if normalized.is_empty() {
        return None;
    }
    Some(normalized.to_owned())
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        if byte == b'%'
            && let Some(hi) = bytes.get(index + 1).copied().and_then(hex_value)
            && let Some(lo) = bytes
                .get(index + HEX_DIGIT_COUNT)
                .copied()
                .and_then(hex_value)
        {
            out.push((hi << HEX_RADIX_SHIFT) | lo);
            index += HEX_DIGIT_COUNT + 1;
            continue;
        }
        out.push(byte);
        index += 1;
    }
    match String::from_utf8(out) {
        Ok(decoded) => decoded,
        Err(_) => input.to_owned(),
    }
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn starts_with_disallowed_scheme(text: &str) -> bool {
    if extract_scheme(text).is_none() {
        return false;
    }
    if starts_with_any_ci(text, WEB_SCHEMES)
        || starts_with_any_ci(text, INERT_SCHEMES)
        || starts_with_ci(text, FILE_SCHEME)
    {
        return true;
    }
    // Keep known file names with line suffixes such as Makefile:3 and foo.rs:12.
    !is_known_file_with_line_target(text)
}

fn is_known_file_with_line_target(text: &str) -> bool {
    let (path, line, _suffix) = split_line_target(text);
    line.is_some() && !has_path_separator(path) && !path.contains(':') && is_known_file_name(path)
}

fn is_valid_web_destination(text: &str) -> bool {
    !text
        .chars()
        .any(|ch| ch.is_whitespace() || is_unsafe_link_char(ch))
}

fn has_obfuscated_scheme(text: &str) -> bool {
    if is_known_file_with_line_target(text) {
        return false;
    }
    let Some((before_colon, _)) = text.split_once(':') else {
        return false;
    };
    if !before_colon
        .chars()
        .any(|ch| ch.is_whitespace() || is_unsafe_link_char(ch))
    {
        return false;
    }
    let mut cleaned = String::new();
    for ch in before_colon.chars() {
        if ch.is_whitespace() || is_unsafe_link_char(ch) {
            continue;
        }
        cleaned.push(ch);
    }
    let bytes = cleaned.as_bytes();
    bytes.len() > 1
        && bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes
            .iter()
            .skip(1)
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'.' | b'-'))
}

fn extract_scheme(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    let first = bytes.first()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    for (index, &byte) in bytes.iter().enumerate().skip(1) {
        if byte == b':' {
            return text.get(..=index);
        }
        let valid = byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'.' | b'-');
        if !valid {
            return None;
        }
    }
    None
}

fn has_windows_drive(text: &str) -> bool {
    let bytes = text.as_bytes();
    let is_letter = bytes.first().is_some_and(u8::is_ascii_alphabetic);
    let has_colon = bytes.get(1) == Some(&b':');
    let has_sep = matches!(bytes.get(WINDOWS_DRIVE_LEN), Some(&b'\\' | &b'/'));
    is_letter && has_colon && has_sep
}

fn is_windows_drive_root(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() == WINDOWS_DRIVE_LEN {
        return bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.get(1) == Some(&b':');
    }
    bytes.len() == WINDOWS_DRIVE_ROOT_LEN && has_windows_drive(text)
}

fn is_root_only(text: &str) -> bool {
    if ROOT_ONLY_VALUES.contains(&text)
        || is_windows_drive_root(text)
        || text.bytes().all(|byte| matches!(byte, b'/' | b'\\'))
    {
        return true;
    }
    let body = if has_windows_drive(text) {
        text.get(WINDOWS_DRIVE_ROOT_LEN..).unwrap_or("")
    } else {
        text
    };
    body.split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .all(|segment| matches!(segment, "." | ".."))
}

fn starts_with_relative_or_home(text: &str) -> bool {
    RELATIVE_OR_HOME_PREFIXES
        .iter()
        .any(|prefix| text.starts_with(prefix))
}

fn starts_with_env_var(text: &str) -> bool {
    if let Some(after) = text.strip_prefix("${") {
        return after.contains('}');
    }
    if let Some(after) = text.strip_prefix('$') {
        return after
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_');
    }
    if let Some(after) = text.strip_prefix('%')
        && let Some((name, _rest)) = after.split_once('%')
    {
        return !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    }
    false
}

fn starts_with_host_name(text: &str) -> bool {
    if starts_with_relative_or_home(text)
        || text.starts_with('/')
        || text.starts_with('\\')
        || has_windows_drive(text)
    {
        return false;
    }
    let head = text.split(['/', '\\']).next().unwrap_or(text);
    let host = strip_port(head);
    if host.eq_ignore_ascii_case(LOCALHOST) || is_ipv4(host) {
        return true;
    }
    has_known_host_tld(host)
}

fn strip_port(head: &str) -> &str {
    match head.rsplit_once(':') {
        Some((host, port)) if is_ascii_digits(port) => host,
        _ => head,
    }
}

fn is_ipv4(host: &str) -> bool {
    let mut count = 0usize;
    for part in host.split('.') {
        if !is_ascii_digits(part) || part.parse::<u8>().is_err() {
            return false;
        }
        count += 1;
    }
    count == IPV4_PART_COUNT
}

fn is_version_number(segment: &str) -> bool {
    let trimmed = strip_version_prefix(segment);
    let base = trimmed.split(['-', '+']).next().unwrap_or(trimmed);
    let mut count = 0usize;
    for part in base.split('.') {
        if !is_ascii_digits(part) {
            return false;
        }
        count += 1;
    }
    count >= MIN_VERSION_PARTS
}

fn strip_version_prefix(segment: &str) -> &str {
    segment
        .strip_prefix(['v', 'V'])
        .filter(|rest| rest.as_bytes().first().is_some_and(u8::is_ascii_digit))
        .unwrap_or(segment)
}

fn has_path_separator(text: &str) -> bool {
    text.contains('/') || text.contains('\\')
}

fn has_ellipsis_segment(path: &str) -> bool {
    path.split(['/', '\\'])
        .any(|segment| segment == ELLIPSIS_SEGMENT)
}

fn first_path_segment(path: &str) -> Option<&str> {
    path.trim_start_matches(['/', '\\'])
        .split(['/', '\\'])
        .find(|segment| !segment.is_empty())
}

fn trailing_segment_exact(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(index) => path.get(index + 1..).unwrap_or(""),
        None => path,
    }
}

fn last_non_empty_segment(path: &str) -> Option<&str> {
    path.split(['/', '\\']).rfind(|segment| !segment.is_empty())
}

fn starts_with_any_ci(text: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|prefix| starts_with_ci(text, prefix))
}

fn starts_with_ci(text: &str, prefix: &str) -> bool {
    text.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

#[cfg(test)]
#[path = "message_text_links_tests.rs"]
mod tests;
