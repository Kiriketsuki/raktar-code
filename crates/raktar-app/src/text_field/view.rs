use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    App, Bounds, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Font, Hsla,
    KeyDownEvent, Pixels, ShapedLine, SharedString, Subscription, Window, WindowTextSystem, px,
};

use super::focus_state::{install_text_field_focus, set_composition_state};
use super::layout::{FieldLayout, LayoutConfig, TextMetrics, VisibleRow};
use super::model::{FieldMode, ShownRow, TextConfig, TextModel};
use super::mouse::key_event;
use super::moves::{MoveCommand, command_for_key};
use super::scroll_bar::{
    cancel_field_scroll_bar, notify_field_scroll_bar, register_focus_subscriptions,
    spawn_field_scroll_bar,
};
use super::text::Position;
use super::undo::EditKind;
use crate::composer_model::ScrollAction;
use crate::control_look::{
    clear_pending_focus_return, control_focus_handle, is_plain_tab_key, record_keyboard_focus_step,
};
use crate::open_parts_state::{OpenPartsState, handle_escape_key};
use crate::scroll_bar_view::ScrollBarView;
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
    Scroll { action: ScrollAction, is_held: bool },
    FocusIn,
    FocusOut,
}

#[derive(Clone)]
pub struct TextFieldProps {
    pub label: String,
    pub placeholder: Option<SharedString>,
    pub width: f32,
    pub max_height: f32,
    pub invalid: bool,
    pub composer_mode: bool,
    pub free_focus: Option<FocusHandle>,
}

impl TextFieldProps {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            placeholder: None,
            width: theme::TEXT_FIELD_DEFAULT_WIDTH,
            max_height: theme::TEXT_FIELD_MAX_HEIGHT,
            invalid: false,
            composer_mode: false,
            free_focus: None,
        }
    }

    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = Some(text.into());
        self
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

    pub fn composer_mode(mut self, enabled: bool) -> Self {
        self.composer_mode = enabled;
        self
    }

    pub fn free_focus(mut self, focus: FocusHandle) -> Self {
        self.free_focus = Some(focus);
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderStats {
    pub frames: usize,
    pub shaped_lines: usize,
    pub drawn_lines: usize,
    pub paint_failures: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaintMarks {
    pub caret: Option<Bounds<Pixels>>,
    pub selection: Option<Bounds<Pixels>>,
    pub selection_color: Option<Hsla>,
    pub composition: Option<Bounds<Pixels>>,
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
    pub text_left: f32,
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
    pub(super) scroll_bar: Option<Entity<ScrollBarView>>,
    pub(super) dragging: Rc<Cell<bool>>,
    pub(super) metrics: ViewMetrics,
    pub(super) shape_cache: Rc<RefCell<ShapeCache>>,
    pub(super) geometry: Rc<RefCell<FieldGeometry>>,
    pub(super) stats: Rc<RefCell<RenderStats>>,
    pub(super) marks: Rc<RefCell<PaintMarks>>,
    pub(super) scroll_remainder: f32,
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
        let focus_handle = control_focus_handle(cx);
        let metrics = ViewMetrics::new(Rc::clone(window.text_system()), theme::palette_for(cx));
        let config = layout_config(&model, &props);
        let mut layout = FieldLayout::new(config);
        layout.update(&model, config, &metrics);
        let start = cx.background_executor().now();
        let clock = Box::new(move |cx: &App| {
            let elapsed = cx.background_executor().now().duration_since(start);
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        });
        install_text_field_focus(cx);
        let (_focus_in, _focus_out) =
            register_focus_subscriptions(&focus_handle, !props.composer_mode, window, cx);
        let layout = Rc::new(RefCell::new(layout));
        let scroll_bar = spawn_field_scroll_bar(
            model.multiline(),
            props.composer_mode,
            Rc::clone(&layout),
            cx,
        );
        Self {
            model: Rc::new(RefCell::new(model)),
            layout,
            props,
            focus_handle,
            open_parts,
            scroll_bar,
            dragging: Rc::new(Cell::new(false)),
            metrics,
            shape_cache: Rc::new(RefCell::new(ShapeCache::default())),
            geometry: Rc::new(RefCell::new(FieldGeometry::default())),
            stats: Rc::new(RefCell::new(RenderStats::default())),
            marks: Rc::new(RefCell::new(PaintMarks::default())),
            scroll_remainder: 0.0,
            clock,
            _focus_in,
            _focus_out,
        }
    }

    pub fn is_scroll_bar_dragging(&self, cx: &App) -> bool {
        self.scroll_bar
            .as_ref()
            .is_some_and(|bar| bar.read(cx).is_dragging())
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn value(&self) -> String {
        self.model.borrow().value()
    }

    pub fn value_equals(&self, other: &str) -> bool {
        self.model.borrow().value_equals(other)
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

    pub fn invalid(&self) -> bool {
        self.props.invalid
    }

    pub fn label(&self) -> &str {
        self.props.label.as_str()
    }

    pub fn set_label(&mut self, label: String, cx: &mut Context<Self>) {
        if self.props.label != label {
            self.props.label = label;
            cx.notify();
        }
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

    pub fn height(&self) -> f32 {
        let layout = self.layout.borrow();
        field_height(&layout)
    }

    pub fn width(&self) -> f32 {
        self.props.width
    }

    pub fn visible_rows(&self) -> Vec<VisibleRow> {
        let model = self.model.borrow();
        self.layout.borrow().visible_rows(&model)
    }

    fn rows_around_cursor(&self) -> Vec<ShownRow> {
        let model = self.model.borrow();
        let cursor = model.snap_position(model.cursor());
        self.layout.borrow().rows_around(&model, cursor, 1)
    }

    pub fn cursor_visible(&self) -> bool {
        let model = self.model.borrow();
        self.layout.borrow().is_cursor_visible(&model)
    }

    pub fn render_stats(&self) -> RenderStats {
        *self.stats.borrow()
    }

    pub fn paint_marks(&self) -> PaintMarks {
        *self.marks.borrow()
    }

    pub fn reset_render_stats(&self) {
        *self.stats.borrow_mut() = RenderStats::default();
    }

    /// Sets a new value for a clean start.
    ///
    /// The cursor moves to the end and the undo history clears.
    pub fn set_value(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        cancel_field_scroll_bar(&self.scroll_bar, cx);
        let now = self.now_ms(cx);
        let current = self.take_model();
        let next = current.set_value(text, now);
        self.store_model(next, false, window, cx);
    }

    /// Sets a new value and selects all of it for inline rename (spec 09 B20, 11 B2).
    pub fn set_value_selected(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        cancel_field_scroll_bar(&self.scroll_bar, cx);
        let now = self.now_ms(cx);
        let current = self.take_model();
        let next = current.set_value(text, now).select_all();
        self.store_model(next, false, window, cx);
    }

    /// Set a new value with a fresh undo history and no window notification.
    pub fn set_value_quiet(&mut self, text: &str, cx: &mut Context<Self>) {
        cancel_field_scroll_bar(&self.scroll_bar, cx);
        let now = self.now_ms(cx);
        let current = self.take_model();
        let next = current.set_value(text, now);
        *self.model.borrow_mut() = next;
        set_composition_state(cx, &self.focus_handle, false);
        self.scroll_remainder = 0.0;
        self.layout.borrow_mut().follow_cursor();
        self.sync_and_notify(cx);
    }

    /// Set a new value at its start with a fresh undo history and no window notification.
    pub fn set_value_quiet_at_start(&mut self, text: &str, cx: &mut Context<Self>) {
        cancel_field_scroll_bar(&self.scroll_bar, cx);
        let now = self.now_ms(cx);
        let current = self.take_model();
        let next = current.set_value_at_start(text, now);
        *self.model.borrow_mut() = next;
        set_composition_state(cx, &self.focus_handle, false);
        self.scroll_remainder = 0.0;
        self.layout.borrow_mut().follow_cursor();
        self.sync_and_notify(cx);
    }

    /// Restores a value that comes back.
    ///
    /// The cursor moves to the end and the undo history keeps one new step.
    pub fn restore_value(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        cancel_field_scroll_bar(&self.scroll_bar, cx);
        let now = self.now_ms(cx);
        let current = self.take_model();
        let next = current.restore_value(text, now);
        self.store_model(next, false, window, cx);
    }

    pub fn restore_value_quiet(&mut self, text: &str, cx: &mut Context<Self>) {
        cancel_field_scroll_bar(&self.scroll_bar, cx);
        let now = self.now_ms(cx);
        let current = self.take_model();
        let next = current.restore_value(text, now);
        *self.model.borrow_mut() = next;
        set_composition_state(cx, &self.focus_handle, false);
        self.scroll_remainder = 0.0;
        self.layout.borrow_mut().follow_cursor();
        self.sync_and_notify(cx);
    }

    pub fn insert_line_break(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.model.borrow().multiline() {
            return;
        }
        let now = self.now_ms(cx);
        self.edit_model(window, cx, |model| model.insert_line_break(now));
    }

    pub fn set_width(&mut self, width: f32, _window: &mut Window, cx: &mut Context<Self>) {
        self.props.width = width;
        self.sync_and_notify(cx);
    }

    pub fn set_width_quiet(&mut self, width: f32, cx: &mut Context<Self>) {
        self.props.width = width;
        self.sync_and_notify(cx);
    }

    pub fn set_max_height(
        &mut self,
        max_height: f32,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.props.max_height = max_height;
        self.sync_and_notify(cx);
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

    pub fn set_hidden(&mut self, hidden: bool, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.take_model();
        let next = current.with_hidden(hidden);
        self.store_model(next, false, window, cx);
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
    }

    pub(super) fn now_ms(&self, cx: &App) -> u64 {
        (self.clock)(cx)
    }

    pub(super) fn take_model(&self) -> TextModel {
        std::mem::replace(
            &mut *self.model.borrow_mut(),
            TextModel::new(TextConfig::single_line()),
        )
    }

    pub(super) fn sync_layout(&self) {
        let model = self.model.borrow();
        let config = layout_config(&model, &self.props);
        self.layout
            .borrow_mut()
            .update(&model, config, &self.metrics);
    }

    fn sync_and_notify(&self, cx: &mut Context<Self>) {
        self.sync_layout();
        notify_field_scroll_bar(&self.scroll_bar, cx);
        cx.notify();
    }

    fn store_model(
        &mut self,
        next: TextModel,
        emit_changed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before_revision = self.model.borrow().text_revision();
        let composing = next.is_composing();
        *self.model.borrow_mut() = next;
        set_composition_state(cx, &self.focus_handle, composing);
        self.scroll_remainder = 0.0;
        self.layout.borrow_mut().follow_cursor();
        self.sync_and_notify(cx);
        let changed = self.model.borrow().text_revision() != before_revision;
        if changed {
            window.notify_text_input_changed(&self.focus_handle);
            if emit_changed {
                cx.emit(TextEvent::Changed);
            }
        }
        window.notify_text_selection_changed(&self.focus_handle);
    }

    pub(super) fn edit_model(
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
        let composing = next.is_composing();
        let changed = next.text_revision() != before_revision;
        let state_changed = changed
            || next.cursor() != before_cursor
            || next.selection() != before_selection
            || next.composition_range() != before_composition;
        *self.model.borrow_mut() = next;
        set_composition_state(cx, &self.focus_handle, composing);
        if !state_changed {
            return;
        }
        self.scroll_remainder = 0.0;
        self.layout.borrow_mut().follow_cursor();
        self.sync_and_notify(cx);
        if changed {
            clear_pending_focus_return(window, cx);
            window.notify_text_input_changed(&self.focus_handle);
            cx.emit(TextEvent::Changed);
        }
        window.notify_text_selection_changed(&self.focus_handle);
    }

    pub(super) fn blur_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let key_modifiers = super::composer::composer_modifiers(modifiers);
        let platform = crate::shortcuts::Platform::current();
        let primary = crate::composer_model::primary_down(key_modifiers, platform);
        if self.props.composer_mode && self.composer_scroll_key(key, modifiers, event.is_held, cx) {
            cx.stop_propagation();
            return;
        }
        if key == "enter" {
            self.on_enter(event, primary, window, cx);
            return;
        }
        if key == "escape" && !modifiers.modified() {
            self.on_escape(event, primary, window, cx);
            return;
        }
        if is_plain_tab_key(event) {
            self.handle_tab_key(event, primary, shift, window, cx);
            cx.stop_propagation();
            return;
        }
        let Some(command) = command_for_key(key, key_modifiers, platform) else {
            return;
        };
        self.on_command(command, shift, window, cx);
        cx.stop_propagation();
    }

    fn handle_tab_key(
        &mut self,
        event: &KeyDownEvent,
        primary: bool,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composition_open = self.model.borrow().is_composing();
        let repeat = crate::x11_held_key::key_event_is_held(event, window, cx);
        cx.emit(TextEvent::Key(key_event(
            TextKey::Tab,
            event,
            primary,
            repeat,
            composition_open,
        )));
        if composition_open {
            return;
        }
        if shift {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        record_keyboard_focus_step(window, cx);
    }

    fn on_enter(
        &mut self,
        event: &KeyDownEvent,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composition_open = self.model.borrow().is_composing();
        if self.props.composer_mode {
            self.on_composer_enter(event, primary, window, cx);
            cx.stop_propagation();
            return;
        }
        if composition_open {
            let now = self.now_ms(cx);
            self.edit_model(window, cx, |model| model.commit_composition(None, now));
        }
        let repeat = crate::x11_held_key::key_event_is_held(event, window, cx);
        cx.emit(TextEvent::Key(key_event(
            TextKey::Enter,
            event,
            primary,
            repeat,
            composition_open,
        )));
        cx.stop_propagation();
    }

    fn on_escape(
        &mut self,
        event: &KeyDownEvent,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.model.borrow().is_composing() {
            self.edit_model(window, cx, TextModel::cancel_composition);
            cx.stop_propagation();
            return;
        }
        if handle_escape_key(&self.open_parts, event, window, cx) {
            cx.stop_propagation();
            return;
        }
        let repeat = crate::x11_held_key::key_event_is_held(event, window, cx);
        cx.emit(TextEvent::Key(key_event(
            TextKey::Escape,
            event,
            primary,
            repeat,
            false,
        )));
        if !self.props.composer_mode {
            cx.stop_propagation();
        }
    }

    fn on_command(
        &mut self,
        command: MoveCommand,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.now_ms(cx);
        match command {
            MoveCommand::Copy => self.copy(cx),
            MoveCommand::Cut => self.cut(window, cx),
            MoveCommand::Paste => self.paste_from_clipboard(window, cx),
            other => {
                let rows = match other {
                    MoveCommand::Up | MoveCommand::Down | MoveCommand::Home | MoveCommand::End => {
                        Some(self.rows_around_cursor())
                    }
                    _ => None,
                };
                self.edit_model(window, cx, |model| {
                    model.apply_command_with_rows(other, shift, now, rows.as_deref())
                });
            }
        }
    }
}
