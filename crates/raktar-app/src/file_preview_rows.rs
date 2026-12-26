//! Row rendering and pointer watcher elements for the file preview.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, DispatchPhase, Div, Font, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, SharedString, Stateful, Styled,
    StyledText, canvas, div, px, rgb, size,
};

use crate::a11y_label::as_accessible_label;
use crate::control_look::apply_selectable_text_cursor;
use crate::file_preview_geometry::{
    RenderedLineLayout, VisiblePreviewLayouts, build_line_highlights,
};
use crate::file_preview_model::{FilePreviewText, PreviewLine};
use crate::file_preview_selection::{FilePreviewSelection, PreviewPoint};
use crate::file_preview_view::{
    FILE_PREVIEW_LAST_LINE_ID, FILE_PREVIEW_LINE_HEIGHT, FILE_PREVIEW_LINE_NUMBER_ID,
    FILE_PREVIEW_LINE_TEXT_ID, FILE_PREVIEW_MARKED_LINE_ID, FilePreviewHandlers, PreviewPointPress,
};
use crate::theme::{Palette, TEXT_SIZE_BODY, Theme, selected_text_background};

const FILE_PREVIEW_LINE_NUMBER_WIDTH: f32 = 40.0;
const FILE_PREVIEW_GUTTER_GAP: f32 = 12.0;
const FILE_PREVIEW_EMPTY_SELECTION_WIDTH: f32 = 6.0;
const EMPTY_BYTE_OFFSET: usize = 0;
const ZERO_SIZE: f32 = 0.0;

pub(crate) fn preview_pointer_watcher(handlers: &FilePreviewHandlers) -> AnyElement {
    let clear_layouts = handlers.lists.visible_layouts().clone();
    let drag_move = handlers.on_drag_move.clone();
    let drag_end_move = handlers.on_drag_end.clone();
    let drag_end_up = handlers.on_drag_end.clone();
    canvas(
        move |_, _window, _cx| {
            clear_layouts.borrow_mut().clear_lines();
        },
        move |_, _, window, _cx| {
            let on_move = drag_move.clone();
            let on_move_end = drag_end_move.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                if event.pressed_button == Some(MouseButton::Left) {
                    on_move(event.position, window, cx);
                } else {
                    on_move_end(window, cx);
                }
            });
            let on_up_end = drag_end_up.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                    on_up_end(window, cx);
                }
            });
        },
    )
    .absolute()
    .size(px(ZERO_SIZE))
    .into_any_element()
}

pub(crate) struct RowRenderContext<'a> {
    pub(crate) theme: &'a Theme,
    pub(crate) code_font: Font,
    pub(crate) text: &'a FilePreviewText,
    pub(crate) wrap_on: bool,
    pub(crate) total_lines: usize,
    pub(crate) selection: FilePreviewSelection,
    pub(crate) visible: &'a Rc<RefCell<VisiblePreviewLayouts>>,
    pub(crate) on_line_down: &'a PreviewPointPress,
}

pub(crate) fn render_line_rows(
    ctx: &RowRenderContext<'_>,
    lines: &[PreviewLine],
) -> Vec<AnyElement> {
    lines
        .iter()
        .map(|line| render_line_row(ctx, line))
        .collect()
}

pub(crate) fn render_line_row(ctx: &RowRenderContext<'_>, line: &PreviewLine) -> AnyElement {
    let palette = ctx.theme.palette;
    let line_index = usize::try_from(line.number.saturating_sub(1)).unwrap_or(0);
    let line_selection = ctx.selection.line_range(line_index, ctx.text);
    let includes_break = ctx.selection.line_includes_break(line_index, ctx.text);
    let (text, highlights) = build_line_highlights(&line.tokens, line_selection, palette);
    let label = SharedString::from(text);
    let styled = StyledText::new(label.clone()).with_highlights(highlights);
    let text_element = build_line_text_element(
        ctx,
        line.number as usize,
        line_index,
        label,
        styled,
        includes_break,
    );
    let row_bg = if line.marked {
        palette.selection_background
    } else {
        palette.code_background
    };
    let row = div()
        .id(("file-preview-line", line.number as usize))
        .flex()
        .flex_row()
        .items_start()
        .min_h(px(FILE_PREVIEW_LINE_HEIGHT))
        .bg(rgb(row_bg))
        .font(ctx.code_font.clone())
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(palette.foreground))
        .child(render_line_number(line.number, palette))
        .child(text_element);
    let row = if ctx.wrap_on {
        row.w_full()
    } else {
        row.flex_none()
    };
    finish_row_selector(row, line.marked, line.number as usize == ctx.total_lines)
}

fn render_line_number(number: u32, palette: Palette) -> Stateful<Div> {
    div()
        .id(("file-preview-line-number", number as usize))
        .debug_selector(|| FILE_PREVIEW_LINE_NUMBER_ID.to_string())
        .w(px(FILE_PREVIEW_LINE_NUMBER_WIDTH))
        .flex_none()
        .flex()
        .justify_end()
        .pr(px(FILE_PREVIEW_GUTTER_GAP))
        .text_color(rgb(palette.muted_foreground))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(format!("{number}"))
}

fn finish_row_selector(row: Stateful<Div>, marked: bool, is_last: bool) -> AnyElement {
    if marked {
        row.debug_selector(|| FILE_PREVIEW_MARKED_LINE_ID.to_string())
            .into_any_element()
    } else if is_last {
        row.debug_selector(|| FILE_PREVIEW_LAST_LINE_ID.to_string())
            .into_any_element()
    } else {
        row.into_any_element()
    }
}

fn build_line_text_element(
    ctx: &RowRenderContext<'_>,
    line_id: usize,
    line_index: usize,
    label: SharedString,
    styled: StyledText,
    includes_break: bool,
) -> Stateful<Div> {
    let text_len = label.len();
    let down_layout = styled.layout().clone();
    let prepaint_layout = styled.layout().clone();
    let line_down = ctx.on_line_down.clone();
    let base = div()
        .id(("file-preview-line-text", line_id))
        .debug_selector(|| FILE_PREVIEW_LINE_TEXT_ID.to_string());
    let sized = if ctx.wrap_on {
        base.flex_1().min_w(px(ZERO_SIZE))
    } else {
        base.flex_none().whitespace_nowrap()
    };
    let interactive = apply_selectable_text_cursor(sized).on_mouse_down(
        MouseButton::Left,
        move |event: &MouseDownEvent, window, cx| {
            cx.stop_propagation();
            let byte = resolve_line_mouse_byte(&down_layout, event.position, text_len);
            let point = PreviewPoint::new(line_index, byte);
            line_down(point, event.click_count, event.modifiers.shift, window, cx);
        },
    );
    let inner = build_prepaint_text_container(
        ctx.wrap_on,
        ctx.visible.clone(),
        line_index,
        text_len,
        prepaint_layout,
    );
    attach_line_text_child(
        interactive,
        inner,
        label,
        styled,
        includes_break,
        ctx.theme.palette,
    )
}

fn resolve_line_mouse_byte(
    layout: &gpui::TextLayout,
    position: gpui::Point<gpui::Pixels>,
    text_len: usize,
) -> usize {
    if text_len == EMPTY_BYTE_OFFSET {
        return EMPTY_BYTE_OFFSET;
    }
    match layout.index_for_position(position) {
        Ok(index) | Err(index) => index,
    }
    .min(text_len)
}

fn build_prepaint_text_container(
    wrap_on: bool,
    visible: Rc<RefCell<VisiblePreviewLayouts>>,
    line_index: usize,
    text_len: usize,
    layout: gpui::TextLayout,
) -> Div {
    let inner = if wrap_on {
        div().w_full().min_w(px(ZERO_SIZE))
    } else {
        div().flex_none().whitespace_nowrap()
    };
    inner.on_children_prepainted(move |bounds, _window, _cx| {
        record_prepainted_line(&bounds, &visible, line_index, text_len, &layout);
    })
}

fn record_prepainted_line(
    bounds: &[Bounds<gpui::Pixels>],
    visible: &Rc<RefCell<VisiblePreviewLayouts>>,
    line_index: usize,
    text_len: usize,
    layout: &gpui::TextLayout,
) {
    let Some(&first) = bounds.first() else {
        return;
    };
    let height = first.size.height.max(px(FILE_PREVIEW_LINE_HEIGHT));
    let text_bounds = Bounds::new(first.origin, size(first.size.width, height));
    visible.borrow_mut().record_line(RenderedLineLayout {
        line_index,
        text_len,
        text_bounds,
        layout: layout.clone(),
    });
}

fn attach_line_text_child(
    element: Stateful<Div>,
    inner: Div,
    label: SharedString,
    styled: StyledText,
    includes_break: bool,
    palette: Palette,
) -> Stateful<Div> {
    let is_empty = label.is_empty();
    let element = if is_empty {
        element
    } else {
        as_accessible_label(element, label)
    };
    let content = if is_empty && includes_break {
        inner.child(
            div().flex().flex_row().child(styled).child(
                div()
                    .w(px(FILE_PREVIEW_EMPTY_SELECTION_WIDTH))
                    .h(px(FILE_PREVIEW_LINE_HEIGHT))
                    .bg(selected_text_background(palette)),
            ),
        )
    } else {
        inner.child(styled)
    };
    element.child(content)
}
