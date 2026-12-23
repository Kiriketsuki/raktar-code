use super::text::Position;

pub const UNDO_LIMIT_ENTRIES: usize = 100;
pub const UNDO_LIMIT_BYTES: usize = 4 * 1024 * 1024;
pub const TYPING_PAUSE_MS: u64 = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditKind {
    Typing,
    DeleteBackward,
    DeleteForward,
    WordDelete,
    Paste,
    Cut,
    Newline,
    Composition,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MergeMode {
    Replace,
    AppendInserted,
    PrependRemoved,
}

#[derive(Clone)]
pub(crate) struct UndoEntry {
    pub start: Position,
    pub end_old: Position,
    pub end_after: Position,
    pub removed: String,
    pub inserted: String,
    pub cursor_before: Position,
    pub anchor_before: Option<Position>,
    pub cursor_after: Position,
    pub anchor_after: Option<Position>,
    pub kind: EditKind,
    pub time_ms: u64,
}

impl UndoEntry {
    pub(crate) fn cost(&self) -> usize {
        self.removed.len().saturating_add(self.inserted.len())
    }
}

#[derive(Clone, Default)]
pub(crate) struct UndoHistory {
    undo: Vec<UndoEntry>,
    redo: Vec<UndoEntry>,
    undo_bytes: usize,
    redo_bytes: usize,
}

impl UndoHistory {
    pub(crate) fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    pub(crate) fn redo_depth(&self) -> usize {
        self.redo.len()
    }

    pub(crate) fn undo_bytes(&self) -> usize {
        self.undo_bytes
    }

    pub(crate) fn redo_bytes(&self) -> usize {
        self.redo_bytes
    }

    pub(crate) fn last(&self) -> Option<&UndoEntry> {
        self.undo.last()
    }

    pub(crate) fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.undo_bytes = 0;
        self.redo_bytes = 0;
    }

    pub(crate) fn record(&mut self, entry: UndoEntry, merge: MergeMode) {
        self.redo.clear();
        self.redo_bytes = 0;
        if merge != MergeMode::Replace
            && let Some(last) = self.undo.last_mut()
        {
            match merge {
                MergeMode::AppendInserted => {
                    self.undo_bytes = self.undo_bytes.saturating_add(entry.inserted.len());
                    last.inserted.push_str(&entry.inserted);
                    last.end_after = entry.end_after;
                }
                MergeMode::PrependRemoved => {
                    self.undo_bytes = self.undo_bytes.saturating_add(entry.removed.len());
                    let mut removed = entry.removed;
                    removed.push_str(&last.removed);
                    last.removed = removed;
                    last.start = entry.start;
                }
                MergeMode::Replace => {}
            }
            last.end_after = entry.end_after;
            last.cursor_after = entry.cursor_after;
            last.anchor_after = entry.anchor_after;
            last.time_ms = entry.time_ms;
            self.trim();
            return;
        }
        self.undo_bytes = self.undo_bytes.saturating_add(entry.cost());
        self.undo.push(entry);
        self.trim();
    }

    fn trim(&mut self) {
        while self.undo.len() > 1
            && (self.undo.len() > UNDO_LIMIT_ENTRIES || self.undo_bytes > UNDO_LIMIT_BYTES)
        {
            let removed = self.undo.remove(0);
            self.undo_bytes = self.undo_bytes.saturating_sub(removed.cost());
        }
    }

    pub(crate) fn pop_undo(&mut self) -> Option<UndoEntry> {
        let entry = self.undo.pop()?;
        self.undo_bytes = self.undo_bytes.saturating_sub(entry.cost());
        Some(entry)
    }

    pub(crate) fn pop_redo(&mut self) -> Option<UndoEntry> {
        let entry = self.redo.pop()?;
        self.redo_bytes = self.redo_bytes.saturating_sub(entry.cost());
        Some(entry)
    }

    pub(crate) fn push_redo(&mut self, entry: UndoEntry) {
        self.redo_bytes = self.redo_bytes.saturating_add(entry.cost());
        self.redo.push(entry);
    }

    pub(crate) fn push_undo(&mut self, entry: UndoEntry) {
        self.undo_bytes = self.undo_bytes.saturating_add(entry.cost());
        self.undo.push(entry);
        self.trim();
    }
}
