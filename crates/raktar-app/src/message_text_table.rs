//! Table rendering for the message text view.

use gpui::prelude::*;
use gpui::{AnyElement, Context, Font, Role, SharedString, TextRun, Window, div, px, rgb};

use crate::message_text_parser::Table;
use crate::message_text_prepared::{PreparedLeaf, PreparedText};
use crate::message_text_table_widths::column_widths;
use crate::message_text_texts as texts;
use crate::message_text_view::{
    MessageTextView, RenderState, leaf_highlights, render_selectable_inline,
};
use crate::theme::{self, Palette};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TableMeasureKey {
    generation: u64,
    scale_factor: u32,
    font: Font,
}

impl TableMeasureKey {
    fn new(generation: u64, window: &Window) -> Self {
        Self {
            generation,
            scale_factor: window.scale_factor().to_bits(),
            font: window.text_style().font(),
        }
    }
}

pub(crate) struct CachedTableWidths {
    key: TableMeasureKey,
    widths: Vec<f32>,
}

pub(crate) fn render_table(
    table: &Table,
    block_id: usize,
    state: &mut RenderState,
    cx: &mut Context<MessageTextView>,
    next_id: &mut usize,
    window: &mut Window,
) -> AnyElement {
    let (cell_ids, next_cell_id) = table_cell_ids(table, *next_id);
    *next_id = next_cell_id;
    let widths = table_widths(table, block_id, &cell_ids, state, window);
    let rows = render_table_rows(table, &cell_ids, &widths, block_id, state, cx);
    let total_width: f32 = widths.iter().sum();
    let inner = div()
        .id(("message-text-table-inner", block_id))
        .role(Role::Table)
        .aria_label(texts::TABLE_ROLE_LABEL)
        .debug_selector(move || format!("message-text-table-inner-{block_id}"))
        .flex()
        .flex_col()
        .flex_none()
        .min_w(px(total_width))
        .children(rows);
    let mut scroll = div()
        .id(("message-text-table-scroll", block_id))
        .debug_selector(move || format!("message-text-table-scroll-{block_id}"))
        .w_full()
        .overflow_x_scroll();
    if let Some(handle) = state.tables.get(&block_id) {
        scroll = scroll.track_scroll(handle);
    }
    scroll.child(inner).into_any_element()
}

fn table_widths(
    table: &Table,
    block_id: usize,
    cell_ids: &[Vec<usize>],
    state: &mut RenderState,
    window: &Window,
) -> Vec<f32> {
    let key = TableMeasureKey::new(state.model.generation(), window);
    let cached = state
        .table_columns
        .get(&block_id)
        .filter(|entry| entry.key == key)
        .map(|entry| entry.widths.clone());
    if let Some(widths) = cached {
        return widths;
    }
    let widths = measure_table(table, cell_ids, state.prepared, state.palette, window);
    state.table_columns.insert(
        block_id,
        CachedTableWidths {
            key,
            widths: widths.clone(),
        },
    );
    widths
}

fn table_cell_ids(table: &Table, first_cell_id: usize) -> (Vec<Vec<usize>>, usize) {
    let mut next = first_cell_id;
    let mut rows = Vec::new();
    if !table.headers.is_empty() {
        let ids = (0..table.headers.len())
            .map(|_| {
                let id = next;
                next = next.saturating_add(1);
                id
            })
            .collect();
        rows.push(ids);
    }
    for row in &table.rows {
        let ids = (0..row.len())
            .map(|_| {
                let id = next;
                next = next.saturating_add(1);
                id
            })
            .collect();
        rows.push(ids);
    }
    (rows, next)
}

fn measure_table(
    table: &Table,
    cell_ids: &[Vec<usize>],
    prepared: &PreparedText,
    palette: Palette,
    window: &Window,
) -> Vec<f32> {
    let mut measured = Vec::new();
    let mut offset = 0usize;
    if !table.headers.is_empty() {
        measured.push(measure_row(&cell_ids[offset], prepared, palette, window));
        offset += 1;
    }
    for _ in &table.rows {
        measured.push(measure_row(&cell_ids[offset], prepared, palette, window));
        offset += 1;
    }
    let extra = theme::TABLE_CELL_PADDING_X * 2.0 + theme::TABLE_CELL_BORDER_WIDTH * 2.0;
    column_widths(&measured, extra)
}

fn measure_row(
    ids: &[usize],
    prepared: &PreparedText,
    palette: Palette,
    window: &Window,
) -> Vec<f32> {
    ids.iter()
        .map(|id| {
            prepared
                .leaf(*id)
                .map(|leaf| measure_cell(leaf, palette, window))
                .unwrap_or(0.0)
        })
        .collect()
}

fn measure_cell(leaf: &PreparedLeaf, palette: Palette, window: &Window) -> f32 {
    if leaf.text.is_empty() {
        return 0.0;
    }
    let base = window.text_style();
    let runs: Vec<TextRun> = leaf_highlights(leaf, None, palette)
        .into_iter()
        .map(|(range, highlight)| base.clone().highlight(highlight).to_run(range.len()))
        .collect();
    match window.text_system().shape_text(
        SharedString::from(leaf.text.clone()),
        px(theme::TEXT_SIZE_BODY),
        &runs,
        None,
        None,
    ) {
        Ok(lines) => lines
            .iter()
            .map(|line| line.width().as_f32())
            .fold(0.0, f32::max),
        Err(_) => 0.0,
    }
}

fn render_table_rows(
    table: &Table,
    cell_ids: &[Vec<usize>],
    widths: &[f32],
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    let mut offset = 0usize;
    if !table.headers.is_empty() {
        rows.push(render_table_row(
            &cell_ids[offset],
            widths,
            block_id,
            0,
            true,
            state,
            cx,
        ));
        offset += 1;
    }
    for index in 0..table.rows.len() {
        rows.push(render_table_row(
            &cell_ids[offset + index],
            widths,
            block_id,
            index + 1,
            false,
            state,
            cx,
        ));
    }
    rows
}

fn render_table_row(
    ids: &[usize],
    widths: &[f32],
    table_id: usize,
    row_index: usize,
    header: bool,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let mut rendered = Vec::with_capacity(widths.len());
    for (cell_index, width) in widths.iter().enumerate() {
        let content = match ids.get(cell_index) {
            Some(id) => render_selectable_inline(*id, state, cx),
            None => div().into_any_element(),
        };
        let role = if header {
            Role::ColumnHeader
        } else {
            Role::Cell
        };
        let selector = format!("message-text-table-cell-{table_id}-{row_index}-{cell_index}");
        rendered.push(
            div()
                .id(selector.clone())
                .debug_selector(move || selector.clone())
                .role(role)
                .flex_none()
                .w(px(*width))
                .whitespace_nowrap()
                .px(px(theme::TABLE_CELL_PADDING_X))
                .py(px(theme::TABLE_CELL_PADDING_Y))
                .border_1()
                .border_color(rgb(state.palette.border))
                .child(content)
                .into_any_element(),
        );
    }
    let selector = format!("message-text-table-row-{table_id}-{row_index}");
    div()
        .id(selector.clone())
        .debug_selector(move || selector.clone())
        .role(Role::Row)
        .flex()
        .children(rendered)
        .into_any_element()
}
