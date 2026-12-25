use super::model::{ShownRow, TextModel};
use super::text::{
    Position, byte_for_column, grapheme_column, next_grapheme_boundary, prev_grapheme_boundary,
    word_bounds_at, word_left_boundary, word_right_boundary,
};
use super::undo::EditKind;

pub use crate::composer_model::{KeyModifiers, extra_modifier_down, primary_down, primary_only};
pub use crate::shortcuts::Platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveCommand {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    Home,
    End,
    DocStart,
    DocEnd,
    Backspace,
    Delete,
    WordBackspace,
    WordDelete,
    DeleteToLineStart,
    DeleteToLineEnd,
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
}

pub fn command_for_key(
    key: &str,
    modifiers: KeyModifiers,
    platform: Platform,
) -> Option<MoveCommand> {
    let primary = primary_down(modifiers, platform);
    arrow_command(key, modifiers, platform)
        .or_else(|| delete_command(key, modifiers, platform))
        .or_else(|| edge_command(key, primary))
        .or_else(|| shortcut_command(key, modifiers, platform))
}

fn arrow_command(key: &str, modifiers: KeyModifiers, platform: Platform) -> Option<MoveCommand> {
    let primary = primary_down(modifiers, platform);
    let alt = modifiers.alt;
    let word = (alt && platform == Platform::MacOs) || (primary && platform == Platform::Other);
    let mac_line = primary && platform == Platform::MacOs;
    let plain = !alt && !primary;
    match key {
        "left" if word => Some(MoveCommand::WordLeft),
        "left" if mac_line => Some(MoveCommand::Home),
        "left" if plain => Some(MoveCommand::Left),
        "right" if word => Some(MoveCommand::WordRight),
        "right" if mac_line => Some(MoveCommand::End),
        "right" if plain => Some(MoveCommand::Right),
        "up" if primary => Some(MoveCommand::DocStart),
        "up" if !alt => Some(MoveCommand::Up),
        "down" if primary => Some(MoveCommand::DocEnd),
        "down" if !alt => Some(MoveCommand::Down),
        _ => None,
    }
}

fn edge_command(key: &str, primary: bool) -> Option<MoveCommand> {
    match key {
        "home" if primary => Some(MoveCommand::DocStart),
        "home" => Some(MoveCommand::Home),
        "end" if primary => Some(MoveCommand::DocEnd),
        "end" => Some(MoveCommand::End),
        _ => None,
    }
}

fn delete_command(key: &str, modifiers: KeyModifiers, platform: Platform) -> Option<MoveCommand> {
    let primary = primary_down(modifiers, platform);
    let alt = modifiers.alt;
    let mac_line = primary && platform == Platform::MacOs;
    let word = (alt && platform == Platform::MacOs) || (primary && platform == Platform::Other);
    let plain = !alt && !primary;
    match key {
        "backspace" if mac_line => Some(MoveCommand::DeleteToLineStart),
        "backspace" if word => Some(MoveCommand::WordBackspace),
        "backspace" if plain => Some(MoveCommand::Backspace),
        "delete" if mac_line => Some(MoveCommand::DeleteToLineEnd),
        "delete" if word => Some(MoveCommand::WordDelete),
        "delete" if plain => Some(MoveCommand::Delete),
        _ => None,
    }
}

fn shortcut_command(key: &str, modifiers: KeyModifiers, platform: Platform) -> Option<MoveCommand> {
    let primary_alone = primary_only(modifiers, platform);
    let primary_shift = primary_down(modifiers, platform)
        && modifiers.shift
        && !modifiers.alt
        && !extra_modifier_down(modifiers, platform);
    let [byte] = key.as_bytes() else {
        return None;
    };
    match byte.to_ascii_lowercase() {
        b'a' if primary_alone => Some(MoveCommand::SelectAll),
        b'c' if primary_alone => Some(MoveCommand::Copy),
        b'x' if primary_alone => Some(MoveCommand::Cut),
        b'v' if primary_alone => Some(MoveCommand::Paste),
        b'z' if primary_alone => Some(MoveCommand::Undo),
        b'z' if primary_shift => Some(MoveCommand::Redo),
        b'y' if primary_alone && platform == Platform::Other => Some(MoveCommand::Redo),
        _ => None,
    }
}

fn row_for_cursor(rows: &[ShownRow], cursor: Position) -> Option<usize> {
    rows.iter()
        .position(|row| cursor >= row.start && cursor < row.end)
        .or_else(|| rows.iter().rposition(|row| cursor == row.end))
        .or_else(|| (!rows.is_empty()).then_some(rows.len() - 1))
}

impl TextModel {
    fn move_cursor(self, target: Position, extend: bool) -> Self {
        let mut model = self.settle_composition();
        model.join_kind = None;
        model.desired_column = None;
        let target = model.snap_position(target);
        if extend {
            let anchor = model.anchor.unwrap_or(model.cursor);
            model.anchor = if anchor == target { None } else { Some(anchor) };
        } else {
            model.anchor = None;
        }
        model.cursor = target;
        model
    }

    pub fn move_left(self, extend: bool) -> Self {
        let model = self.settle_composition();
        if !extend && let Some((start, _)) = model.selection() {
            return model.move_cursor(start, false);
        }
        let cursor = model.snap_position(model.cursor);
        let text = model.line_text(cursor.line);
        let target = if cursor.byte > 0 {
            Position::new(cursor.line, prev_grapheme_boundary(text, cursor.byte))
        } else if cursor.line > 0 {
            let previous = cursor.line.saturating_sub(1);
            Position::new(previous, model.line_text(previous).len())
        } else {
            cursor
        };
        model.move_cursor(target, extend)
    }

    pub fn move_right(self, extend: bool) -> Self {
        let model = self.settle_composition();
        if !extend && let Some((_, end)) = model.selection() {
            return model.move_cursor(end, false);
        }
        let cursor = model.snap_position(model.cursor);
        let text = model.line_text(cursor.line);
        let target = if cursor.byte < text.len() {
            Position::new(cursor.line, next_grapheme_boundary(text, cursor.byte))
        } else {
            let next_line = cursor.line.saturating_add(1);
            if next_line < model.lines.len() {
                Position::new(next_line, 0)
            } else {
                cursor
            }
        };
        model.move_cursor(target, extend)
    }

    pub fn move_word_left(self, extend: bool) -> Self {
        if self.config.hidden {
            return self.move_left(extend);
        }
        let model = self.settle_composition();
        if !extend && let Some((start, _)) = model.selection() {
            return model.move_cursor(start, false);
        }
        let cursor = model.snap_position(model.cursor);
        let text = model.line_text(cursor.line);
        let target = if cursor.byte == 0 {
            if cursor.line > 0 {
                let previous = cursor.line.saturating_sub(1);
                Position::new(previous, model.line_text(previous).len())
            } else {
                cursor
            }
        } else {
            Position::new(cursor.line, word_left_boundary(text, cursor.byte))
        };
        model.move_cursor(target, extend)
    }

    pub fn move_word_right(self, extend: bool) -> Self {
        if self.config.hidden {
            return self.move_right(extend);
        }
        let model = self.settle_composition();
        if !extend && let Some((_, end)) = model.selection() {
            return model.move_cursor(end, false);
        }
        let cursor = model.snap_position(model.cursor);
        let text = model.line_text(cursor.line);
        let target = if cursor.byte >= text.len() {
            let next_line = cursor.line.saturating_add(1);
            if next_line < model.lines.len() {
                Position::new(next_line, 0)
            } else {
                cursor
            }
        } else {
            Position::new(cursor.line, word_right_boundary(text, cursor.byte))
        };
        model.move_cursor(target, extend)
    }

    fn vertical_move(self, delta: i32, extend: bool) -> Self {
        let mut model = self.settle_composition();
        model.join_kind = None;
        if !model.config.multiline {
            model.desired_column = None;
            return model;
        }
        let cursor = model.snap_position(model.cursor);
        let text = model.line_text(cursor.line);
        let column = model
            .desired_column
            .unwrap_or_else(|| grapheme_column(text, cursor.byte));
        let target_line = if delta < 0 {
            cursor.line.checked_sub(1)
        } else {
            let line = cursor.line.saturating_add(1);
            if line < model.lines.len() {
                Some(line)
            } else {
                None
            }
        };
        let Some(target_line) = target_line else {
            model.desired_column = Some(column);
            return model;
        };
        let target_text = model.line_text(target_line);
        let target = Position::new(target_line, byte_for_column(target_text, column));
        let target = model.snap_position(target);
        if extend {
            let anchor = model.anchor.unwrap_or(cursor);
            model.anchor = if anchor == target { None } else { Some(anchor) };
        } else {
            model.anchor = None;
        }
        model.cursor = target;
        model.desired_column = Some(column);
        model
    }

    pub fn move_up(self, extend: bool) -> Self {
        self.vertical_move(-1, extend)
    }

    pub fn move_down(self, extend: bool) -> Self {
        self.vertical_move(1, extend)
    }

    fn vertical_move_with_rows(self, delta: i32, extend: bool, rows: &[ShownRow]) -> Self {
        let mut model = self.settle_composition();
        model.join_kind = None;
        if !model.config.multiline {
            model.desired_column = None;
            return model;
        }
        let cursor = model.snap_position(model.cursor);
        let Some(index) = row_for_cursor(rows, cursor) else {
            return model;
        };
        let Some(row) = rows.get(index).copied() else {
            return model;
        };
        let text = model.line_text(cursor.line);
        let base = grapheme_column(text, row.start.byte);
        let column = model
            .desired_column
            .unwrap_or_else(|| grapheme_column(text, cursor.byte).saturating_sub(base));
        let target_index = if delta < 0 {
            index.checked_sub(1)
        } else {
            let next = index.saturating_add(1);
            (next < rows.len()).then_some(next)
        };
        let Some(target_index) = target_index else {
            model.desired_column = Some(column);
            return model;
        };
        let Some(target_row) = rows.get(target_index).copied() else {
            return model;
        };
        let target_line = target_row.start.line;
        let target_text = model.line_text(target_line);
        let target_base = grapheme_column(target_text, target_row.start.byte);
        let byte = byte_for_column(target_text, target_base.saturating_add(column))
            .clamp(target_row.start.byte, target_row.last_cursor.byte);
        let target = model.snap_position(Position::new(target_line, byte));
        if extend {
            let anchor = model.anchor.unwrap_or(cursor);
            model.anchor = if anchor == target { None } else { Some(anchor) };
        } else {
            model.anchor = None;
        }
        model.cursor = target;
        model.desired_column = Some(column);
        model
    }

    pub fn move_up_with_rows(self, extend: bool, rows: &[ShownRow]) -> Self {
        self.vertical_move_with_rows(-1, extend, rows)
    }

    pub fn move_down_with_rows(self, extend: bool, rows: &[ShownRow]) -> Self {
        self.vertical_move_with_rows(1, extend, rows)
    }

    fn horizontal_edge_with_rows(self, extend: bool, rows: &[ShownRow], start_edge: bool) -> Self {
        let model = self.settle_composition();
        let cursor = model.snap_position(model.cursor);
        if let Some(index) = row_for_cursor(rows, cursor)
            && let Some(row) = rows.get(index)
        {
            let target = if start_edge {
                row.start
            } else {
                row.last_cursor
            };
            return model.move_cursor(target, extend);
        }
        let target = if start_edge {
            Position::new(cursor.line, 0)
        } else {
            Position::new(cursor.line, model.line_text(cursor.line).len())
        };
        model.move_cursor(target, extend)
    }

    pub fn move_home_with_rows(self, extend: bool, rows: &[ShownRow]) -> Self {
        self.horizontal_edge_with_rows(extend, rows, true)
    }

    pub fn move_end_with_rows(self, extend: bool, rows: &[ShownRow]) -> Self {
        self.horizontal_edge_with_rows(extend, rows, false)
    }

    pub fn move_home(self, extend: bool) -> Self {
        let model = self.settle_composition();
        let line = model.snap_position(model.cursor).line;
        model.move_cursor(Position::new(line, 0), extend)
    }

    pub fn move_end(self, extend: bool) -> Self {
        let model = self.settle_composition();
        let line = model.snap_position(model.cursor).line;
        let end = model.line_text(line).len();
        model.move_cursor(Position::new(line, end), extend)
    }

    pub fn move_doc_start(self, extend: bool) -> Self {
        let model = self.settle_composition();
        let start = model.doc_start();
        model.move_cursor(start, extend)
    }

    pub fn move_doc_end(self, extend: bool) -> Self {
        let model = self.settle_composition();
        let end = model.doc_end();
        model.move_cursor(end, extend)
    }

    pub fn select_all(self) -> Self {
        let mut model = self.settle_composition();
        model.join_kind = None;
        model.desired_column = None;
        let start = model.doc_start();
        let end = model.doc_end();
        model.cursor = end;
        model.anchor = if start == end { None } else { Some(start) };
        model
    }

    pub fn select_to(self, position: Position, extend: bool) -> Self {
        let mut model = self.settle_composition();
        model.join_kind = None;
        model.desired_column = None;
        let target = model.snap_position(position);
        if extend {
            let anchor = model.anchor.unwrap_or(model.cursor);
            model.anchor = if anchor == target { None } else { Some(anchor) };
        } else {
            model.anchor = None;
        }
        model.cursor = target;
        model
    }

    pub fn select_word_at(self, position: Position) -> Self {
        if self.config.hidden {
            return self.select_to(position, false);
        }
        let mut model = self.settle_composition();
        model.join_kind = None;
        model.desired_column = None;
        let position = model.snap_position(position);
        let text = model.line_text(position.line);
        let (start, end) = word_bounds_at(text, position.byte);
        let start = Position::new(position.line, start);
        let end = Position::new(position.line, end);
        model.cursor = end;
        model.anchor = if start == end { None } else { Some(start) };
        model
    }

    pub fn select_line_at(self, position: Position) -> Self {
        let mut model = self.settle_composition();
        model.join_kind = None;
        model.desired_column = None;
        let position = model.snap_position(position);
        let end = model.line_text(position.line).len();
        let start = Position::new(position.line, 0);
        let end = Position::new(position.line, end);
        model.cursor = end;
        model.anchor = if start == end { None } else { Some(start) };
        model
    }

    fn delete_to_line_start(self, now_ms: u64) -> Self {
        if !self.can_edit() {
            return self;
        }
        let model = self.settle_composition();
        if let Some((start, end)) = model.selection() {
            return model.apply_replace(start, end, "", EditKind::Other, now_ms, true);
        }
        let cursor = model.snap_position(model.cursor);
        if cursor.byte == 0 {
            return model;
        }
        model.apply_replace(
            Position::new(cursor.line, 0),
            cursor,
            "",
            EditKind::WordDelete,
            now_ms,
            true,
        )
    }

    fn delete_to_line_end(self, now_ms: u64) -> Self {
        if !self.can_edit() {
            return self;
        }
        let model = self.settle_composition();
        if let Some((start, end)) = model.selection() {
            return model.apply_replace(start, end, "", EditKind::Other, now_ms, true);
        }
        let cursor = model.snap_position(model.cursor);
        let end = model.line_text(cursor.line).len();
        if cursor.byte >= end {
            return model;
        }
        model.apply_replace(
            cursor,
            Position::new(cursor.line, end),
            "",
            EditKind::WordDelete,
            now_ms,
            true,
        )
    }

    pub fn apply_command(self, command: MoveCommand, extend: bool, now_ms: u64) -> Self {
        self.apply_command_with_rows(command, extend, now_ms, None)
    }

    pub fn apply_command_with_rows(
        self,
        command: MoveCommand,
        extend: bool,
        now_ms: u64,
        rows: Option<&[ShownRow]>,
    ) -> Self {
        match command {
            MoveCommand::Left => self.move_left(extend),
            MoveCommand::Right => self.move_right(extend),
            MoveCommand::WordLeft => self.move_word_left(extend),
            MoveCommand::WordRight => self.move_word_right(extend),
            MoveCommand::Up => match rows {
                Some(rows) => self.move_up_with_rows(extend, rows),
                None => self.move_up(extend),
            },
            MoveCommand::Down => match rows {
                Some(rows) => self.move_down_with_rows(extend, rows),
                None => self.move_down(extend),
            },
            MoveCommand::Home => match rows {
                Some(rows) => self.move_home_with_rows(extend, rows),
                None => self.move_home(extend),
            },
            MoveCommand::End => match rows {
                Some(rows) => self.move_end_with_rows(extend, rows),
                None => self.move_end(extend),
            },
            MoveCommand::DocStart => self.move_doc_start(extend),
            MoveCommand::DocEnd => self.move_doc_end(extend),
            MoveCommand::Backspace => self.delete_backward(now_ms),
            MoveCommand::Delete => self.delete_forward(now_ms),
            MoveCommand::WordBackspace => self.delete_word_backward(now_ms),
            MoveCommand::WordDelete => self.delete_word_forward(now_ms),
            MoveCommand::DeleteToLineStart => self.delete_to_line_start(now_ms),
            MoveCommand::DeleteToLineEnd => self.delete_to_line_end(now_ms),
            MoveCommand::SelectAll => self.select_all(),
            MoveCommand::Undo => self.undo(now_ms),
            MoveCommand::Redo => self.redo(now_ms),
            MoveCommand::Copy | MoveCommand::Cut | MoveCommand::Paste => self,
        }
    }
}
