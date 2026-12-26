use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};

use super::{TextEdit, apply_edits, edit_within_bound, pad_table_headers};
use crate::message_text_parser::{
    Block, CodeBlock, Span, Table, fence_info, markdown_options, parse_message_text,
};

#[derive(Debug, PartialEq, Eq)]
enum RawCodeKind {
    Indented,
    Fenced(String),
}

#[derive(Debug, PartialEq, Eq)]
struct RawCodeBlock {
    kind: RawCodeKind,
    body: String,
}

fn pad(input: &str) -> String {
    pad_table_headers(input, markdown_options())
}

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

fn collect_code_blocks(blocks: &[Block], out: &mut Vec<CodeBlock>) {
    for block in blocks {
        match block {
            Block::CodeBlock(code) => out.push(code.clone()),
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

fn raw_parser_code_blocks(input: &str) -> Vec<RawCodeBlock> {
    let mut out = Vec::new();
    let mut active: Option<RawCodeBlock> = None;
    for event in Parser::new_ext(input, markdown_options()) {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let raw_kind = match kind {
                    CodeBlockKind::Indented => RawCodeKind::Indented,
                    CodeBlockKind::Fenced(info) => RawCodeKind::Fenced(info.to_string()),
                };
                active = Some(RawCodeBlock {
                    kind: raw_kind,
                    body: String::new(),
                });
            }
            Event::Text(text) => {
                if let Some(code) = active.as_mut() {
                    code.body.push_str(&text);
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

fn expected_parsed_code_blocks(raw: &[RawCodeBlock]) -> Vec<CodeBlock> {
    raw.iter()
        .map(|block| {
            let info = match &block.kind {
                RawCodeKind::Indented => "",
                RawCodeKind::Fenced(info) => info.as_str(),
            };
            let (language, title) = fence_info(info);
            CodeBlock {
                language,
                title,
                code: block.body.clone(),
            }
        })
        .collect()
}

fn assert_code_blocks_unchanged(input: &str) {
    let expected_raw = raw_parser_code_blocks(input);
    assert!(!expected_raw.is_empty(), "sample must hold a code block");
    let normalized = pad(input);
    assert_eq!(raw_parser_code_blocks(&normalized), expected_raw);

    let parsed = parse_message_text(input, false);
    let mut parsed_codes = Vec::new();
    collect_code_blocks(&parsed.blocks, &mut parsed_codes);
    assert_eq!(parsed_codes, expected_parsed_code_blocks(&expected_raw));
}

#[test]
fn b48_escaped_bar_in_table_keeps_two_columns() {
    let input = "| Name | Value |\n| --- | --- |\n| a \\| b | 1 |\n";
    assert_eq!(pad(input), input);

    let parsed = parse_message_text(input, false);
    let table = first_table(&parsed.blocks);
    assert_eq!(row_texts(&table.headers), vec!["Name", "Value"]);
    assert_eq!(table.rows.len(), 1);
    assert_eq!(row_texts(&table.rows[0]), vec!["a | b", "1"]);

    let plain = "Name | Value\n--- | ---\na \\| b | 1\n";
    assert_eq!(pad(plain), plain);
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
    assert_eq!(pad(four_spaces), four_spaces);
    assert_code_blocks_unchanged(four_spaces);

    let tabbed = "\t| Name |\n\t| --- |\n\t| one | two | three |\n";
    assert_eq!(pad(tabbed), tabbed);
    assert_code_blocks_unchanged(tabbed);

    let in_list = "- item\n\n      | Name |\n      | --- |\n      | one | two | three |\n";
    assert_eq!(pad(in_list), in_list);
    assert_code_blocks_unchanged(in_list);
}

#[test]
fn b48_fenced_code_blocks_stay_byte_for_byte() {
    let simple = "```markdown title=\"demo.md\"\n| A |\n| - |\n| 1 | 2 | 3 |\n```\n";
    let longer = "````markdown\n| A |\n| - |\n| 1 | 2 |\n```\n| B |\n| - |\n| 3 | 4 | 5 |\n````\n";
    let backticks_with_word =
        "```markdown\n| A |\n| - |\n| 1 | 2 |\n```rust\n| B |\n| - |\n| 3 | 4 | 5 |\n```\n";
    let tilde_longer =
        "~~~~markdown\n| A |\n| - |\n| 1 | 2 |\n~~~\n~~~text\n| B |\n| - |\n| 3 | 4 |\n~~~~\n";
    let unclosed = "```markdown\n| A |\n| - |\n| 1 | 2 | 3 |\n";

    for sample in [simple, longer, backticks_with_word, tilde_longer, unclosed] {
        assert_eq!(pad(sample), sample);
        assert_code_blocks_unchanged(sample);
    }
}

#[test]
fn b48_bare_cr_tables_preserve_following_code_blocks_and_cells() {
    let fenced_cr = "| A |\r| - |\r| 1 | 2 |\n```rust\rlet secret = 1;\n```\n";
    let indented_cr = "| A |\r| - |\r| 1 | 2 |\n\r    let secret = 1;\n";
    let fence_line_cr = "| A |\r| - |\r| 1 | 2 |\n```rust\nlet secret = 1;\n```\n";

    for sample in [fenced_cr, indented_cr, fence_line_cr] {
        assert_code_blocks_unchanged(sample);
        let parsed = parse_message_text(sample, false);
        let table = first_table(&parsed.blocks);
        assert_eq!(table.headers.len(), 2);
        assert_eq!(row_texts(&table.rows[0]), vec!["1", "2"]);
    }

    let bare_cr_only = "| A |\r| - |\r| 1 | 2 |\r";
    let parsed = parse_message_text(bare_cr_only, false);
    let table = first_table(&parsed.blocks);
    assert_eq!(table.headers.len(), 2);
    assert_eq!(row_texts(&table.rows[0]), vec!["1", "2"]);
}

#[test]
fn b48_row_with_more_cells_than_header_shows_each_cell() {
    let cases = [
        (
            "| First |\n| - |\n| one | two | three |\n",
            vec!["one", "two", "three"],
        ),
        (
            "| First |\n| - |\n| | two | three |\n",
            vec!["", "two", "three"],
        ),
        (
            "First | Second\n--- | ---\none | two | three | four\n",
            vec!["one", "two", "three", "four"],
        ),
        (
            "Step | Detail\n--- | ---\n| 2. run | ok | extra |\n",
            vec!["2. run", "ok", "extra"],
        ),
        (
            "Step | Detail\n--- | ---\n| 2) run | ok | extra |\n",
            vec!["2) run", "ok", "extra"],
        ),
        (
            "Key | Value\n--- | ---\n[a]: http://x|y|z\n",
            vec!["[a]: http://x", "y", "z"],
        ),
    ];

    for (input, expected) in cases {
        let parsed = parse_message_text(input, false);
        let table = first_table(&parsed.blocks);
        assert_eq!(table.headers.len(), expected.len(), "input: {input:?}");
        assert_eq!(row_texts(&table.rows[0]), expected, "input: {input:?}");
    }
}

#[test]
fn b48_list_interrupt_after_table_does_not_add_empty_header_column() {
    for input in [
        "Step | Detail\n--- | ---\n2. run | ok | extra\n",
        "Step | Detail\n--- | ---\n2) run | ok | extra\n",
    ] {
        assert_eq!(pad(input), input, "input: {input:?}");
        let parsed = parse_message_text(input, false);
        assert_eq!(parsed.blocks.len(), 2, "input: {input:?}");
        let table = first_table(&parsed.blocks);
        assert_eq!(table.headers.len(), 2, "input: {input:?}");
        assert!(table.rows.is_empty(), "input: {input:?}");
        assert!(
            matches!(parsed.blocks[1], Block::List(_)),
            "expected list after table for {input:?}: {:?}",
            parsed.blocks
        );
    }
}

#[test]
fn b48_quoted_crlf_and_escaped_header_tables_pad_cleanly() {
    let quoted = "> | First |\n> | - |\n> | one | two | three |\n";
    let quoted_parsed = parse_message_text(quoted, false);
    let Block::Quote(inner) = &quoted_parsed.blocks[0] else {
        panic!("expected blockquote");
    };
    let quoted_table = first_table(inner);
    assert_eq!(
        row_texts(&quoted_table.rows[0]),
        vec!["one", "two", "three"]
    );

    let crlf = "| First |\r\n| - |\r\n| one | two |\r\n";
    assert_eq!(
        pad(crlf),
        "| First |  |\r\n| - | --- |\r\n| one | two |\r\n"
    );

    let trailing_escaped = "Name | a \\|\n--- | ---\nx | y | z\n";
    let escaped_parsed = parse_message_text(trailing_escaped, false);
    let escaped_table = first_table(&escaped_parsed.blocks);
    assert_eq!(row_texts(&escaped_table.headers), vec!["Name", "a |", ""]);
    assert_eq!(row_texts(&escaped_table.rows[0]), vec!["x", "y", "z"]);
}

#[test]
fn b48_html_block_and_table_adjacent_to_fence() {
    let html_block = "<div>\n| Fake |\n| - |\n| 1 | 2 | 3 |\n</div>\n";
    assert_eq!(pad(html_block), html_block);

    let table_after_fence =
        "```rust title=\"a.rs\"\nlet x = 1;\n```\n| First |\n| - |\n| one | two |\n";
    assert_code_blocks_unchanged(table_after_fence);
    let after_parsed = parse_message_text(table_after_fence, false);
    let after_table = first_table(&after_parsed.blocks);
    assert_eq!(row_texts(&after_table.rows[0]), vec!["one", "two"]);

    let fence_after_table =
        "| First |\n| - |\n| one | two |\n```rust title=\"b.rs\"\nlet y = 2;\n```\n";
    assert_code_blocks_unchanged(fence_after_table);
    let before_parsed = parse_message_text(fence_after_table, false);
    let before_table = first_table(&before_parsed.blocks);
    assert_eq!(row_texts(&before_table.rows[0]), vec!["one", "two"]);
}

#[test]
fn b48_unpiped_header_keeps_trailing_non_ascii_space() {
    let input = "Name | Value\u{00a0}\n--- | ---\n1 | 2 | 3\n";
    let expected = "Name | Value\u{00a0} |  |\n--- | --- | --- |\n1 | 2 | 3\n";
    assert_eq!(pad(input), expected);

    let with_ascii_tail = "Name | Value\u{00a0} \n--- | ---\n1 | 2 | 3\n";
    assert_eq!(pad(with_ascii_tail), expected);

    let parsed = parse_message_text(input, false);
    let table = first_table(&parsed.blocks);
    assert_eq!(row_texts(&table.headers), vec!["Name", "Value\u{00a0}", ""]);
    assert_eq!(row_texts(&table.rows[0]), vec!["1", "2", "3"]);
}

#[test]
fn b48_out_of_range_edit_is_skipped() {
    let input = "| A |\n| - |\n| 1 |\n```rust\nlet x = 1;\n```\n";
    let bad_edit = TextEdit {
        range: 20..20,
        bound: 0..18,
        replacement: " | --- |".to_string(),
    };
    assert_eq!(apply_edits(input, &[bad_edit]), input);
}

#[test]
fn b48_edit_off_utf8_char_boundary_is_skipped() {
    const MID_UTF8_BYTE_OFFSET: usize = 1;
    let input = "| é |\n| - |\n| 1 |\n";
    let char_start = input.find('é').expect("input holds multi-byte char");
    let char_end = char_start + 'é'.len_utf8();
    let mid_char = char_start + MID_UTF8_BYTE_OFFSET;
    assert!(!input.is_char_boundary(mid_char));

    let edits = [
        TextEdit {
            range: mid_char..mid_char,
            bound: 0..input.len(),
            replacement: " |  |".to_string(),
        },
        TextEdit {
            range: char_start..mid_char,
            bound: 0..input.len(),
            replacement: " |  |".to_string(),
        },
        TextEdit {
            range: mid_char..char_end,
            bound: 0..input.len(),
            replacement: " |  |".to_string(),
        },
        TextEdit {
            range: 0..0,
            bound: 0..mid_char,
            replacement: " |  |".to_string(),
        },
        TextEdit {
            range: input.len()..input.len(),
            bound: mid_char..input.len(),
            replacement: " |  |".to_string(),
        },
    ];

    for edit in edits {
        assert!(!edit_within_bound(&edit, input));
        assert_eq!(apply_edits(input, &[edit]), input);
    }
}

#[test]
fn b48_every_code_block_in_mixed_inputs_stays_byte_for_byte() {
    let inputs = [
        "    | Indented |\n    | - |\n    | 1 | 2 |\n\n| Real |\n| - |\n| 1 | 2 |\n",
        "```markdown title=\"guide.md\"\n```rust\n| Fake |\n| - |\n| 1 | 2 |\n```\n\n| Real |\n| - |\n| 1 | 2 | 3 |\n",
        "````\n| A |\n| - |\n| 1 | 2 |\n```\n| B |\n| - |\n| 3 | 4 |\n````\n\n| Name | Value |\n| --- | --- |\n| a \\| b | 1 |\n",
        "> ```markdown\n> ```text\n> | QuotedFake |\n> | - |\n> | 1 | 2 |\n> ```\n\n| Real |\n| - |\n| a | b |\n",
        "- item\n\n      | ListIndented |\n      | - |\n      | 1 | 2 | 3 |\n\n| Real |\n| - |\n| x | y |\n",
        "| Before |\n| - |\n| 1 | 2 |\n\n```rust\n| Unclosed |\n| - |\n| 1 | 2 | 3 |\n",
        "~~~~\n~~~word\n| TildeFake |\n| - |\n| 1 | 2 |\n~~~~\n\n\t| TabAndSpace |\n    | - |\n\t| 1 | 2 |\n",
        "| A |\r| - |\r| 1 | 2 |\n```rust title=\"cr.rs\"\rlet secret = 1;\n```\n",
    ];

    for input in inputs {
        assert_code_blocks_unchanged(input);
    }
}
