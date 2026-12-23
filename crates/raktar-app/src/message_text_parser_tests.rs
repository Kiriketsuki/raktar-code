use crate::message_text_parser::ParsedText;
use crate::message_text_parser::{Block, MAX_BLOCK_DEPTH, parse_message_text};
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
    matches!(
        (earlier, later),
        (Some(Block::Table(_)), Some(Block::Table(_)))
            | (Some(Block::Paragraph(_)), Some(Block::Heading { .. }))
    )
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
