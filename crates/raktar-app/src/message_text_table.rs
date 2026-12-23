//! Table rendering for the message text view.

use gpui::prelude::*;
use gpui::{AnyElement, Context, Role, div, px, rgb};

use crate::message_text_parser::{Span, Table};
use crate::message_text_texts as texts;
use crate::message_text_view::{MessageTextView, RenderState, render_selectable_inline, take_id};
use crate::theme;

pub(crate) fn render_table(
    table: &Table,
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
    next_id: &mut usize,
) -> AnyElement {
    let rows = (!table.headers.is_empty())
        .then(|| render_table_row(&table.headers, block_id, 0, true, state, cx, next_id))
        .into_iter()
        .chain(table.rows.iter().enumerate().map(|(index, row)| {
            render_table_row(row, block_id, index + 1, false, state, cx, next_id)
        }))
        .collect::<Vec<_>>();
    let inner = div()
        .id(("message-text-table-inner", block_id))
        .role(Role::Table)
        .aria_label(texts::TABLE_ROLE_LABEL)
        .debug_selector(move || format!("message-text-table-inner-{block_id}"))
        .flex()
        .flex_col()
        .flex_none()
        .min_w(px(table_min_width(table)))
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

fn table_min_width(table: &Table) -> f32 {
    let mut max_chars = 0usize;
    for row in std::iter::once(&table.headers).chain(table.rows.iter()) {
        for cell in row {
            let chars: usize = cell.iter().map(|span| span.text.chars().count()).sum();
            max_chars = max_chars.max(chars);
        }
    }
    max_chars as f32 * theme::TABLE_CELL_CHAR_WIDTH + theme::TABLE_CELL_PADDING_X * 2.0
}

fn render_table_row(
    cells: &[Vec<Span>],
    table_id: usize,
    row_index: usize,
    header: bool,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
    next_id: &mut usize,
) -> AnyElement {
    let mut rendered = Vec::with_capacity(cells.len());
    for (cell_index, _spans) in cells.iter().enumerate() {
        let cell_id = take_id(next_id);
        let role = if header {
            Role::ColumnHeader
        } else {
            Role::Cell
        };
        let content = render_selectable_inline(cell_id, state, cx);
        rendered.push(
            div()
                .id(format!(
                    "message-text-table-cell-{table_id}-{row_index}-{cell_index}"
                ))
                .role(role)
                .flex_none()
                .whitespace_nowrap()
                .px(px(theme::TABLE_CELL_PADDING_X))
                .py(px(theme::TABLE_CELL_PADDING_Y))
                .border_1()
                .border_color(rgb(state.palette.border))
                .child(content)
                .into_any_element(),
        );
    }
    div()
        .id(format!("message-text-table-row-{table_id}-{row_index}"))
        .role(Role::Row)
        .flex()
        .children(rendered)
        .into_any_element()
}
