use gpui::{App, Bounds, Hsla, TextAlign, Window, fill, point, px, size};

use super::layout::VisibleRow;
use super::model::{FieldMode, TextModel};
use super::render::{PaintFrame, PaintShared, RowState};
use super::text::Position;
use super::view::{RenderStats, TextFieldProps};
use crate::shared_texts::{
    DISABLED_DESCRIPTION, TEXT_FIELD_DESCRIPTION_SEPARATOR, TEXT_FIELD_INVALID_DESCRIPTION,
    TEXT_FIELD_READ_ONLY_DESCRIPTION,
};
use crate::theme;

pub(super) fn accessibility_description(
    model: &TextModel,
    props: &TextFieldProps,
) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    match model.mode() {
        FieldMode::Disabled => parts.push(DISABLED_DESCRIPTION),
        FieldMode::ReadOnly => parts.push(TEXT_FIELD_READ_ONLY_DESCRIPTION),
        FieldMode::Editable => {}
    }
    if props.invalid {
        parts.push(TEXT_FIELD_INVALID_DESCRIPTION);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(TEXT_FIELD_DESCRIPTION_SEPARATOR))
    }
}

pub(super) fn line_display_range(
    model: &TextModel,
    line: usize,
    range: (Position, Position),
) -> Option<(usize, usize)> {
    let (start, end) = range;
    if line < start.line || line > end.line {
        return None;
    }
    let line_len = model.line_text(line).len();
    let start_byte = if line == start.line { start.byte } else { 0 };
    let end_byte = if line == end.line { end.byte } else { line_len };
    if start_byte >= end_byte {
        return None;
    }
    Some((
        model.display_offset(line, start_byte),
        model.display_offset(line, end_byte),
    ))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_row_selection(
    window: &mut Window,
    model: &TextModel,
    row: &VisibleRow,
    shaped: &gpui::ShapedLine,
    row_start_x: f32,
    frame: &PaintFrame,
    row_top: f32,
    selection: Option<(Position, Position)>,
    color: Hsla,
) {
    let Some(selection) = selection else {
        return;
    };
    let Some((start, end)) = line_display_range(model, row.line, selection) else {
        return;
    };
    let start = start.max(row.display_start);
    let end = end.min(row.display_end);
    if start >= end {
        return;
    }
    let x0 = shaped.x_for_index(start).as_f32() - row_start_x;
    let x1 = shaped.x_for_index(end).as_f32() - row_start_x;
    if x1 <= x0 {
        return;
    }
    window.paint_quad(fill(
        Bounds::new(
            point(px(frame.content_left + x0), px(row_top)),
            size(px(x1 - x0), px(frame.line_height)),
        ),
        color,
    ));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_row_text(
    window: &mut Window,
    cx: &mut App,
    shaped: &gpui::ShapedLine,
    row: &VisibleRow,
    origin_x: f32,
    row_top: f32,
    line_height: f32,
    stats: &mut RenderStats,
) {
    let length = row.display_end.saturating_sub(row.display_start);
    let (_, after) = shaped.split_at(row.display_start);
    let (segment, _) = after.split_at(length);
    let painted = segment.paint(
        point(px(origin_x), px(row_top)),
        px(line_height),
        TextAlign::Left,
        None,
        window,
        cx,
    );
    if painted.is_err() {
        stats.paint_failures = stats.paint_failures.saturating_add(1);
    }
    stats.drawn_lines = stats.drawn_lines.saturating_add(1);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_row_decorations(
    window: &mut Window,
    model: &TextModel,
    row: &VisibleRow,
    shaped: &gpui::ShapedLine,
    row_start_x: f32,
    frame: &PaintFrame,
    row_top: f32,
    state: &RowState,
    shared: &PaintShared,
) {
    if let Some(range) = state.composition {
        paint_row_span(
            window,
            model,
            row,
            shaped,
            row_start_x,
            range,
            frame.content_left,
            row_top + frame.line_height - theme::TEXT_FIELD_MARK_THICKNESS,
            theme::TEXT_FIELD_MARK_THICKNESS,
            shared.mark_color,
        );
    }
    if !state.focused || row.line != state.cursor.line {
        return;
    }
    let display_offset = model.display_offset(state.cursor.line, state.cursor.byte);
    if display_offset < row.display_start || display_offset > row.display_end {
        return;
    }
    if display_offset == row.display_end && row.display_end < shaped.len() {
        return;
    }
    let x = shaped.x_for_index(display_offset).as_f32() - row_start_x;
    window.paint_quad(fill(
        Bounds::new(
            point(px(frame.content_left + x), px(row_top)),
            size(px(frame.caret_width), px(frame.line_height)),
        ),
        shared.caret_color,
    ));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_row_span(
    window: &mut Window,
    model: &TextModel,
    row: &VisibleRow,
    shaped: &gpui::ShapedLine,
    row_start_x: f32,
    range: (Position, Position),
    content_left: f32,
    y: f32,
    height: f32,
    color: Hsla,
) {
    let Some((start, end)) = line_display_range(model, row.line, range) else {
        return;
    };
    let start = start.max(row.display_start);
    let end = end.min(row.display_end);
    if start >= end {
        return;
    }
    let x0 = shaped.x_for_index(start).as_f32() - row_start_x;
    let x1 = shaped.x_for_index(end).as_f32() - row_start_x;
    if x1 <= x0 {
        return;
    }
    window.paint_quad(fill(
        Bounds::new(
            point(px(content_left + x0), px(y)),
            size(px(x1 - x0), px(height)),
        ),
        color,
    ));
}
