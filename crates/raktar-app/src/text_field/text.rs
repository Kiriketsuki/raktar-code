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

fn class_at(text: &str, byte: usize) -> Option<u8> {
    text.get(byte..)?.chars().next().map(class_of)
}

pub(crate) fn word_left_boundary(text: &str, byte_offset: usize) -> usize {
    if text.is_empty() {
        return 0;
    }
    let mut cursor = floor_grapheme_boundary(text, byte_offset.min(text.len()));
    if cursor == text.len() {
        cursor = prev_grapheme_boundary(text, cursor);
    }
    if cursor > 0 && class_at(text, cursor) != Some(WORD_CLASS) {
        while cursor > 0 && class_at(text, cursor) != Some(WORD_CLASS) {
            let previous = prev_grapheme_boundary(text, cursor);
            cursor = previous;
        }
    }
    while cursor > 0 {
        let previous = prev_grapheme_boundary(text, cursor);
        if class_at(text, previous) == Some(WORD_CLASS) {
            cursor = previous;
        } else {
            break;
        }
    }
    cursor
}

pub(crate) fn word_right_boundary(text: &str, byte_offset: usize) -> usize {
    if text.is_empty() {
        return 0;
    }
    let mut cursor = floor_grapheme_boundary(text, byte_offset.min(text.len()));
    while cursor < text.len() && class_at(text, cursor) != Some(WORD_CLASS) {
        cursor = next_grapheme_boundary(text, cursor);
    }
    while cursor < text.len() && class_at(text, cursor) == Some(WORD_CLASS) {
        cursor = next_grapheme_boundary(text, cursor);
    }
    cursor
}

pub(crate) fn word_bounds_at(text: &str, byte_offset: usize) -> (usize, usize) {
    if text.is_empty() {
        return (0, 0);
    }
    let byte = floor_grapheme_boundary(text, byte_offset.min(text.len()));
    let probe = if byte < text.len() {
        byte
    } else {
        prev_grapheme_boundary(text, byte)
    };
    let Some(class) = class_at(text, probe) else {
        return (text.len(), text.len());
    };
    let mut start = probe;
    while start > 0 {
        let previous = prev_grapheme_boundary(text, start);
        if class_at(text, previous) == Some(class) {
            start = previous;
        } else {
            break;
        }
    }
    let mut end = start;
    while end < text.len() && class_at(text, end) == Some(class) {
        end = next_grapheme_boundary(text, end);
    }
    (start, end)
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
