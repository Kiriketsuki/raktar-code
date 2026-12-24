use std::ops::Range;

use gpui::{
    Bounds, ClipboardItem, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window, px,
    size,
};

use super::undo::EditKind;
use super::view::TextFieldView;
use crate::theme;

impl EntityInputHandler for TextFieldView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let model = self.model.borrow();
        if model.hidden() {
            return None;
        }
        let start = model.position_from_utf16(range.start);
        let end = model.position_from_utf16(range.end);
        *adjusted_range = Some(model.position_to_utf16(start)..model.position_to_utf16(end));
        Some(model.text_between(start, end))
    }

    fn selected_text_range(
        &mut self,
        ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let model = self.model.borrow();
        if model.hidden() || (ignore_disabled_input && !model.can_edit()) {
            return None;
        }
        match model.selection() {
            Some((start, end)) => {
                let reversed = model.cursor() == start;
                Some(UTF16Selection {
                    range: model.position_to_utf16(start)..model.position_to_utf16(end),
                    reversed,
                })
            }
            None => {
                let offset = model.position_to_utf16(model.cursor());
                Some(UTF16Selection {
                    range: offset..offset,
                    reversed: false,
                })
            }
        }
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let model = self.model.borrow();
        if model.hidden() {
            return None;
        }
        let (start, end) = model.composition_range()?;
        Some(model.position_to_utf16(start)..model.position_to_utf16(end))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts_input_now(window, cx) {
            return;
        }
        if self.takes_unfocused_input(window, cx) {
            return;
        }
        let now = self.now_ms(cx);
        self.edit_model(window, cx, |model| model.commit_composition(None, now));
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts_input_now(window, cx) {
            return;
        }
        if self.takes_unfocused_input(window, cx) {
            self.append_unfocused_text(text, window, cx);
            return;
        }
        let now = self.now_ms(cx);
        let text_owned = text.to_string();
        if self.model.borrow().is_composing() {
            self.edit_model(window, cx, |model| {
                model.commit_composition(Some(&text_owned), now)
            });
            return;
        }
        let mapped = range.map(|range| {
            let model = self.model.borrow();
            (
                model.position_from_utf16(range.start),
                model.position_from_utf16(range.end),
            )
        });
        let kind = if text.chars().count() == 1 && !text.contains('\n') && !text.contains('\r') {
            EditKind::Typing
        } else {
            EditKind::Paste
        };
        self.edit_model(window, cx, |model| {
            model.insert_text_at(mapped, &text_owned, kind, now)
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts_input_now(window, cx) {
            return;
        }
        if self.takes_unfocused_input(window, cx) {
            self.compose_unfocused_text(
                new_text,
                new_selected_range.map(|range| range.end),
                window,
                cx,
            );
            return;
        }
        let now = self.now_ms(cx);
        let composing = self.model.borrow().is_composing();
        let mapped = if composing {
            None
        } else {
            range.map(|range| {
                let model = self.model.borrow();
                (
                    model.position_from_utf16(range.start),
                    model.position_from_utf16(range.end),
                )
            })
        };
        let cursor_utf16 = new_selected_range.map(|range| range.end);
        let text = new_text.to_string();
        self.edit_model(window, cx, |model| {
            model.compose_at(mapped, &text, cursor_utf16, now)
        });
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts_input_now(window, cx) {
            return;
        }
        let Some(text) = item.text() else {
            return;
        };
        if self.takes_unfocused_input(window, cx) {
            self.append_unfocused_text(&text, window, cx);
            return;
        }
        let now = self.now_ms(cx);
        self.edit_model(window, cx, |model| model.paste(&text, now));
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let model = self.model.borrow();
        if model.hidden() {
            return None;
        }
        let position = model.position_from_utf16(range_utf16.start);
        let display = model.display_offset(position.line, position.byte);
        let line_id = model.line_id_at(position.line);
        drop(model);
        let geometry = self.geometry.borrow();
        let Some(row) = geometry.rows.iter().find(|row| {
            row.line == position.line && display >= row.display_start && display <= row.display_end
        }) else {
            return Some(element_bounds);
        };
        let cache = self.shape_cache.borrow();
        let Some(cached) = cache.shapes.get(&line_id) else {
            return Some(element_bounds);
        };
        let row_start = cached.shaped.x_for_index(row.display_start).as_f32();
        let x = cached.shaped.x_for_index(display).as_f32() - row_start;
        let origin = gpui::point(px(geometry.text_left + x), px(row.top));
        Some(Bounds::new(
            origin,
            size(px(theme::TEXT_FIELD_CARET_WIDTH), px(row.bottom - row.top)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        if self.model.borrow().hidden() {
            return None;
        }
        let position = self.position_for_point(point)?;
        let model = self.model.borrow();
        Some(model.position_to_utf16(position))
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let can_edit = {
            let model = self.model.borrow();
            !model.hidden() && model.can_edit()
        };
        if !can_edit {
            return;
        }
        let (start, end) = {
            let model = self.model.borrow();
            (
                model.position_from_utf16(range_utf16.start),
                model.position_from_utf16(range_utf16.end),
            )
        };
        self.edit_model(window, cx, |model| {
            model.select_to(start, false).select_to(end, true)
        });
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let model = self.model.borrow();
        if model.hidden() {
            return None;
        }
        Some(model.utf16_len())
    }

    fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        self.model.borrow().can_edit()
    }
}
