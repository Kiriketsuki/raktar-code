use std::fmt;
use std::sync::Arc;

use super::text::{
    Position, byte_to_utf16_offset, ceil_grapheme_boundary, floor_grapheme_boundary,
    hidden_display_offset, hidden_model_offset, masked_text, normalize_inserted,
    utf16_to_byte_offset,
};
use super::undo::{EditKind, MergeMode, TYPING_PAUSE_MS, UndoEntry, UndoHistory};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldMode {
    Editable,
    ReadOnly,
    Disabled,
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
    pub seq: u64,
}

#[derive(Clone)]
struct Composition {
    range: (Position, Position),
    original: (Position, Position),
    original_text: String,
    original_cursor: Position,
    original_anchor: Option<Position>,
    time_ms: u64,
}

#[derive(Clone)]
pub struct TextModel {
    pub(crate) config: TextConfig,
    pub(crate) lines: Vec<Line>,
    pub(crate) cursor: Position,
    pub(crate) anchor: Option<Position>,
    pub(crate) desired_column: Option<usize>,
    composition: Option<Composition>,
    pub(crate) undo: UndoHistory,
    next_id: u64,
    next_revision: u64,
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
                seq: 0,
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
        self.config.mode = mode;
        self
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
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

    fn merge_mode(
        &self,
        start: Position,
        end: Position,
        inserted: &str,
        kind: EditKind,
        now_ms: u64,
    ) -> MergeMode {
        let Some(last) = self.undo.last() else {
            return MergeMode::Replace;
        };
        if last.kind != kind || self.join_kind != Some(kind) {
            return MergeMode::Replace;
        }
        if now_ms < last.time_ms || now_ms - last.time_ms > TYPING_PAUSE_MS {
            return MergeMode::Replace;
        }
        match kind {
            EditKind::Typing
                if inserted.is_empty()
                    || inserted.contains('\n')
                    || start != end
                    || last.end_after != start
                    || !last.removed.is_empty() =>
            {
                MergeMode::Replace
            }
            EditKind::Typing => MergeMode::AppendInserted,
            EditKind::DeleteBackward
                if inserted.is_empty()
                    && start.line == end.line
                    && last.start.line == last.end_old.line
                    && end == last.start
                    && start < end =>
            {
                MergeMode::PrependRemoved
            }
            _ => MergeMode::Replace,
        }
    }

    pub(crate) fn apply_replace(
        mut self,
        start: Position,
        end: Position,
        text: &str,
        kind: EditKind,
        now_ms: u64,
        record: bool,
    ) -> Self {
        let start = self.snap_position(start);
        let end = self.snap_position(end);
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        let inserted = normalize_inserted(text, self.config.multiline);
        let cursor_before = self.cursor;
        let anchor_before = self.anchor;
        let removed = if record {
            self.text_between(start, end)
        } else {
            String::new()
        };
        let merged = self.merge_mode(start, end, &inserted, kind, now_ms);
        let capacity = self
            .line_text(start.line)
            .len()
            .saturating_add(inserted.len())
            .saturating_add(self.line_text(end.line).len());
        let mut combined = String::with_capacity(capacity);
        if let Some(prefix) = self.line_text(start.line).get(..start.byte) {
            combined.push_str(prefix);
        }
        combined.push_str(&inserted);
        if let Some(suffix) = self.line_text(end.line).get(end.byte..) {
            combined.push_str(suffix);
        }
        let new_texts: Vec<Arc<str>> = if self.config.multiline {
            combined.split('\n').map(Arc::from).collect()
        } else {
            vec![Arc::from(combined)]
        };
        let first_old_id = self.lines.get(start.line).map(|line| line.id).unwrap_or(0);
        let old_len = end.line.saturating_sub(start.line).saturating_add(1);
        let mut next_id = self.next_id;
        let mut next_revision = self.next_revision;
        let mut new_lines = Vec::with_capacity(new_texts.len());
        for (index, text) in new_texts.into_iter().enumerate() {
            let id = if index == 0 {
                first_old_id
            } else {
                let id = next_id;
                next_id = next_id.wrapping_add(1);
                id
            };
            let revision = next_revision;
            next_revision = next_revision.wrapping_add(1);
            new_lines.push(Line { id, revision, text });
        }
        let new_len = new_lines.len();
        self.next_id = next_id;
        self.next_revision = next_revision;
        let old_range = start.line..start.line.saturating_add(old_len);
        let _ = self.lines.splice(old_range, new_lines);
        let newlines = inserted.matches('\n').count();
        let (cursor_line, raw_byte) = if newlines == 0 {
            (start.line, start.byte.saturating_add(inserted.len()))
        } else {
            let tail = inserted.rsplit('\n').next().map(str::len).unwrap_or(0);
            (start.line.saturating_add(newlines), tail)
        };
        let cursor_text = self.line_text(cursor_line);
        let snapped_byte = if inserted.is_empty() {
            floor_grapheme_boundary(cursor_text, raw_byte.min(cursor_text.len()))
        } else {
            ceil_grapheme_boundary(cursor_text, raw_byte.min(cursor_text.len()))
        };
        let cursor = Position::new(cursor_line, snapped_byte);
        self.cursor = cursor;
        self.anchor = None;
        self.desired_column = None;
        self.text_revision = self.text_revision.wrapping_add(1);
        self.seq = self.seq.wrapping_add(1);
        self.change = LineChange {
            old_start: start.line,
            old_len,
            new_start: start.line,
            new_len,
            seq: self.seq,
        };
        if record {
            let entry = UndoEntry {
                start,
                end_old: end,
                end_after: cursor,
                removed,
                inserted: inserted.clone(),
                cursor_before,
                anchor_before,
                cursor_after: cursor,
                anchor_after: None,
                kind,
                time_ms: now_ms,
            };
            self.undo.record(entry, merged);
            self.join_kind = match kind {
                EditKind::Typing if !inserted.is_empty() => Some(EditKind::Typing),
                EditKind::DeleteBackward if inserted.is_empty() => Some(EditKind::DeleteBackward),
                _ => None,
            };
        } else {
            self.join_kind = None;
        }
        self
    }

    pub(crate) fn settle_composition(self) -> Self {
        let Some(time_ms) = self
            .composition
            .as_ref()
            .map(|composition| composition.time_ms)
        else {
            return self;
        };
        self.commit_composition(None, time_ms)
    }

    pub(crate) fn insert_text_at(
        mut self,
        range: Option<(Position, Position)>,
        text: &str,
        kind: EditKind,
        now_ms: u64,
    ) -> Self {
        if !self.can_edit() {
            return self;
        }
        self = self.settle_composition();
        let (start, end) = match range {
            Some((start, end)) => {
                let start = self.snap_position(start);
                let end = self.snap_position(end);
                if start <= end {
                    (start, end)
                } else {
                    (end, start)
                }
            }
            None => match self.selection() {
                Some((start, end)) => (start, end),
                None => (self.cursor, self.cursor),
            },
        };
        if text.is_empty() && start == end {
            return self;
        }
        self.apply_replace(start, end, text, kind, now_ms, true)
    }

    pub fn type_text(self, text: &str, now_ms: u64) -> Self {
        self.insert_text_at(None, text, EditKind::Typing, now_ms)
    }

    pub fn paste(self, text: &str, now_ms: u64) -> Self {
        self.insert_text_at(None, text, EditKind::Paste, now_ms)
    }

    pub fn insert_line_break(self, now_ms: u64) -> Self {
        if !self.config.multiline {
            return self;
        }
        self.insert_text_at(None, "\n", EditKind::Newline, now_ms)
    }

    pub(crate) fn delete_selection(self, kind: EditKind, now_ms: u64) -> Self {
        if !self.can_edit() {
            return self;
        }
        let Some((start, end)) = self.selection() else {
            return self;
        };
        self.settle_composition()
            .apply_replace(start, end, "", kind, now_ms, true)
    }

    pub fn delete_backward(self, now_ms: u64) -> Self {
        if !self.can_edit() {
            return self;
        }
        let model = self.settle_composition();
        if let Some((start, end)) = model.selection() {
            return model.apply_replace(start, end, "", EditKind::Other, now_ms, true);
        }
        let cursor = model.snap_position(model.cursor);
        let line = model.line_text(cursor.line);
        if cursor.byte > 0 {
            let start = super::text::prev_grapheme_boundary(line, cursor.byte);
            return model.apply_replace(
                Position::new(cursor.line, start),
                cursor,
                "",
                EditKind::DeleteBackward,
                now_ms,
                true,
            );
        }
        if cursor.line > 0 {
            let previous = cursor.line.saturating_sub(1);
            let start = Position::new(previous, model.line_text(previous).len());
            let end = Position::new(cursor.line, 0);
            return model.apply_replace(start, end, "", EditKind::DeleteBackward, now_ms, true);
        }
        model
    }

    pub fn delete_forward(self, now_ms: u64) -> Self {
        if !self.can_edit() {
            return self;
        }
        let model = self.settle_composition();
        if let Some((start, end)) = model.selection() {
            return model.apply_replace(start, end, "", EditKind::Other, now_ms, true);
        }
        let cursor = model.snap_position(model.cursor);
        let line = model.line_text(cursor.line);
        if cursor.byte < line.len() {
            let end = super::text::next_grapheme_boundary(line, cursor.byte);
            return model.apply_replace(
                cursor,
                Position::new(cursor.line, end),
                "",
                EditKind::DeleteForward,
                now_ms,
                true,
            );
        }
        let next_line = cursor.line.saturating_add(1);
        if next_line < model.lines.len() {
            let start = Position::new(cursor.line, line.len());
            let end = Position::new(next_line, 0);
            return model.apply_replace(start, end, "", EditKind::DeleteForward, now_ms, true);
        }
        model
    }

    pub fn delete_word_backward(self, now_ms: u64) -> Self {
        if !self.can_edit() {
            return self;
        }
        if self.config.hidden {
            return self.delete_backward(now_ms);
        }
        let model = self.settle_composition();
        if let Some((start, end)) = model.selection() {
            return model.apply_replace(start, end, "", EditKind::Other, now_ms, true);
        }
        let cursor = model.snap_position(model.cursor);
        let line = model.line_text(cursor.line);
        if cursor.byte == 0 {
            return model.delete_backward(now_ms);
        }
        let start = super::text::word_left_boundary(line, cursor.byte);
        model.apply_replace(
            Position::new(cursor.line, start),
            cursor,
            "",
            EditKind::WordDelete,
            now_ms,
            true,
        )
    }

    pub fn delete_word_forward(self, now_ms: u64) -> Self {
        if !self.can_edit() {
            return self;
        }
        if self.config.hidden {
            return self.delete_forward(now_ms);
        }
        let model = self.settle_composition();
        if let Some((start, end)) = model.selection() {
            return model.apply_replace(start, end, "", EditKind::Other, now_ms, true);
        }
        let cursor = model.snap_position(model.cursor);
        let line = model.line_text(cursor.line);
        if cursor.byte >= line.len() {
            return model.delete_forward(now_ms);
        }
        let end = super::text::word_right_boundary(line, cursor.byte);
        model.apply_replace(
            cursor,
            Position::new(cursor.line, end.max(cursor.byte)),
            "",
            EditKind::WordDelete,
            now_ms,
            true,
        )
    }

    pub fn set_value(self, text: &str, now_ms: u64) -> Self {
        let start = Position::new(0, 0);
        let end = self.doc_end();
        let mut next = self.apply_replace(start, end, text, EditKind::Other, now_ms, false);
        next.composition = None;
        next.undo.clear();
        next.join_kind = None;
        next.anchor = None;
        next.desired_column = None;
        next
    }

    pub fn restore_value(self, text: &str, now_ms: u64) -> Self {
        let start = Position::new(0, 0);
        let end = self.doc_end();
        let mut next = self.apply_replace(start, end, text, EditKind::Other, now_ms, true);
        next.composition = None;
        next.join_kind = None;
        next.anchor = None;
        next.desired_column = None;
        next
    }

    pub fn undo(self, now_ms: u64) -> Self {
        if !self.can_edit() {
            return self;
        }
        if self.composition.is_some() {
            return self.cancel_composition();
        }
        let mut model = self;
        let Some(entry) = model.undo.pop_undo() else {
            return model;
        };
        model = model.apply_replace(
            entry.start,
            entry.end_after,
            &entry.removed,
            EditKind::Other,
            now_ms,
            false,
        );
        let cursor = model.snap_position(entry.cursor_before);
        model.cursor = cursor;
        model.anchor = entry
            .anchor_before
            .map(|anchor| model.snap_position(anchor));
        model.join_kind = None;
        model.desired_column = None;
        model.undo.push_redo(entry);
        model
    }

    pub fn redo(self, now_ms: u64) -> Self {
        if !self.can_edit() {
            return self;
        }
        let mut model = self.settle_composition();
        let Some(entry) = model.undo.pop_redo() else {
            return model;
        };
        model = model.apply_replace(
            entry.start,
            entry.end_old,
            &entry.inserted,
            EditKind::Other,
            now_ms,
            false,
        );
        let cursor = model.snap_position(entry.cursor_after);
        model.cursor = cursor;
        model.anchor = entry.anchor_after.map(|anchor| model.snap_position(anchor));
        model.join_kind = None;
        model.desired_column = None;
        model.undo.push_undo(entry);
        model
    }

    pub fn undo_depth(&self) -> usize {
        self.undo.undo_depth()
    }

    pub fn redo_depth(&self) -> usize {
        self.undo.redo_depth()
    }

    pub fn undo_bytes(&self) -> usize {
        self.undo.undo_bytes()
    }

    pub fn redo_bytes(&self) -> usize {
        self.undo.redo_bytes()
    }

    pub(crate) fn compose_at(
        self,
        range: Option<(Position, Position)>,
        text: &str,
        cursor_utf16_in_text: Option<usize>,
        now_ms: u64,
    ) -> Self {
        if !self.can_edit() {
            return self;
        }
        let existing = self.composition.clone();
        let mut model = self;
        let (start, end, original, original_text, original_cursor, original_anchor) =
            if let Some(composition) = existing {
                (
                    composition.range.0,
                    composition.range.1,
                    composition.original,
                    composition.original_text,
                    composition.original_cursor,
                    composition.original_anchor,
                )
            } else {
                let (start, end) = match range {
                    Some((start, end)) => {
                        let start = model.snap_position(start);
                        let end = model.snap_position(end);
                        if start <= end {
                            (start, end)
                        } else {
                            (end, start)
                        }
                    }
                    None => match model.selection() {
                        Some((start, end)) => (start, end),
                        None => (model.cursor, model.cursor),
                    },
                };
                let original_text = model.text_between(start, end);
                (
                    start,
                    end,
                    (start, end),
                    original_text,
                    model.cursor,
                    model.anchor,
                )
            };
        model = model.apply_replace(start, end, text, EditKind::Composition, now_ms, false);
        let composed_end = model.cursor;
        let cursor = model.position_after_utf16_text(start, text, cursor_utf16_in_text);
        let cursor = model.snap_position(cursor);
        model.cursor = cursor;
        model.anchor = None;
        model.composition = Some(Composition {
            range: (start, composed_end),
            original,
            original_text,
            original_cursor,
            original_anchor,
            time_ms: now_ms,
        });
        model
    }

    pub fn compose_text(self, text: &str, now_ms: u64) -> Self {
        self.compose_at(None, text, None, now_ms)
    }

    pub fn commit_composition(self, text: Option<&str>, now_ms: u64) -> Self {
        let Some(composition) = self.composition.clone() else {
            return match text {
                Some(text) => self.insert_text_at(None, text, EditKind::Typing, now_ms),
                None => self,
            };
        };
        let mut model = self;
        model.composition = None;
        if let Some(text) = text {
            model = model.apply_replace(
                composition.range.0,
                composition.range.1,
                text,
                EditKind::Composition,
                now_ms,
                false,
            );
            model.composition = None;
        }
        let final_end = if text.is_some() {
            model.cursor
        } else {
            composition.range.1
        };
        let final_start = composition.original.0;
        let inserted = model.text_between(final_start, final_end);
        let changed = inserted != composition.original_text || final_end != composition.original.1;
        if changed {
            let entry = UndoEntry {
                start: composition.original.0,
                end_old: composition.original.1,
                end_after: final_end,
                removed: composition.original_text,
                inserted,
                cursor_before: composition.original_cursor,
                anchor_before: composition.original_anchor,
                cursor_after: model.cursor,
                anchor_after: None,
                kind: EditKind::Composition,
                time_ms: now_ms,
            };
            model.undo.record(entry, MergeMode::Replace);
        }
        model.join_kind = None;
        model.desired_column = None;
        model
    }

    pub fn cancel_composition(self) -> Self {
        let Some(composition) = self.composition.clone() else {
            return self;
        };
        let mut model = self;
        model.composition = None;
        model = model.apply_replace(
            composition.range.0,
            composition.range.1,
            &composition.original_text,
            EditKind::Other,
            composition.time_ms,
            false,
        );
        model.cursor = model.snap_position(composition.original_cursor);
        model.anchor = composition
            .original_anchor
            .map(|anchor| model.snap_position(anchor));
        model.join_kind = None;
        model.desired_column = None;
        model
    }
}

fn line_to_utf16(text: &str) -> usize {
    text.encode_utf16().count()
}
