//! Bounded agent error output collection and safe start failure logging.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::redact::{CarryMask, ScrubConfig, tail_start_byte};
use crate::provider_worker::SECRET_MARK;

pub(crate) const AGENT_ERROR_OUTPUT_MAX_CHARS: usize = 4_096;
pub(crate) const EVENT_AGENT_START_ERROR_OUTPUT: &str = "agent_start_error_output";

const PATTERN_MARGIN_CHARS: usize = 4_096;
const RAW_TRIM_SLACK_CHARS: usize = 1_024;
const UNKNOWN_EXIT_CODE: &str = "unknown";
const START_ERROR_LOG_MESSAGE: &str = "agent start failed with error output";
const REPLACEMENT_CHAR_STR: &str = "\u{FFFD}";
const ESCAPED_QUOTE_MOD: usize = 4;
const ESCAPED_QUOTE_REM: usize = 1;

struct CollectorState {
    disabled: bool,
    front_trimmed: bool,
    prefix_redacted: bool,
    leading_partial_line: bool,
    carry: CarryMask,
    pending_utf8: Vec<u8>,
    raw_buffer: String,
    config: ScrubConfig,
}

/// Collects a bounded tail of raw error output and scrubs once before cutting.
pub(crate) struct ErrorOutputCollector {
    enabled: AtomicBool,
    state: Mutex<CollectorState>,
}

impl ErrorOutputCollector {
    pub(crate) fn new(config: ScrubConfig) -> Self {
        Self {
            enabled: AtomicBool::new(true),
            state: Mutex::new(CollectorState {
                disabled: false,
                front_trimmed: false,
                prefix_redacted: false,
                leading_partial_line: false,
                carry: CarryMask::None,
                pending_utf8: Vec::new(),
                raw_buffer: String::new(),
                config,
            }),
        }
    }

    pub(crate) fn push_bytes(&self, bytes: &[u8]) {
        if bytes.is_empty() || !self.enabled.load(Ordering::Acquire) {
            return;
        }
        let mut state = lock_state(&self.state);
        if state.disabled {
            return;
        }
        decode_and_append(&mut state, bytes);
        trim_raw_buffer(&mut state);
    }

    pub(crate) fn disable(&self) {
        let mut state = lock_state(&self.state);
        state.disabled = true;
        self.enabled.store(false, Ordering::Release);
        state.front_trimmed = false;
        state.prefix_redacted = false;
        state.leading_partial_line = false;
        state.carry = CarryMask::None;
        state.pending_utf8.clear();
        state.pending_utf8.shrink_to_fit();
        state.raw_buffer.clear();
        state.raw_buffer.shrink_to_fit();
    }

    pub(crate) fn take_excerpt(&self) -> Option<String> {
        let mut guard = lock_state(&self.state);
        let state = &mut *guard;
        if state.disabled {
            return None;
        }
        state.disabled = true;
        self.enabled.store(false, Ordering::Release);
        let pending = std::mem::take(&mut state.pending_utf8);
        if !pending.is_empty() {
            let tail = String::from_utf8_lossy(&pending);
            append_decoded(&mut state.raw_buffer, &mut state.carry, &tail);
        }
        state.pending_utf8.shrink_to_fit();
        let front_trimmed = state.front_trimmed;
        let prefix_redacted = state.prefix_redacted;
        let leading_partial_line = state.leading_partial_line;
        state.front_trimmed = false;
        state.prefix_redacted = false;
        state.leading_partial_line = false;
        state.carry = CarryMask::None;
        let raw = std::mem::take(&mut state.raw_buffer);
        state.raw_buffer.shrink_to_fit();
        if raw.is_empty() {
            return if prefix_redacted {
                Some(SECRET_MARK.to_string())
            } else {
                None
            };
        }
        // Scrub the full raw tail once so split patterns stay intact.
        let scrubbed = state
            .config
            .scrub_trimmed(&raw, front_trimmed, leading_partial_line);
        let combined = if prefix_redacted && !scrubbed.starts_with(SECRET_MARK) {
            format!("{SECRET_MARK}{scrubbed}")
        } else {
            scrubbed
        };
        let excerpt = last_n_chars(&combined, AGENT_ERROR_OUTPUT_MAX_CHARS);
        if excerpt.is_empty() {
            None
        } else {
            Some(excerpt)
        }
    }
}

/// Emit one structured warning log line for an early agent start failure.
pub(crate) fn log_agent_start_error_output(
    agent: &str,
    cause: &str,
    exit_code: Option<i32>,
    excerpt: &str,
) {
    match exit_code {
        Some(code) => {
            tracing::warn!(
                component = crate::logging::COMPONENT,
                event = EVENT_AGENT_START_ERROR_OUTPUT,
                agent = agent,
                cause = cause,
                exit_code = code,
                excerpt = excerpt,
                message = START_ERROR_LOG_MESSAGE
            );
        }
        None => {
            tracing::warn!(
                component = crate::logging::COMPONENT,
                event = EVENT_AGENT_START_ERROR_OUTPUT,
                agent = agent,
                cause = cause,
                exit_code = UNKNOWN_EXIT_CODE,
                excerpt = excerpt,
                message = START_ERROR_LOG_MESSAGE
            );
        }
    }
}

fn lock_state(mutex: &Mutex<CollectorState>) -> MutexGuard<'_, CollectorState> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn decode_and_append(state: &mut CollectorState, bytes: &[u8]) {
    if state.pending_utf8.is_empty() {
        decode_slice(
            &mut state.raw_buffer,
            &mut state.pending_utf8,
            &mut state.carry,
            bytes,
        );
        return;
    }
    let mut combined = std::mem::take(&mut state.pending_utf8);
    combined.extend_from_slice(bytes);
    decode_slice(
        &mut state.raw_buffer,
        &mut state.pending_utf8,
        &mut state.carry,
        &combined,
    );
}

fn decode_slice(
    raw_buffer: &mut String,
    pending_utf8: &mut Vec<u8>,
    carry: &mut CarryMask,
    input: &[u8],
) {
    let mut rest = input;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                append_decoded(raw_buffer, carry, valid);
                return;
            }
            Err(error) => {
                let valid_up_to = error.valid_up_to();
                if let Some(valid_bytes) = rest.get(..valid_up_to)
                    && let Ok(valid) = std::str::from_utf8(valid_bytes)
                    && !valid.is_empty()
                {
                    append_decoded(raw_buffer, carry, valid);
                }
                let Some(after_valid) = rest.get(valid_up_to..) else {
                    return;
                };
                match error.error_len() {
                    Some(bad_len) => {
                        append_decoded(raw_buffer, carry, REPLACEMENT_CHAR_STR);
                        let Some(next) = after_valid.get(bad_len..) else {
                            return;
                        };
                        rest = next;
                    }
                    None => {
                        pending_utf8.extend_from_slice(after_valid);
                        return;
                    }
                }
            }
        }
    }
}

fn append_decoded(raw_buffer: &mut String, carry: &mut CarryMask, text: &str) {
    let visible = consume_carry(carry, text);
    if !visible.is_empty() {
        raw_buffer.push_str(visible);
    }
}

fn consume_carry<'a>(carry: &mut CarryMask, text: &'a str) -> &'a str {
    match *carry {
        CarryMask::None => text,
        CarryMask::UntilNewline => consume_until_newline(carry, text),
        CarryMask::UntilHeaderEnd => consume_until_header_end(carry, text),
        CarryMask::UntilPlainQuote { quote, escaped } => {
            consume_plain_quote(carry, text, quote, escaped)
        }
        CarryMask::UntilEscapedQuote { quote, backslashes } => {
            consume_escaped_quote(carry, text, quote, backslashes)
        }
        CarryMask::UntilTokenEnd { pending_ws } => consume_token_end(carry, text, pending_ws),
        CarryMask::UntilUrlEnd => consume_url_end(carry, text),
    }
}

fn consume_until_newline<'a>(carry: &mut CarryMask, text: &'a str) -> &'a str {
    match text.bytes().position(|b| matches!(b, b'\n' | b'\r')) {
        Some(idx) => {
            *carry = CarryMask::None;
            text.get(idx..).unwrap_or_default()
        }
        None => "",
    }
}

fn consume_until_header_end<'a>(carry: &mut CarryMask, text: &'a str) -> &'a str {
    match text
        .bytes()
        .position(|b| matches!(b, b'\r' | b'\n' | b'}' | b']'))
    {
        Some(idx) => {
            *carry = CarryMask::None;
            text.get(idx..).unwrap_or_default()
        }
        None => "",
    }
}

fn consume_plain_quote<'a>(
    carry: &mut CarryMask,
    text: &'a str,
    quote: u8,
    mut escaped: bool,
) -> &'a str {
    let bytes = text.as_bytes();
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        if matches!(byte, b'\r' | b'\n') {
            *carry = CarryMask::None;
            return text.get(index..).unwrap_or_default();
        }
        if escaped {
            escaped = false;
            if byte.is_ascii() {
                index = index.saturating_add(1);
            }
            continue;
        }
        if byte == b'\\' {
            escaped = true;
            index = index.saturating_add(1);
            continue;
        }
        if byte == quote {
            *carry = CarryMask::None;
            return text.get(index.saturating_add(1)..).unwrap_or_default();
        }
        index = index.saturating_add(1);
    }
    *carry = CarryMask::UntilPlainQuote { quote, escaped };
    ""
}

fn consume_escaped_quote<'a>(
    carry: &mut CarryMask,
    text: &'a str,
    quote: u8,
    mut backslashes: usize,
) -> &'a str {
    for (index, &byte) in text.as_bytes().iter().enumerate() {
        if matches!(byte, b'\r' | b'\n') {
            *carry = CarryMask::None;
            return text.get(index..).unwrap_or_default();
        }
        if byte == b'\\' {
            backslashes = backslashes.saturating_add(1);
            continue;
        }
        if byte == quote && backslashes % ESCAPED_QUOTE_MOD == ESCAPED_QUOTE_REM {
            *carry = CarryMask::None;
            return text.get(index.saturating_add(1)..).unwrap_or_default();
        }
        backslashes = 0;
    }
    *carry = CarryMask::UntilEscapedQuote { quote, backslashes };
    ""
}

fn consume_token_end<'a>(carry: &mut CarryMask, text: &'a str, mut pending_ws: bool) -> &'a str {
    let bytes = text.as_bytes();
    let mut index = 0;
    if pending_ws {
        while matches!(bytes.get(index), Some(b' ' | b'\t')) {
            index = index.saturating_add(1);
        }
        let Some(&byte) = bytes.get(index) else {
            *carry = CarryMask::UntilTokenEnd { pending_ws: true };
            return "";
        };
        if matches!(byte, b'\r' | b'\n') {
            *carry = CarryMask::None;
            return text.get(index..).unwrap_or_default();
        }
        if matches!(byte, b'"' | b'\'') {
            *carry = CarryMask::UntilPlainQuote {
                quote: byte,
                escaped: false,
            };
            let rest = text.get(index.saturating_add(1)..).unwrap_or_default();
            return consume_plain_quote(carry, rest, byte, false);
        }
        if let Some([b'\\', second @ (b'"' | b'\'')]) = bytes.get(index..index.saturating_add(2)) {
            let quote = *second;
            *carry = CarryMask::UntilEscapedQuote {
                quote,
                backslashes: 0,
            };
            let rest = text.get(index.saturating_add(2)..).unwrap_or_default();
            return consume_escaped_quote(carry, rest, quote, 0);
        }
        pending_ws = false;
    }
    while let Some(&byte) = bytes.get(index) {
        if is_token_stop(byte) || is_escaped_quote_prefix(bytes, index) {
            *carry = CarryMask::None;
            return text.get(index..).unwrap_or_default();
        }
        index = index.saturating_add(1);
    }
    *carry = CarryMask::UntilTokenEnd { pending_ws };
    ""
}

fn consume_url_end<'a>(carry: &mut CarryMask, text: &'a str) -> &'a str {
    let bytes = text.as_bytes();
    for (index, &byte) in bytes.iter().enumerate() {
        if byte.is_ascii_whitespace()
            || matches!(byte, b'"' | b'\'' | b'<' | b'>' | b')' | b']' | b'}')
            || is_escaped_quote_prefix(bytes, index)
        {
            *carry = CarryMask::None;
            return text.get(index..).unwrap_or_default();
        }
    }
    ""
}

fn is_token_stop(byte: u8) -> bool {
    byte.is_ascii_whitespace()
        || matches!(
            byte,
            b',' | b';' | b'&' | b'"' | b'\'' | b'>' | b')' | b'}' | b']'
        )
}

fn is_escaped_quote_prefix(bytes: &[u8], index: usize) -> bool {
    matches!(
        bytes.get(index..index.saturating_add(2)),
        Some(b"\\\"" | b"\\'")
    )
}

fn trim_raw_buffer(state: &mut CollectorState) {
    let raw_cap = AGENT_ERROR_OUTPUT_MAX_CHARS
        .saturating_add(PATTERN_MARGIN_CHARS)
        .saturating_add(state.config.max_exact_chars());
    let trim_threshold = raw_cap.saturating_add(RAW_TRIM_SLACK_CHARS);
    if state.raw_buffer.chars().count() <= trim_threshold {
        return;
    }
    let plan = state.config.plan_raw_front_trim(&state.raw_buffer, raw_cap);
    if plan.drop_bytes > 0 {
        state.raw_buffer.drain(..plan.drop_bytes);
        state.front_trimmed = true;
        state.prefix_redacted |= plan.dropped_secret;
        state.leading_partial_line = plan.leading_partial_line;
        state.carry = plan.carry;
    }
}

fn last_n_chars(text: &str, max_chars: usize) -> String {
    let start_byte = tail_start_byte(text, max_chars);
    text.get(start_byte..).unwrap_or_default().to_string()
}

#[cfg(test)]
#[path = "error_output_tests.rs"]
mod tests;
