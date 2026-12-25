use crate::text_scanner::BlockScanner;

/// Maximum length of a client supplied id in UTF-16 code units after the trim.
/// Spec 02 B189.
pub const ID_MAX_LENGTH: usize = 256;

/// Spec 05 B136: one message gets at most one step in 400 ms.
pub const TEXT_STEP_INTERVAL_MS: u64 = 400;

/// Spec 05 B137: when no new text arrives for 800 ms, show all held text.
pub const TEXT_QUIET_RELEASE_MS: u64 = 800;

/// Trim the ECMAScript white space and line terminator set at both ends.
pub fn trim_white_space(text: &str) -> &str {
    text.trim_matches(|character| {
        matches!(
            character,
            '\u{0009}'
                | '\u{000A}'
                | '\u{000B}'
                | '\u{000C}'
                | '\u{000D}'
                | '\u{0020}'
                | '\u{00A0}'
                | '\u{1680}'
                | '\u{2000}'
                ..='\u{200A}'
                    | '\u{2028}'
                    | '\u{2029}'
                    | '\u{202F}'
                    | '\u{205F}'
                    | '\u{3000}'
                    | '\u{FEFF}'
        )
    })
}

/// Count the UTF-16 code units of the text.
pub fn utf16_length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Check one client supplied id against the limit after the trim.
/// Spec 02 B189 and the spec 07 input table.
pub fn id_within_limit(id: &str) -> bool {
    let trimmed = trim_white_space(id);
    let units = utf16_length(trimmed);
    (1..=ID_MAX_LENGTH).contains(&units)
}

/// Cut the text at a limit in UTF-16 code units.
/// A cut inside a character of two code units drops the whole character.
pub fn cut_utf16(text: &str, limit: usize) -> &str {
    let mut units = 0usize;
    for (index, character) in text.char_indices() {
        let next = units.saturating_add(character.len_utf16());
        if next > limit {
            return text.get(..index).unwrap_or_default();
        }
        units = next;
    }
    text
}

/// Spec 05 B140: the offset in UTF-16 code units when next continues previous.
/// Returns nothing when next does not start with previous.
pub fn text_step(previous: &str, next: &str) -> Option<u64> {
    if !next.starts_with(previous) {
        return None;
    }
    u64::try_from(utf16_length(previous)).ok()
}

/// State of one streamed text item across the steps of spec 05 B133 to B139.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextStream {
    full_text: String,
    shown_text: String,
    prefix_match_len: usize,
    scanner: BlockScanner,
    last_text_ms: Option<u64>,
    last_step_ms: Option<u64>,
}

/// Result of one text stream input.
/// The release holds the whole item text of one step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextStreamStep {
    pub stream: TextStream,
    pub release: Option<String>,
}

impl TextStream {
    /// Spec 05 B137: time in milliseconds when held text reaches the quiet limit.
    pub fn quiet_deadline_ms(&self) -> Option<u64> {
        if self.is_caught_up() {
            return None;
        }
        let last_text_ms = self.last_text_ms?;
        Some(last_text_ms.saturating_add(TEXT_QUIET_RELEASE_MS))
    }

    pub fn shown_text(&self) -> &str {
        &self.shown_text
    }

    pub fn full_text(&self) -> &str {
        &self.full_text
    }

    /// Total bytes read by the incremental block scanner.
    pub fn bytes_scanned(&self) -> u64 {
        self.scanner.bytes_scanned()
    }

    fn is_caught_up(&self) -> bool {
        self.prefix_match_len == self.shown_text.len()
            && self.full_text.len() == self.shown_text.len()
    }
}

/// Spec 05 B133 to B139: add a new part of the text item at a fixed time.
pub fn text_stream_push(stream: TextStream, part: &str, now_ms: u64) -> TextStreamStep {
    if part.is_empty() {
        return no_release(stream);
    }
    let mut next = stream;
    let old_full_len = next.full_text.len();
    next.full_text.push_str(part);
    next.scanner.push_bytes(part.as_bytes());
    if next.prefix_match_len == old_full_len
        && let Some(shown_tail) = next.shown_text.as_bytes().get(old_full_len..)
    {
        let extra = common_prefix_bytes(part.as_bytes(), shown_tail);
        next.prefix_match_len = next.prefix_match_len.saturating_add(extra);
    }
    next.last_text_ms = Some(now_ms);
    decide_text_step(next, now_ms)
}

/// Spec 05 B139: set the held text to a new full text at a fixed time.
pub fn text_stream_replace(stream: TextStream, full_text: &str, now_ms: u64) -> TextStreamStep {
    if full_text == stream.full_text {
        return no_release(stream);
    }
    let mut next = stream;
    next.full_text.clear();
    next.full_text.push_str(full_text);
    next.scanner.reset_and_scan(next.full_text.as_bytes());
    next.prefix_match_len =
        common_prefix_bytes(next.full_text.as_bytes(), next.shown_text.as_bytes());
    next.last_text_ms = Some(now_ms);
    decide_text_step(next, now_ms)
}

/// Spec 05 B138: show the full text at once at the end of the message.
pub fn text_stream_end(stream: TextStream, part: &str, now_ms: u64) -> TextStreamStep {
    let mut next = stream;
    if !part.is_empty() {
        next.full_text.push_str(part);
        next.scanner.push_bytes(part.as_bytes());
        next.last_text_ms = Some(now_ms);
    }
    release_full(next, now_ms)
}

/// Spec 05 B137: show all held text after 800 ms without new text.
pub fn text_stream_quiet(stream: TextStream, now_ms: u64) -> TextStreamStep {
    let Some(last_text_ms) = stream.last_text_ms else {
        return no_release(stream);
    };
    if stream.is_caught_up() {
        return no_release(stream);
    }
    if now_ms.saturating_sub(last_text_ms) < TEXT_QUIET_RELEASE_MS {
        return no_release(stream);
    }
    release_full(stream, now_ms)
}

fn no_release(stream: TextStream) -> TextStreamStep {
    TextStreamStep {
        stream,
        release: None,
    }
}

fn release_full(stream: TextStream, now_ms: u64) -> TextStreamStep {
    let text = stream.full_text.clone();
    let mut next = stream;
    next.prefix_match_len = text.len();
    next.shown_text = text.clone();
    next.last_step_ms = Some(now_ms);
    TextStreamStep {
        stream: next,
        release: Some(text),
    }
}

fn decide_text_step(stream: TextStream, now_ms: u64) -> TextStreamStep {
    if let Some(last_step_ms) = stream.last_step_ms
        && now_ms.saturating_sub(last_step_ms) < TEXT_STEP_INTERVAL_MS
    {
        return no_release(stream);
    }
    let Some(end) = stream.scanner.effective_boundary() else {
        return no_release(stream);
    };
    if end <= stream.prefix_match_len {
        return no_release(stream);
    }
    let Some(candidate) = stream.full_text.get(..end) else {
        return no_release(stream);
    };
    let release = candidate.to_string();
    let mut next = stream;
    next.prefix_match_len = release.len();
    next.shown_text = release.clone();
    next.last_step_ms = Some(now_ms);
    TextStreamStep {
        stream: next,
        release: Some(release),
    }
}

fn common_prefix_bytes(left: &[u8], right: &[u8]) -> usize {
    left.iter()
        .zip(right.iter())
        .take_while(|(first, second)| first == second)
        .count()
}
