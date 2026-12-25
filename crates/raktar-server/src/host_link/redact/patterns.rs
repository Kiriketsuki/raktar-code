//! Pattern collectors for redacting sensitive text ranges.

use super::{CarryMask, Replacement, ReplacementKind, name_looks_sensitive};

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
const ESCAPED_QUOTE_MOD: usize = 4;
const ESCAPED_QUOTE_REM: usize = 1;

#[derive(Debug, Clone, Copy)]
struct ValueSpan {
    start: usize,
    end: usize,
    trim_end: usize,
    open_carry: CarryMask,
}

fn vspan(start: usize, end: usize, trim_end: usize, open_carry: CarryMask) -> ValueSpan {
    ValueSpan {
        start,
        end,
        trim_end,
        open_carry,
    }
}

fn eof_ws_span(pos: usize) -> ValueSpan {
    vspan(pos, pos, pos, CarryMask::UntilTokenEnd { pending_ws: true })
}

pub(super) fn collect_pattern_ranges(raw: &str, out: &mut Vec<Replacement>) {
    collect_urls(raw, out);
    collect_scheme_tokens(raw, out);
    collect_prefixed_tokens(raw, out);
    collect_named_fields(raw, out);
    collect_cli_flags(raw, out);
}

fn push_span(
    out: &mut Vec<Replacement>,
    raw: &str,
    trig: usize,
    s: ValueSpan,
    kind: ReplacementKind,
) {
    push_range(
        out,
        raw,
        trig,
        s.start,
        s.end,
        s.trim_end,
        kind,
        s.open_carry,
    );
}

#[allow(clippy::too_many_arguments)]
fn push_range(
    out: &mut Vec<Replacement>,
    raw: &str,
    trigger_start: usize,
    start: usize,
    end: usize,
    trim_end: usize,
    kind: ReplacementKind,
    open_carry: CarryMask,
) {
    let ordered =
        trigger_start <= start && start <= end && end <= trim_end && trim_end <= raw.len();
    let non_empty = start < end || (open_carry != CarryMask::None && trim_end == raw.len());
    let aligned = raw.is_char_boundary(trigger_start)
        && raw.is_char_boundary(start)
        && raw.is_char_boundary(end)
        && raw.is_char_boundary(trim_end);
    if ordered && non_empty && aligned {
        out.push(Replacement {
            trigger_start,
            start,
            end,
            trim_end,
            kind,
            open_carry,
        });
    }
}

fn collect_urls(raw: &str, out: &mut Vec<Replacement>) {
    let bytes = raw.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if let Some(scheme_len) = match_keyword(bytes, index, &URL_SCHEMES) {
            let url_end = collect_url_at(raw, index, scheme_len, out);
            index = url_end.max(index.saturating_add(1));
            continue;
        }
        index = index.saturating_add(1);
    }
}

fn collect_url_at(raw: &str, start: usize, scheme_len: usize, out: &mut Vec<Replacement>) -> usize {
    let rest_start = start.saturating_add(scheme_len);
    let end = url_end_at(raw.as_bytes(), rest_start);
    let Some(rest) = raw.get(rest_start..end) else {
        return end;
    };
    let carry = if end == raw.len() {
        CarryMask::UntilUrlEnd
    } else {
        CarryMask::None
    };
    let full = vspan(start, end, end, carry);
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let Some(auth) = rest.get(..auth_end) else {
        push_span(out, raw, start, full, ReplacementKind::UnreadableUrl);
        return end;
    };
    let (at_idx, host) = auth
        .rsplit_once('@')
        .map_or((None, auth), |(u, h)| (Some(u.len()), h));
    if !is_valid_host_port(host) {
        push_span(out, raw, start, full, ReplacementKind::UnreadableUrl);
        return end;
    }
    let tail = rest.get(auth_end..).unwrap_or("");
    if is_invitation_tail(tail) {
        push_span(out, raw, start, full, ReplacementKind::Secret);
        return end;
    }
    if let Some(at_pos) = at_idx {
        let user_end = rest_start.saturating_add(at_pos).saturating_add(1);
        let span = vspan(rest_start, user_end, user_end, CarryMask::None);
        push_span(out, raw, start, span, ReplacementKind::Strip);
    }
    if let Some(qf) = tail.find(['?', '#']) {
        let qf_start = rest_start.saturating_add(auth_end).saturating_add(qf);
        let span = vspan(qf_start, end, end, carry);
        push_span(out, raw, start, span, ReplacementKind::Strip);
    }
    end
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
            && let Some(scheme_len) = match_keyword(bytes, index, &SCHEME_KEYWORDS)
        {
            let after_scheme = index.saturating_add(scheme_len);
            let value_start = skip_hws(bytes, after_scheme);
            if value_start > after_scheme {
                if let Some(span) = span_or_eof_ws(bytes, value_start) {
                    push_span(out, raw, index, span, ReplacementKind::Secret);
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
                let span = vspan(index, end, end, token_carry_at(bytes, end));
                push_span(out, raw, index, span, ReplacementKind::Secret);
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
            collect_named_field_at(raw, index, out);
        }
    }
}

fn collect_named_field_at(raw: &str, sep_index: usize, out: &mut Vec<Replacement>) {
    let Some((trigger_start, field_name)) = field_name_before(raw, sep_index) else {
        return;
    };
    if !name_looks_sensitive(field_name) {
        return;
    }
    let bytes = raw.as_bytes();
    let value_start = skip_hws(bytes, sep_index.saturating_add(1));
    if field_is_authorization(field_name) {
        if let Some(span) = quoted_value_span_at(bytes, value_start) {
            push_span(out, raw, trigger_start, span, ReplacementKind::Secret);
            return;
        }
        if !starts_with_quote(bytes, value_start) {
            let span = header_value_span(bytes, value_start);
            push_span(out, raw, trigger_start, span, ReplacementKind::Secret);
        }
        return;
    }
    let span = (value_start == bytes.len())
        .then(|| eof_ws_span(value_start))
        .or_else(|| field_value_span(bytes, value_start));
    if let Some(span) = span {
        push_span(out, raw, trigger_start, span, ReplacementKind::Secret);
    }
}

fn field_name_before(raw: &str, sep_index: usize) -> Option<(usize, &str)> {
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
    let trigger_start = step_back_trigger_start(bytes, name_start);
    raw.get(name_start..name_end)
        .map(|name| (trigger_start, name))
}

fn step_back_trigger_start(bytes: &[u8], mut index: usize) -> usize {
    while index > 0
        && bytes
            .get(index.saturating_sub(1))
            .is_some_and(|&b| matches!(b, b'"' | b'\'' | b'\\'))
    {
        index = index.saturating_sub(1);
    }
    index
}

fn field_is_authorization(name: &str) -> bool {
    name.to_ascii_lowercase().contains(AUTHORIZATION_FIELD)
}

fn field_value_span(bytes: &[u8], value_start: usize) -> Option<ValueSpan> {
    if starts_with_quote(bytes, value_start) {
        return quoted_value_span_at(bytes, value_start);
    }
    if let Some(scheme_len) = match_keyword(bytes, value_start, &SCHEME_KEYWORDS) {
        let after_scheme = value_start.saturating_add(scheme_len);
        let token_start = skip_hws(bytes, after_scheme);
        if token_start > after_scheme {
            return span_or_eof_ws(bytes, token_start);
        }
    }
    value_span_at(bytes, value_start)
}

fn header_value_span(bytes: &[u8], value_start: usize) -> ValueSpan {
    let mut scan_end = value_start;
    while let Some(&byte) = bytes.get(scan_end) {
        if matches!(byte, b'\r' | b'\n' | b'}' | b']') {
            break;
        }
        scan_end = scan_end.saturating_add(1);
    }
    let mut trim_end = scan_end;
    while trim_end > value_start
        && bytes
            .get(trim_end.saturating_sub(1))
            .is_some_and(|&b| is_hws(b))
    {
        trim_end = trim_end.saturating_sub(1);
    }
    let carry = if scan_end == bytes.len() {
        CarryMask::UntilHeaderEnd
    } else {
        CarryMask::None
    };
    vspan(value_start, trim_end, scan_end, carry)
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
        && let Some(span) = span_or_eof_ws(bytes, value_start)
    {
        let trigger_start = step_back_trigger_start(bytes, flag_start);
        push_span(out, raw, trigger_start, span, ReplacementKind::Secret);
    }
    flag_end
}

fn flag_value_start(bytes: &[u8], after_flag: usize) -> Option<usize> {
    let sep_start = skip_optional_closing_quote(bytes, after_flag);
    let after_ws = skip_hws(bytes, sep_start);
    match bytes.get(after_ws).copied() {
        Some(b'=') => None,
        Some(b',') => Some(skip_hws(bytes, after_ws.saturating_add(1))),
        Some(_) | None if after_ws > sep_start => Some(after_ws),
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

fn span_or_eof_ws(bytes: &[u8], start: usize) -> Option<ValueSpan> {
    if start == bytes.len() {
        return Some(eof_ws_span(start));
    }
    value_span_at(bytes, start)
}

fn token_carry_at(bytes: &[u8], end: usize) -> CarryMask {
    if end == bytes.len() {
        CarryMask::UntilTokenEnd { pending_ws: false }
    } else {
        CarryMask::None
    }
}

fn value_span_at(bytes: &[u8], start: usize) -> Option<ValueSpan> {
    if starts_with_quote(bytes, start) {
        return quoted_value_span_at(bytes, start);
    }
    let end = unquoted_token_end(bytes, start);
    (end > start).then(|| vspan(start, end, end, token_carry_at(bytes, end)))
}

fn quoted_value_span_at(bytes: &[u8], start: usize) -> Option<ValueSpan> {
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

fn scan_escaped_quoted(bytes: &[u8], content_start: usize, quote: u8) -> Option<ValueSpan> {
    let done = |end: usize, trim: usize| {
        (end > content_start).then(|| vspan(content_start, end, trim, CarryMask::None))
    };
    let mut index = content_start;
    let mut backslashes: usize = 0;
    while let Some(&byte) = bytes.get(index) {
        if byte == b'\n' || byte == b'\r' {
            return done(index, index);
        }
        if byte == b'\\' {
            backslashes = backslashes.saturating_add(1);
            index = index.saturating_add(1);
            continue;
        }
        if byte == quote && backslashes % ESCAPED_QUOTE_MOD == ESCAPED_QUOTE_REM {
            return done(index.saturating_sub(1), index.saturating_add(1));
        }
        backslashes = 0;
        index = index.saturating_add(1);
    }
    let carry = CarryMask::UntilEscapedQuote { quote, backslashes };
    Some(vspan(content_start, bytes.len(), bytes.len(), carry))
}

fn scan_plain_quoted(bytes: &[u8], content_start: usize, quote: u8) -> Option<ValueSpan> {
    let done = |end: usize, trim: usize| {
        (end > content_start).then(|| vspan(content_start, end, trim, CarryMask::None))
    };
    let mut index = content_start;
    let mut escaped = false;
    while let Some(&byte) = bytes.get(index) {
        if byte == b'\n' || byte == b'\r' {
            return done(index, index);
        }
        if byte == b'\\' {
            let next = index.saturating_add(1);
            if next == bytes.len() {
                escaped = true;
                break;
            }
            if bytes
                .get(next)
                .is_some_and(|&n| n.is_ascii() && n != b'\n' && n != b'\r')
            {
                index = index.saturating_add(ESCAPED_PAIR_LEN);
                continue;
            }
        }
        if byte == quote {
            return done(index, index.saturating_add(1));
        }
        index = index.saturating_add(1);
    }
    let carry = CarryMask::UntilPlainQuote { quote, escaped };
    Some(vspan(content_start, bytes.len(), bytes.len(), carry))
}

fn unquoted_token_end(bytes: &[u8], start: usize) -> usize {
    let mut index = start;
    while let Some(&b) = bytes.get(index) {
        let stop = b.is_ascii_whitespace()
            || matches!(
                b,
                b',' | b';' | b'&' | b'"' | b'\'' | b'>' | b')' | b'}' | b']'
            )
            || is_escaped_quote_prefix(bytes, index);
        if stop {
            break;
        }
        index = index.saturating_add(1);
    }
    index
}

fn match_keyword(bytes: &[u8], index: usize, list: &[&[u8]]) -> Option<usize> {
    list.iter()
        .find(|kw| matches_ascii_ci(bytes, index, kw))
        .map(|kw| kw.len())
}

fn match_token_prefix(bytes: &[u8], index: usize) -> Option<&'static [u8]> {
    let rest = bytes.get(index..)?;
    TOKEN_PREFIXES
        .iter()
        .copied()
        .find(|prefix| rest.starts_with(prefix))
}

fn matches_ascii_ci(bytes: &[u8], start: usize, needle: &[u8]) -> bool {
    bytes
        .get(start..start.saturating_add(needle.len()))
        .is_some_and(|slice| slice.eq_ignore_ascii_case(needle))
}

fn starts_with_quote(bytes: &[u8], index: usize) -> bool {
    bytes.get(index).is_some_and(|&b| b == b'"' || b == b'\'')
        || is_escaped_quote_prefix(bytes, index)
}

fn is_escaped_quote_prefix(bytes: &[u8], index: usize) -> bool {
    bytes.get(index) == Some(&b'\\')
        && matches!(bytes.get(index.saturating_add(1)), Some(b'"' | b'\''))
}

fn is_word_boundary_before(bytes: &[u8], index: usize) -> bool {
    index == 0
        || bytes
            .get(index.saturating_sub(1))
            .is_some_and(|&p| !p.is_ascii_alphanumeric() && p != b'_')
}

fn is_token_boundary_before(raw: &str, index: usize) -> bool {
    index == 0
        || raw
            .get(..index)
            .and_then(|p| p.chars().next_back())
            .is_some_and(|c| !c.is_alphanumeric() && c != '_' && c != '-')
}

fn is_hws(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

fn skip_hws(bytes: &[u8], mut index: usize) -> usize {
    while bytes.get(index).is_some_and(|&b| is_hws(b)) {
        index = index.saturating_add(1);
    }
    index
}
