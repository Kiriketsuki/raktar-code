//! Prepared text, colours and runs built once off the frame path.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use crate::code_tokenizer::{CodeState, language_from_info, tokenize_line};
use crate::message_text_parser::{Block, CodeBlock, ParsedText, Span, SpanStyle};
use crate::theme::{Palette, code_color};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RunStyle {
    pub color: Option<u32>,
    pub background: Option<u32>,
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedRun {
    pub range: Range<usize>,
    pub style: RunStyle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedLeaf {
    pub text: Arc<str>,
    pub runs: Vec<PreparedRun>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PreparedText {
    leaves: BTreeMap<usize, PreparedLeaf>,
}

impl PreparedText {
    pub fn leaf(&self, block_id: usize) -> Option<&PreparedLeaf> {
        self.leaves.get(&block_id)
    }

    pub fn text(&self, block_id: usize) -> Option<&str> {
        self.leaf(block_id).map(|leaf| leaf.text.as_ref())
    }
}

pub fn prepare_text(parsed: &ParsedText, palette: Palette) -> PreparedText {
    let mut leaves = BTreeMap::new();
    let mut next = 0usize;
    prepare_blocks(&parsed.blocks, &mut next, &mut leaves, palette);
    PreparedText { leaves }
}

fn prepare_blocks(
    blocks: &[Block],
    next: &mut usize,
    leaves: &mut BTreeMap<usize, PreparedLeaf>,
    palette: Palette,
) {
    for block in blocks {
        let id = take_id(next);
        match block {
            Block::Paragraph(spans) | Block::Heading { spans, .. } => {
                leaves.insert(id, inline_leaf(spans, palette));
            }
            Block::CodeBlock(code) => {
                leaves.insert(id, code_leaf(code, palette));
            }
            Block::Quote(inner) => prepare_blocks(inner, next, leaves, palette),
            Block::List(list) => {
                for item in &list.items {
                    prepare_blocks(&item.blocks, next, leaves, palette);
                }
            }
            Block::Table(table) => {
                for cell in &table.headers {
                    let cell_id = take_id(next);
                    leaves.insert(cell_id, inline_leaf(cell, palette));
                }
                for row in &table.rows {
                    for cell in row {
                        let cell_id = take_id(next);
                        leaves.insert(cell_id, inline_leaf(cell, palette));
                    }
                }
            }
            Block::Rule => {}
        }
    }
}

fn take_id(next: &mut usize) -> usize {
    let id = *next;
    *next = (*next).saturating_add(1);
    id
}

fn inline_leaf(spans: &[Span], palette: Palette) -> PreparedLeaf {
    let mut text = String::new();
    let mut runs = Vec::new();
    for span in spans {
        let start = text.len();
        text.push_str(&span.text);
        let end = text.len();
        if start < end {
            runs.push(PreparedRun {
                range: start..end,
                style: span_style(span.style, palette),
            });
        }
    }
    fill_gaps(text.len(), &mut runs);
    PreparedLeaf {
        text: Arc::from(text),
        runs,
    }
}

fn span_style(style: SpanStyle, palette: Palette) -> RunStyle {
    RunStyle {
        color: None,
        background: style.code.then_some(palette.code_background),
        bold: style.bold,
        italic: style.italic,
        strikethrough: style.strikethrough,
    }
}

fn code_leaf(code: &CodeBlock, palette: Palette) -> PreparedLeaf {
    let code_text = code.copy_text();
    let language = language_from_info(&code.language);
    let mut state = CodeState::default();
    let mut text = String::new();
    let mut runs = Vec::new();
    let mut first = true;
    for line in code_text.split('\n') {
        if !first {
            text.push('\n');
        }
        first = false;
        let line_start = text.len();
        let (tokens, next_state) = tokenize_line(language, line, state);
        state = next_state;
        let mut offset = 0usize;
        for token in &tokens {
            let start = line_start + offset;
            let end = start + token.text.len();
            offset = offset.saturating_add(token.text.len());
            if start < end {
                runs.push(PreparedRun {
                    range: start..end,
                    style: RunStyle {
                        color: Some(code_color(palette, token.kind)),
                        ..RunStyle::default()
                    },
                });
            }
        }
        text.push_str(line);
    }
    fill_gaps(text.len(), &mut runs);
    PreparedLeaf {
        text: Arc::from(text),
        runs,
    }
}

fn fill_gaps(text_len: usize, runs: &mut Vec<PreparedRun>) {
    let mut filled = Vec::with_capacity(runs.len());
    let mut cursor = 0usize;
    for run in runs.drain(..) {
        if run.range.start > cursor {
            filled.push(PreparedRun {
                range: cursor..run.range.start,
                style: RunStyle::default(),
            });
        }
        cursor = cursor.max(run.range.end);
        filled.push(run);
    }
    if cursor < text_len {
        filled.push(PreparedRun {
            range: cursor..text_len,
            style: RunStyle::default(),
        });
    }
    *runs = filled;
}
