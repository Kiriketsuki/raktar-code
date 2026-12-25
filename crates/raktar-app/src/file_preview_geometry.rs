//! Visible line geometry and highlight helpers for file preview text selection.

use std::ops::Range;

use gpui::{Bounds, HighlightStyle, Hsla, Pixels, Point, TextLayout, point, rgb};

use crate::file_preview_model::PreviewToken;
use crate::file_preview_selection::PreviewPoint;
use crate::theme::{Palette, TEXT_FIELD_SELECTION_OPACITY, code_color};

const EDGE_TOLERANCE: f32 = 0.5;
const ZERO_DELTA: f32 = 0.0;
const EMPTY_BYTE_OFFSET: usize = 0;

/// Measured layout of one rendered preview line text column.
#[derive(Clone)]
pub(crate) struct RenderedLineLayout {
    pub(crate) line_index: usize,
    pub(crate) text_len: usize,
    pub(crate) text_bounds: Bounds<Pixels>,
    pub(crate) layout: TextLayout,
}

/// Per-frame geometry of visible preview lines and the preview viewport.
#[derive(Default)]
pub(crate) struct VisiblePreviewLayouts {
    viewport: Option<Bounds<Pixels>>,
    lines: Vec<RenderedLineLayout>,
    drag_pointer: Option<Point<Pixels>>,
    drag_frame_pending: bool,
    needs_post_scroll_sync: bool,
}

impl VisiblePreviewLayouts {
    pub(crate) fn clear_lines(&mut self) {
        self.lines.clear();
    }

    pub(crate) fn record_line(&mut self, line: RenderedLineLayout) {
        if let Some(existing) = self
            .lines
            .iter_mut()
            .find(|item| item.line_index == line.line_index)
        {
            *existing = line;
        } else {
            self.lines.push(line);
        }
    }

    pub(crate) fn set_viewport(&mut self, viewport: Bounds<Pixels>) {
        self.viewport = Some(viewport);
    }

    pub(crate) fn viewport(&self) -> Option<Bounds<Pixels>> {
        self.viewport
    }

    pub(crate) fn set_drag_pointer(&mut self, pointer: Option<Point<Pixels>>) {
        self.drag_pointer = pointer;
        if pointer.is_none() {
            self.needs_post_scroll_sync = false;
        }
    }

    pub(crate) fn drag_pointer(&self) -> Option<Point<Pixels>> {
        self.drag_pointer
    }

    pub(crate) fn drag_frame_pending(&self) -> bool {
        self.drag_frame_pending
    }

    pub(crate) fn set_drag_frame_pending(&mut self, pending: bool) {
        self.drag_frame_pending = pending;
    }

    pub(crate) fn set_needs_post_scroll_sync(&mut self, needs: bool) {
        self.needs_post_scroll_sync = needs;
    }

    pub(crate) fn take_needs_post_scroll_sync(&mut self) -> bool {
        std::mem::take(&mut self.needs_post_scroll_sync)
    }

    pub(crate) fn sort_lines(&mut self) {
        self.lines.sort_by_key(|line| line.line_index);
    }

    pub(crate) fn line_bounds(&self, line_index: usize) -> Option<Bounds<Pixels>> {
        self.lines
            .iter()
            .find(|line| line.line_index == line_index)
            .map(|line| line.text_bounds)
    }

    pub(crate) fn is_in_text_area(&self, position: Point<Pixels>) -> bool {
        self.lines
            .first()
            .is_some_and(|first| position.x >= first.text_bounds.origin.x)
    }

    pub(crate) fn point_for_position(&self, position: Point<Pixels>) -> Option<PreviewPoint> {
        let first = self.lines.first()?;
        let last = self.lines.last()?;
        if position.y < first.text_bounds.origin.y {
            return Some(PreviewPoint::new(first.line_index, EMPTY_BYTE_OFFSET));
        }
        if position.y >= last.text_bounds.bottom() {
            return Some(PreviewPoint::new(last.line_index, last.text_len));
        }
        let row = self.nearest_line(position.y)?;
        if row.text_len == EMPTY_BYTE_OFFSET {
            return Some(PreviewPoint::new(row.line_index, EMPTY_BYTE_OFFSET));
        }
        let clamped_x = position.x.max(row.text_bounds.origin.x);
        let query = point(clamped_x, position.y);
        let byte = match row.layout.index_for_position(query) {
            Ok(index) | Err(index) => index,
        }
        .min(row.text_len);
        Some(PreviewPoint::new(row.line_index, byte))
    }

    pub(crate) fn can_scroll_vertical(&self, delta: f32, total_lines: usize) -> bool {
        let Some(viewport) = self.viewport else {
            return false;
        };
        let (Some(first), Some(last)) = (self.lines.first(), self.lines.last()) else {
            return false;
        };
        if delta > ZERO_DELTA {
            last.line_index.saturating_add(1) < total_lines
                || last.text_bounds.bottom().as_f32() > viewport.bottom().as_f32() + EDGE_TOLERANCE
        } else if delta < ZERO_DELTA {
            first.line_index > 0
                || first.text_bounds.origin.y.as_f32() < viewport.origin.y.as_f32() - EDGE_TOLERANCE
        } else {
            false
        }
    }

    fn nearest_line(&self, y: Pixels) -> Option<&RenderedLineLayout> {
        if let Some(exact) = self
            .lines
            .iter()
            .find(|row| row.text_bounds.origin.y <= y && y < row.text_bounds.bottom())
        {
            return Some(exact);
        }
        let y_f32 = y.as_f32();
        self.lines.iter().min_by(|left, right| {
            let left_dist = vertical_distance(y_f32, left.text_bounds);
            let right_dist = vertical_distance(y_f32, right.text_bounds);
            left_dist.total_cmp(&right_dist)
        })
    }
}

fn vertical_distance(y: f32, bounds: Bounds<Pixels>) -> f32 {
    let top = bounds.origin.y.as_f32();
    let bottom = bounds.bottom().as_f32();
    if y < top {
        top - y
    } else if y > bottom {
        y - bottom
    } else {
        ZERO_DELTA
    }
}

pub(crate) fn selection_fill_color(palette: Palette) -> Hsla {
    Hsla::from(rgb(palette.accent)).opacity(TEXT_FIELD_SELECTION_OPACITY)
}

pub(crate) fn build_line_highlights(
    tokens: &[PreviewToken],
    selection: Option<Range<usize>>,
    palette: Palette,
) -> (String, Vec<(Range<usize>, HighlightStyle)>) {
    let mut text = String::new();
    let mut highlights = Vec::new();
    let fill = selection_fill_color(palette);
    for token in tokens {
        let start = text.len();
        text.push_str(&token.text);
        let end = text.len();
        let base = HighlightStyle {
            color: Some(rgb(code_color(palette, token.kind)).into()),
            ..HighlightStyle::default()
        };
        push_token_with_selection(&mut highlights, start..end, base, selection.as_ref(), fill);
    }
    (text, highlights)
}

fn push_token_with_selection(
    highlights: &mut Vec<(Range<usize>, HighlightStyle)>,
    range: Range<usize>,
    base: HighlightStyle,
    selection: Option<&Range<usize>>,
    fill: Hsla,
) {
    if range.start >= range.end {
        return;
    }
    let Some(selection) = selection else {
        highlights.push((range, base));
        return;
    };
    if range.end <= selection.start || range.start >= selection.end {
        highlights.push((range, base));
        return;
    }
    let sel_start = range.start.max(selection.start);
    let sel_end = range.end.min(selection.end);
    if range.start < sel_start {
        highlights.push((range.start..sel_start, base));
    }
    if sel_start < sel_end {
        let mut selected = base;
        selected.background_color = Some(fill);
        highlights.push((sel_start..sel_end, selected));
    }
    if sel_end < range.end {
        highlights.push((sel_end..range.end, base));
    }
}
