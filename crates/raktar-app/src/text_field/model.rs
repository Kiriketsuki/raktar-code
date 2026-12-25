use std::fmt;
use std::sync::Arc;

use super::text::{
    Position, byte_to_utf16_offset, floor_grapheme_boundary, hidden_display_offset,
    hidden_model_offset, masked_text, utf16_to_byte_offset,
};
use super::undo::{EditKind, UndoHistory};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldMode {
    Editable,
    ReadOnly,
    Disabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShownRow {
    pub start: Position,
    pub end: Position,
    pub last_cursor: Position,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextConfig {
    pub multiline: bool,
    pub hidden: bool,
    pub mode: FieldMode,
}

impl TextConfig {
    pub const fn single_line() -> Self {
        Self {
            multiline: false,
            hidden: false,
            mode: FieldMode::Editable,
        }
    }

    pub const fn multi_line() -> Self {
        Self {
            multiline: true,
            hidden: false,
            mode: FieldMode::Editable,
        }
    }

    pub const fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }

    pub const fn mode(mut self, mode: FieldMode) -> Self {
        self.mode = mode;
        self
    }
}

#[derive(Clone)]
pub(crate) struct Line {
    pub id: u64,
    pub revision: u64,
    pub text: Arc<str>,
}

#[derive(Clone, Copy)]
pub(crate) struct LineChange {
    pub old_start: usize,
    pub old_len: usize,
    pub new_start: usize,
    pub new_len: usize,
}

#[derive(Clone)]
pub(crate) struct Composition {
    pub(crate) range: (Position, Position),
    pub(crate) original: (Position, Position),
    pub(crate) original_text: String,
    pub(crate) original_cursor: Position,
    pub(crate) original_anchor: Option<Position>,
    pub(crate) time_ms: u64,
}

#[derive(Clone)]
pub struct TextModel {
    pub(crate) config: TextConfig,
    pub(crate) lines: Vec<Line>,
    pub(crate) cursor: Position,
    pub(crate) anchor: Option<Position>,
    pub(crate) desired_column: Option<usize>,
    pub(crate) composition: Option<Composition>,
    pub(crate) undo: UndoHistory,
    pub(crate) next_id: u64,
    pub(crate) next_revision: u64,
    pub(crate) text_revision: u64,
    pub(crate) change: LineChange,
    pub(crate) seq: u64,
    pub(crate) join_kind: Option<EditKind>,
}

impl fmt::Debug for TextModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextModel")
            .field("multiline", &self.config.multiline)
            .field("hidden", &self.config.hidden)
            .field("mode", &self.config.mode)
            .field("line_count", &self.lines.len())
            .finish_non_exhaustive()
    }
}

impl TextModel {
    pub fn new(config: TextConfig) -> Self {
        let line = Line {
            id: 0,
            revision: 0,
            text: Arc::from(""),
        };
        Self {
            config,
            lines: vec![line],
            cursor: Position::default(),
            anchor: None,
            desired_column: None,
            composition: None,
            undo: UndoHistory::default(),
            next_id: 1,
            next_revision: 1,
            text_revision: 0,
            change: LineChange {
                old_start: 0,
                old_len: 0,
                new_start: 0,
                new_len: 1,
            },
            seq: 0,
            join_kind: None,
        }
    }

    pub fn config(&self) -> TextConfig {
        self.config
    }

    pub fn multiline(&self) -> bool {
        self.config.multiline
    }

    pub fn hidden(&self) -> bool {
        self.config.hidden
    }

    pub fn mode(&self) -> FieldMode {
        self.config.mode
    }

    pub fn can_edit(&self) -> bool {
        self.config.mode == FieldMode::Editable
    }

    pub fn with_mode(mut self, mode: FieldMode) -> Self {
        if self.config.mode != mode && self.composition.is_some() {
            self = self.settle_composition();
        }
        self.config.mode = mode;
        self
    }

    pub fn with_hidden(mut self, hidden: bool) -> Self {
        if self.config.hidden != hidden && self.composition.is_some() {
            self = self.settle_composition();
        }
        self.config.hidden = hidden;
        self
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.iter().all(|line| line.text.is_empty())
    }

    pub fn line_revision(&self, line: usize) -> Option<u64> {
        self.lines.get(line).map(|line| line.revision)
    }

    pub fn line_id(&self, line: usize) -> Option<u64> {
        self.lines.get(line).map(|line| line.id)
    }

    pub(crate) fn line_text(&self, line: usize) -> &str {
        self.lines
            .get(line)
            .map(|line| line.text.as_ref())
            .unwrap_or("")
    }

    pub(crate) fn line_id_at(&self, line: usize) -> u64 {
        self.lines.get(line).map(|line| line.id).unwrap_or(0)
    }

    pub(crate) fn line_revision_at(&self, line: usize) -> u64 {
        self.lines.get(line).map(|line| line.revision).unwrap_or(0)
    }

    pub fn text_revision(&self) -> u64 {
        self.text_revision
    }

    pub fn value(&self) -> String {
        let mut out = String::new();
        for (index, line) in self.lines.iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            out.push_str(&line.text);
        }
        out
    }

    pub fn value_equals(&self, other: &str) -> bool {
        let mut parts = other.split('\n');
        for line in &self.lines {
            if parts.next() != Some(line.text.as_ref()) {
                return false;
            }
        }
        parts.next().is_none()
    }

    pub fn cursor(&self) -> Position {
        self.cursor
    }

    pub fn selection(&self) -> Option<(Position, Position)> {
        let anchor = self.anchor?;
        if anchor == self.cursor {
            return None;
        }
        Some(if anchor <= self.cursor {
            (anchor, self.cursor)
        } else {
            (self.cursor, anchor)
        })
    }

    pub fn is_composing(&self) -> bool {
        self.composition.is_some()
    }

    pub fn composition_range(&self) -> Option<(Position, Position)> {
        self.composition
            .as_ref()
            .map(|composition| composition.range)
    }

    pub fn can_copy(&self) -> bool {
        !self.config.hidden
    }

    pub fn snap_position(&self, position: Position) -> Position {
        let line = if self.lines.is_empty() {
            0
        } else {
            position.line.min(self.lines.len().saturating_sub(1))
        };
        let text = self.line_text(line);
        let byte = floor_grapheme_boundary(text, position.byte.min(text.len()));
        Position::new(line, byte)
    }

    pub(crate) fn is_char_position(&self, position: Position) -> bool {
        let Some(line) = self.lines.get(position.line) else {
            return false;
        };
        position.byte <= line.text.len() && line.text.is_char_boundary(position.byte)
    }

    pub(crate) fn end_after_text(start: Position, inserted: &str) -> Position {
        let newlines = inserted.matches('\n').count();
        if newlines == 0 {
            return Position::new(start.line, start.byte.saturating_add(inserted.len()));
        }
        let tail = inserted.rsplit('\n').next().map(str::len).unwrap_or(0);
        Position::new(start.line.saturating_add(newlines), tail)
    }

    pub(crate) fn doc_start(&self) -> Position {
        Position::new(0, 0)
    }

    pub(crate) fn doc_end(&self) -> Position {
        let line = self.lines.len().saturating_sub(1);
        Position::new(line, self.line_text(line).len())
    }

    pub(crate) fn text_between(&self, start: Position, end: Position) -> String {
        let start = self.snap_position(start);
        let end = self.snap_position(end);
        self.text_between_exact(start, end)
    }

    pub(crate) fn text_between_exact(&self, start: Position, end: Position) -> String {
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        if start.line == end.line {
            return self
                .line_text(start.line)
                .get(start.byte..end.byte)
                .unwrap_or("")
                .to_string();
        }
        let mut out = String::new();
        out.push_str(self.line_text(start.line).get(start.byte..).unwrap_or(""));
        for line in (start.line.saturating_add(1))..end.line {
            out.push('\n');
            out.push_str(self.line_text(line));
        }
        out.push('\n');
        out.push_str(self.line_text(end.line).get(..end.byte).unwrap_or(""));
        out
    }

    pub(crate) fn selected_text(&self) -> String {
        match self.selection() {
            Some((start, end)) => self.text_between(start, end),
            None => String::new(),
        }
    }

    pub(crate) fn display_text(&self, line: usize) -> Arc<str> {
        let text = self.line_text(line);
        if self.config.hidden {
            Arc::from(masked_text(text).as_str())
        } else {
            self.lines
                .get(line)
                .map(|line| Arc::clone(&line.text))
                .unwrap_or_else(|| Arc::from(""))
        }
    }

    pub(crate) fn display_offset(&self, line: usize, byte: usize) -> usize {
        let text = self.line_text(line);
        let byte = floor_grapheme_boundary(text, byte.min(text.len()));
        if self.config.hidden {
            hidden_display_offset(text, byte)
        } else {
            byte
        }
    }

    pub(crate) fn model_offset(&self, line: usize, display_byte: usize) -> usize {
        let text = self.line_text(line);
        if self.config.hidden {
            hidden_model_offset(text, display_byte)
        } else {
            floor_grapheme_boundary(text, display_byte.min(text.len()))
        }
    }

    pub fn utf16_len(&self) -> usize {
        let mut total = 0usize;
        for (index, line) in self.lines.iter().enumerate() {
            if index > 0 {
                total = total.saturating_add(1);
            }
            total = total.saturating_add(line_to_utf16(&line.text));
        }
        total
    }

    pub fn position_to_utf16(&self, position: Position) -> usize {
        let position = self.snap_position(position);
        let mut total = 0usize;
        for (index, line) in self.lines.iter().enumerate() {
            if index >= position.line {
                break;
            }
            total = total.saturating_add(line_to_utf16(&line.text));
            total = total.saturating_add(1);
        }
        total = total.saturating_add(byte_to_utf16_offset(
            self.line_text(position.line),
            position.byte,
        ));
        total
    }

    pub fn position_from_utf16(&self, offset: usize) -> Position {
        let mut remaining = offset;
        for (index, line) in self.lines.iter().enumerate() {
            let line_units = line_to_utf16(&line.text);
            if remaining <= line_units {
                let byte = utf16_to_byte_offset(&line.text, remaining);
                return Position::new(index, byte);
            }
            let is_last = index.saturating_add(1) >= self.lines.len();
            if is_last {
                return Position::new(index, line.text.len());
            }
            if remaining == line_units.saturating_add(1) {
                return Position::new(index.saturating_add(1), 0);
            }
            remaining = remaining.saturating_sub(line_units.saturating_add(1));
        }
        Position::default()
    }

    pub(crate) fn position_after_utf16_text(
        &self,
        start: Position,
        inserted: &str,
        utf16_offset: Option<usize>,
    ) -> Position {
        let byte_in_text = match utf16_offset {
            Some(offset) => utf16_to_byte_offset(inserted, offset),
            None => inserted.len(),
        };
        let prefix = inserted.get(..byte_in_text).unwrap_or(inserted);
        let newlines = prefix.matches('\n').count();
        if newlines == 0 {
            return Position::new(start.line, start.byte.saturating_add(prefix.len()));
        }
        let tail = prefix.rsplit('\n').next().map(str::len).unwrap_or(0);
        Position::new(start.line.saturating_add(newlines), tail)
    }
}

fn line_to_utf16(text: &str) -> usize {
    text.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_equals_matches_empty_single_line_multiline_and_hidden_text() {
        let empty = TextModel::new(TextConfig::single_line());
        assert!(empty.value_equals(""));
        assert!(!empty.value_equals("a"));
        assert!(!empty.value_equals("\n"));

        let secret = TextModel::new(TextConfig::single_line().hidden()).set_value("token-123", 0);
        assert!(secret.value_equals("token-123"));
        assert!(!secret.value_equals("token-124"));
        assert!(!secret.value_equals("token-123\n"));

        let multi = TextModel::new(TextConfig::multi_line()).set_value("one\ntwo\n", 0);
        assert!(multi.value_equals("one\ntwo\n"));
        assert!(!multi.value_equals("one\ntwo"));
        assert!(!multi.value_equals("one\ntwo\nthree"));
    }
}
