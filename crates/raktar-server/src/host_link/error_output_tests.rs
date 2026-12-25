//! Unit tests for bounded error output collection and carried trim redaction.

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
const TEST_OVERSIZED_TOKEN_REPEAT: usize = 3_000;
const TEST_OVERSIZED_QUOTED_REPEAT: usize = 1_500;
const TEST_UNIX_HOME: &str = "/home/alice";
const TEST_F1_PREFIX_LEN: usize = 1_022;
const TEST_F1_TAIL_T_LEN: usize = 8_167;
const TEST_F1_QUOTED_TAIL_T_LEN: usize = 8_172;
const TEST_F1_QUOTE_REPEAT: usize = 1_188;
const TEST_F1_DIGEST_REPEAT: usize = 1_530;
const TEST_F1_DIGEST_MULTI_REPEAT: usize = 1_700;
const TEST_H3_URL_PREFIX_LEN: usize = 12_270;
const TEST_H3_EXACT_PREFIX_LEN: usize = 12_285;
const TEST_H3_MULTI_PREFIX_LEN: usize = 8_179;
const TEST_H3_MULTI_TAIL_LEN: usize = 4_081;
const TEST_H3_SPACED_PREFIX_LEN: usize = 4_100;
const TEST_H3_SPACED_TAIL_LEN: usize = 8_165;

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
    assert!(excerpt.contains(SECRET_MARK), "missing mark in {excerpt:?}");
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
    assert_redacted(&excerpt, &[TEST_SECRET]);

    let split = ErrorOutputCollector::new(config_with_secret(TEST_SECRET));
    split.push_bytes(format!("err {first_half}").as_bytes());
    split.push_bytes(format!("{second_half} end").as_bytes());
    let excerpt = split.take_excerpt().expect("excerpt");
    assert_redacted(&excerpt, &[TEST_SECRET, second_half]);

    let tail_len = AGENT_ERROR_OUTPUT_MAX_CHARS - second_half.chars().count();
    let straddling = ErrorOutputCollector::new(config_with_secret(TEST_SECRET));
    straddling.push_bytes(format!("prefix {first_half}").as_bytes());
    straddling.push_bytes(second_half.as_bytes());
    straddling.push_bytes("x".repeat(tail_len).as_bytes());
    let excerpt = straddling.take_excerpt().expect("excerpt");
    assert_eq!(excerpt.chars().count(), AGENT_ERROR_OUTPUT_MAX_CHARS);
    assert_redacted(&excerpt, &[TEST_SECRET, second_half]);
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
    assert_redacted(&excerpt, &[TEST_SECRET, second_half]);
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
    assert_redacted(&excerpt, &[TEST_SECRET, second_half]);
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
fn f1_raw_front_trim_masks_whitespace_after_cut_keywords() {
    let prefix = "a".repeat(TEST_F1_PREFIX_LEN);
    let spaced_prefix = format!("{} ", "a".repeat(TEST_F1_PREFIX_LEN - 1));
    let tail = "T".repeat(TEST_F1_TAIL_T_LEN);
    let quoted_tail = "T".repeat(TEST_F1_QUOTED_TAIL_T_LEN);
    let cases = [
        (
            &prefix,
            "Bearer SUPER_SECRET_466 Bearer ",
            "SUPER_SECRET_466",
            &tail,
        ),
        (
            &spaced_prefix,
            "Bearer SUPER_SECRET_466 Bearer ",
            "SUPER_SECRET_466",
            &tail,
        ),
        (
            &spaced_prefix,
            "x-api-key: SUPER_SECRET_466 Bearer ",
            "SUPER_SECRET_466",
            &tail,
        ),
        (
            &spaced_prefix,
            "password: SUPER_SECRET_466 Bearer ",
            "SUPER_SECRET_466",
            &tail,
        ),
        (
            &spaced_prefix,
            "--token SUPER_SECRET_466 Bearer ",
            "SUPER_SECRET_466",
            &tail,
        ),
        (
            &spaced_prefix,
            "Authorization: Basic SUPER_SECRET_466 Bearer ",
            "SUPER_SECRET_466",
            &tail,
        ),
        (
            &spaced_prefix,
            "password: \"my secret\" Bearer ",
            "my secret",
            &quoted_tail,
        ),
    ];
    for (lead, middle, secret, filler) in cases {
        let collector = ErrorOutputCollector::new(ScrubConfig::default());
        let payload = format!("{lead}{middle}{filler}");
        collector.push_bytes(payload.as_bytes());
        let excerpt = collector.take_excerpt().expect("f1 keyword excerpt");
        assert_redacted(&excerpt, &[secret, "TTTT"]);
    }
}

#[test]
fn f1_raw_front_trim_carries_unclosed_quote_and_even_quote_count() {
    let base = format!("password=\"{}", "SECRETQ ".repeat(TEST_F1_QUOTE_REPEAT));

    let unclosed = ErrorOutputCollector::new(ScrubConfig::default());
    unclosed.push_bytes(base.as_bytes());
    let excerpt = unclosed.take_excerpt().expect("unclosed excerpt");
    assert_redacted(&excerpt, &["SECRETQ"]);

    let continued = ErrorOutputCollector::new(ScrubConfig::default());
    continued.push_bytes(base.as_bytes());
    continued.push_bytes(b"SECRETQ_MORE");
    let excerpt = continued.take_excerpt().expect("continued excerpt");
    assert_redacted(&excerpt, &["SECRETQ"]);

    let closed_later = ErrorOutputCollector::new(ScrubConfig::default());
    closed_later.push_bytes(base.as_bytes());
    closed_later.push_bytes(b"SECRETQ_END\" safe_after");
    let excerpt = closed_later.take_excerpt().expect("closed later excerpt");
    assert_redacted(&excerpt, &["SECRETQ"]);
    assert!(excerpt.ends_with(" safe_after"));

    let even_quotes = ErrorOutputCollector::new(ScrubConfig::default());
    even_quotes.push_bytes(base.as_bytes());
    even_quotes.push_bytes(b"\" note=\"unclosed");
    let excerpt = even_quotes.take_excerpt().expect("even quotes excerpt");
    assert_redacted(&excerpt, &["SECRETQ"]);
}

#[test]
fn f1_raw_front_trim_carries_long_multiword_authorization_header() {
    let single = ErrorOutputCollector::new(ScrubConfig::default());
    let single_payload = format!(
        "Authorization: Digest {}SECRET_RESPONSE_999\n",
        "param ".repeat(TEST_F1_DIGEST_REPEAT)
    );
    single.push_bytes(single_payload.as_bytes());
    let excerpt = single.take_excerpt().expect("single digest excerpt");
    assert_redacted(&excerpt, &["SECRET_RESPONSE_999", "param"]);

    let chunked = ErrorOutputCollector::new(ScrubConfig::default());
    let chunked_payload = format!(
        "Authorization: Digest {}SECRET_RESPONSE_999\nsafe_line",
        "param ".repeat(TEST_F1_DIGEST_MULTI_REPEAT)
    );
    push_in_chunks(&chunked, chunked_payload.as_bytes());
    let excerpt = chunked.take_excerpt().expect("chunked digest excerpt");
    assert_redacted(&excerpt, &["SECRET_RESPONSE_999", "param"]);
    assert!(excerpt.ends_with("safe_line"));
}

#[test]
fn h3_url_query_and_fragment_split_across_compaction_chunks() {
    let prefix = "x".repeat(TEST_H3_URL_PREFIX_LEN);

    let query = ErrorOutputCollector::new(ScrubConfig::default());
    push_in_chunks(
        &query,
        format!("{prefix} https://host.test/path?k=").as_bytes(),
    );
    query.push_bytes(b"URL_QUERY_SECRET_466 end");
    let excerpt = query.take_excerpt().expect("query excerpt");
    assert!(excerpt.contains("https://host.test/path"));
    assert!(!excerpt.contains("URL_QUERY_SECRET_466"));

    let fragment = ErrorOutputCollector::new(ScrubConfig::default());
    push_in_chunks(
        &fragment,
        format!("{prefix} https://host.test/path#").as_bytes(),
    );
    fragment.push_bytes(b"URL_FRAG_SECRET_466 end");
    let excerpt = fragment.take_excerpt().expect("fragment excerpt");
    assert!(excerpt.contains("https://host.test/path"));
    assert!(!excerpt.contains("URL_FRAG_SECRET_466"));

    let invite = ErrorOutputCollector::new(ScrubConfig::default());
    push_in_chunks(
        &invite,
        format!("{prefix} https://host.test/join#code=PART1").as_bytes(),
    );
    invite.push_bytes(b"&extra=INVITE_TAIL_466 end");
    let excerpt = invite.take_excerpt().expect("invite excerpt");
    assert_redacted(&excerpt, &["PART1", "INVITE_TAIL_466"]);
}

#[test]
fn h3_pattern_prefixed_exact_secret_split_across_compaction_chunks() {
    let prefix = "x".repeat(TEST_H3_EXACT_PREFIX_LEN);

    let token_secret = "sk-part1,SECRET_TAIL";
    let token_collector = ErrorOutputCollector::new(config_with_secret(token_secret));
    push_in_chunks(&token_collector, format!("{prefix} sk-part1").as_bytes());
    token_collector.push_bytes(b",SECRET_TAIL end");
    let excerpt = token_collector.take_excerpt().expect("prefixed excerpt");
    assert_redacted(&excerpt, &["sk-part1", "SECRET_TAIL"]);
    assert!(excerpt.ends_with(" end"));

    let home_secret = format!("{TEST_UNIX_HOME}/secret_tail");
    let mut home_config = ScrubConfig::from_launch(&[], &[], Some(TEST_UNIX_HOME));
    home_config.with_extra_exact_value(&home_secret);
    let home_collector = ErrorOutputCollector::new(home_config);
    push_in_chunks(
        &home_collector,
        format!("{prefix} {TEST_UNIX_HOME}").as_bytes(),
    );
    home_collector.push_bytes(b"/secret_tail end");
    let excerpt = home_collector.take_excerpt().expect("home excerpt");
    assert_redacted(&excerpt, &["secret_tail", TEST_UNIX_HOME]);
    assert!(excerpt.ends_with(" end"));
}

#[test]
fn h3_multiline_secret_newline_split_at_compaction_edge() {
    let secret = "sk-multihead466\nMULTI_TAIL_466";
    let collector = ErrorOutputCollector::new(config_with_secret(secret));
    let payload = format!(
        "{} sk-multihead466\nMULTI_TAIL_466 {}",
        "a".repeat(TEST_H3_MULTI_PREFIX_LEN),
        "b".repeat(TEST_H3_MULTI_TAIL_LEN),
    );
    push_in_chunks(&collector, payload.as_bytes());
    let excerpt = collector.take_excerpt().expect("multiline excerpt");
    assert_redacted(&excerpt, &["sk-multihead466", "MULTI_TAIL_466"]);
}

#[test]
fn h3_spaced_password_split_at_compaction_edge() {
    let collector = ErrorOutputCollector::new(ScrubConfig::default());
    let payload = format!(
        "{}password = SPACED_PW_466&sk-{}",
        "a".repeat(TEST_H3_SPACED_PREFIX_LEN),
        "T".repeat(TEST_H3_SPACED_TAIL_LEN),
    );
    push_in_chunks(&collector, payload.as_bytes());
    let excerpt = collector.take_excerpt().expect("spaced excerpt");
    assert_redacted(&excerpt, &["SPACED_PW_466", "TTTT"]);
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
    let trimmed = config.scrub_trimmed("exact-tail-466 end", true, false);
    assert_redacted(&trimmed, &["exact-tail-466"]);
    assert!(trimmed.ends_with(" end"));
}
