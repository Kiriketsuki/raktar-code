use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::time::Duration;

use unicode_segmentation::UnicodeSegmentation;

#[path = "timeline_selection_geometry.rs"]
mod geometry;
pub use geometry::{BlockHit, HitBlockSide, PaintedBlockRect, edge_scroll_delta, hit_test_blocks};

pub const BLOCK_SEPARATOR: &str = "\n\n";
pub const EDGE_SCROLL_INTERVAL: Duration = Duration::from_millis(16);
pub const EDGE_SCROLL_MIN_STEP_PX: f32 = 4.0;
pub const EDGE_SCROLL_MAX_STEP_PX: f32 = 48.0;
pub const EDGE_SCROLL_SCALE: f32 = 0.25;
pub const EDGE_SCROLL_MAX_OUTSIDE_PX: f32 = 200.0;

const WORD_CLASS: u8 = 0;
const SPACE_CLASS: u8 = 1;
const OTHER_CLASS: u8 = 2;
const DOUBLE_CLICK_COUNT: usize = 2;
const TRIPLE_CLICK_COUNT: usize = 3;

/// Identifies one byte offset inside one block of one timeline row.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SelectionPoint {
    pub row_id: String,
    pub block_index: usize,
    pub byte_offset: usize,
}

impl SelectionPoint {
    pub fn new(row_id: impl Into<String>, block_index: usize, byte_offset: usize) -> Self {
        Self {
            row_id: row_id.into(),
            block_index,
            byte_offset,
        }
    }
}

impl fmt::Debug for SelectionPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SelectionPoint")
            .field("row_id", &self.row_id)
            .field("block_index", &self.block_index)
            .field("byte_offset", &self.byte_offset)
            .finish()
    }
}

/// Pair of row order index and endpoint reference.
pub type OrderedEndpoint<'a> = (usize, &'a SelectionPoint);

/// Tracks the click unit used while dragging a selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectionGranularity {
    #[default]
    Char,
    Word {
        origin_start: usize,
        origin_end: usize,
    },
    Block {
        origin_len: usize,
    },
}

/// Borrows one text block for copy extraction.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SelectableBlock<'a> {
    pub block_index: usize,
    pub text: &'a str,
}

impl fmt::Debug for SelectableBlock<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SelectableBlock")
            .field("block_index", &self.block_index)
            .field("len", &self.text.len())
            .finish()
    }
}

/// Borrows one timeline row and its text blocks for copy extraction.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SelectableRow<'a> {
    pub row_id: &'a str,
    pub blocks: &'a [SelectableBlock<'a>],
}

impl fmt::Debug for SelectableRow<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SelectableRow")
            .field("row_id", &self.row_id)
            .field("block_count", &self.blocks.len())
            .finish()
    }
}

/// Holds the active selection across blocks and rows of a timeline.
#[derive(Clone, Default)]
pub struct TimelineSelection {
    anchor: Option<SelectionPoint>,
    head: Option<SelectionPoint>,
    dragging: bool,
    granularity: SelectionGranularity,
    origin_row_id: Option<String>,
    origin_block_index: Option<usize>,
}

impl fmt::Debug for TimelineSelection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimelineSelection")
            .field("has_anchor", &self.anchor.is_some())
            .field("has_head", &self.head.is_some())
            .field("dragging", &self.dragging)
            .field("granularity", &self.granularity)
            .finish()
    }
}

impl TimelineSelection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn has_selection(&self) -> bool {
        self.anchor.is_some() && self.head.is_some() && self.anchor != self.head
    }

    pub fn anchor(&self) -> Option<&SelectionPoint> {
        self.anchor.as_ref()
    }

    pub fn head(&self) -> Option<&SelectionPoint> {
        self.head.as_ref()
    }

    /// Clears the selection and returns true if any selection state changed.
    pub fn clear(&mut self) -> bool {
        let had_state = self.anchor.is_some() || self.head.is_some() || self.dragging;
        self.anchor = None;
        self.head = None;
        self.dragging = false;
        self.granularity = SelectionGranularity::Char;
        self.origin_row_id = None;
        self.origin_block_index = None;
        had_state
    }

    /// Ends the active drag and returns true if a drag was active.
    pub fn finish_drag(&mut self) -> bool {
        let was_dragging = self.dragging;
        self.dragging = false;
        was_dragging
    }

    /// Starts or extends a selection from a pointer press event.
    pub fn begin_press(
        &mut self,
        row_id: &str,
        block_index: usize,
        byte_offset: usize,
        block_text: &str,
        click_count: usize,
        shift: bool,
    ) -> bool {
        let clamped = clamp_char_boundary(block_text, byte_offset);
        let prev_anchor = self.anchor.clone();
        let prev_head = self.head.clone();

        if click_count >= TRIPLE_CLICK_COUNT {
            self.anchor = Some(SelectionPoint::new(row_id, block_index, 0));
            self.head = Some(SelectionPoint::new(row_id, block_index, block_text.len()));
            self.granularity = SelectionGranularity::Block {
                origin_len: block_text.len(),
            };
            self.set_origin(row_id, block_index);
        } else if click_count == DOUBLE_CLICK_COUNT {
            let (word_start, word_end) = word_bounds_at(block_text, clamped);
            self.anchor = Some(SelectionPoint::new(row_id, block_index, word_start));
            self.head = Some(SelectionPoint::new(row_id, block_index, word_end));
            self.granularity = SelectionGranularity::Word {
                origin_start: word_start,
                origin_end: word_end,
            };
            self.set_origin(row_id, block_index);
        } else if shift && self.anchor.is_some() {
            self.head = Some(SelectionPoint::new(row_id, block_index, clamped));
            self.granularity = SelectionGranularity::Char;
        } else {
            let point = SelectionPoint::new(row_id, block_index, clamped);
            self.anchor = Some(point.clone());
            self.head = Some(point);
            self.granularity = SelectionGranularity::Char;
            self.set_origin(row_id, block_index);
        }

        self.dragging = true;
        self.anchor != prev_anchor || self.head != prev_head
    }

    /// Extends the active drag selection to a new pointer location.
    pub fn extend_drag(
        &mut self,
        row_id: &str,
        block_index: usize,
        byte_offset: usize,
        block_text: &str,
        row_order: impl Fn(&str) -> Option<usize>,
    ) -> bool {
        if !self.dragging {
            return false;
        }
        let clamped = clamp_char_boundary(block_text, byte_offset);
        let prev_anchor = self.anchor.clone();
        let prev_head = self.head.clone();

        match self.granularity {
            SelectionGranularity::Char => {
                self.head = Some(SelectionPoint::new(row_id, block_index, clamped));
            }
            SelectionGranularity::Word {
                origin_start,
                origin_end,
            } => {
                self.extend_word(
                    row_id,
                    block_index,
                    clamped,
                    block_text,
                    origin_start,
                    origin_end,
                    &row_order,
                );
            }
            SelectionGranularity::Block { origin_len } => {
                self.extend_block(
                    row_id,
                    block_index,
                    block_text.len(),
                    origin_len,
                    &row_order,
                );
            }
        }

        self.anchor != prev_anchor || self.head != prev_head
    }

    /// Returns the selection endpoints ordered from start to end.
    pub fn ordered_endpoints(
        &self,
        row_order: impl Fn(&str) -> Option<usize>,
    ) -> Option<(OrderedEndpoint<'_>, OrderedEndpoint<'_>)> {
        if !self.has_selection() {
            return None;
        }
        let anchor = self.anchor.as_ref()?;
        let head = self.head.as_ref()?;
        let anchor_row = row_order(&anchor.row_id)?;
        let head_row = row_order(&head.row_id)?;
        let anchor_key = (anchor_row, anchor.block_index, anchor.byte_offset);
        let head_key = (head_row, head.block_index, head.byte_offset);

        match anchor_key.cmp(&head_key) {
            Ordering::Less => Some(((anchor_row, anchor), (head_row, head))),
            Ordering::Greater => Some(((head_row, head), (anchor_row, anchor))),
            Ordering::Equal => None,
        }
    }

    /// Computes the selected byte range inside one block in constant time.
    pub fn range_for_block(
        &self,
        row_id: &str,
        block_index: usize,
        block_text: &str,
        row_order: impl Fn(&str) -> Option<usize>,
    ) -> Option<Range<usize>> {
        let row_pos = row_order(row_id)?;
        let (start, end) = self.ordered_endpoints(&row_order)?;
        clamped_block_range(row_pos, block_index, block_text, start, end)
    }

    /// Extracts selected text by querying only rows in the selected span.
    pub fn selected_text<R, B>(
        &self,
        row_order: impl Fn(&str) -> Option<usize>,
        mut row_blocks: impl FnMut(usize) -> R,
    ) -> Option<String>
    where
        R: IntoIterator<Item = (usize, B)>,
        B: AsRef<str>,
    {
        let (start, end) = self.ordered_endpoints(&row_order)?;
        let mut out = String::new();
        for row_idx in start.0..=end.0 {
            let mut blocks: Vec<(usize, B)> = row_blocks(row_idx).into_iter().collect();
            blocks.sort_by_key(|(idx, _)| *idx);
            for (block_index, block_text) in blocks {
                let text = block_text.as_ref();
                if let Some(range) = clamped_block_range(row_idx, block_index, text, start, end)
                    && let Some(slice) = text.get(range)
                {
                    if !out.is_empty() {
                        out.push_str(BLOCK_SEPARATOR);
                    }
                    out.push_str(slice);
                }
            }
        }
        if out.is_empty() { None } else { Some(out) }
    }

    /// Extracts selected text from a contiguous slice of rows.
    pub fn selected_text_from_rows(&self, rows: &[SelectableRow<'_>]) -> Option<String> {
        let row_map: HashMap<&str, usize> = rows
            .iter()
            .enumerate()
            .map(|(index, row)| (row.row_id, index))
            .collect();
        self.selected_text(
            |id| row_map.get(id).copied(),
            |idx| {
                rows.get(idx).into_iter().flat_map(|row| {
                    row.blocks
                        .iter()
                        .map(|block| (block.block_index, block.text))
                })
            },
        )
    }

    /// Returns true if anchor, head, or drag origin references `row_id`.
    pub fn references_row(&self, row_id: &str) -> bool {
        self.anchor
            .as_ref()
            .is_some_and(|point| point.row_id == row_id)
            || self
                .head
                .as_ref()
                .is_some_and(|point| point.row_id == row_id)
            || self.origin_row_id.as_deref() == Some(row_id)
    }

    /// Returns the distinct row IDs referenced by anchor, head, or drag origin.
    pub fn referenced_row_ids(&self) -> Vec<String> {
        let mut ids = Vec::with_capacity(3);
        let mut push_unique = |id: &str| {
            if !ids.iter().any(|existing| existing == id) {
                ids.push(id.to_owned());
            }
        };
        if let Some(anchor) = self.anchor.as_ref() {
            push_unique(&anchor.row_id);
        }
        if let Some(head) = self.head.as_ref() {
            push_unique(&head.row_id);
        }
        if let Some(origin) = self.origin_row_id.as_deref() {
            push_unique(origin);
        }
        ids
    }

    /// Clears the selection if either endpoint row no longer exists.
    pub fn reconcile_rows(&mut self, row_exists: impl Fn(&str) -> bool) -> bool {
        let missing_anchor = self
            .anchor
            .as_ref()
            .is_some_and(|point| !row_exists(&point.row_id));
        let missing_head = self
            .head
            .as_ref()
            .is_some_and(|point| !row_exists(&point.row_id));
        if missing_anchor || missing_head {
            self.clear();
            return true;
        }
        false
    }

    /// Reconciles selection endpoints against current block texts of the endpoint rows.
    /// Clears if an endpoint row or block disappeared, clamps offsets and granularity origins
    /// to valid UTF-8 character boundaries, and clears collapsed non-dragging selections.
    pub fn reconcile_endpoints<'a>(
        &mut self,
        block_text: impl Fn(&str, usize) -> Option<&'a str>,
    ) -> bool {
        if self.anchor.is_none() && self.head.is_none() {
            return false;
        }
        let Some(anchor_clamped) = clamp_endpoint(self.anchor.as_ref(), &block_text) else {
            self.clear();
            return true;
        };
        let Some(head_clamped) = clamp_endpoint(self.head.as_ref(), &block_text) else {
            self.clear();
            return true;
        };
        let mut changed = anchor_clamped || head_clamped;
        if let Some(anchor) = self.anchor.as_mut()
            && let Some(text) = block_text(&anchor.row_id, anchor.block_index)
        {
            anchor.byte_offset = clamp_char_boundary(text, anchor.byte_offset);
        }
        if let Some(head) = self.head.as_mut()
            && let Some(text) = block_text(&head.row_id, head.block_index)
        {
            head.byte_offset = clamp_char_boundary(text, head.byte_offset);
        }
        changed |= self.reconcile_granularity(&block_text);
        if !self.dragging && self.anchor == self.head && self.anchor.is_some() {
            self.clear();
            return true;
        }
        changed
    }

    fn reconcile_granularity<'a>(
        &mut self,
        block_text: &impl Fn(&str, usize) -> Option<&'a str>,
    ) -> bool {
        let (Some(orig_row), Some(orig_block)) =
            (self.origin_row_id.as_deref(), self.origin_block_index)
        else {
            return false;
        };
        let Some(text) = block_text(orig_row, orig_block) else {
            let had = !matches!(self.granularity, SelectionGranularity::Char);
            self.granularity = SelectionGranularity::Char;
            self.origin_row_id = None;
            self.origin_block_index = None;
            return had;
        };
        match self.granularity {
            SelectionGranularity::Char => false,
            SelectionGranularity::Word {
                origin_start,
                origin_end,
            } => {
                let next_start = clamp_char_boundary(text, origin_start);
                let next_end = clamp_char_boundary(text, origin_end);
                if next_start != origin_start || next_end != origin_end {
                    self.granularity = SelectionGranularity::Word {
                        origin_start: next_start,
                        origin_end: next_end,
                    };
                    true
                } else {
                    false
                }
            }
            SelectionGranularity::Block { origin_len } => {
                if text.len() != origin_len {
                    self.granularity = SelectionGranularity::Block {
                        origin_len: text.len(),
                    };
                    true
                } else {
                    false
                }
            }
        }
    }

    fn set_origin(&mut self, row_id: &str, block_index: usize) {
        self.origin_row_id = Some(row_id.to_owned());
        self.origin_block_index = Some(block_index);
    }

    #[allow(clippy::too_many_arguments)]
    fn extend_word(
        &mut self,
        row_id: &str,
        block_index: usize,
        clamped: usize,
        block_text: &str,
        origin_start: usize,
        origin_end: usize,
        row_order: &impl Fn(&str) -> Option<usize>,
    ) {
        let (Some(orig_row), Some(orig_block)) =
            (self.origin_row_id.as_deref(), self.origin_block_index)
        else {
            return;
        };
        let (Some(orig_order), Some(target_order)) = (row_order(orig_row), row_order(row_id))
        else {
            return;
        };
        let (word_start, word_end) = word_bounds_at(block_text, clamped);
        let origin_pos = (orig_order, orig_block);
        let target_pos = (target_order, block_index);
        let is_backward =
            target_pos < origin_pos || (target_pos == origin_pos && word_start < origin_start);
        if is_backward {
            self.anchor = Some(SelectionPoint::new(orig_row, orig_block, origin_end));
            self.head = Some(SelectionPoint::new(row_id, block_index, word_start));
        } else {
            self.anchor = Some(SelectionPoint::new(orig_row, orig_block, origin_start));
            self.head = Some(SelectionPoint::new(row_id, block_index, word_end));
        }
    }

    fn extend_block(
        &mut self,
        row_id: &str,
        block_index: usize,
        target_len: usize,
        origin_len: usize,
        row_order: &impl Fn(&str) -> Option<usize>,
    ) {
        let (Some(orig_row), Some(orig_block)) =
            (self.origin_row_id.as_deref(), self.origin_block_index)
        else {
            return;
        };
        let (Some(orig_order), Some(target_order)) = (row_order(orig_row), row_order(row_id))
        else {
            return;
        };
        if (target_order, block_index) < (orig_order, orig_block) {
            self.anchor = Some(SelectionPoint::new(orig_row, orig_block, origin_len));
            self.head = Some(SelectionPoint::new(row_id, block_index, 0));
        } else {
            self.anchor = Some(SelectionPoint::new(orig_row, orig_block, 0));
            self.head = Some(SelectionPoint::new(row_id, block_index, target_len));
        }
    }
}

/// Clamps a byte index down to the nearest UTF-8 character boundary.
pub fn clamp_char_boundary(text: &str, index: usize) -> usize {
    let mut clamped = index.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped = clamped.saturating_sub(1);
    }
    clamped
}

/// Returns the byte range of the grapheme class run at the given offset.
pub fn word_bounds_at(text: &str, byte_offset: usize) -> (usize, usize) {
    if text.is_empty() {
        return (0, 0);
    }
    let limit = clamp_char_boundary(text, byte_offset);
    let mut run_start = 0usize;
    let mut run_class = None;
    let mut probe_start = 0usize;
    let mut probe_class = OTHER_CLASS;
    let mut found = false;

    for (start, grapheme) in text.grapheme_indices(true) {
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

    let end = if found {
        scan_run_end(text, probe_start, probe_class)
    } else {
        probe_start
    };
    (run_start, end)
}

fn clamp_endpoint<'a>(
    point: Option<&SelectionPoint>,
    block_text: &impl Fn(&str, usize) -> Option<&'a str>,
) -> Option<bool> {
    let Some(point) = point else {
        return Some(false);
    };
    let text = block_text(&point.row_id, point.block_index)?;
    let clamped = clamp_char_boundary(text, point.byte_offset);
    Some(clamped != point.byte_offset)
}

fn clamped_block_range(
    row_pos: usize,
    block_index: usize,
    block_text: &str,
    start: (usize, &SelectionPoint),
    end: (usize, &SelectionPoint),
) -> Option<Range<usize>> {
    let block_key = (row_pos, block_index);
    let start_key = (start.0, start.1.block_index);
    let end_key = (end.0, end.1.block_index);
    if block_key < start_key || block_key > end_key {
        return None;
    }
    let raw_start = if block_key == start_key {
        start.1.byte_offset
    } else {
        0
    };
    let raw_end = if block_key == end_key {
        end.1.byte_offset
    } else {
        block_text.len()
    };
    let clamped_start = clamp_char_boundary(block_text, raw_start);
    let clamped_end = clamp_char_boundary(block_text, raw_end);
    if clamped_start >= clamped_end {
        None
    } else {
        Some(clamped_start..clamped_end)
    }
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

fn scan_run_end(text: &str, probe_start: usize, probe_class: u8) -> usize {
    let mut end = probe_start;
    let Some(tail) = text.get(probe_start..) else {
        return end;
    };
    for (offset, grapheme) in tail.grapheme_indices(true) {
        let class = grapheme_class(grapheme).unwrap_or(OTHER_CLASS);
        if class != probe_class {
            break;
        }
        end = probe_start
            .saturating_add(offset)
            .saturating_add(grapheme.len());
    }
    end
}

#[cfg(test)]
#[path = "timeline_selection_tests.rs"]
mod tests;
