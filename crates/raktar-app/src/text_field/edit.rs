use std::sync::Arc;

use super::model::{Line, LineChange, TextModel};
use super::text::{Position, ceil_grapheme_boundary, floor_grapheme_boundary, normalize_inserted};
use super::undo::{EditKind, MergeMode, TYPING_PAUSE_MS, UndoEntry};

struct ReplaceRecord {
    start: Position,
    end: Position,
    end_after: Position,
    cursor: Position,
    removed: String,
    inserted: String,
    cursor_before: Position,
    anchor_before: Option<Position>,
    kind: EditKind,
    now_ms: u64,
    merged: MergeMode,
}

impl TextModel {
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
        self,
        start: Position,
        end: Position,
        text: &str,
        kind: EditKind,
        now_ms: u64,
        record: bool,
    ) -> Self {
        let (start, end) = ordered_span(self.snap_position(start), self.snap_position(end));
        self.apply_replace_ordered(start, end, text, kind, now_ms, record)
    }

    pub(crate) fn apply_replace_exact(
        self,
        start: Position,
        end: Position,
        text: &str,
        kind: EditKind,
        now_ms: u64,
        record: bool,
    ) -> Self {
        if !self.is_char_position(start) || !self.is_char_position(end) {
            return self;
        }
        let (start, end) = ordered_span(start, end);
        self.apply_replace_ordered(start, end, text, kind, now_ms, record)
    }

    fn apply_replace_ordered(
        mut self,
        start: Position,
        end: Position,
        text: &str,
        kind: EditKind,
        now_ms: u64,
        record: bool,
    ) -> Self {
        let inserted = normalize_inserted(text, self.config.multiline);
        let cursor_before = self.cursor;
        let anchor_before = self.anchor;
        let removed = if record {
            self.text_between_exact(start, end)
        } else {
            String::new()
        };
        let merged = self.merge_mode(start, end, &inserted, kind, now_ms);
        let old_len = end.line.saturating_sub(start.line).saturating_add(1);
        let new_texts = self.replacement_texts(start, end, &inserted);
        let new_len = self.install_lines(start.line, old_len, new_texts);
        let cursor = self.finish_replace(start, old_len, new_len, &inserted);
        let end_after = TextModel::end_after_text(start, &inserted);
        if record {
            let record = ReplaceRecord {
                start,
                end,
                end_after,
                cursor,
                removed,
                inserted,
                cursor_before,
                anchor_before,
                kind,
                now_ms,
                merged,
            };
            self.record_replace(record);
        } else {
            self.join_kind = None;
        }
        self
    }

    fn finish_replace(
        &mut self,
        start: Position,
        old_len: usize,
        new_len: usize,
        inserted: &str,
    ) -> Position {
        let cursor = self.cursor_after_text(start, inserted);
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
        };
        cursor
    }

    fn replacement_texts(&self, start: Position, end: Position, inserted: &str) -> Vec<Arc<str>> {
        let capacity = self
            .line_text(start.line)
            .len()
            .saturating_add(inserted.len())
            .saturating_add(self.line_text(end.line).len());
        let mut combined = String::with_capacity(capacity);
        if let Some(prefix) = self.line_text(start.line).get(..start.byte) {
            combined.push_str(prefix);
        }
        combined.push_str(inserted);
        if let Some(suffix) = self.line_text(end.line).get(end.byte..) {
            combined.push_str(suffix);
        }
        if self.config.multiline {
            combined.split('\n').map(Arc::from).collect()
        } else {
            vec![Arc::from(combined)]
        }
    }

    fn install_lines(
        &mut self,
        start_line: usize,
        old_len: usize,
        new_texts: Vec<Arc<str>>,
    ) -> usize {
        let first_old_id = self.lines.get(start_line).map(|line| line.id).unwrap_or(0);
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
        let old_range = start_line..start_line.saturating_add(old_len);
        let _ = self.lines.splice(old_range, new_lines);
        new_len
    }

    fn cursor_after_text(&self, start: Position, inserted: &str) -> Position {
        let newlines = inserted.matches('\n').count();
        let (cursor_line, raw_byte) = if newlines == 0 {
            (start.line, start.byte.saturating_add(inserted.len()))
        } else {
            let tail = inserted.rsplit('\n').next().map(str::len).unwrap_or(0);
            (start.line.saturating_add(newlines), tail)
        };
        let cursor_text = self.line_text(cursor_line);
        let raw_byte = raw_byte.min(cursor_text.len());
        let snapped = if inserted.is_empty() {
            floor_grapheme_boundary(cursor_text, raw_byte)
        } else {
            ceil_grapheme_boundary(cursor_text, raw_byte)
        };
        Position::new(cursor_line, snapped)
    }

    fn record_replace(&mut self, record: ReplaceRecord) {
        let entry = UndoEntry {
            start: record.start,
            end_old: record.end,
            end_after: record.end_after,
            removed: record.removed,
            inserted: record.inserted.clone(),
            cursor_before: record.cursor_before,
            anchor_before: record.anchor_before,
            cursor_after: record.cursor,
            anchor_after: None,
            kind: record.kind,
            time_ms: record.now_ms,
        };
        self.undo.record(entry, record.merged);
        self.join_kind = match record.kind {
            EditKind::Typing if !record.inserted.is_empty() => Some(EditKind::Typing),
            EditKind::DeleteBackward if record.inserted.is_empty() => {
                Some(EditKind::DeleteBackward)
            }
            _ => None,
        };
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

    pub(crate) fn append_text(self, text: &str, kind: EditKind, now_ms: u64) -> Self {
        let end = self.doc_end();
        self.insert_text_at(Some((end, end)), text, kind, now_ms)
    }

    pub(crate) fn compose_at_end(
        self,
        text: &str,
        cursor_utf16: Option<usize>,
        now_ms: u64,
    ) -> Self {
        let end = self.doc_end();
        self.compose_at(Some((end, end)), text, cursor_utf16, now_ms)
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

    /// Replaces the whole value for a clean start.
    ///
    /// The cursor moves to the end and the selection clears.
    /// The composition ends and the undo history clears.
    /// Undo cannot return the old value after this call.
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

    /// Replaces the whole value and puts the cursor at its start.
    pub fn set_value_at_start(self, text: &str, now_ms: u64) -> Self {
        self.set_value(text, now_ms).move_doc_start(false)
    }

    /// Replaces the whole value with a text that comes back.
    ///
    /// The cursor moves to the end and the selection clears.
    /// The composition ends and the undo history stays.
    /// This change records as one undo step.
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
        model = model.apply_replace_exact(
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
        model = model.apply_replace_exact(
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
}

fn ordered_span(start: Position, end: Position) -> (Position, Position) {
    if start <= end {
        (start, end)
    } else {
        (end, start)
    }
}
