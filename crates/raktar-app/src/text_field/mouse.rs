use gpui::{
    App, Context, KeyDownEvent, MouseDownEvent, MouseUpEvent, Pixels, Point, ScrollEvent, Window,
    px,
};

use super::moves::Platform;
use super::text::Position;
use super::view::{TextFieldView, TextKey, TextKeyEvent};
use crate::theme;

impl TextFieldView {
    pub(super) fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        let Some(position) = self.position_for_point(event.position) else {
            return;
        };
        self.dragging.set(true);
        let hidden = self.model.borrow().hidden();
        let click_count = event.click_count.max(1);
        if click_count >= 3 {
            self.edit_model(window, cx, |model| model.select_line_at(position));
        } else if click_count == 2 && !hidden {
            self.edit_model(window, cx, |model| model.select_word_at(position));
        } else if event.modifiers.shift && click_count == 1 {
            self.edit_model(window, cx, |model| model.select_to(position, true));
        } else {
            self.edit_model(window, cx, |model| model.select_to(position, false));
        }
        cx.stop_propagation();
    }

    pub(super) fn on_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.dragging.set(false);
    }

    pub(super) fn on_scroll(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line_height = px(theme::TEXT_FIELD_LINE_HEIGHT);
        let delta = event.delta.pixel_delta(line_height);
        let multiline = self.model.borrow().multiline();
        let moved = if multiline {
            let mut rows = (-delta.y.as_f32() / theme::TEXT_FIELD_LINE_HEIGHT).round() as i32;
            if rows == 0 && delta.y != px(0.0) {
                rows = if delta.y < px(0.0) { 1 } else { -1 };
            }
            self.layout.borrow_mut().scroll_rows(rows)
        } else {
            let dx = if delta.x != px(0.0) {
                -delta.x.as_f32()
            } else {
                -delta.y.as_f32()
            };
            self.layout.borrow_mut().scroll_x_by(dx)
        };
        if moved {
            cx.notify();
            cx.stop_propagation();
        }
    }

    pub(super) fn drag_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.dragging.get() {
            return;
        }
        let Some(target) = self.position_for_point(position) else {
            return;
        };
        let current = self.take_model();
        let before_cursor = current.cursor();
        let before_selection = current.selection();
        let next = current.select_to(target, true);
        let changed = next.selection() != before_selection || next.cursor() != before_cursor;
        *self.model.borrow_mut() = next;
        if changed {
            cx.notify();
        }
    }

    pub(super) fn position_for_point(&self, point: Point<Pixels>) -> Option<Position> {
        let geometry = self.geometry.borrow();
        let first = geometry.rows.first()?;
        let y = point.y.as_f32();
        let row = match geometry
            .rows
            .iter()
            .find(|row| y >= row.top && y < row.bottom)
        {
            Some(row) => row,
            None => {
                if y < first.top {
                    first
                } else {
                    geometry.rows.last()?
                }
            }
        };
        let model = self.model.borrow();
        let cache = self.shape_cache.borrow();
        let Some(cached) = cache.shapes.get(&row.line_id) else {
            return Some(Position::new(
                row.line,
                model.model_offset(row.line, row.display_start),
            ));
        };
        let unwrapped_x =
            point.x.as_f32() - geometry.content_left + geometry.scroll_x + row.row_start_x;
        let display_byte = cached
            .shaped
            .closest_index_for_x(px(unwrapped_x))
            .clamp(row.display_start, row.display_end);
        Some(Position::new(
            row.line,
            model.model_offset(row.line, display_byte),
        ))
    }
}

pub(super) fn key_event(
    key: TextKey,
    event: &KeyDownEvent,
    primary: bool,
    composition_open: bool,
) -> TextKeyEvent {
    let modifiers = event.keystroke.modifiers;
    TextKeyEvent {
        key,
        shift: modifiers.shift,
        alt: modifiers.alt,
        primary,
        repeat: event.is_held,
        composition_open,
    }
}

pub(super) fn platform_for(cx: &App) -> Platform {
    if cx.platform_info().is_mac() {
        Platform::MacOs
    } else {
        Platform::Other
    }
}
