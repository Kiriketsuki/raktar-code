//! Source normalization so table rows keep cells past the header count.

use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

const HEADER_PAD_CELL: &str = "  |";
const DELIMITER_PAD_CELL: &str = " --- |";
const CLOSING_PIPE_PREFIX: &str = " |";
const LINE_SPACE_CHARS: [char; 2] = [' ', '\t'];

struct TableSpan {
    range: Range<usize>,
    columns: usize,
    max_columns: usize,
}

struct RowSpan {
    range: Range<usize>,
    cell_count: usize,
    last_cell: Option<Range<usize>>,
}

struct TextEdit {
    range: Range<usize>,
    bound: Range<usize>,
    replacement: String,
}

/// Pad table headers and delimiter rows to the widest row in each parsed table.
pub fn pad_table_headers(input: &str, options: Options) -> String {
    let edits = collect_table_edits(input, options);
    if edits.is_empty() {
        return input.to_string();
    }
    apply_edits(input, &edits)
}

fn collect_table_edits(input: &str, options: Options) -> Vec<TextEdit> {
    let mut edits = Vec::new();
    let mut current: Option<TableSpan> = None;
    let mut row: Option<RowSpan> = None;
    let mut in_head = false;
    for (event, range) in Parser::new_ext(input, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Table(alignments)) => {
                current = Some(TableSpan {
                    range,
                    columns: alignments.len(),
                    max_columns: alignments.len(),
                });
                row = None;
                in_head = false;
            }
            Event::Start(Tag::TableHead) => in_head = true,
            Event::End(TagEnd::TableHead) => in_head = false,
            Event::Start(Tag::TableRow) if !in_head => {
                row = Some(RowSpan {
                    range,
                    cell_count: 0,
                    last_cell: None,
                });
            }
            Event::Start(Tag::TableCell) if !in_head => {
                record_table_cell(&mut row, range);
            }
            Event::End(TagEnd::TableRow) if !in_head => {
                if let (Some(table), Some(active_row)) = (current.as_mut(), row.take()) {
                    let cells = row_cell_count(input, table, &active_row);
                    table.max_columns = table.max_columns.max(cells);
                }
            }
            Event::End(TagEnd::Table) => {
                row = None;
                if let Some(table) = current.take()
                    && table.max_columns > table.columns
                    && let Some(pair) = table_padding_edits(input, &table)
                {
                    edits.extend(pair);
                }
            }
            _ => {}
        }
    }
    edits
}

fn record_table_cell(row: &mut Option<RowSpan>, range: Range<usize>) {
    let Some(active_row) = row.as_mut() else {
        return;
    };
    active_row.cell_count = active_row.cell_count.saturating_add(1);
    let inside_row = range.start >= active_row.range.start
        && range.end <= active_row.range.end
        && range.start <= range.end;
    if !inside_row {
        return;
    }
    let advances = match active_row.last_cell.as_ref() {
        Some(prev) => range.end >= prev.end,
        None => true,
    };
    if advances {
        active_row.last_cell = Some(range);
    }
}

fn row_cell_count(input: &str, table: &TableSpan, row: &RowSpan) -> usize {
    if row.cell_count < table.columns {
        return row.cell_count;
    }
    let Some((row_start, row_line_end, _)) =
        line_bounds_within(input, row.range.start, table.range.end)
    else {
        return row.cell_count;
    };
    let Some(last_cell) = row.last_cell.as_ref() else {
        return row.cell_count;
    };
    if last_cell.start < row_start || last_cell.end > row_line_end {
        return row.cell_count;
    }
    let cell_slice = input.get(last_cell.start..last_cell.end).unwrap_or("");
    let tail = input.get(last_cell.end..row_line_end).unwrap_or("");
    let extra = extra_cells_after_last_cell(tail, ends_with_unescaped_pipe(cell_slice));
    row.cell_count.saturating_add(extra)
}

fn extra_cells_after_last_cell(tail: &str, cell_ended_with_pipe: bool) -> usize {
    let after_close = if cell_ended_with_pipe {
        tail
    } else {
        let trimmed = tail.trim_start_matches(LINE_SPACE_CHARS);
        match trimmed.strip_prefix('|') {
            Some(rest) => rest,
            None => return 0,
        }
    };
    count_extra_cells(after_close)
}

fn count_extra_cells(after_close: &str) -> usize {
    let trimmed = after_close.trim_matches(LINE_SPACE_CHARS);
    if trimmed.is_empty() {
        return 0;
    }
    let body = if ends_with_unescaped_pipe(trimmed) {
        trimmed.strip_suffix('|').unwrap_or(trimmed)
    } else {
        trimmed
    };
    count_unescaped_pipes(body) + 1
}

fn table_padding_edits(input: &str, table: &TableSpan) -> Option<[TextEdit; 2]> {
    if table.range.start >= table.range.end || table.range.end > input.len() {
        return None;
    }
    let (header_start, header_end, next_line) =
        line_bounds_within(input, table.range.start, table.range.end)?;
    let delim_start = next_line?;
    if delim_start >= table.range.end {
        return None;
    }
    let (_, delim_end, _) = line_bounds_within(input, delim_start, table.range.end)?;
    let extra = table.max_columns.saturating_sub(table.columns);
    let header_edit = pad_line_edit(
        input,
        header_start,
        header_end,
        table.range.clone(),
        extra,
        HEADER_PAD_CELL,
    );
    let delim_edit = pad_line_edit(
        input,
        delim_start,
        delim_end,
        table.range.clone(),
        extra,
        DELIMITER_PAD_CELL,
    );
    if !edit_within_bound(&header_edit, input) || !edit_within_bound(&delim_edit, input) {
        return None;
    }
    Some([header_edit, delim_edit])
}

fn line_bounds_within(
    input: &str,
    start: usize,
    limit: usize,
) -> Option<(usize, usize, Option<usize>)> {
    if start > limit || limit > input.len() {
        return None;
    }
    let slice = input.get(start..limit)?;
    let bytes = slice.as_bytes();
    for (offset, &byte) in bytes.iter().enumerate() {
        if byte == b'\n' {
            let content_end = start + offset;
            let next_start = start + offset + 1;
            let next = (next_start <= limit).then_some(next_start);
            return Some((start, content_end, next));
        }
        if byte == b'\r' {
            let content_end = start + offset;
            let step = if bytes.get(offset + 1) == Some(&b'\n') {
                2
            } else {
                1
            };
            let next_start = start + offset + step;
            let next = (next_start <= limit).then_some(next_start);
            return Some((start, content_end, next));
        }
    }
    Some((start, limit, None))
}

fn pad_line_edit(
    input: &str,
    start: usize,
    content_end: usize,
    bound: Range<usize>,
    extra: usize,
    cell: &str,
) -> TextEdit {
    let line = input.get(start..content_end).unwrap_or("");
    let trimmed = line.trim_end_matches(LINE_SPACE_CHARS);
    let trimmed_end = start + trimmed.len();
    let needs_closing = !ends_with_unescaped_pipe(trimmed);
    let capacity = extra * cell.len()
        + if needs_closing {
            CLOSING_PIPE_PREFIX.len()
        } else {
            0
        };
    let mut replacement = String::with_capacity(capacity);
    if needs_closing {
        replacement.push_str(CLOSING_PIPE_PREFIX);
    }
    for _ in 0..extra {
        replacement.push_str(cell);
    }
    TextEdit {
        range: trimmed_end..content_end,
        bound,
        replacement,
    }
}

fn ends_with_unescaped_pipe(text: &str) -> bool {
    let Some(before) = text.strip_suffix('|') else {
        return false;
    };
    let slashes = before
        .bytes()
        .rev()
        .take_while(|byte| *byte == b'\\')
        .count();
    slashes % 2 == 0
}

fn count_unescaped_pipes(text: &str) -> usize {
    let mut count = 0usize;
    let mut escaped = false;
    for byte in text.bytes() {
        if escaped {
            escaped = false;
        } else if byte == b'\\' {
            escaped = true;
        } else if byte == b'|' {
            count += 1;
        }
    }
    count
}

fn edit_within_bound(edit: &TextEdit, input: &str) -> bool {
    edit.bound.start <= edit.bound.end
        && edit.bound.end <= input.len()
        && edit.range.start >= edit.bound.start
        && edit.range.end <= edit.bound.end
        && edit.range.start <= edit.range.end
        && input.is_char_boundary(edit.bound.start)
        && input.is_char_boundary(edit.bound.end)
        && input.is_char_boundary(edit.range.start)
        && input.is_char_boundary(edit.range.end)
}

fn apply_edits(input: &str, edits: &[TextEdit]) -> String {
    let extra_len: usize = edits.iter().map(|edit| edit.replacement.len()).sum();
    let mut output = String::with_capacity(input.len() + extra_len);
    let mut cursor = 0usize;
    for edit in edits {
        if !edit_within_bound(edit, input) || edit.range.start < cursor {
            continue;
        }
        if let Some(chunk) = input.get(cursor..edit.range.start) {
            output.push_str(chunk);
        }
        output.push_str(&edit.replacement);
        cursor = edit.range.end;
    }
    if let Some(tail) = input.get(cursor..) {
        output.push_str(tail);
    }
    output
}

#[cfg(test)]
#[path = "message_text_table_source_tests.rs"]
mod tests;
