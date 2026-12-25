use crate::code_tokenizer::{CodeLanguage, language_from_info};
use crate::message_text_links::LinkParseOptions;
use crate::message_text_parser::{
    Block, MAX_BLOCK_DEPTH, ParsedText, Span, SpanTarget, Table, fence_info, parse_message_text,
    parse_message_text_with_options,
};
use crate::message_text_prepared::prepare_text;

const SAMPLE_EVERY_MARK: &str = r##"# Heading one

A **bold** word, an *italic* word, a ~~struck~~ word and `inline code`.
A [link](https://example.com) with café and 日本.

> A quote with **bold** and `code`.

- [ ] task one
- item two

1. first
2. second

| Head A | Head B |
| --- | --- |
| cell 1 | cell 2 |

---

```rust
fn main() {
    let text = "hé";
}
```
"##;

const SAMPLE_NESTED_MARKS: &str = r##"# **Bold *é* `code`**

> **bold *italic* ~~strike~~ `inline` [link](https://example.com) 日本**
> - [ ] **task** with *italic* and `code`
>
> | **Head** | *Cell* |
> | --- | --- |
> | `1` | ~~2~~ |

1. **bold** [link](https://example.com) with *italic* and `code` é
   - [x] nested ~~task~~
2. plain

```python
value = "héllo"
```
"##;

#[test]
fn r1_3_b24_cut_at_each_character_keeps_finished_blocks() {
    // Excluded Markdown rewrite cases: a partial row line can parse as a
    // paragraph and then join a finished table as a row when more text comes.
    // A setext underline can also turn a paragraph into a heading. The helper
    // skips these rewritten block kinds and keeps every other finished block.
    assert_cut_stability(SAMPLE_EVERY_MARK);
    assert_cut_stability(SAMPLE_NESTED_MARKS);
}

fn assert_cut_stability(sample: &str) {
    let cuts = cut_parses(sample);
    for (index, (position, cut)) in cuts.iter().enumerate() {
        let finished = cut.blocks.len().saturating_sub(1);
        for (later, longer) in cuts.iter().enumerate().skip(index + 1) {
            for block_index in 0..finished {
                let earlier_block = cut.blocks.get(block_index);
                let later_block = longer.1.blocks.get(block_index);
                if is_markdown_rewrite(earlier_block, later_block) {
                    continue;
                }
                assert_eq!(
                    later_block, earlier_block,
                    "cut at {position} changed finished block {block_index} by cut at {later}"
                );
            }
        }
    }
}

fn is_markdown_rewrite(earlier: Option<&Block>, later: Option<&Block>) -> bool {
    match (earlier, later) {
        (Some(Block::Table(before)), Some(Block::Table(after))) => {
            is_table_row_appended(before, after)
        }
        (Some(Block::Paragraph(_)), Some(Block::Heading { .. })) => true,
        _ => false,
    }
}

fn is_table_row_appended(before: &Table, after: &Table) -> bool {
    let headers_prefix = after.headers.len() >= before.headers.len()
        && after.headers.get(..before.headers.len()) == Some(before.headers.as_slice());
    let rows_extended = after.rows.len() > before.rows.len()
        && after.rows.get(..before.rows.len()) == Some(before.rows.as_slice());
    headers_prefix && rows_extended
}

#[test]
fn r1_3_b24_table_rewrite_skips_only_appended_rows() {
    let base = parse_message_text("| A | B |\n| - | - |\n| 1 | 2 |\n", false);
    let appended = parse_message_text("| A | B |\n| - | - |\n| 1 | 2 |\n| 3 | 4 |\n", false);
    let edited = parse_message_text("| A | B |\n| - | - |\n| 1 | 9 |\n", false);
    let header_edited = parse_message_text("| X | B |\n| - | - |\n| 1 | 2 |\n", false);
    assert!(is_markdown_rewrite(
        base.blocks.first(),
        appended.blocks.first()
    ));
    assert!(!is_markdown_rewrite(
        base.blocks.first(),
        edited.blocks.first()
    ));
    assert!(!is_markdown_rewrite(
        base.blocks.first(),
        header_edited.blocks.first()
    ));
}

fn cut_parses(sample: &str) -> Vec<(usize, ParsedText)> {
    let mut positions: Vec<usize> = sample.char_indices().map(|(index, _)| index).collect();
    positions.push(sample.len());
    positions
        .into_iter()
        .map(|position| {
            let prefix = sample.get(..position).unwrap_or("");
            let parsed = parse_message_text(prefix, false);
            let _prepared = prepare_text(&parsed);
            (position, parsed)
        })
        .collect()
}

#[test]
fn r1_2_m2_deep_nesting_is_capped_and_drops_safely() {
    for input in deep_nesting_inputs() {
        let parsed = parse_message_text(&input, false);
        assert!(!parsed.blocks.is_empty());
        assert!(block_depth(&parsed.blocks) <= MAX_BLOCK_DEPTH + 1);
        let copy = parsed.clone();
        assert_eq!(parsed, copy);
        drop(parsed);
        drop(copy);
    }
}

fn deep_nesting_inputs() -> Vec<String> {
    vec![
        format!("{}x", "> ".repeat(10_000)),
        format!("{}x", "- ".repeat(10_000)),
        format!("{}x", "> - ".repeat(5_000)),
    ]
}

fn block_depth(blocks: &[Block]) -> usize {
    let mut max = 0usize;
    let mut stack: Vec<(&[Block], usize)> = vec![(blocks, 1)];
    while let Some((blocks, depth)) = stack.pop() {
        max = max.max(depth);
        for block in blocks {
            match block {
                Block::Quote(inner) => stack.push((inner, depth + 1)),
                Block::List(list) => {
                    for item in &list.items {
                        stack.push((&item.blocks, depth + 1));
                    }
                }
                _ => {}
            }
        }
    }
    max
}

fn paragraph_text(parsed: &ParsedText) -> String {
    parsed
        .blocks
        .iter()
        .filter_map(|block| match block {
            Block::Paragraph(spans) => Some(
                spans
                    .iter()
                    .map(|span| span.text.as_str())
                    .collect::<String>(),
            ),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn collect_all_spans(blocks: &[Block], out: &mut Vec<Span>) {
    for block in blocks {
        match block {
            Block::Paragraph(spans) | Block::Heading { spans, .. } => {
                out.extend(spans.iter().cloned());
            }
            Block::Quote(inner) => collect_all_spans(inner, out),
            Block::List(list) => {
                for item in &list.items {
                    collect_all_spans(&item.blocks, out);
                }
            }
            Block::Table(table) => {
                for cell in &table.headers {
                    out.extend(cell.iter().cloned());
                }
                for row in &table.rows {
                    for cell in row {
                        out.extend(cell.iter().cloned());
                    }
                }
            }
            Block::CodeBlock(_) | Block::Rule => {}
        }
    }
}

#[test]
fn b11_b48_marks_produce_blocks_and_spans() {
    let source = "# Head\n\n**bold** *italic* ~~strike~~ `code`\n\n- [x] done\n- [ ] todo\n\n> quote\n\n---\n\n| a | b |\n| - | - |\n| 1 | 2 |";
    let parsed = parse_message_text(source, false);
    assert!(matches!(
        parsed.blocks.first(),
        Some(Block::Heading { level: 1, .. })
    ));
    assert!(
        parsed
            .blocks
            .iter()
            .any(|block| matches!(block, Block::List(list) if list.items.len() == 2))
    );
    assert!(
        parsed
            .blocks
            .iter()
            .any(|block| matches!(block, Block::Quote(_)))
    );
    assert!(parsed.blocks.iter().any(|block| matches!(
        block,
        Block::Table(table) if table.headers.len() == 2 && table.rows.len() == 1
    )));
    assert!(
        parsed
            .blocks
            .iter()
            .any(|block| matches!(block, Block::Rule))
    );
    let bold = parse_message_text("**bold**", false);
    assert!(matches!(&bold.blocks[0], Block::Paragraph(spans) if spans[0].style.bold));
    let italic = parse_message_text("*italic*", false);
    assert!(matches!(&italic.blocks[0], Block::Paragraph(spans) if spans[0].style.italic));
    let strike = parse_message_text("~~strike~~", false);
    assert!(matches!(&strike.blocks[0], Block::Paragraph(spans) if spans[0].style.strikethrough));
    let code = parse_message_text("`code`", false);
    assert!(matches!(&code.blocks[0], Block::Paragraph(spans) if spans[0].style.code));
}

#[test]
fn b47_preserve_line_breaks_setting() {
    let kept = parse_message_text("one\ntwo", true);
    let folded = parse_message_text("one\ntwo", false);
    assert_eq!(paragraph_text(&kept), "one\ntwo");
    assert_eq!(paragraph_text(&folded), "one two");
}

#[test]
fn b48_links_images_and_raw_html() {
    let link = parse_message_text("[words](https://example.com/a)", false);
    let Block::Paragraph(spans) = &link.blocks[0] else {
        panic!("paragraph")
    };
    assert_eq!(spans[0].text, "words");
    assert_eq!(spans[0].link.as_deref(), Some("https://example.com/a"));
    let image = parse_message_text("![alt words](https://example.com/pic.png)", false);
    let Block::Paragraph(spans) = &image.blocks[0] else {
        panic!("paragraph")
    };
    assert_eq!(spans[0].text, "alt words");
    assert!(spans[0].link.is_none());
    assert!(!paragraph_text(&image).contains("example.com"));
    let html = parse_message_text("<b>hello</b>", false);
    assert_eq!(paragraph_text(&html), "<b>hello</b>");
}

#[test]
fn b49_b68_b69_a20_fence_info_uses_spec_table_rows() {
    assert_eq!(
        fence_info("rust title=\"My file\""),
        ("rust".to_string(), Some("My file".to_string()))
    );
    assert_eq!(
        fence_info("rust title=src/main.rs"),
        ("rust".to_string(), Some("src/main.rs".to_string()))
    );
    assert_eq!(
        fence_info("rust title=\"\" app.rs"),
        ("rust".to_string(), Some("app.rs".to_string()))
    );
    assert_eq!(
        fence_info("rust lib.rs file=src/main.rs"),
        ("rust".to_string(), Some("src/main.rs".to_string()))
    );
    assert_eq!(
        fence_info("rust ./src/lib.rs"),
        ("rust".to_string(), Some("./src/lib.rs".to_string()))
    );
    assert_eq!(fence_info("rust /src/lib.rs"), ("rust".to_string(), None));
    assert_eq!(fence_info("src/main.rs"), ("src/main.rs".to_string(), None));
    assert_eq!(
        fence_info("src/main.rs title=\"My file\""),
        ("src/main.rs".to_string(), Some("My file".to_string()))
    );
    assert_eq!(
        fence_info("src/main.rs lib.rs"),
        ("src/main.rs".to_string(), Some("lib.rs".to_string()))
    );
    assert_eq!(fence_info(""), ("text".to_string(), None));
    assert_eq!(
        fence_info("rust FILE='a b.rs'"),
        ("rust".to_string(), Some("a b.rs".to_string()))
    );
    assert_eq!(
        fence_info("rust title='  ' app.rs"),
        ("rust".to_string(), Some("app.rs".to_string()))
    );
    assert_eq!(
        fence_info("rust Makefile title=x.rs"),
        ("rust".to_string(), Some("x.rs".to_string()))
    );
    assert_eq!(language_from_info("src/main.rs"), CodeLanguage::Plain);
}

#[test]
fn b49_b61_code_block_copy_and_growth() {
    let parsed = parse_message_text("```rust\nfn main() {}\n```", false);
    let Block::CodeBlock(code) = &parsed.blocks[0] else {
        panic!("code")
    };
    assert_eq!(code.language, "rust");
    assert_eq!(code.title, None);
    assert_eq!(
        code.copy_text(),
        "fn main() {}",
        "copy leaves out the last line end"
    );
    let growing = parse_message_text("```rust\nfn main(", false);
    assert!(
        matches!(&growing.blocks[0], Block::CodeBlock(code) if code.code.starts_with("fn main"))
    );
    let first = parse_message_text("first\n\nsecond\n\nthird", false);
    let grown = parse_message_text("first\n\nsecond\n\nthird and more", false);
    assert_eq!(&first.blocks[..2], &grown.blocks[..2]);
}

#[test]
fn b24_large_growing_text_parses_with_stable_prefix() {
    let line = "word ".repeat(40);
    let mut text = format!("## Start\n\n{line}\n\n");
    while text.len() < 512 * 1024 {
        text.push_str(&line);
        text.push_str("\n\n");
    }
    let parsed = parse_message_text(&text, false);
    assert!(parsed.blocks.len() > 10);
    assert!(matches!(parsed.blocks.first(), Some(Block::Heading { .. })));
    let mut grown = text.clone();
    grown.push_str("tail **open");
    let next = parse_message_text(&grown, false);
    assert!(next.blocks.len() >= parsed.blocks.len());
    assert_eq!(&parsed.blocks[..], &next.blocks[..parsed.blocks.len()]);
}

#[test]
fn b50_b52_a15_parser_classifies_web_bare_inert_and_unknown_links() {
    let text = "Check [https://safe.example.com](https://real.example.org/doc), \
                bare https://bare.example.net/x, [mail](mailto:a@example.com), \
                and [bad](javascript:alert(1)).";
    let parsed = parse_message_text(text, false);
    let mut spans = Vec::new();
    collect_all_spans(&parsed.blocks, &mut spans);
    assert!(spans.iter().any(|span| {
        span.text == "https://safe.example.com"
            && matches!(
                &span.target,
                Some(SpanTarget::WebLink { url }) if url == "https://real.example.org/doc"
            )
    }));
    assert!(spans.iter().any(|span| {
        span.text == "https://bare.example.net/x"
            && matches!(
                &span.target,
                Some(SpanTarget::WebLink { url }) if url == "https://bare.example.net/x"
            )
    }));
    assert!(spans.iter().any(|span| {
        span.text == "mail"
            && matches!(
                &span.target,
                Some(SpanTarget::InertLink { address }) if address == "mailto:a@example.com"
            )
    }));
    assert!(
        spans
            .iter()
            .any(|span| span.text.contains("bad") && span.target.is_none())
    );
    assert!(!spans.iter().any(|span| {
        matches!(
            &span.target,
            Some(SpanTarget::WebLink { url }) if url.contains("javascript")
        )
    }));
}

#[test]
fn b53_b54_b55_b56_b57_b58_a16_parser_extracts_paths_and_labels_across_message() {
    let text = "Inline: `src/main.rs:12`, `./notes`, `Makefile:3`, \
                `example.com:8080`, `1.2.3`, `$HOME/a.txt`.\n\n\
                Link: [Read the guide](docs/guide.md) and /tmp/report.md.\n\n\
                - Duplicate `crates/a/lib.rs:5`\n\
                - Duplicate `crates/b/lib.rs:9`\n\n\
                ```rust\n\
                // src/in_code.rs:4 and /tmp/in_code.md\n\
                ```\n";
    let parsed = parse_message_text_with_options(
        text,
        false,
        LinkParseOptions {
            allow_windows_drives: false,
        },
    );
    let mut spans = Vec::new();
    collect_all_spans(&parsed.blocks, &mut spans);
    let paths: Vec<(&str, &str, Option<u32>, &str)> = spans
        .iter()
        .filter_map(|span| match &span.target {
            Some(SpanTarget::PathReference {
                path, line, hint, ..
            }) => Some((span.text.as_str(), path.as_str(), *line, hint.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        paths,
        vec![
            ("main.rs:12", "src/main.rs", Some(12), "src/main.rs:12"),
            ("notes", "./notes", None, "./notes"),
            ("Makefile:3", "Makefile", Some(3), "Makefile:3"),
            ("Read the guide", "docs/guide.md", None, "docs/guide.md"),
            ("report.md", "/tmp/report.md", None, "/tmp/report.md"),
            (
                "a/lib.rs:5",
                "crates/a/lib.rs",
                Some(5),
                "crates/a/lib.rs:5"
            ),
            (
                "b/lib.rs:9",
                "crates/b/lib.rs",
                Some(9),
                "crates/b/lib.rs:9"
            ),
        ]
    );
    let prepared = prepare_text(&parsed);
    assert_eq!(prepared.link_ids().len(), 7);
}

#[test]
fn b50_b52_f1_parser_blocks_entity_obfuscated_and_control_schemes() {
    let text = "[x1](java&#9;script:alert(1)) \
                [x2](&#1;javascript:alert(1)) \
                [x3](&#1;data:text/html,hi) \
                [x4](da&#9;ta:text/html,hi) \
                [x5](java&#9;script:alert(1)//x) \
                [x6](vbscript:msgbox(1)) \
                [x7](< JavaScript:alert(1)>) \
                [x8](https://example.com/a&#9;b) \
                [x9](<https://example.com/a b>) \
                [x10](news:123)";
    let parsed = parse_message_text(text, false);
    let mut spans = Vec::new();
    collect_all_spans(&parsed.blocks, &mut spans);
    assert!(
        spans.iter().all(|span| span.target.is_none()),
        "obfuscated or control-char destinations must never become links or paths: {spans:?}"
    );
    let rendered = paragraph_text(&parsed);
    for label in ["x1", "x2", "x3", "x4", "x5", "x6", "x7", "x8", "x9", "x10"] {
        assert!(
            rendered.contains(label),
            "expected plain text words {label} in {rendered:?}"
        );
    }
}

#[test]
fn b50_b51_b52_b55_r2_f1_r2_f2_r2_f3_parser_format_chars_entities_and_spaced_paths() {
    let blocked_text = "[u1](&#x0000;javascript:alert(1)) \
                        [u2](&#x007F;javascript:alert(1)) \
                        [u3](&#x0085;javascript:alert(1)) \
                        [u4](&#X200B;javascript:alert(1)) \
                        [u5](&#X200B;data:text/html,hi) \
                        [u6](&#xFEFF;data:text/html,hi) \
                        [u7](&#X202E;javascript:alert(1)) \
                        [u8](&#X202E;data:text/html,hi) \
                        [u9](&#x2066;javascript:alert(1)) \
                        [u10](https://evil.com/&#X202E;moc.efas) \
                        [u11](JAVASCRIPT:) \
                        [u12](&#x0000;https://x) \
                        [u13](https://example.com/a&lt;b) \
                        [u14](https://example.com/a&gt;b) \
                        [u15](https://example.com/a`b) \
                        [u16](\u{0000}https://x) \
                        `java\u{200B}script:foo/bar.rs`";
    let parsed_blocked = parse_message_text(blocked_text, false);
    let mut blocked_spans = Vec::new();
    collect_all_spans(&parsed_blocked.blocks, &mut blocked_spans);
    assert!(
        blocked_spans.iter().all(|span| span.target.is_none()),
        "format, control and unsafe web chars must stay plain text: {blocked_spans:?}"
    );
    let rendered = paragraph_text(&parsed_blocked);
    for label in [
        "u1", "u4", "u5", "u6", "u7", "u10", "u11", "u12", "u13", "u15",
    ] {
        assert!(
            rendered.contains(label),
            "expected label {label} in {rendered:?}"
        );
    }

    let spaced = "Open [Read guide](<my guide.md:12>), [Notes](<release notes.txt:5>), \
                  and [Report](<my report.md:12-20>).";
    let parsed_spaced = parse_message_text(spaced, false);
    let mut spaced_spans = Vec::new();
    collect_all_spans(&parsed_spaced.blocks, &mut spaced_spans);
    let paths: Vec<(&str, &str, Option<u32>)> = spaced_spans
        .iter()
        .filter_map(|span| match &span.target {
            Some(SpanTarget::PathReference { path, line, .. }) => {
                Some((span.text.as_str(), path.as_str(), *line))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        paths,
        vec![
            ("Read guide", "my guide.md", Some(12)),
            ("Notes", "release notes.txt", Some(5)),
            ("Report", "my report.md", Some(12)),
        ]
    );
}
