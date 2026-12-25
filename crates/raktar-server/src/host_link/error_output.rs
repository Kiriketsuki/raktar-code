//! Bounded agent error output collection and safe start failure logging.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::redact::{ScrubConfig, name_looks_sensitive};
use crate::provider_worker::SECRET_MARK;

pub(crate) const AGENT_ERROR_OUTPUT_MAX_CHARS: usize = 4_096;
pub(crate) const EVENT_AGENT_START_ERROR_OUTPUT: &str = "agent_start_error_output";

const MIN_TAIL_GUARD_CHARS: usize = 4_096;
const COMPACT_MARGIN_CHARS: usize = 4_096;
const UNKNOWN_EXIT_CODE: &str = "unknown";
const START_ERROR_LOG_MESSAGE: &str = "agent start failed with error output";
const REPLACEMENT_CHAR: char = '\u{FFFD}';
const SENSITIVE_KEYWORDS: [&str; 2] = ["bearer", "basic"];
const TOKEN_DELIMITERS: [char; 8] = [',', ';', '&', '"', '\'', '>', '}', ']'];

struct CollectorState {
    disabled: bool,
    pending_utf8: Vec<u8>,
    buffer: String,
    redacting_long_token: bool,
    config: ScrubConfig,
}

/// Collects a bounded tail of agent error output and scrubs secrets before cutting.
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
                pending_utf8: Vec::new(),
                buffer: String::new(),
                redacting_long_token: false,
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
        compact_buffer(&mut state);
    }

    pub(crate) fn disable(&self) {
        let mut state = lock_state(&self.state);
        state.disabled = true;
        self.enabled.store(false, Ordering::Release);
        state.pending_utf8.clear();
        state.pending_utf8.shrink_to_fit();
        state.buffer.clear();
        state.buffer.shrink_to_fit();
        state.redacting_long_token = false;
    }

    pub(crate) fn take_excerpt(&self) -> Option<String> {
        let mut state = lock_state(&self.state);
        if state.disabled {
            return None;
        }
        state.disabled = true;
        self.enabled.store(false, Ordering::Release);
        let pending = std::mem::take(&mut state.pending_utf8);
        if !pending.is_empty() {
            let tail = String::from_utf8_lossy(&pending);
            append_text(&mut state, &tail);
        }
        state.pending_utf8.shrink_to_fit();
        state.redacting_long_token = false;
        let raw = std::mem::take(&mut state.buffer);
        state.buffer.shrink_to_fit();
        if raw.is_empty() {
            return None;
        }
        let scrubbed = state.config.scrub(&raw);
        let excerpt = last_n_chars(&scrubbed, AGENT_ERROR_OUTPUT_MAX_CHARS);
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
        decode_slice(state, bytes);
        return;
    }
    let mut combined = std::mem::take(&mut state.pending_utf8);
    combined.extend_from_slice(bytes);
    decode_slice(state, &combined);
}

fn decode_slice(state: &mut CollectorState, input: &[u8]) {
    let mut rest = input;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                append_text(state, valid);
                return;
            }
            Err(error) => {
                let valid_up_to = error.valid_up_to();
                if let Some(valid_bytes) = rest.get(..valid_up_to)
                    && let Ok(valid) = std::str::from_utf8(valid_bytes)
                    && !valid.is_empty()
                {
                    append_text(state, valid);
                }
                let Some(after_valid) = rest.get(valid_up_to..) else {
                    return;
                };
                match error.error_len() {
                    Some(bad_len) => {
                        append_char(state, REPLACEMENT_CHAR);
                        let Some(next) = after_valid.get(bad_len..) else {
                            return;
                        };
                        rest = next;
                    }
                    None => {
                        state.pending_utf8.extend_from_slice(after_valid);
                        return;
                    }
                }
            }
        }
    }
}

fn is_token_delimiter(ch: char) -> bool {
    ch.is_ascii_whitespace() || TOKEN_DELIMITERS.contains(&ch)
}

fn append_text(state: &mut CollectorState, text: &str) {
    if text.is_empty() {
        return;
    }
    if !state.redacting_long_token {
        state.buffer.push_str(text);
        return;
    }
    let Some(delim_byte) = text.find(is_token_delimiter) else {
        return;
    };
    state.redacting_long_token = false;
    if let Some(rest) = text.get(delim_byte..) {
        state.buffer.push_str(rest);
    }
}

fn append_char(state: &mut CollectorState, ch: char) {
    if state.redacting_long_token {
        if is_token_delimiter(ch) {
            state.redacting_long_token = false;
            state.buffer.push(ch);
        }
        return;
    }
    state.buffer.push(ch);
}

fn compact_buffer(state: &mut CollectorState) {
    let tail_guard = MIN_TAIL_GUARD_CHARS.max(state.config.max_exact_chars());
    let keep_chars = AGENT_ERROR_OUTPUT_MAX_CHARS.saturating_add(tail_guard);
    let compact_threshold = keep_chars.saturating_add(COMPACT_MARGIN_CHARS);
    let char_count = state.buffer.chars().count();
    if char_count <= compact_threshold {
        return;
    }
    let target_chars = char_count.saturating_sub(tail_guard);
    let search_start_chars = target_chars.saturating_sub(AGENT_ERROR_OUTPUT_MAX_CHARS);
    if let Some(split_byte) = find_newline_split(&state.buffer, search_start_chars, target_chars)
        .or_else(|| find_safe_space_split(&state.buffer, search_start_chars, target_chars))
    {
        scrub_head_and_trim(state, split_byte, keep_chars);
        return;
    }
    scrub_all_and_trim(state, keep_chars);
}

fn char_window_bytes(text: &str, start_char: usize, end_char: usize) -> (usize, usize) {
    let mut start_byte = text.len();
    let mut end_byte = text.len();
    for (idx, (byte_idx, _)) in text.char_indices().enumerate() {
        if idx == start_char {
            start_byte = byte_idx;
        }
        if idx == end_char {
            end_byte = byte_idx;
            break;
        }
    }
    (start_byte, end_byte)
}

fn find_newline_split(text: &str, start_char: usize, end_char: usize) -> Option<usize> {
    let (start_byte, end_byte) = char_window_bytes(text, start_char, end_char);
    let window = text.get(start_byte..end_byte)?;
    for (rel_byte, ch) in window.char_indices().rev() {
        if ch == '\n' || ch == '\r' {
            let abs_byte = start_byte.saturating_add(rel_byte);
            return Some(abs_byte.saturating_add(ch.len_utf8()));
        }
    }
    None
}

fn find_safe_space_split(text: &str, start_char: usize, end_char: usize) -> Option<usize> {
    let (start_byte, end_byte) = char_window_bytes(text, start_char, end_char);
    let window = text.get(start_byte..end_byte)?;
    for (rel_byte, ch) in window.char_indices().rev() {
        if !ch.is_whitespace() {
            continue;
        }
        let abs_byte = start_byte.saturating_add(rel_byte);
        if is_safe_space_boundary(text, abs_byte) {
            return Some(abs_byte.saturating_add(ch.len_utf8()));
        }
    }
    None
}

fn is_safe_space_boundary(text: &str, space_byte: usize) -> bool {
    let before = text.get(..space_byte).unwrap_or_default().trim_end();
    if before.is_empty() {
        return true;
    }
    if before.ends_with(':') || before.ends_with('=') {
        return false;
    }
    let last_word = before.split_whitespace().next_back().unwrap_or_default();
    let tail_word = last_word.rsplit([':', '=']).next().unwrap_or(last_word);
    if tail_word.starts_with('-') {
        let flag_name = tail_word.trim_start_matches('-');
        if name_looks_sensitive(flag_name) {
            return false;
        }
    }
    let normalized = tail_word
        .trim_matches(|ch: char| !ch.is_ascii_alphanumeric())
        .to_ascii_lowercase();
    !SENSITIVE_KEYWORDS.contains(&normalized.as_str())
}

fn scrub_head_and_trim(state: &mut CollectorState, split_byte: usize, keep_chars: usize) {
    let Some((head, tail)) = split_at_opt(&state.buffer, split_byte) else {
        return;
    };
    let scrubbed_head = state.config.scrub(head);
    let mut rebuilt = String::with_capacity(scrubbed_head.len().saturating_add(tail.len()));
    rebuilt.push_str(&scrubbed_head);
    rebuilt.push_str(tail);
    trim_front_to_chars(&mut rebuilt, keep_chars);
    state.buffer = rebuilt;
}

fn split_at_opt(text: &str, byte_index: usize) -> Option<(&str, &str)> {
    let head = text.get(..byte_index)?;
    let tail = text.get(byte_index..)?;
    Some((head, tail))
}

fn scrub_all_and_trim(state: &mut CollectorState, keep_chars: usize) {
    let mut scrubbed = state.config.scrub(&state.buffer);
    if scrubbed.ends_with(SECRET_MARK) {
        state.redacting_long_token = true;
    }
    trim_front_to_chars(&mut scrubbed, keep_chars);
    state.buffer = scrubbed;
}

fn trim_front_to_chars(text: &mut String, max_chars: usize) {
    let count = text.chars().count();
    if count <= max_chars {
        return;
    }
    let drop_chars = count.saturating_sub(max_chars);
    let drop_bytes = text
        .char_indices()
        .nth(drop_chars)
        .map_or(text.len(), |(byte_idx, _)| byte_idx);
    text.drain(..drop_bytes);
}

fn last_n_chars(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let drop_chars = count.saturating_sub(max_chars);
    let start_byte = text
        .char_indices()
        .nth(drop_chars)
        .map_or(text.len(), |(byte_idx, _)| byte_idx);
    text.get(start_byte..).unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::fmt::MakeWriter;

    use super::{
        AGENT_ERROR_OUTPUT_MAX_CHARS, EVENT_AGENT_START_ERROR_OUTPUT, ErrorOutputCollector,
        UNKNOWN_EXIT_CODE, log_agent_start_error_output,
    };
    use crate::host_link::redact::ScrubConfig;
    use crate::logging::COMPONENT;
    use crate::provider_worker::SECRET_MARK;

    const TEST_SECRET: &str = "cred_alpha_beta_gamma_delta";
    const TEST_SECRET_SPLIT_INDEX: usize = 13;
    const TEST_LARGE_LINE_REPEAT: usize = 700;
    const TEST_LARGE_WORD_LEN: usize = 20_000;
    const TEST_CHUNK_SIZE: usize = 1_024;
    const TEST_EXIT_CODE: i32 = 2;

    #[derive(Clone)]
    struct CaptureWriter {
        buffer: Arc<Mutex<Vec<u8>>>,
    }

    impl<'a> MakeWriter<'a> for CaptureWriter {
        type Writer = CaptureWriter;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    impl io::Write for CaptureWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            match self.buffer.lock() {
                Ok(mut buffer) => buffer.extend_from_slice(bytes),
                Err(poisoned) => poisoned.into_inner().extend_from_slice(bytes),
            }
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn capture_warn_logs(f: impl FnOnce()) -> String {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::fmt()
            .json()
            .flatten_event(true)
            .with_current_span(false)
            .with_span_list(false)
            .with_target(false)
            .with_ansi(false)
            .with_max_level(tracing::Level::WARN)
            .with_writer(CaptureWriter {
                buffer: Arc::clone(&buffer),
            })
            .finish();
        tracing::subscriber::with_default(subscriber, f);
        let bytes = match buffer.lock() {
            Ok(buffer) => buffer.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn config_with_secret(secret: &str) -> ScrubConfig {
        let mut config = ScrubConfig::from_launch(&[], &[], None);
        config.with_extra_exact_value(secret);
        config
    }

    fn push_in_chunks(collector: &ErrorOutputCollector, bytes: &[u8]) {
        for chunk in bytes.chunks(TEST_CHUNK_SIZE) {
            collector.push_bytes(chunk);
        }
    }

    #[test]
    fn row_05_a34_01_removes_one_part_split_and_cut_straddling_secret() {
        let (first_half, second_half) = TEST_SECRET.split_at(TEST_SECRET_SPLIT_INDEX);

        let one_part = ErrorOutputCollector::new(config_with_secret(TEST_SECRET));
        one_part.push_bytes(format!("err {TEST_SECRET} end").as_bytes());
        let excerpt = one_part.take_excerpt().expect("excerpt");
        assert!(excerpt.contains(SECRET_MARK));
        assert!(!excerpt.contains(TEST_SECRET));

        let split = ErrorOutputCollector::new(config_with_secret(TEST_SECRET));
        split.push_bytes(format!("err {first_half}").as_bytes());
        split.push_bytes(format!("{second_half} end").as_bytes());
        let excerpt = split.take_excerpt().expect("excerpt");
        assert!(excerpt.contains(SECRET_MARK));
        assert!(!excerpt.contains(TEST_SECRET));
        assert!(!excerpt.contains(second_half));

        let tail_len = AGENT_ERROR_OUTPUT_MAX_CHARS - second_half.chars().count();
        let straddling = ErrorOutputCollector::new(config_with_secret(TEST_SECRET));
        straddling.push_bytes(format!("prefix {first_half}").as_bytes());
        straddling.push_bytes(second_half.as_bytes());
        straddling.push_bytes("x".repeat(tail_len).as_bytes());
        let excerpt = straddling.take_excerpt().expect("excerpt");
        assert_eq!(excerpt.chars().count(), AGENT_ERROR_OUTPUT_MAX_CHARS);
        assert!(excerpt.contains(SECRET_MARK));
        assert!(!excerpt.contains(TEST_SECRET));
        assert!(!excerpt.contains(second_half));
    }

    #[test]
    fn row_05_a34_01_compaction_preserves_secret_across_cut_after_large_prefix() {
        let (first_half, second_half) = TEST_SECRET.split_at(TEST_SECRET_SPLIT_INDEX);
        let tail_len = AGENT_ERROR_OUTPUT_MAX_CHARS - second_half.chars().count();
        let tail = "y".repeat(tail_len);

        let lined = ErrorOutputCollector::new(config_with_secret(TEST_SECRET));
        let prefix = "filler line for compaction test\n".repeat(TEST_LARGE_LINE_REPEAT);
        push_in_chunks(&lined, prefix.as_bytes());
        lined.push_bytes(first_half.as_bytes());
        lined.push_bytes(second_half.as_bytes());
        push_in_chunks(&lined, tail.as_bytes());
        let excerpt = lined.take_excerpt().expect("lined excerpt");
        assert_eq!(excerpt.chars().count(), AGENT_ERROR_OUTPUT_MAX_CHARS);
        assert!(excerpt.contains(SECRET_MARK));
        assert!(!excerpt.contains(TEST_SECRET));
        assert!(!excerpt.contains(second_half));
        assert!(excerpt.ends_with(&tail));

        let unbroken = ErrorOutputCollector::new(config_with_secret(TEST_SECRET));
        let word_prefix = "z".repeat(TEST_LARGE_WORD_LEN);
        push_in_chunks(&unbroken, word_prefix.as_bytes());
        unbroken.push_bytes(first_half.as_bytes());
        unbroken.push_bytes(second_half.as_bytes());
        push_in_chunks(&unbroken, tail.as_bytes());
        let excerpt = unbroken.take_excerpt().expect("unbroken excerpt");
        assert_eq!(excerpt.chars().count(), AGENT_ERROR_OUTPUT_MAX_CHARS);
        assert!(excerpt.contains(SECRET_MARK));
        assert!(!excerpt.contains(TEST_SECRET));
        assert!(!excerpt.contains(second_half));
        assert!(excerpt.ends_with(&tail));
    }

    #[test]
    fn row_05_a34_03_handles_multibyte_utf8_across_chunks_and_cut() {
        let euro = "€".as_bytes();
        let emoji = "😀".as_bytes();

        let split_chars = ErrorOutputCollector::new(ScrubConfig::default());
        split_chars.push_bytes(b"price ");
        split_chars.push_bytes(euro.get(..2).expect("euro lead"));
        split_chars.push_bytes(euro.get(2..).expect("euro tail"));
        split_chars.push_bytes(b" ");
        split_chars.push_bytes(emoji.get(..2).expect("emoji lead"));
        split_chars.push_bytes(emoji.get(2..).expect("emoji tail"));
        let excerpt = split_chars.take_excerpt().expect("utf8 excerpt");
        assert_eq!(excerpt, "price € 😀");
        assert!(!excerpt.contains('\u{FFFD}'));

        let tail = "b".repeat(AGENT_ERROR_OUTPUT_MAX_CHARS - 1);
        let euro_cut = ErrorOutputCollector::new(ScrubConfig::default());
        euro_cut.push_bytes(b"prefix");
        euro_cut.push_bytes(euro.get(..1).expect("euro byte 0"));
        euro_cut.push_bytes(euro.get(1..).expect("euro rest"));
        euro_cut.push_bytes(tail.as_bytes());
        let excerpt = euro_cut.take_excerpt().expect("euro cut excerpt");
        assert_eq!(excerpt.chars().count(), AGENT_ERROR_OUTPUT_MAX_CHARS);
        assert!(excerpt.starts_with('€'));
        assert!(excerpt.ends_with(&tail));
        assert!(!excerpt.contains('\u{FFFD}'));

        let emoji_cut = ErrorOutputCollector::new(ScrubConfig::default());
        emoji_cut.push_bytes(b"prefix");
        emoji_cut.push_bytes(emoji.get(..3).expect("emoji first 3"));
        emoji_cut.push_bytes(emoji.get(3..).expect("emoji last"));
        emoji_cut.push_bytes(tail.as_bytes());
        let excerpt = emoji_cut.take_excerpt().expect("emoji cut excerpt");
        assert_eq!(excerpt.chars().count(), AGENT_ERROR_OUTPUT_MAX_CHARS);
        assert!(excerpt.starts_with('😀'));
        assert!(excerpt.ends_with(&tail));
        assert!(!excerpt.contains('\u{FFFD}'));
    }

    #[test]
    fn row_05_a34_04_disable_clears_buffer_and_ignores_later_bytes() {
        let collector = ErrorOutputCollector::new(ScrubConfig::default());
        collector.push_bytes(b"early error output\n");
        collector.disable();
        collector.push_bytes(b"late error output\n");
        assert!(collector.take_excerpt().is_none());
    }

    #[test]
    fn take_excerpt_returns_none_when_empty_or_called_twice() {
        let empty = ErrorOutputCollector::new(ScrubConfig::default());
        assert!(empty.take_excerpt().is_none());

        let once = ErrorOutputCollector::new(ScrubConfig::default());
        once.push_bytes(b"startup failed");
        assert_eq!(once.take_excerpt().as_deref(), Some("startup failed"));
        once.push_bytes(b"ignored after take");
        assert!(once.take_excerpt().is_none());
    }

    #[test]
    fn row_05_a34_03_logs_multiline_excerpt_as_one_json_line() {
        let excerpt = "line one\nline two\r\nline three";
        let output = capture_warn_logs(|| {
            log_agent_start_error_output("agent-a", "exited early", Some(TEST_EXIT_CODE), excerpt);
        });
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 1);
        let entry: serde_json::Value =
            serde_json::from_str(lines.first().expect("line")).expect("valid json");
        assert_eq!(entry["component"], COMPONENT);
        assert_eq!(entry["event"], EVENT_AGENT_START_ERROR_OUTPUT);
        assert_eq!(entry["agent"], "agent-a");
        assert_eq!(entry["cause"], "exited early");
        assert_eq!(entry["exit_code"], TEST_EXIT_CODE);
        assert_eq!(entry["excerpt"], excerpt);

        let unknown_output = capture_warn_logs(|| {
            log_agent_start_error_output("agent-b", "killed", None, excerpt);
        });
        let unknown_lines: Vec<&str> = unknown_output.lines().collect();
        assert_eq!(unknown_lines.len(), 1);
        let unknown_entry: serde_json::Value =
            serde_json::from_str(unknown_lines.first().expect("line")).expect("valid json");
        assert_eq!(unknown_entry["exit_code"], UNKNOWN_EXIT_CODE);
        assert_eq!(unknown_entry["excerpt"], excerpt);
    }
}
