use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Canvas, Context, DispatchPhase, Div, ElementInputHandler, Entity, FocusHandle,
    Font, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Render, Role, ScrollEvent, SharedString, Stateful, TextRun, WeakEntity, Window,
    WindowTextSystem, canvas, div, px, rgb,
};

use super::layout::{FieldLayout, VisibleRow};
use super::model::{FieldMode, TextModel};
use super::paint::{
    accessibility_description, paint_row_decorations, paint_row_selection, paint_row_text,
};
use super::text::Position;
use super::view::{
    CachedShape, FieldGeometry, GeometryRow, PaintMarks, RenderStats, ShapeCache, TextFieldView,
    field_height,
};
use crate::control_look::{ControlLook, apply_control_look, window_focus_origin};
use crate::control_look_rule::FocusOrigin;
use crate::scroll_bar_view::{
    MULTI_LINE_TEXT_FIELD_KEY_CONTEXT, SINGLE_LINE_TEXT_FIELD_KEY_CONTEXT,
};
use crate::theme;

const FIELD_DEBUG_SELECTOR: &str = "text-field";
const FIELD_PLACEHOLDER_SELECTOR: &str = "text-field-placeholder";

struct FieldLook {
    palette: theme::Palette,
    origin: FocusOrigin,
    enabled: bool,
}

impl Render for TextFieldView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.focus_handle.is_focused(window) {
            super::focus_state::set_text_field_focus(cx, self.focus_handle.clone());
        }
        self.sync_layout();
        let palette = theme::palette_for(cx);
        let origin = window_focus_origin(window, cx);
        let total_height = {
            let layout = self.layout.borrow();
            field_height(&layout)
        };
        let (role, description, value, enabled, placeholder) = {
            let model = self.model.borrow();
            (
                field_role(&model),
                accessibility_description(&model, &self.props),
                accessibility_value(&model, window),
                model.mode() != FieldMode::Disabled,
                placeholder_text(&model, self.props.placeholder.as_ref()),
            )
        };
        let mut stats = self.stats.borrow_mut();
        stats.frames = stats.frames.saturating_add(1);
        drop(stats);
        *self.marks.borrow_mut() = PaintMarks::default();
        let shared = PaintShared::new(self, cx, palette);
        let look = FieldLook {
            palette,
            origin,
            enabled,
        };
        field_element(
            self,
            cx,
            shared,
            total_height,
            role,
            description,
            value,
            placeholder,
            look,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn field_element(
    view: &TextFieldView,
    cx: &mut Context<TextFieldView>,
    shared: PaintShared,
    total_height: f32,
    role: Role,
    description: Option<String>,
    value: Option<String>,
    placeholder: Option<SharedString>,
    look: FieldLook,
) -> Stateful<Div> {
    let selector = format!("text-field-{:x}", cx.entity_id().as_u64());
    let mut element = div()
        .id(selector)
        .role(role)
        .aria_label(view.props.label.clone())
        .key_context(field_key_context(role))
        .debug_selector(|| FIELD_DEBUG_SELECTOR.to_string());
    let disabled_reason = (!look.enabled).then(|| description.clone()).flatten();
    if let Some(description) = description {
        element = element.aria_description(description);
    }
    if let Some(value) = value {
        element = element.aria_value(value);
    }
    let element = attach_field_events(element, cx);
    style_field(
        element,
        view,
        shared,
        total_height,
        disabled_reason,
        placeholder,
        look,
    )
}

fn attach_field_events(element: Stateful<Div>, cx: &mut Context<TextFieldView>) -> Stateful<Div> {
    element
        .on_key_down(
            cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.on_key_down(event, window, cx)
            }),
        )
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
        .on_scroll(
            cx.listener(|this, event: &ScrollEvent, window, cx| this.on_scroll(event, window, cx)),
        )
}

fn style_field(
    element: Stateful<Div>,
    view: &TextFieldView,
    shared: PaintShared,
    total_height: f32,
    disabled_reason: Option<String>,
    placeholder: Option<SharedString>,
    look: FieldLook,
) -> Stateful<Div> {
    let scroll_overlay = view.scroll_bar.clone().map(|bar| {
        div()
            .absolute()
            .right_0()
            .top(px(theme::TEXT_FIELD_PADDING_Y))
            .bottom(px(theme::TEXT_FIELD_PADDING_Y))
            .w(px(theme::SCROLL_BAR_HIT_WIDTH))
            .child(bar)
    });
    let placeholder_child = placeholder.map(|text| placeholder_element(text, look.palette));
    let styled = element
        .relative()
        .w(px(view.props.width))
        .h(px(total_height))
        .bg(rgb(look.palette.panel))
        .border_1()
        .border_color(if view.props.invalid {
            rgb(look.palette.danger)
        } else {
            rgb(look.palette.border)
        })
        .overflow_hidden()
        .children(placeholder_child)
        .child(field_canvas(shared))
        .children(scroll_overlay);
    apply_control_look(
        styled,
        Some(&view.focus_handle),
        ControlLook::text_field(
            look.palette,
            look.origin,
            look.enabled,
            view.props.composer_mode,
        )
        .with_disabled_reason(disabled_reason),
    )
}

fn placeholder_text(model: &TextModel, placeholder: Option<&SharedString>) -> Option<SharedString> {
    let text = placeholder?;
    let empty_single_line = model.line_count() == 1 && model.is_empty();
    if empty_single_line && model.composition_range().is_none() {
        Some(text.clone())
    } else {
        None
    }
}

fn placeholder_element(text: SharedString, palette: theme::Palette) -> Div {
    div()
        .debug_selector(|| FIELD_PLACEHOLDER_SELECTOR.to_string())
        .absolute()
        .left(px(theme::TEXT_FIELD_PADDING_X))
        .top(px(theme::TEXT_FIELD_PADDING_Y))
        .text_size(px(theme::TEXT_SIZE_BODY))
        .text_color(rgb(palette.muted_foreground))
        .child(text)
}

fn field_canvas(shared: PaintShared) -> Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| shared.paint(bounds, window, cx),
    )
    .size_full()
}

fn field_role(model: &TextModel) -> Role {
    if model.multiline() {
        Role::MultilineTextInput
    } else {
        Role::TextInput
    }
}

fn field_key_context(role: Role) -> &'static str {
    match role {
        Role::MultilineTextInput => MULTI_LINE_TEXT_FIELD_KEY_CONTEXT,
        _ => SINGLE_LINE_TEXT_FIELD_KEY_CONTEXT,
    }
}

fn accessibility_value(model: &TextModel, window: &Window) -> Option<String> {
    if window.is_a11y_active() && !model.hidden() {
        Some(model.value())
    } else {
        None
    }
}

pub(super) struct PaintShared {
    model: Rc<RefCell<TextModel>>,
    layout: Rc<RefCell<FieldLayout>>,
    shape_cache: Rc<RefCell<ShapeCache>>,
    geometry: Rc<RefCell<FieldGeometry>>,
    stats: Rc<RefCell<RenderStats>>,
    marks: Rc<RefCell<PaintMarks>>,
    focus_handle: FocusHandle,
    free_focus: Option<FocusHandle>,
    entity: Entity<TextFieldView>,
    weak: WeakEntity<TextFieldView>,
    dragging: Rc<Cell<bool>>,
    text_system: Rc<WindowTextSystem>,
    font: Font,
    font_size: Pixels,
    color_key: u32,
    text_color: Hsla,
    selection_color: Hsla,
    pub(super) mark_color: Hsla,
    pub(super) caret_color: Hsla,
}

impl PaintShared {
    fn new(view: &TextFieldView, cx: &Context<TextFieldView>, palette: theme::Palette) -> Self {
        Self {
            model: Rc::clone(&view.model),
            layout: Rc::clone(&view.layout),
            shape_cache: Rc::clone(&view.shape_cache),
            geometry: Rc::clone(&view.geometry),
            stats: Rc::clone(&view.stats),
            marks: Rc::clone(&view.marks),
            focus_handle: view.focus_handle.clone(),
            free_focus: view.props.free_focus.clone(),
            entity: cx.entity(),
            weak: cx.entity().downgrade(),
            dragging: Rc::clone(&view.dragging),
            text_system: Rc::clone(&view.metrics.text_system),
            font: view.metrics.font.clone(),
            font_size: view.metrics.font_size,
            color_key: palette.foreground,
            text_color: Hsla::from(rgb(palette.foreground)),
            selection_color: Hsla::from(rgb(palette.accent))
                .opacity(theme::TEXT_FIELD_SELECTION_OPACITY),
            mark_color: Hsla::from(rgb(palette.accent)),
            caret_color: Hsla::from(rgb(palette.foreground)),
        }
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        if let Some(free_focus) = self.free_focus.as_ref() {
            window.handle_input(
                free_focus,
                ElementInputHandler::new(bounds, self.entity.clone()),
                cx,
            );
        }
        window.handle_input(
            &self.focus_handle,
            ElementInputHandler::new(bounds, self.entity.clone()),
            cx,
        );
        self.install_mouse(window);
        self.paint_content(bounds, window, cx);
    }

    fn install_mouse(&self, window: &mut Window) {
        let drag_weak = self.weak.clone();
        let drag_flag = Rc::clone(&self.dragging);
        let drag_focus = self.focus_handle.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble
                || event.pressed_button != Some(MouseButton::Left)
                || !drag_flag.get()
            {
                return;
            }
            let position = event.position;
            let updated = drag_weak.update(cx, |view, cx| view.drag_to(position, cx));
            if updated.is_ok() {
                window.notify_text_selection_changed(&drag_focus);
            }
        });
        let up_flag = Rc::clone(&self.dragging);
        window.on_mouse_event(move |_event: &MouseUpEvent, phase, _window, _cx| {
            if phase == DispatchPhase::Bubble && up_flag.get() {
                up_flag.set(false);
            }
        });
    }

    fn paint_content(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let model = self.model.borrow();
        let layout = self.layout.borrow();
        let config = layout.config();
        let scroll_x = if config.multiline {
            0.0
        } else {
            layout.scroll_x()
        };
        let content_left = bounds.left().as_f32() + theme::TEXT_FIELD_PADDING_X;
        let frame = PaintFrame {
            text_left: content_left - scroll_x,
            viewport_left: content_left,
            viewport_right: content_left + config.width,
            content_top: bounds.top().as_f32() + theme::TEXT_FIELD_PADDING_Y,
            line_height: config.line_height,
            caret_width: config.caret_width,
        };
        let rows = layout.visible_rows(&model);
        let row_state = RowState {
            selection: model.selection(),
            composition: model.composition_range(),
            cursor: model.snap_position(model.cursor()),
            focused: self.focus_handle.is_focused(window),
        };
        let mut cache = self.shape_cache.borrow_mut();
        let mut stats = self.stats.borrow_mut();
        cache.clear_if_large();
        let geometry_rows = self.paint_rows(
            &model, &layout, &rows, &frame, &row_state, &mut cache, &mut stats, window, cx,
        );
        *self.geometry.borrow_mut() = FieldGeometry {
            text_left: frame.text_left,
            rows: geometry_rows,
        };
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_rows(
        &self,
        model: &TextModel,
        layout: &FieldLayout,
        rows: &[VisibleRow],
        frame: &PaintFrame,
        state: &RowState,
        cache: &mut ShapeCache,
        stats: &mut RenderStats,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<GeometryRow> {
        let mut geometry_rows = Vec::with_capacity(rows.len());
        for (row_index, row) in rows.iter().enumerate() {
            if let Some(geometry) = self.paint_row(
                model, layout, row, row_index, frame, state, cache, stats, window, cx,
            ) {
                geometry_rows.push(geometry);
            }
        }
        geometry_rows
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_row(
        &self,
        model: &TextModel,
        layout: &FieldLayout,
        row: &VisibleRow,
        row_index: usize,
        frame: &PaintFrame,
        state: &RowState,
        cache: &mut ShapeCache,
        stats: &mut RenderStats,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<GeometryRow> {
        let entry = layout.entry(row.line)?;
        let display = Arc::clone(&entry.display);
        let line_id = model.line_id_at(row.line);
        let revision = model.line_revision_at(row.line);
        self.ensure_shaped(cache, &display, line_id, revision, stats);
        let shaped = &cache.shapes.get(&line_id)?.shaped;
        let row_top = frame.content_top + row_index as f32 * frame.line_height;
        let row_start_x = shaped.x_for_index(row.display_start).as_f32();
        self.paint_row_content(
            model,
            row,
            shaped,
            row_start_x,
            row_top,
            frame,
            state,
            stats,
            window,
            cx,
        );
        Some(GeometryRow {
            line: row.line,
            line_id,
            display_start: row.display_start,
            display_end: row.display_end,
            top: row_top,
            bottom: row_top + frame.line_height,
            row_start_x,
        })
    }

    fn ensure_shaped(
        &self,
        cache: &mut ShapeCache,
        display: &Arc<str>,
        line_id: u64,
        revision: u64,
        stats: &mut RenderStats,
    ) {
        let needs_shape = cache
            .shapes
            .get(&line_id)
            .is_none_or(|cached| cached.revision != revision || cached.color_key != self.color_key);
        if !needs_shape {
            return;
        }
        let shared = SharedString::new(display.as_ref());
        let runs = [TextRun {
            len: shared.len(),
            font: self.font.clone(),
            color: self.text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        }];
        let shaped = self
            .text_system
            .shape_line(shared, self.font_size, &runs, None);
        cache.shapes.insert(
            line_id,
            CachedShape {
                revision,
                color_key: self.color_key,
                shaped,
            },
        );
        stats.shaped_lines = stats.shaped_lines.saturating_add(1);
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_row_content(
        &self,
        model: &TextModel,
        row: &VisibleRow,
        shaped: &gpui::ShapedLine,
        row_start_x: f32,
        row_top: f32,
        frame: &PaintFrame,
        state: &RowState,
        stats: &mut RenderStats,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut marks = self.marks.borrow_mut();
        paint_row_selection(
            window,
            model,
            row,
            shaped,
            row_start_x,
            frame,
            row_top,
            state.selection,
            self.selection_color,
            &mut marks,
        );
        paint_row_text(
            window,
            cx,
            shaped,
            row,
            frame.text_left,
            row_top,
            frame.line_height,
            stats,
        );
        paint_row_decorations(
            window,
            model,
            row,
            shaped,
            row_start_x,
            frame,
            row_top,
            state,
            self,
            &mut marks,
        );
    }
}

pub(super) struct PaintFrame {
    pub(super) text_left: f32,
    pub(super) viewport_left: f32,
    pub(super) viewport_right: f32,
    pub(super) content_top: f32,
    pub(super) line_height: f32,
    pub(super) caret_width: f32,
}

pub(super) struct RowState {
    pub(super) selection: Option<(Position, Position)>,
    pub(super) composition: Option<(Position, Position)>,
    pub(super) cursor: Position,
    pub(super) focused: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_field::model::TextConfig;

    #[test]
    fn placeholder_text_avoids_copying_and_checks_empty_single_line_without_composition() {
        let label = SharedString::from("Search settings");
        let empty = TextModel::new(TextConfig::single_line());
        assert_eq!(placeholder_text(&empty, None), None);
        assert_eq!(placeholder_text(&empty, Some(&label)), Some(label.clone()));

        let typed = empty.set_value("clock", 0);
        assert_eq!(placeholder_text(&typed, Some(&label)), None);

        let multiline_blank = TextModel::new(TextConfig::multi_line()).set_value("\n", 0);
        assert_eq!(placeholder_text(&multiline_blank, Some(&label)), None);

        let composing = TextModel::new(TextConfig::single_line()).compose_text("a", 0);
        assert_eq!(placeholder_text(&composing, Some(&label)), None);

        let hidden_secret = TextModel::new(TextConfig::single_line())
            .with_hidden(true)
            .set_value("secret-token", 0);
        assert_eq!(placeholder_text(&hidden_secret, None), None);
        assert_eq!(placeholder_text(&hidden_secret, Some(&label)), None);

        let hidden_empty = TextModel::new(TextConfig::single_line()).with_hidden(true);
        assert_eq!(placeholder_text(&hidden_empty, None), None);
        assert_eq!(placeholder_text(&hidden_empty, Some(&label)), Some(label));
    }
}
