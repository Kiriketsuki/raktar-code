//! Pure policy and error-text rules of the provider worker.
//!
//! Rules: spec 05 B31 to B36, B129 to B132, B156, B188 to B194, B110 and B111.

use raktar_core::{
    ApprovalOutcome, ChangedPaths, RequestKind, ToolKind, approval_outcome, request_kind,
};
use raktar_messages::{ApprovalDecision, PermissionMode};
use raktar_provider_acp::{
    ApprovalDecision as DriverDecision, ApprovalToolKind, AutomaticAnswer,
    ChangedPaths as DriverChangedPaths,
};

use super::config::{
    PROMPT_ERROR_CODE_MAX_CHARS, PROMPT_ERROR_EMPTY_MESSAGE, PROMPT_ERROR_MESSAGE_MAX_CHARS,
    SECRET_MARK, UNREADABLE_URL_MARK,
};

const FIELD_KEYWORDS: [&str; 7] = [
    "access token",
    "api key",
    "authorization",
    "credential",
    "password",
    "secret",
    "token",
];
const ELLIPSIS: char = '\u{2026}';
const MAX_FIELD_LOOKBACK_BYTES: usize = 64;

pub(super) fn map_tool_kind(kind: ApprovalToolKind) -> ToolKind {
    match kind {
        ApprovalToolKind::Read => ToolKind::Read,
        ApprovalToolKind::Edit => ToolKind::Edit,
        ApprovalToolKind::Delete => ToolKind::Delete,
        ApprovalToolKind::Move => ToolKind::Move,
        ApprovalToolKind::Search => ToolKind::Search,
        ApprovalToolKind::Execute => ToolKind::Execute,
        ApprovalToolKind::Think => ToolKind::Think,
        ApprovalToolKind::SwitchMode => ToolKind::SwitchMode,
        ApprovalToolKind::Fetch => ToolKind::Fetch,
        ApprovalToolKind::Other => ToolKind::Other,
    }
}

pub(super) fn map_changed_paths(paths: &DriverChangedPaths) -> ChangedPaths {
    match paths {
        DriverChangedPaths::Known(items) => ChangedPaths::Known(items.clone()),
        DriverChangedPaths::Unknown => ChangedPaths::Unknown,
    }
}

pub(super) fn map_decision(decision: ApprovalDecision) -> DriverDecision {
    match decision {
        ApprovalDecision::Approve => DriverDecision::Approve,
        ApprovalDecision::Decline => DriverDecision::Decline,
    }
}

pub(super) fn outcome_for(
    mode: PermissionMode,
    tool_kind: ApprovalToolKind,
    changed_paths: &DriverChangedPaths,
    against_paths: &DriverChangedPaths,
    folder: &str,
    policy_denied: bool,
) -> ApprovalOutcome {
    let core_kind = map_tool_kind(tool_kind);
    if !needs_path_resolution(mode, core_kind, policy_denied) {
        return approval_outcome(
            mode,
            core_kind,
            &ChangedPaths::Unknown,
            folder,
            policy_denied,
        );
    }
    let (resolved_folder, core_paths) =
        super::paths::resolved_inputs(changed_paths, against_paths, folder);
    approval_outcome(
        mode,
        core_kind,
        &core_paths,
        &resolved_folder,
        policy_denied,
    )
}

pub(super) async fn outcome_for_offloaded(
    mode: PermissionMode,
    tool_kind: ApprovalToolKind,
    changed_paths: &DriverChangedPaths,
    against_paths: &DriverChangedPaths,
    folder: &str,
    policy_denied: bool,
) -> ApprovalOutcome {
    let core_kind = map_tool_kind(tool_kind);
    if !needs_path_resolution(mode, core_kind, policy_denied) {
        return approval_outcome(
            mode,
            core_kind,
            &ChangedPaths::Unknown,
            folder,
            policy_denied,
        );
    }
    let changed = changed_paths.clone();
    let against = against_paths.clone();
    let folder = folder.to_owned();
    tokio::task::spawn_blocking(move || {
        outcome_for(mode, tool_kind, &changed, &against, &folder, policy_denied)
    })
    .await
    .unwrap_or_else(|_| {
        approval_outcome(mode, core_kind, &ChangedPaths::Unknown, "", policy_denied)
    })
}

fn needs_path_resolution(mode: PermissionMode, core_kind: ToolKind, policy_denied: bool) -> bool {
    !policy_denied
        && mode == PermissionMode::AcceptEdits
        && request_kind(core_kind) == RequestKind::FileChange
}

pub(super) fn automatic_answer(outcome: ApprovalOutcome) -> Option<AutomaticAnswer> {
    match outcome {
        ApprovalOutcome::ApproveWithoutPerson => Some(AutomaticAnswer::Allow),
        ApprovalOutcome::DeclineByPolicy => Some(AutomaticAnswer::Deny),
        ApprovalOutcome::Request => None,
    }
}

pub(super) fn request_kind_for(tool_kind: ApprovalToolKind) -> RequestKind {
    request_kind(map_tool_kind(tool_kind))
}

pub(super) fn request_kind_text(kind: RequestKind) -> &'static str {
    match kind {
        RequestKind::Command => raktar_messages::REQUEST_KIND_COMMAND,
        RequestKind::FileChange => raktar_messages::REQUEST_KIND_FILE_CHANGE,
        RequestKind::FileRead => raktar_messages::REQUEST_KIND_FILE_READ,
    }
}

pub(super) fn clean_error_message(raw_message: &str) -> String {
    let cleaned = clean_agent_text(raw_message);
    let limited = limit_with_ellipsis(&cleaned, PROMPT_ERROR_MESSAGE_MAX_CHARS);
    if limited.trim().is_empty() {
        PROMPT_ERROR_EMPTY_MESSAGE.to_string()
    } else {
        limited
    }
}

pub(super) fn clean_error_code(raw_code: &str) -> String {
    let cleaned = clean_agent_text(raw_code);
    limit_without_ellipsis(&cleaned, PROMPT_ERROR_CODE_MAX_CHARS)
}

/// Spec 05 B130 and B131: clean agent error text.
fn clean_agent_text(raw: &str) -> String {
    let controls = replace_control_characters(raw);
    let urls = strip_url_private_parts(&controls);
    let words = mask_after_words(&urls, &["bearer", "basic"]);
    let prefixes = mask_prefixed_tokens(&words, "sk-");
    mask_field_values(&prefixes)
}

fn replace_control_characters(raw: &str) -> String {
    let mut output = String::with_capacity(raw.len());
    for character in raw.chars() {
        if character.is_control() && character != '\t' && character != '\n' && character != '\r' {
            output.push(' ');
        } else {
            output.push(character);
        }
    }
    output
}

fn strip_url_private_parts(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = String::with_capacity(text.len());
    let mut index = 0usize;
    let mut copied = 0usize;
    while index < bytes.len() {
        let Some((scheme_end, scheme_len)) = scheme_at(bytes, index) else {
            index += next_char_len(text, index);
            continue;
        };
        let end = url_end(bytes, scheme_end);
        output.push_str(text.get(copied..index).unwrap_or_default());
        let candidate = text.get(index..end).unwrap_or_default();
        let cleaned = clean_one_url(candidate, scheme_len);
        output.push_str(&cleaned);
        index = end;
        copied = end;
    }
    output.push_str(text.get(copied..).unwrap_or_default());
    output
}

fn scheme_at(bytes: &[u8], index: usize) -> Option<(usize, usize)> {
    let schemes: [(&[u8], usize); 2] = [(b"https://", 8usize), (b"http://", 7usize)];
    for (scheme, length) in schemes {
        if index + length <= bytes.len()
            && bytes
                .get(index..index + length)
                .is_some_and(|part| part.eq_ignore_ascii_case(scheme))
        {
            return Some((index + length, length));
        }
    }
    None
}

fn next_char_len(text: &str, index: usize) -> usize {
    text.get(index..)
        .and_then(|rest| rest.chars().next())
        .map_or(1, char::len_utf8)
}

fn url_end(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while let Some(byte) = bytes.get(end) {
        if byte.is_ascii_whitespace()
            || matches!(*byte, b'"' | b'\'' | b'<' | b'>' | b')' | b']' | b'}')
        {
            break;
        }
        end += 1;
    }
    end
}

fn clean_one_url(candidate: &str, scheme_len: usize) -> String {
    let Some(rest) = candidate.get(scheme_len..) else {
        return UNREADABLE_URL_MARK.to_string();
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = rest.get(..authority_end).unwrap_or_default();
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if host_port.is_empty()
        || host_port
            .bytes()
            .any(|byte| !byte.is_ascii_graphic() || matches!(byte, b'@'))
        || host_port.contains('[') != host_port.contains(']')
    {
        return UNREADABLE_URL_MARK.to_string();
    }
    let path = rest
        .get(authority_end..)
        .unwrap_or_default()
        .split(['?', '#'])
        .next()
        .unwrap_or_default();
    let scheme = candidate.get(..scheme_len).unwrap_or_default();
    format!("{scheme}{host_port}{path}")
}

fn mask_after_words(text: &str, words: &[&str]) -> String {
    let bytes = text.as_bytes();
    let mut output = String::with_capacity(text.len());
    let mut index = 0usize;
    let mut copied = 0usize;
    while index < bytes.len() {
        let Some(word_len) = word_at(text.as_bytes(), index, words) else {
            index += next_char_len(text, index);
            continue;
        };
        let mut value_start = index + word_len;
        while bytes.get(value_start).is_some_and(u8::is_ascii_whitespace) {
            value_start += 1;
        }
        if value_start == index + word_len {
            index += word_len;
            continue;
        }
        let value_end = token_end(bytes, value_start);
        if value_end == value_start {
            index = value_start;
            continue;
        }
        output.push_str(text.get(copied..value_start).unwrap_or_default());
        output.push_str(SECRET_MARK);
        copied = value_end;
        index = value_end;
    }
    output.push_str(text.get(copied..).unwrap_or_default());
    output
}

fn word_at(bytes: &[u8], index: usize, words: &[&str]) -> Option<usize> {
    if index > 0
        && bytes
            .get(index - 1)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    {
        return None;
    }
    for word in words {
        let length = word.len();
        if index + length <= bytes.len()
            && bytes
                .get(index..index + length)
                .is_some_and(|part| part.eq_ignore_ascii_case(word.as_bytes()))
            && !bytes
                .get(index + length)
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            return Some(length);
        }
    }
    None
}

fn token_end(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while let Some(byte) = bytes.get(end) {
        if byte.is_ascii_whitespace()
            || matches!(
                *byte,
                b',' | b';' | b'&' | b'"' | b'\'' | b'>' | b')' | b'}'
            )
        {
            break;
        }
        end += 1;
    }
    end
}

fn mask_prefixed_tokens(text: &str, prefix: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = String::with_capacity(text.len());
    let mut index = 0usize;
    let mut copied = 0usize;
    while index < bytes.len() {
        let token_start = index;
        let end = token_end(bytes, token_start);
        if end > token_start {
            let token = text.get(token_start..end).unwrap_or_default();
            if token.starts_with(prefix) {
                output.push_str(text.get(copied..token_start).unwrap_or_default());
                output.push_str(SECRET_MARK);
                copied = end;
            }
            index = end;
        } else {
            index += next_char_len(text, index);
        }
    }
    output.push_str(text.get(copied..).unwrap_or_default());
    output
}

fn mask_field_values(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = String::with_capacity(text.len());
    let mut index = 0usize;
    let mut copied = 0usize;
    while index < bytes.len() {
        if !bytes
            .get(index)
            .is_some_and(|byte| *byte == b':' || *byte == b'=')
        {
            index += next_char_len(text, index);
            continue;
        }
        if !field_name_before(text, index) {
            index += 1;
            continue;
        }
        let mut value_start = index + 1;
        while bytes
            .get(value_start)
            .is_some_and(|byte| byte.is_ascii_whitespace() || *byte == b'"' || *byte == b'\'')
        {
            value_start += 1;
        }
        let value_end = token_end(bytes, value_start);
        if value_end == value_start {
            index = value_start.max(index + 1);
            continue;
        }
        let value = text.get(value_start..value_end).unwrap_or_default();
        if value != SECRET_MARK {
            output.push_str(text.get(copied..value_start).unwrap_or_default());
            output.push_str(SECRET_MARK);
            copied = value_end;
        }
        index = value_end;
    }
    output.push_str(text.get(copied..).unwrap_or_default());
    output
}

fn field_name_before(text: &str, separator: usize) -> bool {
    let start = separator.saturating_sub(MAX_FIELD_LOOKBACK_BYTES);
    let start = floor_char_boundary(text, start);
    let fragment = text.get(start..separator).unwrap_or_default();
    let tail: String = fragment
        .chars()
        .rev()
        .take_while(|character| {
            character.is_ascii_alphanumeric()
                || *character == ' '
                || *character == '_'
                || *character == '-'
                || *character == '"'
                || *character == '\''
        })
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    let normalized = trim_field_quotes(&tail)
        .to_ascii_lowercase()
        .replace(['_', '-'], " ");
    if normalized.is_empty() {
        return false;
    }
    FIELD_KEYWORDS
        .iter()
        .any(|keyword| normalized == *keyword || normalized.ends_with(&format!(" {keyword}")))
        || FIELD_KEYWORDS
            .iter()
            .any(|keyword| normalized.ends_with(keyword) && normalized.len() <= keyword.len() + 2)
}

fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn trim_field_quotes(value: &str) -> &str {
    value.trim_matches(|character: char| character == '"' || character == '\'' || character == ' ')
}

pub(super) fn limit_with_ellipsis(text: &str, limit: usize) -> String {
    if text.encode_utf16().count() <= limit {
        return text.to_string();
    }
    if limit == 0 {
        return String::new();
    }
    let budget = limit.saturating_sub(1);
    let mut output = String::new();
    let mut units = 0usize;
    for cluster in grapheme_clusters(text) {
        let cluster_units = cluster.encode_utf16().count();
        if units + cluster_units > budget {
            break;
        }
        output.push_str(cluster);
        units += cluster_units;
    }
    output.push(ELLIPSIS);
    output
}

fn limit_without_ellipsis(text: &str, limit: usize) -> String {
    let mut output = String::new();
    let mut units = 0usize;
    for cluster in grapheme_clusters(text) {
        let cluster_units = cluster.encode_utf16().count();
        if units + cluster_units > limit {
            break;
        }
        output.push_str(cluster);
        units += cluster_units;
    }
    output
}

fn grapheme_clusters(text: &str) -> Vec<&str> {
    let mut clusters = Vec::new();
    let mut indices = text.char_indices().peekable();
    while let Some((start, first)) = indices.next() {
        let mut end = start + first.len_utf8();
        if is_regional_indicator(first)
            && indices
                .peek()
                .is_some_and(|(_, next)| is_regional_indicator(*next))
            && let Some((index, next)) = indices.next()
        {
            end = index + next.len_utf8();
        }
        while let Some((index, next)) = indices.peek().copied() {
            if is_cluster_extension(next) {
                end = index + next.len_utf8();
                indices.next();
                if next == '\u{200D}'
                    && let Some((join_index, joined)) = indices.next()
                {
                    end = join_index + joined.len_utf8();
                }
            } else {
                break;
            }
        }
        clusters.push(text.get(start..end).unwrap_or_default());
    }
    clusters
}

fn is_regional_indicator(character: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&character)
}

fn is_cluster_extension(character: char) -> bool {
    character == '\u{200D}'
        || ('\u{FE00}'..='\u{FE0F}').contains(&character)
        || ('\u{1AB0}'..='\u{1AFF}').contains(&character)
        || ('\u{1DC0}'..='\u{1DFF}').contains(&character)
        || ('\u{20D0}'..='\u{20FF}').contains(&character)
        || ('\u{FE20}'..='\u{FE2F}').contains(&character)
        || ('\u{0300}'..='\u{036F}').contains(&character)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b130_replaces_control_characters_but_keeps_tab_and_line_ends() {
        assert_eq!(
            clean_agent_text("a\tb\nc\r\u{0001}d"),
            "a\tb\nc\r d".to_string()
        );
    }

    #[test]
    fn b130_removes_url_private_parts_and_marks_unreadable_urls() {
        let cleaned = clean_agent_text(
            "See https://user:pass@example.com:8080/path?q=1#frag and http://[bad",
        );
        assert!(cleaned.contains("https://example.com:8080/path"));
        assert!(!cleaned.contains("user"));
        assert!(!cleaned.contains("pass"));
        assert!(!cleaned.contains("q=1"));
        assert!(!cleaned.contains("frag"));
        assert!(cleaned.contains(UNREADABLE_URL_MARK));
    }

    #[test]
    fn b131_masks_known_secret_forms() {
        let cleaned = clean_agent_text(
            "Bearer abc123 Basic xyz456 sk-live-1 password=hunter2 api_key: key123 token: tok1",
        );
        assert!(!cleaned.contains("abc123"));
        assert!(!cleaned.contains("xyz456"));
        assert!(!cleaned.contains("sk-live-1"));
        assert!(!cleaned.contains("hunter2"));
        assert!(!cleaned.contains("key123"));
        assert!(!cleaned.contains("tok1"));
        assert!(cleaned.matches(SECRET_MARK).count() >= 6);
    }

    #[test]
    fn b132_message_limit_and_empty_message() {
        assert_eq!(clean_error_message(""), PROMPT_ERROR_EMPTY_MESSAGE);
        let long = format!("{}\u{1F600}tail", "a".repeat(4_094));
        let cleaned = clean_error_message(&long);
        assert_eq!(cleaned, format!("{}\u{2026}", "a".repeat(4_094)));
        assert!(cleaned.encode_utf16().count() <= PROMPT_ERROR_MESSAGE_MAX_CHARS);
    }

    #[test]
    fn b132_code_limit() {
        let code = "c".repeat(200);
        let cleaned = clean_error_code(&code);
        assert_eq!(cleaned.encode_utf16().count(), PROMPT_ERROR_CODE_MAX_CHARS);
    }
}
