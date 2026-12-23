use unicode_segmentation::UnicodeSegmentation;

use crate::shared_texts::HIDDEN_MASK;

const SINGLE_LINE_BREAK: char = ' ';
const MULTI_LINE_BREAK: char = '\n';
const WORD_CLASS: u8 = 0;
const SPACE_CLASS: u8 = 1;
const OTHER_CLASS: u8 = 2;

/// A byte offset in the text at a grapheme boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub line: usize,
    pub byte: usize,
}

impl Position {
    pub const fn new(line: usize, byte: usize) -> Self {
        Self { line, byte }
    }
}

fn snap_prefix(text: &str, byte_offset: usize) -> (usize, usize) {
    let mut bytes = 0usize;
    let mut utf16 = 0usize;
    for grapheme in text.graphemes(true) {
        let next_bytes = bytes.saturating_add(grapheme.len());
        if next_bytes > byte_offset {
            break;
        }
        bytes = next_bytes;
        utf16 = utf16.saturating_add(grapheme.chars().map(char::len_utf16).sum::<usize>());
    }
    (bytes, utf16)
}

/// Counts UTF-16 code units before `byte_offset`, rounded down to a grapheme.
pub fn byte_to_utf16_offset(text: &str, byte_offset: usize) -> usize {
    snap_prefix(text, byte_offset).1
}

/// Converts a UTF-16 offset to a byte offset, rounded down to a grapheme.
pub fn utf16_to_byte_offset(text: &str, utf16_offset: usize) -> usize {
    let mut bytes = 0usize;
    let mut utf16 = 0usize;
    for grapheme in text.graphemes(true) {
        let units: usize = grapheme.chars().map(char::len_utf16).sum();
        if utf16.saturating_add(units) > utf16_offset {
            break;
        }
        utf16 = utf16.saturating_add(units);
        bytes = bytes.saturating_add(grapheme.len());
    }
    bytes
}

pub(crate) fn floor_grapheme_boundary(text: &str, byte_offset: usize) -> usize {
    snap_prefix(text, byte_offset).0
}

pub(crate) fn ceil_grapheme_boundary(text: &str, byte_offset: usize) -> usize {
    let mut bytes = 0usize;
    for grapheme in text.graphemes(true) {
        let next = bytes.saturating_add(grapheme.len());
        if next >= byte_offset {
            return next;
        }
        bytes = next;
    }
    text.len()
}

pub(crate) fn next_grapheme_boundary(text: &str, byte_offset: usize) -> usize {
    let mut bytes = 0usize;
    for grapheme in text.graphemes(true) {
        let next = bytes.saturating_add(grapheme.len());
        if next > byte_offset {
            return next;
        }
        bytes = next;
    }
    text.len()
}

pub(crate) fn prev_grapheme_boundary(text: &str, byte_offset: usize) -> usize {
    let mut bytes = 0usize;
    for grapheme in text.graphemes(true) {
        let next = bytes.saturating_add(grapheme.len());
        if next >= byte_offset {
            return bytes;
        }
        bytes = next;
    }
    text.len()
}

pub(crate) fn grapheme_column(text: &str, byte_offset: usize) -> usize {
    let mut bytes = 0usize;
    let mut column = 0usize;
    for grapheme in text.graphemes(true) {
        if bytes >= byte_offset {
            break;
        }
        bytes = bytes.saturating_add(grapheme.len());
        column = column.saturating_add(1);
    }
    column
}

pub(crate) fn byte_for_column(text: &str, column: usize) -> usize {
    let mut bytes = 0usize;
    let mut index = 0usize;
    for grapheme in text.graphemes(true) {
        if index == column {
            return bytes;
        }
        bytes = bytes.saturating_add(grapheme.len());
        index = index.saturating_add(1);
    }
    text.len()
}

pub(crate) fn grapheme_count(text: &str) -> usize {
    text.graphemes(true).count()
}

pub(crate) fn masked_text(text: &str) -> String {
    let count = grapheme_count(text);
    HIDDEN_MASK.repeat(count)
}

pub(crate) fn hidden_display_offset(text: &str, byte_offset: usize) -> usize {
    let graphemes = text
        .graphemes(true)
        .take_while({
            let mut consumed = 0usize;
            move |grapheme| {
                if consumed >= byte_offset {
                    return false;
                }
                consumed = consumed.saturating_add(grapheme.len());
                true
            }
        })
        .count();
    graphemes.saturating_mul(HIDDEN_MASK.len())
}

pub(crate) fn hidden_model_offset(text: &str, display_byte: usize) -> usize {
    let mask_len = HIDDEN_MASK.len().max(1);
    let column = display_byte / mask_len;
    byte_for_column(text, column)
}

fn class_of(ch: char) -> u8 {
    if ch.is_alphanumeric() || ch == '_' {
        WORD_CLASS
    } else if ch.is_whitespace() {
        SPACE_CLASS
    } else {
        OTHER_CLASS
    }
}

fn grapheme_class(grapheme: &str) -> Option<u8> {
    grapheme.chars().next().map(class_of)
}

fn word_left_with_steps(text: &str, byte_offset: usize) -> (usize, usize) {
    if text.is_empty() {
        return (0, 0);
    }
    let limit = byte_offset.min(text.len());
    let mut boundary = 0usize;
    let mut steps = 0usize;
    let mut run_start = 0usize;
    let mut last_word = false;
    let mut last_word_start = None;
    for (start, grapheme) in text.grapheme_indices(true) {
        let end = start.saturating_add(grapheme.len());
        if end > limit {
            break;
        }
        steps = steps.saturating_add(1);
        let word = grapheme_class(grapheme) == Some(WORD_CLASS);
        if word != last_word {
            last_word = word;
            run_start = start;
        }
        if word {
            last_word_start = Some(run_start);
        }
        boundary = end;
    }
    if boundary == 0 {
        return (0, steps);
    }
    let target = if last_word {
        run_start
    } else {
        last_word_start.unwrap_or(0)
    };
    (target, steps)
}

pub(crate) fn word_left_boundary(text: &str, byte_offset: usize) -> usize {
    word_left_with_steps(text, byte_offset).0
}

pub fn word_left_scan_steps(text: &str, byte_offset: usize) -> usize {
    word_left_with_steps(text, byte_offset).1
}

fn word_right_with_steps(text: &str, byte_offset: usize) -> (usize, usize) {
    if text.is_empty() {
        return (0, 0);
    }
    let limit = byte_offset.min(text.len());
    let mut cursor = 0usize;
    let mut steps = 0usize;
    let mut found_word = false;
    for (start, grapheme) in text.grapheme_indices(true) {
        steps = steps.saturating_add(1);
        let end = start.saturating_add(grapheme.len());
        if end <= limit {
            cursor = end;
            continue;
        }
        let word = grapheme_class(grapheme) == Some(WORD_CLASS);
        if word {
            found_word = true;
            cursor = end;
        } else if found_word {
            break;
        } else {
            cursor = end;
        }
    }
    (cursor, steps)
}

pub(crate) fn word_right_boundary(text: &str, byte_offset: usize) -> usize {
    word_right_with_steps(text, byte_offset).0
}

pub fn word_right_scan_steps(text: &str, byte_offset: usize) -> usize {
    word_right_with_steps(text, byte_offset).1
}

fn word_bounds_with_steps(text: &str, byte_offset: usize) -> ((usize, usize), usize) {
    if text.is_empty() {
        return ((0, 0), 0);
    }
    let limit = byte_offset.min(text.len());
    let mut steps = 0usize;
    let mut run_start = 0usize;
    let mut run_class = None;
    let mut probe_start = 0usize;
    let mut probe_class = OTHER_CLASS;
    let mut found = false;
    for (start, grapheme) in text.grapheme_indices(true) {
        steps = steps.saturating_add(1);
        let end = start.saturating_add(grapheme.len());
        let class = grapheme_class(grapheme).unwrap_or(OTHER_CLASS);
        if Some(class) != run_class {
            run_class = Some(class);
            run_start = start;
        }
        if limit < text.len() && start <= limit && limit < end {
            probe_start = start;
            probe_class = class;
            found = true;
            break;
        }
        if limit == text.len() {
            probe_start = start;
            probe_class = class;
            found = true;
        }
    }
    let mut end = probe_start;
    if found {
        for (offset, grapheme) in text[probe_start..].grapheme_indices(true) {
            steps = steps.saturating_add(1);
            let class = grapheme_class(grapheme).unwrap_or(OTHER_CLASS);
            if class != probe_class {
                break;
            }
            end = probe_start
                .saturating_add(offset)
                .saturating_add(grapheme.len());
        }
    }
    ((run_start, end), steps)
}

pub(crate) fn word_bounds_at(text: &str, byte_offset: usize) -> (usize, usize) {
    word_bounds_with_steps(text, byte_offset).0
}

pub fn word_bounds_scan_steps(text: &str, byte_offset: usize) -> usize {
    word_bounds_with_steps(text, byte_offset).1
}

pub(crate) fn normalize_inserted(text: &str, multiline: bool) -> String {
    let break_char = if multiline {
        MULTI_LINE_BREAK
    } else {
        SINGLE_LINE_BREAK
    };
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(break_char);
            }
            '\n' => out.push(break_char),
            other => out.push(other),
        }
    }
    out
}
