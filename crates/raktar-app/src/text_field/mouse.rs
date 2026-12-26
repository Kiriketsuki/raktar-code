use gpui::{
    App, Context, KeyDownEvent, MouseDownEvent, MouseUpEvent, Pixels, Point, ScrollEvent, Window,
    px,
};

use super::scroll_bar::notify_field_scroll_bar;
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
        if self.model.borrow().mode() == super::model::FieldMode::Disabled {
            return;
        }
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
        if !multiline {
            if self.scroll_horizontal(delta.x.as_f32(), delta.y.as_f32()) {
                cx.notify();
                cx.stop_propagation();
            }
            return;
        }
        let scroll_down = -delta.y.as_f32();
        if scroll_down == 0.0 {
            return;
        }
        let direction = if scroll_down > 0.0 { 1 } else { -1 };
        if self.scroll_remainder != 0.0 && self.scroll_remainder.signum() != scroll_down.signum() {
            self.scroll_remainder = 0.0;
        }
        if !self.layout.borrow().can_scroll_rows(direction) {
            self.scroll_remainder = 0.0;
            return;
        }
        self.scroll_remainder += scroll_down;
        let rows = (self.scroll_remainder / theme::TEXT_FIELD_LINE_HEIGHT).trunc() as i32;
        if rows == 0 {
            cx.stop_propagation();
            return;
        }
        if !self.layout.borrow_mut().scroll_rows(rows) {
            return;
        }
        if !self.layout.borrow().can_scroll_rows(rows.signum()) {
            self.scroll_remainder = 0.0;
        } else {
            self.scroll_remainder -= rows as f32 * theme::TEXT_FIELD_LINE_HEIGHT;
        }
        notify_field_scroll_bar(&self.scroll_bar, cx);
        cx.notify();
        cx.stop_propagation();
    }

    fn scroll_horizontal(&mut self, delta_x: f32, delta_y: f32) -> bool {
        let dx = if delta_x != 0.0 { -delta_x } else { -delta_y };
        self.layout.borrow_mut().scroll_x_by(dx)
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
        let unwrapped_x = point.x.as_f32() - geometry.text_left + row.row_start_x;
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
    window: &Window,
    cx: &App,
) -> TextKeyEvent {
    let modifiers = event.keystroke.modifiers;
    TextKeyEvent {
        key,
        shift: modifiers.shift,
        alt: modifiers.alt,
        primary,
        repeat: crate::x11_held_key::is_key_held(event, window, cx),
        composition_open,
    }
}
