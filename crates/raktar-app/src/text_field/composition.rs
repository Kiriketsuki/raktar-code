use super::model::{Composition, TextModel};
use super::text::{Position, normalize_inserted};
use super::undo::{EditKind, MergeMode, UndoEntry};

struct ComposeStart {
    start: Position,
    end: Position,
    original: (Position, Position),
    original_text: String,
    original_cursor: Position,
    original_anchor: Option<Position>,
}

fn commit_end(composition: &Composition, text: Option<&str>, multiline: bool) -> Position {
    match text {
        Some(text) => {
            let inserted = normalize_inserted(text, multiline);
            TextModel::end_after_text(composition.range.0, &inserted)
        }
        None => composition.range.1,
    }
}

impl TextModel {
    fn compose_start_span(
        &self,
        existing: Option<&Composition>,
        range: Option<(Position, Position)>,
    ) -> ComposeStart {
        if let Some(composition) = existing {
            return ComposeStart {
                start: composition.range.0,
                end: composition.range.1,
                original: composition.original,
                original_text: composition.original_text.clone(),
                original_cursor: composition.original_cursor,
                original_anchor: composition.original_anchor,
            };
        }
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
            None => self.selection().unwrap_or((self.cursor, self.cursor)),
        };
        ComposeStart {
            start,
            end,
            original: (start, end),
            original_text: self.text_between(start, end),
            original_cursor: self.cursor,
            original_anchor: self.anchor,
        }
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
        let span = model.compose_start_span(existing.as_ref(), range);
        let (start, end) = (span.start, span.end);
        model = model.apply_replace_exact(start, end, text, EditKind::Composition, now_ms, false);
        let inserted = normalize_inserted(text, model.config.multiline);
        let composed_end = TextModel::end_after_text(start, &inserted);
        let cursor = model.position_after_utf16_text(start, text, cursor_utf16_in_text);
        let cursor = model.snap_position(cursor);
        model.cursor = cursor;
        model.anchor = None;
        model.composition = Some(Composition {
            range: (start, composed_end),
            original: span.original,
            original_text: span.original_text,
            original_cursor: span.original_cursor,
            original_anchor: span.original_anchor,
            time_ms: now_ms,
        });
        model
    }

    pub fn compose_text(self, text: &str, now_ms: u64) -> Self {
        self.compose_at(None, text, None, now_ms)
    }

    pub fn commit_composition(self, text: Option<&str>, now_ms: u64) -> Self {
        if !self.can_edit() {
            return self;
        }
        let Some(composition) = self.composition.clone() else {
            return match text {
                Some(text) => self.insert_text_at(None, text, EditKind::Typing, now_ms),
                None => self,
            };
        };
        let mut model = self;
        model.composition = None;
        if let Some(text) = text {
            model = model.apply_replace_exact(
                composition.range.0,
                composition.range.1,
                text,
                EditKind::Composition,
                now_ms,
                false,
            );
            model.composition = None;
        }
        let final_end = commit_end(&composition, text, model.config.multiline);
        let final_start = composition.original.0;
        let inserted = model.text_between_exact(final_start, final_end);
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
        model = model.apply_replace_exact(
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
