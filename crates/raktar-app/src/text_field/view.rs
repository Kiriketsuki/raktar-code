use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, ClipboardItem, Context, Entity, EntityInputHandler, EventEmitter, FocusHandle,
    Font, Hsla, KeyDownEvent, MouseDownEvent, MouseUpEvent, Pixels, Point, ShapedLine,
    Subscription, UTF16Selection, Window, WindowTextSystem, px, size,
};

use super::layout::{FieldLayout, LayoutConfig, TextMetrics, VisibleRow};
use super::model::{FieldMode, TextConfig, TextModel};
use super::moves::{KeyModifiers, MoveCommand, Platform, command_for_key};
use super::text::Position;
use super::undo::EditKind;
use crate::open_parts_state::{OpenPartsState, handle_escape_key};
use crate::theme;

const MAX_CACHED_SHAPES: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextKey {
    Enter,
    Escape,
    Tab,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextKeyEvent {
    pub key: TextKey,
    pub shift: bool,
    pub alt: bool,
    pub primary: bool,
    pub repeat: bool,
    pub composition_open: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextEvent {
    Changed,
    Key(TextKeyEvent),
    FocusIn,
    FocusOut,
}

#[derive(Clone)]
pub struct TextFieldProps {
    pub label: String,
    pub width: f32,
    pub max_height: f32,
    pub invalid: bool,
}

impl TextFieldProps {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            width: theme::TEXT_FIELD_DEFAULT_WIDTH,
            max_height: theme::TEXT_FIELD_MAX_HEIGHT,
            invalid: false,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn max_height(mut self, max_height: f32) -> Self {
        self.max_height = max_height;
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderStats {
    pub shaped_lines: usize,
    pub drawn_lines: usize,
    pub paint_failures: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct GeometryRow {
    pub line: usize,
    pub line_id: u64,
    pub display_start: usize,
    pub display_end: usize,
    pub top: f32,
    pub bottom: f32,
    pub row_start_x: f32,
}

#[derive(Clone, Debug, Default)]
pub(super) struct FieldGeometry {
    pub content_left: f32,
    pub content_top: f32,
    pub scroll_x: f32,
    pub rows: Vec<GeometryRow>,
}

pub(super) struct CachedShape {
    pub revision: u64,
    pub color_key: u32,
    pub shaped: ShapedLine,
}

#[derive(Default)]
pub(super) struct ShapeCache {
    pub shapes: HashMap<u64, CachedShape>,
}

impl ShapeCache {
    pub(super) fn clear_if_large(&mut self) {
        if self.shapes.len() > MAX_CACHED_SHAPES {
            self.shapes.clear();
        }
    }
}

pub(super) struct ViewMetrics {
    pub text_system: Rc<WindowTextSystem>,
    pub font: Font,
    pub font_size: Pixels,
    pub color: Hsla,
    widths: RefCell<HashMap<String, f32>>,
}

impl ViewMetrics {
    fn new(text_system: Rc<WindowTextSystem>, palette: theme::Palette) -> Self {
        Self {
            text_system,
            font: Font::default(),
            font_size: px(theme::TEXT_FIELD_FONT_SIZE),
            color: Hsla::from(gpui::rgb(palette.foreground)),
            widths: RefCell::new(HashMap::new()),
        }
    }
}

impl TextMetrics for ViewMetrics {
    fn grapheme_width(&self, grapheme: &str) -> f32 {
        if let Some(width) = self.widths.borrow().get(grapheme) {
            return *width;
        }
        let runs = [gpui::TextRun {
            len: grapheme.len(),
            font: self.font.clone(),
            color: self.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        }];
        let layout = self
            .text_system
            .layout_line(grapheme, self.font_size, &runs, None);
        let width = layout.width.as_f32();
        self.widths.borrow_mut().insert(grapheme.to_string(), width);
        width
    }
}

pub struct TextFieldView {
    pub(super) model: Rc<RefCell<TextModel>>,
    pub(super) layout: Rc<RefCell<FieldLayout>>,
    pub(super) props: TextFieldProps,
    pub(super) focus_handle: FocusHandle,
    pub(super) open_parts: Entity<OpenPartsState>,
    pub(super) dragging: Rc<Cell<bool>>,
    pub(super) metrics: ViewMetrics,
    pub(super) shape_cache: Rc<RefCell<ShapeCache>>,
    pub(super) geometry: Rc<RefCell<FieldGeometry>>,
    pub(super) stats: Rc<RefCell<RenderStats>>,
    clock: Box<dyn Fn(&App) -> u64>,
    _focus_in: Subscription,
    _focus_out: Subscription,
}

impl EventEmitter<TextEvent> for TextFieldView {}

pub(super) fn layout_config(model: &TextModel, props: &TextFieldProps) -> LayoutConfig {
    let border = theme::TEXT_FIELD_BORDER_WIDTH;
    let padding_x = theme::TEXT_FIELD_PADDING_X;
    let padding_y = theme::TEXT_FIELD_PADDING_Y;
    let width =
        (props.width - 2.0 * border - 2.0 * padding_x).max(theme::TEXT_FIELD_MIN_CONTENT_WIDTH);
    let max_height =
        (props.max_height - 2.0 * border - 2.0 * padding_y).max(theme::TEXT_FIELD_LINE_HEIGHT);
    let min_height = if model.multiline() {
        (theme::TEXT_FIELD_MIN_LINES as f32 * theme::TEXT_FIELD_LINE_HEIGHT).min(max_height)
    } else {
        theme::TEXT_FIELD_LINE_HEIGHT.min(max_height)
    };
    LayoutConfig {
        width,
        line_height: theme::TEXT_FIELD_LINE_HEIGHT,
        min_height,
        max_height,
        multiline: model.multiline(),
        caret_width: theme::TEXT_FIELD_CARET_WIDTH,
    }
}

pub(super) fn field_height(layout: &FieldLayout) -> f32 {
    layout.height() + 2.0 * theme::TEXT_FIELD_PADDING_Y + 2.0 * theme::TEXT_FIELD_BORDER_WIDTH
}

impl TextFieldView {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        open_parts: Entity<OpenPartsState>,
        model: TextModel,
        props: TextFieldProps,
    ) -> Self {
        let focus_handle = cx.focus_handle().tab_stop(true);
        let palette = theme::palette_for(cx);
        let metrics = ViewMetrics::new(Rc::clone(window.text_system()), palette);
        let config = layout_config(&model, &props);
        let mut layout = FieldLayout::new(config);
        layout.update(&model, config, &metrics);
        let start = cx.background_executor().now();
        let clock = Box::new(move |cx: &App| {
            let elapsed = cx.background_executor().now().duration_since(start);
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        });
        let focus_in = cx.on_focus_in(&focus_handle, window, |_view, _window, cx| {
            cx.emit(TextEvent::FocusIn);
        });
        let focus_out = cx.on_blur(&focus_handle, window, |view, window, cx| {
            view.blur_commit(window, cx);
        });
        Self {
            model: Rc::new(RefCell::new(model)),
            layout: Rc::new(RefCell::new(layout)),
            props,
            focus_handle,
            open_parts,
            dragging: Rc::new(Cell::new(false)),
            metrics,
            shape_cache: Rc::new(RefCell::new(ShapeCache::default())),
            geometry: Rc::new(RefCell::new(FieldGeometry::default())),
            stats: Rc::new(RefCell::new(RenderStats::default())),
            clock,
            _focus_in: focus_in,
            _focus_out: focus_out,
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn value(&self) -> String {
        self.model.borrow().value()
    }

    pub fn cursor(&self) -> Position {
        self.model.borrow().cursor()
    }

    pub fn selection(&self) -> Option<(Position, Position)> {
        self.model.borrow().selection()
    }

    pub fn composition_range(&self) -> Option<(Position, Position)> {
        self.model.borrow().composition_range()
    }

    pub fn is_composing(&self) -> bool {
        self.model.borrow().is_composing()
    }

    pub fn mode(&self) -> FieldMode {
        self.model.borrow().mode()
    }

    pub fn hidden(&self) -> bool {
        self.model.borrow().hidden()
    }

    pub fn undo_depth(&self) -> usize {
        self.model.borrow().undo_depth()
    }

    pub fn redo_depth(&self) -> usize {
        self.model.borrow().redo_depth()
    }

    pub fn layout_height(&self) -> f32 {
        self.layout.borrow().height()
    }

    pub fn visible_rows(&self) -> Vec<VisibleRow> {
        let model = self.model.borrow();
        self.layout.borrow().visible_rows(&model)
    }

    pub fn render_stats(&self) -> RenderStats {
        *self.stats.borrow()
    }

    pub fn set_value(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.now_ms(cx);
        let current = self.take_model();
        let next = current.set_value(text, now);
        self.store_model(next, false, window, cx);
    }

    pub fn restore_value(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.now_ms(cx);
        let current = self.take_model();
        let next = current.restore_value(text, now);
        self.store_model(next, false, window, cx);
    }

    pub fn insert_line_break(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.model.borrow().multiline() {
            return;
        }
        let now = self.now_ms(cx);
        self.edit_model(window, cx, |model| model.insert_line_break(now));
    }

    pub fn set_width(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.props.width = width;
        self.sync_layout(window);
        cx.notify();
    }

    pub fn set_max_height(&mut self, max_height: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.props.max_height = max_height;
        self.sync_layout(window);
        cx.notify();
    }

    pub fn set_invalid(&mut self, invalid: bool, cx: &mut Context<Self>) {
        self.props.invalid = invalid;
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: FieldMode, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.take_model();
        let next = current.with_mode(mode);
        self.store_model(next, false, window, cx);
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
    }

    fn now_ms(&self, cx: &App) -> u64 {
        (self.clock)(cx)
    }

    fn take_model(&self) -> TextModel {
        std::mem::replace(
            &mut *self.model.borrow_mut(),
            TextModel::new(TextConfig::single_line()),
        )
    }

    pub(super) fn sync_layout(&self, window: &Window) {
        let model = self.model.borrow();
        let config = layout_config(&model, &self.props);
        self.layout
            .borrow_mut()
            .update(&model, config, &self.metrics);
    }

    fn store_model(
        &mut self,
        next: TextModel,
        emit_changed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before_revision = self.model.borrow().text_revision();
        *self.model.borrow_mut() = next;
        self.sync_layout(window);
        cx.notify();
        let changed = self.model.borrow().text_revision() != before_revision;
        if changed {
            window.notify_text_input_changed(&self.focus_handle);
            if emit_changed {
                cx.emit(TextEvent::Changed);
            }
        }
        window.notify_text_selection_changed(&self.focus_handle);
    }

    fn edit_model(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(TextModel) -> TextModel,
    ) {
        let current = self.take_model();
        let before_revision = current.text_revision();
        let before_cursor = current.cursor();
        let before_selection = current.selection();
        let before_composition = current.composition_range();
        let next = edit(current);
        let changed = next.text_revision() != before_revision;
        let state_changed = changed
            || next.cursor() != before_cursor
            || next.selection() != before_selection
            || next.composition_range() != before_composition;
        *self.model.borrow_mut() = next;
        if !state_changed {
            return;
        }
        self.sync_layout(window);
        cx.notify();
        if changed {
            window.notify_text_input_changed(&self.focus_handle);
            cx.emit(TextEvent::Changed);
        }
        window.notify_text_selection_changed(&self.focus_handle);
    }

    fn blur_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.now_ms(cx);
        let composing = self.model.borrow().is_composing();
        if composing {
            self.edit_model(window, cx, |model| model.commit_composition(None, now));
        }
        cx.emit(TextEvent::FocusOut);
    }

    fn copy(&self, cx: &mut Context<Self>) {
        let model = self.model.borrow();
        if !model.can_copy() || model.selection().is_none() {
            return;
        }
        let text = model.selected_text();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        {
            let model = self.model.borrow();
            if !model.can_copy() || !model.can_edit() || model.selection().is_none() {
                return;
            }
            let text = model.selected_text();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        let now = self.now_ms(cx);
        self.edit_model(window, cx, |model| {
            model.delete_selection(EditKind::Cut, now)
        });
    }

    fn paste_from_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let now = self.now_ms(cx);
        self.edit_model(window, cx, |model| model.paste(&text, now));
    }

    pub(super) fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let shift = modifiers.shift;
        let alt = modifiers.alt;
        let primary = modifiers.secondary(cx);
        let key_modifiers = KeyModifiers {
            shift,
            alt,
            primary,
        };
        if key == "enter" {
            let composition_open = self.model.borrow().is_composing();
            if composition_open {
                let now = self.now_ms(cx);
                self.edit_model(window, cx, |model| model.commit_composition(None, now));
            }
            cx.emit(TextEvent::Key(TextKeyEvent {
                key: TextKey::Enter,
                shift,
                alt,
                primary,
                repeat: event.is_held,
                composition_open,
            }));
            cx.stop_propagation();
            return;
        }
        if key == "escape" && !modifiers.modified() {
            let composition_open = self.model.borrow().is_composing();
            if composition_open {
                self.edit_model(window, cx, TextModel::cancel_composition);
                cx.stop_propagation();
                return;
            }
            if handle_escape_key(&self.open_parts, event, window, cx) {
                cx.stop_propagation();
                return;
            }
            cx.emit(TextEvent::Key(TextKeyEvent {
                key: TextKey::Escape,
                shift,
                alt,
                primary,
                repeat: event.is_held,
                composition_open: false,
            }));
            cx.stop_propagation();
            return;
        }
        if key == "tab" {
            cx.emit(TextEvent::Key(TextKeyEvent {
                key: TextKey::Tab,
                shift,
                alt,
                primary,
                repeat: event.is_held,
                composition_open: self.model.borrow().is_composing(),
            }));
            return;
        }
        let platform = if cx.platform_info().is_mac() {
            Platform::MacOs
        } else {
            Platform::Other
        };
        let Some(command) = command_for_key(key, key_modifiers, platform) else {
            return;
        };
        let now = self.now_ms(cx);
        match command {
            MoveCommand::Copy => self.copy(cx),
            MoveCommand::Cut => self.cut(window, cx),
            MoveCommand::Paste => self.paste_from_clipboard(window, cx),
            other => {
                self.edit_model(window, cx, |model| model.apply_command(other, shift, now));
            }
        }
        cx.stop_propagation();
    }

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

    fn position_for_point(&self, point: Point<Pixels>) -> Option<Position> {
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
        if let Some(adjusted) = adjusted_range {
            *adjusted = Some(model.position_to_utf16(start)..model.position_to_utf16(end));
        }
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
        let Some(text) = item.text() else {
            return;
        };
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
        let origin = gpui::point(px(geometry.content_left + x), px(row.top));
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
        if self.model.borrow().hidden() {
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
