use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    Bounds, Context, DispatchPhase, ElementInputHandler, Entity, Hsla, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Render, Role, SharedString, TextAlign, TextRun,
    Window, canvas, div, fill, point, px, rgb, size,
};

use super::layout::{LayoutConfig, VisibleRow};
use super::model::{FieldMode, TextModel};
use super::text::Position;
use super::view::{
    CachedShape, FieldGeometry, GeometryRow, RenderStats, TextFieldProps, TextFieldView,
    field_height,
};
use crate::shared_texts::{
    DISABLED_DESCRIPTION, TEXT_FIELD_DESCRIPTION_SEPARATOR, TEXT_FIELD_INVALID_DESCRIPTION,
    TEXT_FIELD_READ_ONLY_DESCRIPTION,
};
use crate::theme;

const FIELD_DEBUG_SELECTOR: &str = "text-field";

impl Render for TextFieldView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_layout(window);
        let palette = theme::palette_for(cx);
        let total_height = {
            let layout = self.layout.borrow();
            field_height(&layout)
        };
        let (role, description, value) = {
            let model = self.model.borrow();
            (
                if model.multiline() {
                    Role::MultilineTextInput
                } else {
                    Role::TextInput
                },
                accessibility_description(&model, &self.props),
                if window.is_a11y_active() && !model.hidden() {
                    Some(model.value())
                } else {
                    None
                },
            )
        };
        *self.stats.borrow_mut() = RenderStats::default();
        let selector = format!("text-field-{:x}", cx.entity_id().as_u64());
        let mut element = div()
            .id(selector)
            .role(role)
            .aria_label(self.props.label.clone())
            .debug_selector(|| FIELD_DEBUG_SELECTOR.to_string());
        if let Some(description) = description {
            element = element.aria_description(description);
        }
        if let Some(value) = value {
            element = element.aria_value(value);
        }
        let model = Rc::clone(&self.model);
        let layout = Rc::clone(&self.layout);
        let shape_cache = Rc::clone(&self.shape_cache);
        let geometry = Rc::clone(&self.geometry);
        let stats = Rc::clone(&self.stats);
        let dragging = Rc::clone(&self.dragging);
        let focus_handle = self.focus_handle.clone();
        let weak = cx.entity().downgrade();
        let entity: Entity<TextFieldView> = cx.entity();
        let text_system = Rc::clone(&self.metrics.text_system);
        let font = self.metrics.font.clone();
        let font_size = self.metrics.font_size;
        let color_key = palette.foreground;
        let text_color = Hsla::from(rgb(palette.foreground));
        let selection_color =
            Hsla::from(rgb(palette.accent)).opacity(theme::TEXT_FIELD_SELECTION_OPACITY);
        let mark_color = Hsla::from(rgb(palette.accent));
        let caret_color = Hsla::from(rgb(palette.foreground));
        element
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.on_key_down(event, window, cx)
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.on_mouse_down(event, window, cx)
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.on_mouse_up(event, window, cx)
                }),
            )
            .w(px(self.props.width))
            .h(px(total_height))
            .bg(rgb(palette.panel))
            .border_1()
            .border_color(if self.props.invalid {
                rgb(palette.danger)
            } else {
                rgb(palette.border)
            })
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        window.handle_input(
                            &focus_handle,
                            ElementInputHandler::new(bounds, entity),
                            cx,
                        );
                        let drag_weak = weak.clone();
                        let drag_flag = Rc::clone(&dragging);
                        let drag_focus = focus_handle.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble
                                || event.pressed_button != Some(MouseButton::Left)
                                || !drag_flag.get()
                            {
                                return;
                            }
                            let position = event.position;
                            let updated =
                                drag_weak.update(cx, |view, cx| view.drag_to(position, cx));
                            if updated.is_err() {
                                // The view is gone, so no field remains.
                            }
                            window.notify_text_selection_changed(&drag_focus);
                        });
                        let up_flag = Rc::clone(&dragging);
                        window.on_mouse_event(move |_event: &MouseUpEvent, phase, _window, _cx| {
                            if phase == DispatchPhase::Bubble && up_flag.get() {
                                up_flag.set(false);
                            }
                        });
                        paint_field(
                            bounds,
                            window,
                            cx,
                            &model,
                            &layout,
                            &shape_cache,
                            &geometry,
                            &stats,
                            &focus_handle,
                            &text_system,
                            &font,
                            font_size,
                            color_key,
                            text_color,
                            selection_color,
                            mark_color,
                            caret_color,
                        );
                    },
                )
                .size_full(),
            )
    }
}

fn accessibility_description(model: &TextModel, props: &TextFieldProps) -> Option<String> {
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

#[allow(clippy::too_many_arguments)]
fn paint_field(
    bounds: Bounds<gpui::Pixels>,
    window: &mut Window,
    cx: &mut gpui::App,
    model: &Rc<std::cell::RefCell<TextModel>>,
    layout: &Rc<std::cell::RefCell<super::layout::FieldLayout>>,
    shape_cache: &Rc<std::cell::RefCell<super::view::ShapeCache>>,
    geometry: &Rc<std::cell::RefCell<FieldGeometry>>,
    stats: &Rc<std::cell::RefCell<RenderStats>>,
    focus_handle: &gpui::FocusHandle,
    text_system: &Rc<gpui::WindowTextSystem>,
    font: &gpui::Font,
    font_size: gpui::Pixels,
    color_key: u32,
    text_color: Hsla,
    selection_color: Hsla,
    mark_color: Hsla,
    caret_color: Hsla,
) {
    let model_ref = model.borrow();
    let layout_ref = layout.borrow();
    let config: LayoutConfig = layout_ref.config();
    let scroll_x = if config.multiline {
        0.0
    } else {
        layout_ref.scroll_x()
    };
    let padding_x = theme::TEXT_FIELD_PADDING_X;
    let padding_y = theme::TEXT_FIELD_PADDING_Y;
    let content_left = bounds.left().as_f32() + padding_x;
    let content_top = bounds.top().as_f32() + padding_y;
    let line_height = config.line_height;
    let caret_width = config.caret_width;
    let rows = layout_ref.visible_rows(&model_ref);
    let selection = model_ref.selection();
    let composition = model_ref.composition_range();
    let cursor = model_ref.snap_position(model_ref.cursor());
    let focused = focus_handle.is_focused(window);
    let mut geometry_rows = Vec::with_capacity(rows.len());
    let mut cache = shape_cache.borrow_mut();
    let mut stats_mut = stats.borrow_mut();
    cache.clear_if_large();
    for (row_index, row) in rows.iter().enumerate() {
        let Some(entry) = layout_ref.entry(row.line) else {
            continue;
        };
        let display = Arc::clone(&entry.display);
        let line_id = model_ref.line_id_at(row.line);
        let revision = model_ref.line_revision_at(row.line);
        let needs_shape = cache
            .shapes
            .get(&line_id)
            .is_none_or(|cached| cached.revision != revision || cached.color_key != color_key);
        if needs_shape {
            let shared = SharedString::new(display.as_ref());
            let runs = [TextRun {
                len: shared.len(),
                font: font.clone(),
                color: text_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            }];
            let shaped = text_system.shape_line(shared, font_size, &runs, None);
            cache.shapes.insert(
                line_id,
                CachedShape {
                    revision,
                    color_key,
                    shaped,
                },
            );
            stats_mut.shaped_lines = stats_mut.shaped_lines.saturating_add(1);
        }
        let Some(cached) = cache.shapes.get(&line_id) else {
            continue;
        };
        let shaped = &cached.shaped;
        let row_top = content_top + row_index as f32 * line_height;
        let row_bottom = row_top + line_height;
        let row_start_x = shaped.x_for_index(row.display_start).as_f32();
        paint_row_selection(
            window,
            &model_ref,
            row,
            shaped,
            row_start_x,
            content_left,
            row_top,
            line_height,
            selection,
            selection_color,
        );
        paint_row_text(
            window,
            cx,
            shaped,
            row,
            content_left - scroll_x,
            row_top,
            line_height,
            &mut stats_mut,
        );
        if let Some(range) = composition {
            paint_row_mark(
                window,
                &model_ref,
                row,
                shaped,
                row_start_x,
                range,
                content_left,
                row_top,
                line_height,
                mark_color,
            );
        }
        if focused && row.line == cursor.line {
            paint_row_caret(
                window,
                &model_ref,
                row,
                shaped,
                row_start_x,
                cursor,
                content_left,
                row_top,
                line_height,
                caret_width,
                caret_color,
            );
        }
        geometry_rows.push(GeometryRow {
            line: row.line,
            line_id,
            display_start: row.display_start,
            display_end: row.display_end,
            top: row_top.as_f32(),
            bottom: row_bottom.as_f32(),
            row_start_x,
        });
    }
    *geometry.borrow_mut() = FieldGeometry {
        content_left,
        content_top,
        scroll_x,
        rows: geometry_rows,
    };
}

fn line_display_range(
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
fn paint_row_selection(
    window: &mut Window,
    model: &TextModel,
    row: &VisibleRow,
    shaped: &gpui::ShapedLine,
    row_start_x: f32,
    content_left: f32,
    row_top: f32,
    line_height: f32,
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
            point(px(content_left + x0), px(row_top)),
            size(px(x1 - x0), px(line_height)),
        ),
        color,
    ));
}

fn paint_row_text(
    window: &mut Window,
    cx: &mut gpui::App,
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
fn paint_row_mark(
    window: &mut Window,
    model: &TextModel,
    row: &VisibleRow,
    shaped: &gpui::ShapedLine,
    row_start_x: f32,
    range: (Position, Position),
    content_left: f32,
    row_top: f32,
    line_height: f32,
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
    let thickness = theme::TEXT_FIELD_MARK_THICKNESS;
    window.paint_quad(fill(
        Bounds::new(
            point(px(content_left + x0), px(row_top + line_height - thickness)),
            size(px(x1 - x0), px(thickness)),
        ),
        color,
    ));
}

#[allow(clippy::too_many_arguments)]
fn paint_row_caret(
    window: &mut Window,
    model: &TextModel,
    row: &VisibleRow,
    shaped: &gpui::ShapedLine,
    row_start_x: f32,
    cursor: Position,
    content_left: f32,
    row_top: f32,
    line_height: f32,
    caret_width: f32,
    color: Hsla,
) {
    let display_offset = model.display_offset(cursor.line, cursor.byte);
    if display_offset < row.display_start || display_offset > row.display_end {
        return;
    }
    if display_offset == row.display_end && row.display_end < shaped.len() {
        return;
    }
    let x = shaped.x_for_index(display_offset).as_f32() - row_start_x;
    window.paint_quad(fill(
        Bounds::new(
            point(px(content_left + x), px(row_top)),
            size(px(caret_width), px(line_height)),
        ),
        color,
    ));
}
