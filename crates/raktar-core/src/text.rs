/// Maximum length of a client supplied id in UTF-16 code units after the trim.
/// Spec 02 B189.
pub const ID_MAX_LENGTH: usize = 256;

/// Spec 05 B136: one message gets at most one step in 400 ms.
pub const TEXT_STEP_INTERVAL_MS: u64 = 400;

/// Spec 05 B137: when no new text arrives for 800 ms, show all held text.
pub const TEXT_QUIET_RELEASE_MS: u64 = 800;

const FENCE_MIN_MARKERS: usize = 3;
const MAX_HEADING_HASHES: usize = 6;
const BOLD_MARKER: &str = "**";
const BOLD_ALTERNATE_MARKER: &str = "__";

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
        if self.full_text == self.shown_text {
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
}

/// Spec 05 B133 to B139: add a new part of the text item at a fixed time.
pub fn text_stream_push(stream: TextStream, part: &str, now_ms: u64) -> TextStreamStep {
    if part.is_empty() {
        return no_release(stream);
    }
    let mut next = stream;
    next.full_text.push_str(part);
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
    next.last_text_ms = Some(now_ms);
    decide_text_step(next, now_ms)
}

/// Spec 05 B138: show the full text at once at the end of the message.
pub fn text_stream_end(stream: TextStream, part: &str, now_ms: u64) -> TextStreamStep {
    let mut next = stream;
    if !part.is_empty() {
        next.full_text.push_str(part);
        next.last_text_ms = Some(now_ms);
    }
    release_full(next, now_ms)
}

/// Spec 05 B137: show all held text after 800 ms without new text.
pub fn text_stream_quiet(stream: TextStream, now_ms: u64) -> TextStreamStep {
    let Some(last_text_ms) = stream.last_text_ms else {
        return no_release(stream);
    };
    if stream.full_text == stream.shown_text {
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
    let Some(end) = last_block_end(&stream.full_text) else {
        return no_release(stream);
    };
    let Some(candidate) = stream.full_text.get(..end) else {
        return no_release(stream);
    };
    if !candidate_advances(&stream.full_text, &stream.shown_text, candidate) {
        return no_release(stream);
    }
    let release = candidate.to_string();
    let mut next = stream;
    next.shown_text = release.clone();
    next.last_step_ms = Some(now_ms);
    TextStreamStep {
        stream: next,
        release: Some(release),
    }
}

fn candidate_advances(full_text: &str, shown_text: &str, candidate: &str) -> bool {
    if full_text.starts_with(shown_text) {
        candidate.len() > shown_text.len() && candidate.starts_with(shown_text)
    } else {
        !shown_text.starts_with(candidate)
    }
}

#[derive(Debug, Clone, Copy)]
struct Fence {
    marker: char,
    length: usize,
}

fn last_block_end(full_text: &str) -> Option<usize> {
    let mut position = 0usize;
    let mut boundary = None;
    let mut fence: Option<Fence> = None;
    let mut pending_heading = false;
    let mut first_line = true;
    while position < full_text.len() {
        let rest = full_text.get(position..)?;
        let (raw_content, has_newline, line_end) = match rest.find('\n') {
            Some(offset) => {
                let content_end = position.checked_add(offset)?;
                let line_end = content_end.checked_add(1)?;
                (full_text.get(position..content_end)?, true, line_end)
            }
            None => (rest, false, full_text.len()),
        };
        let line = raw_content.strip_suffix('\r').unwrap_or(raw_content);
        if let Some(open_fence) = fence {
            if fence_closes(line, open_fence) && has_newline {
                boundary = Some(line_end);
                fence = None;
            }
            pending_heading = false;
        } else if let Some(open_fence) = fence_open(line) {
            fence = Some(open_fence);
            pending_heading = false;
        } else {
            let blank = is_blank_line(line);
            let heading = is_heading_first_column(line);
            let bold = is_bold_only(line);
            let heading_like = heading || bold;
            if !first_line && !pending_heading {
                if heading || is_list_item(line) {
                    boundary = Some(position);
                }
                if blank && has_newline {
                    boundary = Some(line_end);
                }
            }
            if !blank {
                pending_heading = heading_like;
            }
        }
        position = line_end;
        first_line = false;
    }
    boundary
}

fn fence_open(line: &str) -> Option<Fence> {
    let trimmed = line.trim_start_matches(|character| character == ' ' || character == '\t');
    let marker = trimmed.chars().next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let length = trimmed
        .chars()
        .take_while(|character| *character == marker)
        .count();
    if length < FENCE_MIN_MARKERS {
        return None;
    }
    Some(Fence { marker, length })
}

fn fence_closes(line: &str, open_fence: Fence) -> bool {
    let trimmed = line.trim_start_matches(|character| character == ' ' || character == '\t');
    let length = trimmed
        .chars()
        .take_while(|character| *character == open_fence.marker)
        .count();
    if length < open_fence.length {
        return false;
    }
    trimmed
        .chars()
        .skip(length)
        .all(|character| character == ' ' || character == '\t')
}

fn is_heading_first_column(line: &str) -> bool {
    let hashes = line
        .chars()
        .take_while(|character| *character == '#')
        .count();
    if !(1..=MAX_HEADING_HASHES).contains(&hashes) {
        return false;
    }
    match line.chars().nth(hashes) {
        None | Some(' ') | Some('\t') => true,
        Some(_) => false,
    }
}

fn is_bold_only(line: &str) -> bool {
    let trimmed = line.trim_matches(|character| character == ' ' || character == '\t');
    let body = match trimmed.strip_suffix(':') {
        Some(rest) => rest.trim_end_matches(|character| character == ' ' || character == '\t'),
        None => trimmed,
    };
    is_bold_span(body, BOLD_MARKER) || is_bold_span(body, BOLD_ALTERNATE_MARKER)
}

fn is_bold_span(text: &str, marker: &str) -> bool {
    let Some(inner) = text
        .strip_prefix(marker)
        .and_then(|rest| rest.strip_suffix(marker))
    else {
        return false;
    };
    !inner.is_empty() && !inner.contains(marker)
}

fn is_list_item(line: &str) -> bool {
    let trimmed = line.trim_start_matches(|character| character == ' ' || character == '\t');
    let mut characters = trimmed.chars().peekable();
    match characters.next() {
        Some('-' | '*' | '+') => matches!(characters.next(), None | Some(' ' | '\t')),
        Some(first) if first.is_ascii_digit() => {
            while characters.peek().is_some_and(|next| next.is_ascii_digit()) {
                let _ = characters.next();
            }
            match characters.next() {
                Some('.' | ')') => matches!(characters.next(), None | Some(' ' | '\t')),
                _ => false,
            }
        }
        _ => false,
    }
}

fn is_blank_line(line: &str) -> bool {
    line.chars()
        .all(|character| character == ' ' || character == '\t')
}
