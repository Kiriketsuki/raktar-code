//! Pattern collectors for redacting sensitive text ranges.

use super::{Replacement, ReplacementKind, name_looks_sensitive};

const URL_SCHEMES: [&[u8]; 2] = [b"https://", b"http://"];
const SCHEME_KEYWORDS: [&[u8]; 2] = [b"bearer", b"basic"];
const TOKEN_PREFIXES: [&[u8]; 3] = [b"sk-", b"ghp_", b"xox"];
const INVITE_JOIN_PATH: &str = "/join";
const INVITE_CODE_PREFIX: &str = "code=";
const AUTHORIZATION_FIELD: &str = "authorization";
const MAX_FIELD_NAME_LOOKBACK: usize = 64;
const PLAIN_QUOTE_LEN: usize = 1;
const ESCAPED_QUOTE_LEN: usize = 2;
const ESCAPED_PAIR_LEN: usize = 2;

pub(super) fn collect_pattern_ranges(raw: &str, out: &mut Vec<Replacement>) {
    collect_urls(raw, out);
    collect_scheme_tokens(raw, out);
    collect_prefixed_tokens(raw, out);
    collect_named_fields(raw, out);
    collect_cli_flags(raw, out);
}

fn push_range(
    out: &mut Vec<Replacement>,
    raw: &str,
    start: usize,
    end: usize,
    kind: ReplacementKind,
) {
    if start < end && end <= raw.len() && raw.is_char_boundary(start) && raw.is_char_boundary(end) {
        out.push(Replacement { start, end, kind });
    }
}

fn collect_urls(raw: &str, out: &mut Vec<Replacement>) {
    let bytes = raw.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if let Some(scheme_len) = match_url_scheme(bytes, index) {
            let url_end = collect_url_at(raw, index, scheme_len, out);
            index = url_end.max(index.saturating_add(1));
            continue;
        }
        index = index.saturating_add(1);
    }
}

fn collect_url_at(
    raw: &str,
    url_start: usize,
    scheme_len: usize,
    out: &mut Vec<Replacement>,
) -> usize {
    let rest_start = url_start.saturating_add(scheme_len);
    let url_end = url_end_at(raw.as_bytes(), rest_start);
    let Some(rest) = raw.get(rest_start..url_end) else {
        return url_end;
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let Some(authority) = rest.get(..authority_end) else {
        push_range(out, raw, url_start, url_end, ReplacementKind::UnreadableUrl);
        return url_end;
    };
    let (at_index, host_port) = match authority.rsplit_once('@') {
        Some((user_info, host)) => (Some(user_info.len()), host),
        None => (None, authority),
    };
    if !is_valid_host_port(host_port) {
        push_range(out, raw, url_start, url_end, ReplacementKind::UnreadableUrl);
        return url_end;
    }
    let tail = rest.get(authority_end..).unwrap_or("");
    if is_invitation_tail(tail) {
        push_range(out, raw, url_start, url_end, ReplacementKind::Secret);
        return url_end;
    }
    if let Some(at_pos) = at_index {
        let user_end = rest_start.saturating_add(at_pos).saturating_add(1);
        push_range(out, raw, rest_start, user_end, ReplacementKind::Strip);
    }
    if let Some(qf_index) = tail.find(['?', '#']) {
        let strip_start = rest_start
            .saturating_add(authority_end)
            .saturating_add(qf_index);
        push_range(out, raw, strip_start, url_end, ReplacementKind::Strip);
    }
    url_end
}

fn url_end_at(bytes: &[u8], start: usize) -> usize {
    let mut index = start;
    while let Some(&byte) = bytes.get(index) {
        if byte.is_ascii_whitespace()
            || matches!(byte, b'"' | b'\'' | b'<' | b'>' | b')' | b']' | b'}')
            || is_escaped_quote_prefix(bytes, index)
        {
            break;
        }
        index = index.saturating_add(1);
    }
    index
}

fn is_valid_host_port(host_port: &str) -> bool {
    if host_port.is_empty()
        || !host_port.bytes().all(|byte| byte.is_ascii_graphic())
        || host_port.contains('@')
    {
        return false;
    }
    if let Some(after_open) = host_port.strip_prefix('[') {
        let Some((inside, after_close)) = after_open.split_once(']') else {
            return false;
        };
        return !inside.is_empty()
            && !inside.contains('[')
            && !after_close.contains('[')
            && !after_close.contains(']')
            && (after_close.is_empty() || after_close.starts_with(':'));
    }
    !host_port.contains('[') && !host_port.contains(']')
}

fn is_invitation_tail(tail: &str) -> bool {
    let Some((before_frag, frag)) = tail.split_once('#') else {
        return false;
    };
    let path = before_frag
        .split_once('?')
        .map_or(before_frag, |(before_query, _)| before_query);
    if path != INVITE_JOIN_PATH && !path.ends_with(INVITE_JOIN_PATH) {
        return false;
    }
    frag.split('&').any(has_invite_code_param)
}

fn has_invite_code_param(part: &str) -> bool {
    part.get(..INVITE_CODE_PREFIX.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(INVITE_CODE_PREFIX))
}

fn collect_scheme_tokens(raw: &str, out: &mut Vec<Replacement>) {
    let bytes = raw.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if is_word_boundary_before(bytes, index)
            && let Some(scheme_len) = match_scheme_keyword(bytes, index)
        {
            let after_scheme = index.saturating_add(scheme_len);
            let value_start = skip_hws(bytes, after_scheme);
            if value_start > after_scheme {
                if let Some((start, end)) = value_span_at(bytes, value_start) {
                    push_range(out, raw, start, end, ReplacementKind::Secret);
                }
                index = after_scheme;
                continue;
            }
        }
        index = index.saturating_add(1);
    }
}

fn collect_prefixed_tokens(raw: &str, out: &mut Vec<Replacement>) {
    let bytes = raw.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if let Some(prefix) = match_token_prefix(bytes, index)
            && is_token_boundary_before(raw, index)
        {
            let end = unquoted_token_end(bytes, index);
            if end > index.saturating_add(prefix.len()) {
                push_range(out, raw, index, end, ReplacementKind::Secret);
            }
            index = end.max(index.saturating_add(1));
            continue;
        }
        index = index.saturating_add(1);
    }
}

fn collect_named_fields(raw: &str, out: &mut Vec<Replacement>) {
    for (index, &byte) in raw.as_bytes().iter().enumerate() {
        if byte == b':' || byte == b'=' {
            collect_named_field_at(raw, index, byte, out);
        }
    }
}

fn collect_named_field_at(raw: &str, sep_index: usize, sep: u8, out: &mut Vec<Replacement>) {
    let Some(field_name) = field_name_before(raw, sep_index) else {
        return;
    };
    if !name_looks_sensitive(field_name) {
        return;
    }
    let bytes = raw.as_bytes();
    let value_start = skip_hws(bytes, sep_index.saturating_add(1));
    if field_is_authorization(field_name) {
        if let Some((start, end)) = quoted_value_span_at(bytes, value_start) {
            push_range(out, raw, start, end, ReplacementKind::Secret);
            return;
        }
        if starts_with_quote(bytes, value_start) {
            return;
        }
        if sep == b':' {
            let end = header_value_end(bytes, value_start);
            push_range(out, raw, value_start, end, ReplacementKind::Secret);
            return;
        }
    }
    if let Some((start, end)) = field_value_span(bytes, value_start) {
        push_range(out, raw, start, end, ReplacementKind::Secret);
    }
}

fn field_name_before(raw: &str, sep_index: usize) -> Option<&str> {
    let bytes = raw.as_bytes();
    let floor = sep_index.saturating_sub(MAX_FIELD_NAME_LOOKBACK);
    let mut name_end = sep_index;
    while name_end > floor {
        let prev = bytes.get(name_end.saturating_sub(1)).copied()?;
        if matches!(prev, b' ' | b'\t' | b'"' | b'\'' | b'`' | b'\\') {
            name_end = name_end.saturating_sub(1);
        } else {
            break;
        }
    }
    let mut name_start = name_end;
    while name_start > floor {
        let prev = bytes.get(name_start.saturating_sub(1)).copied()?;
        if prev.is_ascii_alphanumeric() || matches!(prev, b'_' | b'-' | b'.') {
            name_start = name_start.saturating_sub(1);
        } else {
            break;
        }
    }
    if name_start == name_end {
        return None;
    }
    raw.get(name_start..name_end)
}

fn field_is_authorization(name: &str) -> bool {
    name.to_ascii_lowercase().contains(AUTHORIZATION_FIELD)
}

fn field_value_span(bytes: &[u8], value_start: usize) -> Option<(usize, usize)> {
    if starts_with_quote(bytes, value_start) {
        return quoted_value_span_at(bytes, value_start);
    }
    if let Some(scheme_len) = match_scheme_keyword(bytes, value_start) {
        let after_scheme = value_start.saturating_add(scheme_len);
        let token_start = skip_hws(bytes, after_scheme);
        if token_start > after_scheme {
            return value_span_at(bytes, token_start);
        }
    }
    value_span_at(bytes, value_start)
}

fn header_value_end(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while let Some(&byte) = bytes.get(end) {
        if matches!(byte, b'\r' | b'\n' | b'}' | b']') {
            break;
        }
        end = end.saturating_add(1);
    }
    while end > start && bytes.get(end.saturating_sub(1)).is_some_and(|&b| is_hws(b)) {
        end = end.saturating_sub(1);
    }
    end
}

fn collect_cli_flags(raw: &str, out: &mut Vec<Replacement>) {
    let bytes = raw.as_bytes();
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        if byte == b'-' {
            index = collect_flag_at(raw, index, out);
            continue;
        }
        index = index.saturating_add(1);
    }
}

fn collect_flag_at(raw: &str, flag_start: usize, out: &mut Vec<Replacement>) -> usize {
    let bytes = raw.as_bytes();
    if !is_token_boundary_before(raw, flag_start) {
        return flag_start.saturating_add(1);
    }
    let mut flag_end = flag_start;
    while let Some(&byte) = bytes.get(flag_end) {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') {
            flag_end = flag_end.saturating_add(1);
        } else {
            break;
        }
    }
    let Some(raw_flag) = raw.get(flag_start..flag_end) else {
        return flag_end.max(flag_start.saturating_add(1));
    };
    let flag_name = raw_flag.trim_start_matches('-');
    if flag_name.is_empty() || !name_looks_sensitive(flag_name) {
        return flag_end;
    }
    if let Some(value_start) = flag_value_start(bytes, flag_end)
        && let Some((start, end)) = value_span_at(bytes, value_start)
    {
        push_range(out, raw, start, end, ReplacementKind::Secret);
    }
    flag_end
}

fn flag_value_start(bytes: &[u8], after_flag: usize) -> Option<usize> {
    let sep_start = skip_optional_closing_quote(bytes, after_flag);
    let after_ws = skip_hws(bytes, sep_start);
    match bytes.get(after_ws).copied() {
        Some(b'=') => None,
        Some(b',') => Some(skip_hws(bytes, after_ws.saturating_add(1))),
        Some(_) if after_ws > sep_start => Some(after_ws),
        _ => None,
    }
}

fn skip_optional_closing_quote(bytes: &[u8], index: usize) -> usize {
    if is_escaped_quote_prefix(bytes, index) {
        return index.saturating_add(ESCAPED_QUOTE_LEN);
    }
    if bytes
        .get(index)
        .is_some_and(|&byte| matches!(byte, b'"' | b'\''))
    {
        return index.saturating_add(PLAIN_QUOTE_LEN);
    }
    index
}

fn value_span_at(bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    if starts_with_quote(bytes, start) {
        return quoted_value_span_at(bytes, start);
    }
    let end = unquoted_token_end(bytes, start);
    (end > start).then_some((start, end))
}

fn quoted_value_span_at(bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    let first = bytes.get(start).copied()?;
    if first == b'\\' {
        let quote = bytes.get(start.saturating_add(1)).copied()?;
        if quote == b'"' || quote == b'\'' {
            return scan_escaped_quoted(bytes, start.saturating_add(ESCAPED_QUOTE_LEN), quote);
        }
        return None;
    }
    if first == b'"' || first == b'\'' {
        return scan_plain_quoted(bytes, start.saturating_add(PLAIN_QUOTE_LEN), first);
    }
    None
}

fn scan_escaped_quoted(bytes: &[u8], content_start: usize, quote: u8) -> Option<(usize, usize)> {
    let mut index = content_start;
    while let Some(&byte) = bytes.get(index) {
        if byte == b'\n' || byte == b'\r' {
            break;
        }
        if byte == b'\\' {
            let next = bytes.get(index.saturating_add(1)).copied();
            if next == Some(b'\\') {
                index = index.saturating_add(ESCAPED_PAIR_LEN);
                continue;
            }
            if next == Some(quote) {
                break;
            }
        }
        index = index.saturating_add(1);
    }
    (index > content_start).then_some((content_start, index))
}

fn scan_plain_quoted(bytes: &[u8], content_start: usize, quote: u8) -> Option<(usize, usize)> {
    let mut index = content_start;
    while let Some(&byte) = bytes.get(index) {
        if byte == b'\n' || byte == b'\r' {
            break;
        }
        if byte == b'\\'
            && bytes
                .get(index.saturating_add(1))
                .is_some_and(|&next| next.is_ascii() && next != b'\n' && next != b'\r')
        {
            index = index.saturating_add(ESCAPED_PAIR_LEN);
            continue;
        }
        if byte == quote {
            break;
        }
        index = index.saturating_add(1);
    }
    (index > content_start).then_some((content_start, index))
}

fn unquoted_token_end(bytes: &[u8], start: usize) -> usize {
    let mut index = start;
    while let Some(&byte) = bytes.get(index) {
        if byte.is_ascii_whitespace()
            || matches!(
                byte,
                b',' | b';' | b'&' | b'"' | b'\'' | b'>' | b')' | b'}' | b']'
            )
            || is_escaped_quote_prefix(bytes, index)
        {
            break;
        }
        index = index.saturating_add(1);
    }
    index
}

fn match_url_scheme(bytes: &[u8], index: usize) -> Option<usize> {
    URL_SCHEMES
        .iter()
        .find(|scheme| matches_ascii_ci(bytes, index, scheme))
        .map(|scheme| scheme.len())
}

fn match_scheme_keyword(bytes: &[u8], index: usize) -> Option<usize> {
    SCHEME_KEYWORDS
        .iter()
        .find(|keyword| matches_ascii_ci(bytes, index, keyword))
        .map(|keyword| keyword.len())
}

fn match_token_prefix(bytes: &[u8], index: usize) -> Option<&'static [u8]> {
    let rest = bytes.get(index..)?;
    TOKEN_PREFIXES
        .iter()
        .copied()
        .find(|prefix| rest.starts_with(prefix))
}

fn matches_ascii_ci(bytes: &[u8], start: usize, needle: &[u8]) -> bool {
    let end = start.saturating_add(needle.len());
    bytes
        .get(start..end)
        .is_some_and(|slice| slice.eq_ignore_ascii_case(needle))
}

fn starts_with_quote(bytes: &[u8], index: usize) -> bool {
    bytes
        .get(index)
        .is_some_and(|&byte| matches!(byte, b'"' | b'\''))
        || is_escaped_quote_prefix(bytes, index)
}

fn is_escaped_quote_prefix(bytes: &[u8], index: usize) -> bool {
    bytes.get(index) == Some(&b'\\')
        && matches!(bytes.get(index.saturating_add(1)), Some(b'"' | b'\''))
}

fn is_word_boundary_before(bytes: &[u8], index: usize) -> bool {
    if index == 0 {
        return true;
    }
    bytes
        .get(index.saturating_sub(1))
        .is_some_and(|&prev| !prev.is_ascii_alphanumeric() && prev != b'_')
}

fn is_token_boundary_before(raw: &str, index: usize) -> bool {
    if index == 0 {
        return true;
    }
    raw.get(..index)
        .and_then(|prefix| prefix.chars().next_back())
        .is_some_and(|ch| !ch.is_alphanumeric() && ch != '_' && ch != '-')
}

fn is_hws(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

fn skip_hws(bytes: &[u8], mut index: usize) -> usize {
    while let Some(&byte) = bytes.get(index) {
        if !is_hws(byte) {
            break;
        }
        index = index.saturating_add(1);
    }
    index
}
