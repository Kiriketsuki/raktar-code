//! Source normalization so table rows keep cells past the header count.

use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

const HEADER_PAD_CELL: &str = "  |";
const DELIMITER_PAD_CELL: &str = " --- |";
const CLOSING_PIPE_PREFIX: &str = " |";
const PROBE_DELIMITER_CELL: &str = "-|";
const MAX_FALLBACK_PROBES: usize = 32;

struct TableSpan {
    start: usize,
    columns: usize,
    max_columns: usize,
}

struct TextEdit {
    range: Range<usize>,
    replacement: String,
}

/// Pad table headers and delimiter rows to the widest row in each parsed table.
pub fn pad_table_headers(input: &str) -> String {
    let edits = collect_table_edits(input);
    if edits.is_empty() {
        return input.to_string();
    }
    apply_edits(input, &edits)
}

fn parser_options() -> Options {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options
}

fn collect_table_edits(input: &str) -> Vec<TextEdit> {
    let options = parser_options();
    let mut edits = Vec::new();
    let mut current: Option<TableSpan> = None;
    let mut in_head = false;
    for (event, range) in Parser::new_ext(input, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Table(alignments)) => {
                current = Some(TableSpan {
                    start: range.start,
                    columns: alignments.len(),
                    max_columns: alignments.len(),
                });
                in_head = false;
            }
            Event::Start(Tag::TableHead) => in_head = true,
            Event::End(TagEnd::TableHead) => in_head = false,
            Event::Start(Tag::TableRow) if !in_head => {
                if let Some(table) = current.as_mut() {
                    let row_line = line_from(input, range.start);
                    let cells = row_cell_count(row_line, table.columns, options);
                    table.max_columns = table.max_columns.max(cells);
                }
            }
            Event::End(TagEnd::Table) => {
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

fn table_padding_edits(input: &str, table: &TableSpan) -> Option<[TextEdit; 2]> {
    let (header_start, header_end, next_line) = line_bounds(input, table.start)?;
    let delim_start = next_line?;
    let (_, delim_end, _) = line_bounds(input, delim_start)?;
    let extra = table.max_columns.saturating_sub(table.columns);
    let header_edit = pad_line_edit(input, header_start, header_end, extra, HEADER_PAD_CELL);
    let delim_edit = pad_line_edit(input, delim_start, delim_end, extra, DELIMITER_PAD_CELL);
    Some([header_edit, delim_edit])
}

fn line_bounds(input: &str, start: usize) -> Option<(usize, usize, Option<usize>)> {
    let tail = input.get(start..)?;
    if let Some(rel_lf) = tail.find('\n') {
        let lf = start + rel_lf;
        let has_cr = rel_lf > 0 && tail.as_bytes().get(rel_lf - 1) == Some(&b'\r');
        let content_end = if has_cr { lf - 1 } else { lf };
        Some((start, content_end, Some(lf + 1)))
    } else {
        Some((start, input.len(), None))
    }
}

fn line_from(input: &str, start: usize) -> &str {
    match line_bounds(input, start) {
        Some((_, content_end, _)) => input.get(start..content_end).unwrap_or(""),
        None => "",
    }
}

fn pad_line_edit(
    input: &str,
    start: usize,
    content_end: usize,
    extra: usize,
    cell: &str,
) -> TextEdit {
    let line = input.get(start..content_end).unwrap_or("");
    let trimmed = line.trim_end();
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

fn row_cell_count(row_line: &str, header_columns: usize, options: Options) -> usize {
    let trimmed = row_line.trim();
    let pipes = trimmed.bytes().filter(|byte| *byte == b'|').count();
    if pipes + 1 <= header_columns {
        return header_columns;
    }
    let upper = count_unescaped_cells(trimmed);
    if upper <= header_columns {
        return header_columns;
    }
    // Verify the cell count with the parser so escapes and code spans match it.
    if row_matches_columns(trimmed, upper, options) {
        return upper;
    }
    let alternatives = [
        count_cells_outside_code_spans(trimmed),
        count_cells_prev_backslash(trimmed),
    ];
    for candidate in alternatives {
        if candidate > header_columns
            && candidate < upper
            && row_matches_columns(trimmed, candidate, options)
        {
            return candidate;
        }
    }
    probe_downward(trimmed, upper, header_columns, options)
}

fn probe_downward(trimmed: &str, upper: usize, header_columns: usize, options: Options) -> usize {
    let floor = upper
        .saturating_sub(MAX_FALLBACK_PROBES)
        .max(header_columns + 1);
    for candidate in (floor..upper).rev() {
        if row_matches_columns(trimmed, candidate, options) {
            return candidate;
        }
    }
    header_columns
}

fn row_matches_columns(trimmed_row: &str, columns: usize, options: Options) -> bool {
    if columns == 0 {
        return false;
    }
    let capacity = trimmed_row.len() + 2 + columns * PROBE_DELIMITER_CELL.len();
    let mut probe = String::with_capacity(capacity);
    probe.push_str(trimmed_row);
    probe.push('\n');
    probe.push('|');
    for _ in 0..columns {
        probe.push_str(PROBE_DELIMITER_CELL);
    }
    matches!(
        Parser::new_ext(&probe, options).next(),
        Some(Event::Start(Tag::Table(alignments))) if alignments.len() == columns
    )
}

fn strip_outer_pipes(trimmed: &str) -> (bool, bool, &str) {
    let has_leading = trimmed.starts_with('|');
    let rest = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let has_trailing = ends_with_unescaped_pipe(rest);
    let body = if has_trailing {
        rest.strip_suffix('|').unwrap_or(rest)
    } else {
        rest
    };
    (has_leading, has_trailing, body)
}

fn count_unescaped_cells(trimmed: &str) -> usize {
    if trimmed.is_empty() {
        return 0;
    }
    let (has_leading, has_trailing, body) = strip_outer_pipes(trimmed);
    if body.is_empty() {
        return usize::from(has_leading && has_trailing);
    }
    count_unescaped_pipes(body) + 1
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

fn count_cells_prev_backslash(trimmed: &str) -> usize {
    if trimmed.is_empty() {
        return 0;
    }
    let has_leading = trimmed.starts_with('|');
    let rest = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let has_trailing = rest.ends_with('|') && !rest.ends_with("\\|");
    let body = if has_trailing {
        rest.strip_suffix('|').unwrap_or(rest)
    } else {
        rest
    };
    if body.is_empty() {
        return usize::from(has_leading && has_trailing);
    }
    let bytes = body.as_bytes();
    let mut separators = 0usize;
    for (index, &byte) in bytes.iter().enumerate() {
        let escaped = index > 0 && bytes.get(index - 1) == Some(&b'\\');
        if byte == b'|' && !escaped {
            separators += 1;
        }
    }
    separators + 1
}

fn count_cells_outside_code_spans(trimmed: &str) -> usize {
    if trimmed.is_empty() {
        return 0;
    }
    let (has_leading, has_trailing, body) = strip_outer_pipes(trimmed);
    if body.is_empty() {
        return usize::from(has_leading && has_trailing);
    }
    let bytes = body.as_bytes();
    let mut index = 0usize;
    let mut separators = 0usize;
    let mut escaped = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if escaped {
            escaped = false;
            index += 1;
        } else if byte == b'\\' {
            escaped = true;
            index += 1;
        } else if byte == b'`' {
            index = advance_code_span(bytes, index);
        } else {
            if byte == b'|' {
                separators += 1;
            }
            index += 1;
        }
    }
    separators + 1
}

fn advance_code_span(bytes: &[u8], start: usize) -> usize {
    let ticks = count_backticks(bytes, start);
    let mut cursor = start + ticks;
    while cursor < bytes.len() {
        if bytes[cursor] == b'`' {
            let run = count_backticks(bytes, cursor);
            cursor += run;
            if run == ticks {
                return cursor;
            }
        } else {
            cursor += 1;
        }
    }
    start + ticks
}

fn count_backticks(bytes: &[u8], start: usize) -> usize {
    bytes
        .get(start..)
        .unwrap_or(&[])
        .iter()
        .take_while(|byte| **byte == b'`')
        .count()
}

fn apply_edits(input: &str, edits: &[TextEdit]) -> String {
    let extra_len: usize = edits.iter().map(|edit| edit.replacement.len()).sum();
    let mut output = String::with_capacity(input.len() + extra_len);
    let mut cursor = 0usize;
    for edit in edits {
        if edit.range.start < cursor || edit.range.end < edit.range.start {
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
mod tests {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};

    use super::{pad_table_headers, parser_options};
    use crate::message_text_parser::{Block, Span, Table, parse_message_text};

    fn cell_text(spans: &[Span]) -> String {
        spans.iter().map(|span| span.text.as_str()).collect()
    }

    fn row_texts(row: &[Vec<Span>]) -> Vec<String> {
        row.iter().map(|cell| cell_text(cell)).collect()
    }

    fn first_table(blocks: &[Block]) -> &Table {
        blocks
            .iter()
            .find_map(|block| match block {
                Block::Table(table) => Some(table),
                _ => None,
            })
            .expect("expected a parsed table")
    }

    fn collect_code_blocks(blocks: &[Block], out: &mut Vec<String>) {
        for block in blocks {
            match block {
                Block::CodeBlock(code) => out.push(code.code.clone()),
                Block::Quote(inner) => collect_code_blocks(inner, out),
                Block::List(list) => {
                    for item in &list.items {
                        collect_code_blocks(&item.blocks, out);
                    }
                }
                _ => {}
            }
        }
    }

    fn raw_parser_code_blocks(input: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut active: Option<String> = None;
        for event in Parser::new_ext(input, parser_options()) {
            match event {
                Event::Start(Tag::CodeBlock(_)) => active = Some(String::new()),
                Event::Text(text) => {
                    if let Some(code) = active.as_mut() {
                        code.push_str(&text);
                    }
                }
                Event::End(TagEnd::CodeBlock) => {
                    if let Some(code) = active.take() {
                        out.push(code);
                    }
                }
                _ => {}
            }
        }
        out
    }

    #[test]
    fn b48_escaped_bar_in_table_keeps_two_columns() {
        let input = "| Name | Value |\n| --- | --- |\n| a \\| b | 1 |\n";
        assert_eq!(pad_table_headers(input), input);

        let parsed = parse_message_text(input, false);
        let table = first_table(&parsed.blocks);
        assert_eq!(row_texts(&table.headers), vec!["Name", "Value"]);
        assert_eq!(table.rows.len(), 1);
        assert_eq!(row_texts(&table.rows[0]), vec!["a | b", "1"]);

        let plain = "Name | Value\n--- | ---\na \\| b | 1\n";
        assert_eq!(pad_table_headers(plain), plain);
        let plain_parsed = parse_message_text(plain, false);
        let plain_table = first_table(&plain_parsed.blocks);
        assert_eq!(plain_table.headers.len(), 2);
        assert_eq!(row_texts(&plain_table.rows[0]), vec!["a | b", "1"]);

        let extra = "| Name | Value |\n| --- | --- |\n| a \\| b | 1 | more |\n";
        let extra_parsed = parse_message_text(extra, false);
        let extra_table = first_table(&extra_parsed.blocks);
        assert_eq!(extra_table.headers.len(), 3);
        assert_eq!(row_texts(&extra_table.rows[0]), vec!["a | b", "1", "more"]);
    }

    #[test]
    fn b48_indented_code_block_with_table_lines_stays_byte_for_byte() {
        let four_spaces = "    | Name |\n    | --- |\n    | one | two | three |\n";
        assert_eq!(pad_table_headers(four_spaces), four_spaces);
        let parsed = parse_message_text(four_spaces, false);
        assert_eq!(parsed.blocks.len(), 1);
        let Block::CodeBlock(code) = &parsed.blocks[0] else {
            panic!("expected indented code block");
        };
        assert_eq!(code.code, "| Name |\n| --- |\n| one | two | three |\n");

        let tabbed = "\t| Name |\n\t| --- |\n\t| one | two | three |\n";
        assert_eq!(pad_table_headers(tabbed), tabbed);

        let in_list = "- item\n\n      | Name |\n      | --- |\n      | one | two | three |\n";
        assert_eq!(pad_table_headers(in_list), in_list);
    }

    #[test]
    fn b48_fenced_code_blocks_stay_byte_for_byte() {
        let simple = "```markdown\n| A |\n| - |\n| 1 | 2 | 3 |\n```\n";
        let longer =
            "````markdown\n| A |\n| - |\n| 1 | 2 |\n```\n| B |\n| - |\n| 3 | 4 | 5 |\n````\n";
        let backticks_with_word =
            "```markdown\n| A |\n| - |\n| 1 | 2 |\n```rust\n| B |\n| - |\n| 3 | 4 | 5 |\n```\n";
        let tilde_longer =
            "~~~~markdown\n| A |\n| - |\n| 1 | 2 |\n~~~\n~~~text\n| B |\n| - |\n| 3 | 4 |\n~~~~\n";
        let unclosed = "```markdown\n| A |\n| - |\n| 1 | 2 | 3 |\n";

        for sample in [simple, longer, backticks_with_word, tilde_longer, unclosed] {
            assert_eq!(pad_table_headers(sample), sample);
            let parsed = parse_message_text(sample, false);
            assert_eq!(parsed.blocks.len(), 1);
            assert!(matches!(parsed.blocks[0], Block::CodeBlock(_)));
            let mut got = Vec::new();
            collect_code_blocks(&parsed.blocks, &mut got);
            assert_eq!(got, raw_parser_code_blocks(sample));
        }
    }

    #[test]
    fn b48_row_with_more_cells_than_header_shows_each_cell() {
        let basic = "| First |\n| - |\n| one | two | three |\n";
        let parsed = parse_message_text(basic, false);
        let table = first_table(&parsed.blocks);
        assert_eq!(row_texts(&table.headers), vec!["First", "", ""]);
        assert_eq!(row_texts(&table.rows[0]), vec!["one", "two", "three"]);

        let empty_first = "| First |\n| - |\n| | two | three |\n";
        let empty_parsed = parse_message_text(empty_first, false);
        let empty_table = first_table(&empty_parsed.blocks);
        assert_eq!(empty_table.headers.len(), 3);
        assert_eq!(row_texts(&empty_table.rows[0]), vec!["", "two", "three"]);

        let no_pipes = "First | Second\n--- | ---\none | two | three | four\n";
        let no_pipes_parsed = parse_message_text(no_pipes, false);
        let no_pipes_table = first_table(&no_pipes_parsed.blocks);
        assert_eq!(no_pipes_table.headers.len(), 4);
        assert_eq!(
            row_texts(&no_pipes_table.rows[0]),
            vec!["one", "two", "three", "four"]
        );
    }

    #[test]
    fn b48_quoted_crlf_and_escaped_header_tables_pad_cleanly() {
        let quoted = "> | First |\n> | - |\n> | one | two | three |\n";
        let quoted_parsed = parse_message_text(quoted, false);
        let Block::Quote(inner) = &quoted_parsed.blocks[0] else {
            panic!("expected blockquote");
        };
        let quoted_table = first_table(inner);
        assert_eq!(quoted_table.headers.len(), 3);
        assert_eq!(
            row_texts(&quoted_table.rows[0]),
            vec!["one", "two", "three"]
        );

        let crlf = "| First |\r\n| - |\r\n| one | two |\r\n";
        assert_eq!(
            pad_table_headers(crlf),
            "| First |  |\r\n| - | --- |\r\n| one | two |\r\n"
        );

        let trailing_escaped = "Name | a \\|\n--- | ---\nx | y | z\n";
        let escaped_parsed = parse_message_text(trailing_escaped, false);
        let escaped_table = first_table(&escaped_parsed.blocks);
        assert_eq!(row_texts(&escaped_table.headers), vec!["Name", "a |", ""]);
        assert_eq!(row_texts(&escaped_table.rows[0]), vec!["x", "y", "z"]);
    }

    #[test]
    fn b48_every_code_block_in_mixed_inputs_stays_byte_for_byte() {
        let inputs = [
            "    | Indented |\n    | - |\n    | 1 | 2 |\n\n| Real |\n| - |\n| 1 | 2 |\n",
            "```markdown\n```rust\n| Fake |\n| - |\n| 1 | 2 |\n```\n\n| Real |\n| - |\n| 1 | 2 | 3 |\n",
            "````\n| A |\n| - |\n| 1 | 2 |\n```\n| B |\n| - |\n| 3 | 4 |\n````\n\n| Name | Value |\n| --- | --- |\n| a \\| b | 1 |\n",
            "> ```markdown\n> ```text\n> | QuotedFake |\n> | - |\n> | 1 | 2 |\n> ```\n\n| Real |\n| - |\n| a | b |\n",
            "- item\n\n      | ListIndented |\n      | - |\n      | 1 | 2 | 3 |\n\n| Real |\n| - |\n| x | y |\n",
            "| Before |\n| - |\n| 1 | 2 |\n\n```rust\n| Unclosed |\n| - |\n| 1 | 2 | 3 |\n",
            "~~~~\n~~~word\n| TildeFake |\n| - |\n| 1 | 2 |\n~~~~\n\n    | TabAndSpace |\n    | - |\n    | 1 | 2 |\n",
        ];

        for input in inputs {
            let expected = raw_parser_code_blocks(input);
            assert!(!expected.is_empty(), "sample must hold a code block");
            let normalized = pad_table_headers(input);
            let actual_from_normalized = raw_parser_code_blocks(&normalized);
            assert_eq!(actual_from_normalized, expected);

            let parsed = parse_message_text(input, false);
            let mut parsed_codes = Vec::new();
            collect_code_blocks(&parsed.blocks, &mut parsed_codes);
            assert_eq!(parsed_codes, expected);
        }
    }
}
