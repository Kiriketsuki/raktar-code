use std::sync::Arc;

use unicode_segmentation::UnicodeSegmentation;

use super::model::{ShownRow, TextModel};
use super::text::Position;

const TAB_WIDTH_IN_SPACES: usize = 4;

pub trait TextMetrics {
    fn grapheme_width(&self, grapheme: &str) -> f32;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutConfig {
    pub width: f32,
    pub line_height: f32,
    pub min_height: f32,
    pub max_height: f32,
    pub multiline: bool,
    pub caret_width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisibleRow {
    pub line: usize,
    pub visual: usize,
    pub display_start: usize,
    pub display_end: usize,
    pub model_start: usize,
    pub model_end: usize,
}

#[derive(Clone)]
pub(crate) struct LineEntry {
    pub display: Arc<str>,
    pub breaks: Vec<usize>,
    pub visual_count: usize,
    pub width: f32,
}

pub struct FieldLayout {
    config: LayoutConfig,
    entries: Vec<LineEntry>,
    total_visual_lines: usize,
    scroll_anchor: (usize, usize),
    scroll_x: f32,
    height: f32,
    synced_seq: Option<u64>,
    follow_cursor: bool,
}

impl FieldLayout {
    pub fn new(config: LayoutConfig) -> Self {
        Self {
            config,
            entries: Vec::new(),
            total_visual_lines: 0,
            scroll_anchor: (0, 0),
            scroll_x: 0.0,
            height: 0.0,
            synced_seq: None,
            follow_cursor: true,
        }
    }

    pub fn config(&self) -> LayoutConfig {
        self.config
    }

    pub fn height(&self) -> f32 {
        self.height
    }

    pub fn scroll_anchor(&self) -> (usize, usize) {
        self.scroll_anchor
    }

    pub fn scroll_x(&self) -> f32 {
        self.scroll_x
    }

    pub fn total_visual_lines(&self) -> usize {
        self.total_visual_lines
    }

    pub fn follow_cursor(&mut self) {
        self.follow_cursor = true;
    }

    pub(crate) fn entry(&self, line: usize) -> Option<&LineEntry> {
        self.entries.get(line)
    }

    pub fn update(&mut self, model: &TextModel, config: LayoutConfig, metrics: &dyn TextMetrics) {
        let wrap_changed =
            config.width != self.config.width || config.multiline != self.config.multiline;
        let structural_changed = self.synced_seq != Some(model.seq);
        self.config = config;
        let rebuild = self.entries.is_empty()
            || wrap_changed
            || (structural_changed && !self.apply_change(model, metrics));
        if rebuild {
            self.rebuild_all(model, metrics);
        }
        self.synced_seq = Some(model.seq);
        self.update_height();
        if self.follow_cursor {
            self.update_scroll(model, metrics);
        } else {
            self.clamp_anchor();
            if !self.config.multiline {
                self.clamp_horizontal_scroll();
            }
        }
    }

    fn rebuild_all(&mut self, model: &TextModel, metrics: &dyn TextMetrics) {
        let mut entries = Vec::with_capacity(model.line_count());
        let mut total = 0usize;
        for line in 0..model.line_count() {
            let entry = self.build_entry(model, line, metrics);
            total = total.saturating_add(entry.visual_count);
            entries.push(entry);
        }
        self.entries = entries;
        self.total_visual_lines = total;
    }

    fn apply_change(&mut self, model: &TextModel, metrics: &dyn TextMetrics) -> bool {
        let change = model.change;
        let Some(expected_seq) = self.synced_seq.and_then(|seq| seq.checked_add(1)) else {
            return false;
        };
        if expected_seq != model.seq {
            return false;
        }
        let Some(old_end) = change.old_start.checked_add(change.old_len) else {
            return false;
        };
        let Some(new_end) = change.new_start.checked_add(change.new_len) else {
            return false;
        };
        if old_end > self.entries.len()
            || change.old_start != change.new_start
            || new_end > model.line_count()
        {
            return false;
        }
        let mut removed_visuals = 0usize;
        for entry in self
            .entries
            .iter()
            .skip(change.old_start)
            .take(change.old_len)
        {
            removed_visuals = removed_visuals.saturating_add(entry.visual_count);
        }
        let mut new_entries = Vec::with_capacity(change.new_len);
        let mut new_visuals = 0usize;
        for line in change.new_start..new_end {
            let entry = self.build_entry(model, line, metrics);
            new_visuals = new_visuals.saturating_add(entry.visual_count);
            new_entries.push(entry);
        }
        let _ = self.entries.splice(change.old_start..old_end, new_entries);
        self.total_visual_lines = self
            .total_visual_lines
            .saturating_sub(removed_visuals)
            .saturating_add(new_visuals);
        true
    }

    fn build_entry(&self, model: &TextModel, line: usize, metrics: &dyn TextMetrics) -> LineEntry {
        let display = model.display_text(line);
        let (breaks, width) = if self.config.multiline {
            wrap_breaks(display.as_ref(), self.config.width, metrics)
        } else {
            (vec![0], line_width(display.as_ref(), metrics))
        };
        let visual_count = breaks.len().max(1);
        LineEntry {
            display,
            breaks,
            visual_count,
            width,
        }
    }

    fn update_height(&mut self) {
        let total = self.total_visual_lines as f32 * self.config.line_height;
        let min_height = self.config.min_height.min(self.config.max_height);
        let capped = total.min(self.config.max_height);
        let height = if capped < min_height {
            min_height
        } else {
            capped
        };
        self.height = if height < 0.0 { 0.0 } else { height };
    }

    fn capacity_rows(&self) -> usize {
        if self.config.line_height <= 0.0 {
            return 1;
        }
        ((self.height / self.config.line_height).floor() as usize).max(1)
    }

    fn paint_rows(&self) -> usize {
        if self.config.line_height <= 0.0 {
            return 1;
        }
        ((self.height / self.config.line_height).ceil() as usize).max(1)
    }

    fn clamp_anchor(&mut self) {
        let last_line = self.entries.len().saturating_sub(1);
        let mut line = self.scroll_anchor.0.min(last_line);
        let visual_max = self
            .entries
            .get(line)
            .map(|entry| entry.visual_count.saturating_sub(1))
            .unwrap_or(0);
        let mut visual = self.scroll_anchor.1.min(visual_max);
        if !self.config.multiline {
            line = 0;
            visual = 0;
        }
        self.scroll_anchor = (line, visual);
    }

    fn update_scroll(&mut self, model: &TextModel, metrics: &dyn TextMetrics) {
        self.clamp_anchor();
        if self.config.multiline {
            self.update_vertical_scroll(model);
        } else {
            self.update_horizontal_scroll(model, metrics);
        }
    }

    fn anchor_row_index(&self) -> usize {
        let line = self.scroll_anchor.0.min(self.entries.len());
        let mut index = 0usize;
        for entry in self.entries.iter().take(line) {
            index = index.saturating_add(entry.visual_count);
        }
        let visual = self
            .entries
            .get(line)
            .map(|entry| {
                self.scroll_anchor
                    .1
                    .min(entry.visual_count.saturating_sub(1))
            })
            .unwrap_or(0);
        index.saturating_add(visual)
    }

    fn anchor_from_row_index(&self, mut index: usize) -> (usize, usize) {
        for (line, entry) in self.entries.iter().enumerate() {
            if index < entry.visual_count {
                return (line, index);
            }
            index = index.saturating_sub(entry.visual_count);
        }
        let line = self.entries.len().saturating_sub(1);
        let visual = self
            .entries
            .get(line)
            .map(|entry| entry.visual_count.saturating_sub(1))
            .unwrap_or(0);
        (line, visual)
    }

    pub fn scroll_rows(&mut self, rows: i32) -> bool {
        if !self.config.multiline || rows == 0 {
            return false;
        }
        let capacity = self.capacity_rows();
        if self.total_visual_lines <= capacity {
            return false;
        }
        self.clamp_anchor();
        let max_anchor = self.total_visual_lines.saturating_sub(capacity);
        let current = self.anchor_row_index();
        let target = if rows < 0 {
            current.saturating_sub(rows.unsigned_abs() as usize)
        } else {
            current.saturating_add(rows as usize).min(max_anchor)
        };
        if target == current {
            return false;
        }
        self.scroll_anchor = self.anchor_from_row_index(target);
        self.follow_cursor = false;
        true
    }

    pub fn can_scroll_rows(&self, direction: i32) -> bool {
        if !self.config.multiline || direction == 0 {
            return false;
        }
        let capacity = self.capacity_rows();
        if self.total_visual_lines <= capacity {
            return false;
        }
        let max_anchor = self.total_visual_lines.saturating_sub(capacity);
        let current = self.anchor_row_index();
        if direction < 0 {
            current > 0
        } else {
            current < max_anchor
        }
    }

    pub fn vertical_scroll_metrics(&self) -> (f32, f32, f32) {
        if !self.config.multiline
            || !self.config.line_height.is_finite()
            || self.config.line_height <= 0.0
        {
            return (0.0, 0.0, 0.0);
        }
        let capacity = self.capacity_rows();
        let part_height = self.height;
        if self.total_visual_lines <= capacity {
            return (part_height, part_height, 0.0);
        }
        let max_anchor = self.total_visual_lines.saturating_sub(capacity);
        let current = self.anchor_row_index().min(max_anchor);
        let max_offset = max_anchor as f32 * self.config.line_height;
        (
            part_height,
            part_height + max_offset,
            current as f32 * self.config.line_height,
        )
    }

    pub fn set_vertical_scroll_offset(&mut self, offset: f32) -> bool {
        if !self.config.multiline
            || !self.config.line_height.is_finite()
            || self.config.line_height <= 0.0
            || !offset.is_finite()
        {
            return false;
        }
        let capacity = self.capacity_rows();
        if self.total_visual_lines <= capacity {
            return false;
        }
        let max_anchor = self.total_visual_lines.saturating_sub(capacity);
        let row = (offset / self.config.line_height)
            .round()
            .clamp(0.0, max_anchor as f32) as usize;
        let next = self.anchor_from_row_index(row);
        let changed = next != self.scroll_anchor;
        self.scroll_anchor = next;
        self.follow_cursor = false;
        changed
    }

    fn clamp_horizontal_scroll(&mut self) {
        let max_scroll = self
            .entries
            .first()
            .map(|entry| {
                (entry.width + self.config.caret_width - self.config.width.max(0.0)).max(0.0)
            })
            .unwrap_or(0.0);
        self.scroll_x = self.scroll_x.clamp(0.0, max_scroll);
    }

    pub fn scroll_x_by(&mut self, delta: f32) -> bool {
        if self.config.multiline || delta == 0.0 {
            return false;
        }
        let max_scroll = self
            .entries
            .first()
            .map(|entry| {
                (entry.width + self.config.caret_width - self.config.width.max(0.0)).max(0.0)
            })
            .unwrap_or(0.0);
        let target = (self.scroll_x + delta).clamp(0.0, max_scroll);
        if target == self.scroll_x {
            return false;
        }
        self.scroll_x = target;
        self.follow_cursor = false;
        true
    }

    fn visual_for_offset(&self, line: usize, display_offset: usize) -> usize {
        let Some(entry) = self.entries.get(line) else {
            return 0;
        };
        if entry.visual_count <= 1 {
            return 0;
        }
        let display_len = entry.display.len();
        if display_offset >= display_len {
            return entry.visual_count.saturating_sub(1);
        }
        let mut visual = 0usize;
        for (index, start) in entry.breaks.iter().enumerate() {
            if *start <= display_offset {
                visual = index;
            } else {
                break;
            }
        }
        visual.min(entry.visual_count.saturating_sub(1))
    }

    fn update_vertical_scroll(&mut self, model: &TextModel) {
        let capacity = self.capacity_rows();
        if self.total_visual_lines <= capacity {
            self.scroll_anchor = (0, 0);
            return;
        }
        let cursor = model.snap_position(model.cursor());
        let display_offset = model.display_offset(cursor.line, cursor.byte);
        let cursor_visual = self.visual_for_offset(cursor.line, display_offset);
        let (anchor_line, anchor_visual) = self.scroll_anchor;
        let cursor_before_anchor = cursor.line < anchor_line
            || (cursor.line == anchor_line && cursor_visual < anchor_visual);
        if cursor_before_anchor {
            self.scroll_anchor = (cursor.line, cursor_visual);
            return;
        }
        if self.cursor_within_anchor(
            anchor_line,
            anchor_visual,
            cursor.line,
            cursor_visual,
            capacity,
        ) {
            return;
        }
        self.scroll_anchor = self.anchor_ending_at(cursor.line, cursor_visual, capacity);
    }

    fn cursor_within_anchor(
        &self,
        anchor_line: usize,
        anchor_visual: usize,
        cursor_line: usize,
        cursor_visual: usize,
        capacity: usize,
    ) -> bool {
        let mut line = anchor_line;
        let mut visual = anchor_visual;
        for _ in 0..capacity {
            if line == cursor_line && visual == cursor_visual {
                return true;
            }
            let count = self
                .entries
                .get(line)
                .map(|entry| entry.visual_count)
                .unwrap_or(0);
            if visual.saturating_add(1) < count {
                visual = visual.saturating_add(1);
            } else if line.saturating_add(1) < self.entries.len() {
                line = line.saturating_add(1);
                visual = 0;
            } else {
                break;
            }
        }
        false
    }

    fn anchor_ending_at(
        &self,
        cursor_line: usize,
        cursor_visual: usize,
        capacity: usize,
    ) -> (usize, usize) {
        let mut line = cursor_line;
        let mut visual = cursor_visual;
        for _ in 1..capacity {
            if visual > 0 {
                visual = visual.saturating_sub(1);
            } else if line > 0 {
                line = line.saturating_sub(1);
                visual = self
                    .entries
                    .get(line)
                    .map(|entry| entry.visual_count.saturating_sub(1))
                    .unwrap_or(0);
            } else {
                break;
            }
        }
        (line, visual)
    }

    fn update_horizontal_scroll(&mut self, model: &TextModel, metrics: &dyn TextMetrics) {
        let Some(entry) = self.entries.first().cloned() else {
            self.scroll_x = 0.0;
            return;
        };
        let cursor = model.snap_position(model.cursor());
        let display_offset = model.display_offset(0, cursor.byte);
        let cursor_x = prefix_width(entry.display.as_ref(), display_offset, metrics);
        let width = self.config.width.max(0.0);
        let caret = self.config.caret_width;
        let max_scroll = (entry.width + caret - width).max(0.0);
        let mut scroll = self.scroll_x.clamp(0.0, max_scroll);
        if cursor_x < scroll {
            scroll = cursor_x;
        } else if cursor_x + caret > scroll + width {
            scroll = cursor_x + caret - width;
        }
        self.scroll_x = scroll.clamp(0.0, max_scroll);
    }

    pub fn visible_rows(&self, model: &TextModel) -> Vec<VisibleRow> {
        let mut rows = Vec::new();
        let capacity = self.paint_rows();
        let mut line = self.scroll_anchor.0;
        let mut first_visual = self.scroll_anchor.1;
        while line < self.entries.len() && rows.len() < capacity {
            let Some(entry) = self.entries.get(line) else {
                break;
            };
            let mut visual = first_visual;
            while visual < entry.visual_count && rows.len() < capacity {
                let display_start = entry.breaks.get(visual).copied().unwrap_or(0);
                let display_end = entry
                    .breaks
                    .get(visual.saturating_add(1))
                    .copied()
                    .unwrap_or(entry.display.len());
                let model_start = row_byte(model, line, display_start);
                let model_end = row_byte(model, line, display_end);
                rows.push(VisibleRow {
                    line,
                    visual,
                    display_start,
                    display_end,
                    model_start,
                    model_end,
                });
                visual = visual.saturating_add(1);
            }
            line = line.saturating_add(1);
            first_visual = 0;
        }
        rows
    }

    pub fn rows_around(&self, model: &TextModel, cursor: Position, radius: usize) -> Vec<ShownRow> {
        let Some(entry) = self.entries.get(cursor.line) else {
            return Vec::new();
        };
        let display_offset = if model.hidden() {
            model.display_offset(cursor.line, cursor.byte)
        } else {
            cursor.byte.min(entry.display.len())
        };
        let visual = row_index_for_offset(entry, display_offset);
        let mut positions = Vec::with_capacity(radius.saturating_mul(2).saturating_add(1));
        let mut previous = self.previous_row(cursor.line, visual);
        let mut back = Vec::new();
        for _ in 0..radius {
            let Some(position) = previous else {
                break;
            };
            back.push(position);
            previous = self.previous_row(position.0, position.1);
        }
        back.reverse();
        positions.extend(back);
        positions.push((cursor.line, visual));
        let mut next = self.next_row(cursor.line, visual);
        for _ in 0..radius {
            let Some(position) = next else {
                break;
            };
            positions.push(position);
            next = self.next_row(position.0, position.1);
        }
        positions
            .into_iter()
            .filter_map(|(line, visual)| self.build_shown_row(model, line, visual))
            .collect()
    }

    fn previous_row(&self, line: usize, visual: usize) -> Option<(usize, usize)> {
        if visual > 0 {
            return Some((line, visual.saturating_sub(1)));
        }
        let previous = line.checked_sub(1)?;
        let entry = self.entries.get(previous)?;
        Some((previous, entry.visual_count.saturating_sub(1)))
    }

    fn next_row(&self, line: usize, visual: usize) -> Option<(usize, usize)> {
        let entry = self.entries.get(line)?;
        if visual.saturating_add(1) < entry.visual_count {
            return Some((line, visual.saturating_add(1)));
        }
        let next = line.checked_add(1)?;
        self.entries.get(next)?;
        Some((next, 0))
    }

    fn build_shown_row(&self, model: &TextModel, line: usize, visual: usize) -> Option<ShownRow> {
        let entry = self.entries.get(line)?;
        let display_start = entry.breaks.get(visual).copied().unwrap_or(0);
        let display_end = entry
            .breaks
            .get(visual.saturating_add(1))
            .copied()
            .unwrap_or(entry.display.len());
        let start = row_position(model, line, display_start);
        let end = row_position(model, line, display_end);
        let last_cursor = if display_end >= entry.display.len() {
            end
        } else {
            let previous = previous_grapheme_start(entry.display.as_ref(), display_end);
            row_position(model, line, previous)
        };
        Some(ShownRow {
            start,
            end,
            last_cursor,
        })
    }

    pub fn is_cursor_visible(&self, model: &TextModel) -> bool {
        let cursor = model.snap_position(model.cursor());
        let display_offset = model.display_offset(cursor.line, cursor.byte);
        let display_len = self
            .entries
            .get(cursor.line)
            .map(|entry| entry.display.len())
            .unwrap_or(0);
        let last_visual = self
            .entries
            .get(cursor.line)
            .map(|entry| entry.visual_count.saturating_sub(1))
            .unwrap_or(0);
        self.visible_rows(model).iter().any(|row| {
            row.line == cursor.line
                && display_offset >= row.display_start
                && (display_offset < row.display_end
                    || (display_offset == row.display_end
                        && (row.display_end == display_len || row.visual == last_visual)))
        })
    }
}

fn is_whitespace_grapheme(grapheme: &str) -> bool {
    grapheme.chars().all(char::is_whitespace)
}

fn wrap_breaks(text: &str, max_width: f32, metrics: &dyn TextMetrics) -> (Vec<usize>, f32) {
    let mut starts = vec![0usize];
    let mut total_width = 0.0f32;
    if text.is_empty() {
        return (starts, total_width);
    }
    if max_width <= 0.0 {
        return (starts, line_width(text, metrics));
    }
    let mut line_start = 0usize;
    let mut line_width_value = 0.0f32;
    let mut pending_break: Option<(usize, f32)> = None;
    for (index, grapheme) in text.grapheme_indices(true) {
        let width = grapheme_width(grapheme, metrics);
        total_width += width;
        let is_space = is_whitespace_grapheme(grapheme);
        if !is_space && line_width_value > 0.0 && line_width_value + width > max_width {
            while line_width_value > 0.0 && line_width_value + width > max_width {
                let break_at = match pending_break {
                    Some((byte, width_at_break)) if byte > line_start && byte <= index => {
                        line_width_value = (line_width_value - width_at_break).max(0.0);
                        pending_break = None;
                        byte
                    }
                    _ => {
                        line_width_value = 0.0;
                        index
                    }
                };
                if break_at <= line_start {
                    line_width_value = 0.0;
                    break;
                }
                starts.push(break_at);
                line_start = break_at;
            }
        }
        line_width_value += width;
        if is_space {
            pending_break = Some((index.saturating_add(grapheme.len()), line_width_value));
        }
    }
    (starts, total_width)
}

fn grapheme_width(grapheme: &str, metrics: &dyn TextMetrics) -> f32 {
    if grapheme == "\t" {
        metrics.grapheme_width(" ").max(0.0) * TAB_WIDTH_IN_SPACES as f32
    } else {
        metrics.grapheme_width(grapheme)
    }
}

fn row_byte(model: &TextModel, line: usize, display_byte: usize) -> usize {
    if model.hidden() {
        model.model_offset(line, display_byte)
    } else {
        display_byte
    }
}

fn row_position(model: &TextModel, line: usize, display_byte: usize) -> Position {
    Position::new(line, row_byte(model, line, display_byte))
}

fn row_index_for_offset(entry: &LineEntry, display_offset: usize) -> usize {
    let index = entry
        .breaks
        .partition_point(|start| *start <= display_offset);
    index
        .saturating_sub(1)
        .min(entry.visual_count.saturating_sub(1))
}

fn previous_grapheme_start(text: &str, byte_offset: usize) -> usize {
    let Some(prefix) = text.get(..byte_offset) else {
        return byte_offset;
    };
    prefix
        .graphemes(true)
        .next_back()
        .map(|grapheme| byte_offset.saturating_sub(grapheme.len()))
        .unwrap_or(byte_offset)
}

fn line_width(text: &str, metrics: &dyn TextMetrics) -> f32 {
    text.graphemes(true)
        .map(|grapheme| grapheme_width(grapheme, metrics))
        .sum()
}

fn prefix_width(text: &str, byte_offset: usize, metrics: &dyn TextMetrics) -> f32 {
    let mut width = 0.0f32;
    let mut bytes = 0usize;
    for grapheme in text.graphemes(true) {
        if bytes >= byte_offset {
            break;
        }
        width += grapheme_width(grapheme, metrics);
        bytes = bytes.saturating_add(grapheme.len());
    }
    width
}
