//! Bounded agent error output collection and safe start failure logging.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::redact::ScrubConfig;

pub(crate) const AGENT_ERROR_OUTPUT_MAX_CHARS: usize = 4_096;
pub(crate) const EVENT_AGENT_START_ERROR_OUTPUT: &str = "agent_start_error_output";

const PATTERN_MARGIN_CHARS: usize = 4_096;
const RAW_TRIM_SLACK_CHARS: usize = 1_024;
const UNKNOWN_EXIT_CODE: &str = "unknown";
const START_ERROR_LOG_MESSAGE: &str = "agent start failed with error output";
const REPLACEMENT_CHAR: char = '\u{FFFD}';

struct CollectorState {
    disabled: bool,
    front_trimmed: bool,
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
        state.pending_utf8.clear();
        state.pending_utf8.shrink_to_fit();
        state.raw_buffer.clear();
        state.raw_buffer.shrink_to_fit();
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
            state.raw_buffer.push_str(&tail);
        }
        state.pending_utf8.shrink_to_fit();
        let front_trimmed = state.front_trimmed;
        state.front_trimmed = false;
        let raw = std::mem::take(&mut state.raw_buffer);
        state.raw_buffer.shrink_to_fit();
        if raw.is_empty() {
            return None;
        }
        // Scrub the full raw tail once so split patterns stay intact.
        let scrubbed = state.config.scrub_trimmed(&raw, front_trimmed);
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
        decode_slice(&mut state.raw_buffer, &mut state.pending_utf8, bytes);
        return;
    }
    let mut combined = std::mem::take(&mut state.pending_utf8);
    combined.extend_from_slice(bytes);
    decode_slice(&mut state.raw_buffer, &mut state.pending_utf8, &combined);
}

fn decode_slice(raw_buffer: &mut String, pending_utf8: &mut Vec<u8>, input: &[u8]) {
    let mut rest = input;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                raw_buffer.push_str(valid);
                return;
            }
            Err(error) => {
                let valid_up_to = error.valid_up_to();
                if let Some(valid_bytes) = rest.get(..valid_up_to)
                    && let Ok(valid) = std::str::from_utf8(valid_bytes)
                    && !valid.is_empty()
                {
                    raw_buffer.push_str(valid);
                }
                let Some(after_valid) = rest.get(valid_up_to..) else {
                    return;
                };
                match error.error_len() {
                    Some(bad_len) => {
                        raw_buffer.push(REPLACEMENT_CHAR);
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

fn trim_raw_buffer(state: &mut CollectorState) {
    let raw_cap = AGENT_ERROR_OUTPUT_MAX_CHARS
        .saturating_add(PATTERN_MARGIN_CHARS)
        .saturating_add(state.config.max_exact_chars());
    let trim_threshold = raw_cap.saturating_add(RAW_TRIM_SLACK_CHARS);
    if state.raw_buffer.chars().count() <= trim_threshold {
        return;
    }
    let drop_bytes = tail_start_byte(&state.raw_buffer, raw_cap);
    state.raw_buffer.drain(..drop_bytes);
    state.front_trimmed = true;
}

fn last_n_chars(text: &str, max_chars: usize) -> String {
    let start_byte = tail_start_byte(text, max_chars);
    text.get(start_byte..).unwrap_or_default().to_string()
}

fn tail_start_byte(text: &str, max_chars: usize) -> usize {
    let count = text.chars().count();
    if count <= max_chars {
        return 0;
    }
    let drop_chars = count.saturating_sub(max_chars);
    text.char_indices()
        .nth(drop_chars)
        .map_or(text.len(), |(byte_idx, _)| byte_idx)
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
    const TEST_PREFIX_LINE_REPEAT: usize = 450;
    const TEST_OVERSIZED_TOKEN_REPEAT: usize = 3_000;
    const TEST_OVERSIZED_QUOTED_REPEAT: usize = 1_500;
    const TEST_PREFIX_CHAR_COUNT: usize = 12_500;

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

    fn assert_redacted(excerpt: &str, hidden: &[&str]) {
        assert!(excerpt.contains(SECRET_MARK));
        for value in hidden {
            assert!(!excerpt.contains(value), "leaked {value:?}");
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
        unbroken.push_bytes(b" ");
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

    #[test]
    fn h3_url_query_and_fragment_split_across_chunks_are_stripped() {
        let prefix = "filler line for url split test\n".repeat(TEST_PREFIX_LINE_REPEAT);

        let url_collector = ErrorOutputCollector::new(ScrubConfig::default());
        push_in_chunks(&url_collector, prefix.as_bytes());
        url_collector.push_bytes(b"see https://host.test/path?secret=");
        url_collector.push_bytes(b"url-secret-466#frag-secret-466 end");
        let excerpt = url_collector.take_excerpt().expect("url excerpt");
        assert!(excerpt.contains("https://host.test/path"));
        assert!(!excerpt.contains("url-secret-466"));
        assert!(!excerpt.contains("frag-secret-466"));
        assert!(!excerpt.contains("secret="));

        let invite_collector = ErrorOutputCollector::new(ScrubConfig::default());
        push_in_chunks(&invite_collector, prefix.as_bytes());
        invite_collector.push_bytes(b"open https://host.test/join#code=");
        invite_collector.push_bytes(b"INVITE-CODE-466 end");
        let excerpt = invite_collector.take_excerpt().expect("invite excerpt");
        assert_redacted(&excerpt, &["INVITE-CODE-466", "code="]);
    }

    #[test]
    fn h3_pattern_prefixed_exact_secret_split_across_chunks_is_fully_removed() {
        let secret = "sk-alpha-beta-gamma";
        let prefix = format!("{}\n", "p".repeat(TEST_PREFIX_CHAR_COUNT));
        let collector = ErrorOutputCollector::new(config_with_secret(secret));
        push_in_chunks(&collector, prefix.as_bytes());
        collector.push_bytes(b"err sk-alpha-");
        collector.push_bytes(b"beta-gamma tail");
        let excerpt = collector.take_excerpt().expect("prefixed excerpt");
        assert_redacted(&excerpt, &[secret, "sk-alpha-", "beta-gamma"]);
        assert!(excerpt.ends_with(" tail"));
    }

    #[test]
    fn h3_multiline_secret_and_spaced_field_across_trim_edge_are_removed() {
        let prefix = "filler line for trim edge test\n".repeat(TEST_PREFIX_LINE_REPEAT);
        let multiline = "first-secret-line\nsecond-secret-line";
        let multi_tail = "z".repeat(AGENT_ERROR_OUTPUT_MAX_CHARS - "second-secret-line".len());
        let multi = ErrorOutputCollector::new(config_with_secret(multiline));
        push_in_chunks(&multi, prefix.as_bytes());
        multi.push_bytes(b"first-secret-line\n");
        multi.push_bytes(b"second-secret-line");
        push_in_chunks(&multi, multi_tail.as_bytes());
        let excerpt = multi.take_excerpt().expect("multiline excerpt");
        assert_redacted(&excerpt, &["first-secret-line", "second-secret-line"]);

        let spaced_tail = "w".repeat(AGENT_ERROR_OUTPUT_MAX_CHARS - "spaced-pw-466".len() - 1);
        let spaced = ErrorOutputCollector::new(ScrubConfig::default());
        push_in_chunks(&spaced, prefix.as_bytes());
        spaced.push_bytes(b"password = ");
        spaced.push_bytes(b"spaced-pw-466 ");
        push_in_chunks(&spaced, spaced_tail.as_bytes());
        let excerpt = spaced.take_excerpt().expect("spaced excerpt");
        assert_redacted(&excerpt, &["spaced-pw-466"]);
        assert!(excerpt.ends_with(&spaced_tail));
    }

    #[test]
    fn h3_leading_front_trim_masks_tail_of_oversized_secret_and_quoted_value() {
        let bearer_collector = ErrorOutputCollector::new(ScrubConfig::default());
        let giant_token = "TOK9".repeat(TEST_OVERSIZED_TOKEN_REPEAT);
        let bearer_payload = format!("Bearer {giant_token} end");
        push_in_chunks(&bearer_collector, bearer_payload.as_bytes());
        let excerpt = bearer_collector.take_excerpt().expect("bearer excerpt");
        assert_redacted(&excerpt, &["TOK9"]);
        assert!(excerpt.ends_with(" end"));

        let quoted_collector = ErrorOutputCollector::new(ScrubConfig::default());
        let giant_quoted = "SECRETQ ".repeat(TEST_OVERSIZED_QUOTED_REPEAT);
        let quoted_payload = format!("password=\"{giant_quoted}\" end");
        push_in_chunks(&quoted_collector, quoted_payload.as_bytes());
        let excerpt = quoted_collector.take_excerpt().expect("quoted excerpt");
        assert_redacted(&excerpt, &["SECRETQ"]);
        assert!(excerpt.ends_with(" end"));

        let exact = "exact-head-part\nexact-tail-466";
        let config = config_with_secret(exact);
        let trimmed = config.scrub_trimmed("exact-tail-466 end", true);
        assert_redacted(&trimmed, &["exact-tail-466"]);
        assert!(trimmed.ends_with(" end"));
    }
}
