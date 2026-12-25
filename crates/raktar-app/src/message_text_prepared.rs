//! Prepared text, colours, runs and interactive link parts built once off the frame path.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use crate::code_tokenizer::{CodeState, TokenKind, language_from_info, tokenize_line};
use crate::message_text_parser::{Block, CodeBlock, ParsedText, Span, SpanStyle, SpanTarget};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RunStyle {
    pub token: Option<TokenKind>,
    pub code: bool,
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
pub enum PreparedLinkTarget {
    Web {
        url: Arc<str>,
    },
    Inert {
        address: Arc<str>,
    },
    Path {
        path: Arc<str>,
        line: Option<u32>,
        hint: Arc<str>,
    },
}

impl PreparedLinkTarget {
    pub fn hint(&self) -> &Arc<str> {
        match self {
            Self::Web { url } => url,
            Self::Inert { address } => address,
            Self::Path { hint, .. } => hint,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreparedPart {
    Text {
        byte_offset: usize,
        text: Arc<str>,
        runs: Vec<PreparedRun>,
    },
    Link {
        link_id: usize,
        byte_offset: usize,
        text: Arc<str>,
        style: RunStyle,
        target: PreparedLinkTarget,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedLeaf {
    pub text: Arc<str>,
    pub runs: Vec<PreparedRun>,
    pub parts: Vec<PreparedPart>,
    pub has_links: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PreparedText {
    leaves: BTreeMap<usize, PreparedLeaf>,
    link_ids: Vec<usize>,
    link_hints: BTreeMap<usize, Arc<str>>,
}

impl PreparedText {
    pub fn leaf(&self, block_id: usize) -> Option<&PreparedLeaf> {
        self.leaves.get(&block_id)
    }

    pub fn text(&self, block_id: usize) -> Option<&str> {
        self.leaf(block_id).map(|leaf| leaf.text.as_ref())
    }

    pub fn leaves(&self) -> impl Iterator<Item = (usize, &PreparedLeaf)> {
        self.leaves.iter().map(|(&id, leaf)| (id, leaf))
    }

    pub fn link_ids(&self) -> &[usize] {
        &self.link_ids
    }

    pub fn link_hint(&self, link_id: usize) -> Option<&str> {
        self.link_hints.get(&link_id).map(Arc::as_ref)
    }
}

struct PrepareState {
    next_block: usize,
    next_link: usize,
    leaves: BTreeMap<usize, PreparedLeaf>,
    link_ids: Vec<usize>,
    link_hints: BTreeMap<usize, Arc<str>>,
}

impl PrepareState {
    fn new() -> Self {
        Self {
            next_block: 0,
            next_link: 0,
            leaves: BTreeMap::new(),
            link_ids: Vec::new(),
            link_hints: BTreeMap::new(),
        }
    }

    fn take_block_id(&mut self) -> usize {
        let id = self.next_block;
        self.next_block = self.next_block.saturating_add(1);
        id
    }

    fn take_link_id(&mut self, hint: Arc<str>) -> usize {
        let id = self.next_link;
        self.next_link = self.next_link.saturating_add(1);
        self.link_ids.push(id);
        self.link_hints.insert(id, hint);
        id
    }
}

pub fn prepare_text(parsed: &ParsedText) -> PreparedText {
    let mut state = PrepareState::new();
    prepare_blocks(&parsed.blocks, &mut state);
    PreparedText {
        leaves: state.leaves,
        link_ids: state.link_ids,
        link_hints: state.link_hints,
    }
}

fn prepare_blocks(blocks: &[Block], state: &mut PrepareState) {
    for block in blocks {
        let id = state.take_block_id();
        match block {
            Block::Paragraph(spans) | Block::Heading { spans, .. } => {
                let leaf = inline_leaf(spans, state);
                state.leaves.insert(id, leaf);
            }
            Block::CodeBlock(code) => {
                state.leaves.insert(id, code_leaf(code));
            }
            Block::Quote(inner) => prepare_blocks(inner, state),
            Block::List(list) => {
                for item in &list.items {
                    prepare_blocks(&item.blocks, state);
                }
            }
            Block::Table(table) => {
                for cell in &table.headers {
                    let cell_id = state.take_block_id();
                    let leaf = inline_leaf(cell, state);
                    state.leaves.insert(cell_id, leaf);
                }
                for row in &table.rows {
                    for cell in row {
                        let cell_id = state.take_block_id();
                        let leaf = inline_leaf(cell, state);
                        state.leaves.insert(cell_id, leaf);
                    }
                }
            }
            Block::Rule => {}
        }
    }
}

fn inline_leaf(spans: &[Span], state: &mut PrepareState) -> PreparedLeaf {
    let mut text = String::new();
    let mut runs = Vec::new();
    let has_links = spans.iter().any(|span| span.target.is_some());
    for span in spans {
        let start = text.len();
        text.push_str(&span.text);
        let end = text.len();
        if start < end {
            runs.push(PreparedRun {
                range: start..end,
                style: span_style(span.style),
            });
        }
    }
    fill_gaps(text.len(), &mut runs);
    let parts = if has_links {
        build_inline_parts(spans, state)
    } else {
        Vec::new()
    };
    PreparedLeaf {
        text: Arc::from(text),
        runs,
        parts,
        has_links,
    }
}

fn build_inline_parts(spans: &[Span], state: &mut PrepareState) -> Vec<PreparedPart> {
    let mut parts = Vec::new();
    let mut plain_text = String::new();
    let mut plain_runs = Vec::new();
    let mut leaf_offset = 0usize;
    let mut plain_start = 0usize;
    let mut index = 0usize;
    while let Some(span) = spans.get(index) {
        if let Some(target) = &span.target {
            flush_plain_part(plain_start, &mut plain_text, &mut plain_runs, &mut parts);
            let (part, next, added) = take_link_part(spans, index, leaf_offset, target, state);
            leaf_offset = leaf_offset.saturating_add(added);
            parts.push(part);
            index = next;
            continue;
        }
        if plain_text.is_empty() {
            plain_start = leaf_offset;
        }
        let start = plain_text.len();
        plain_text.push_str(&span.text);
        let end = plain_text.len();
        leaf_offset = leaf_offset.saturating_add(span.text.len());
        if start < end {
            plain_runs.push(PreparedRun {
                range: start..end,
                style: span_style(span.style),
            });
        }
        index = index.saturating_add(1);
    }
    flush_plain_part(plain_start, &mut plain_text, &mut plain_runs, &mut parts);
    parts
}

fn take_link_part(
    spans: &[Span],
    index: usize,
    byte_offset: usize,
    target: &SpanTarget,
    state: &mut PrepareState,
) -> (PreparedPart, usize, usize) {
    let Some(first) = spans.get(index) else {
        let prepared_target = to_prepared_target(target);
        let link_id = state.take_link_id(prepared_target.hint().clone());
        return (
            PreparedPart::Link {
                link_id,
                byte_offset,
                text: Arc::from(""),
                style: RunStyle::default(),
                target: prepared_target,
            },
            index.saturating_add(1),
            0,
        );
    };
    let group = first.link_group;
    let mut label = first.text.clone();
    let style = span_style(first.style);
    let mut next = index.saturating_add(1);
    while let Some(other) = spans.get(next) {
        if group.is_some() && other.link_group == group {
            label.push_str(&other.text);
            next = next.saturating_add(1);
        } else {
            break;
        }
    }
    let len = label.len();
    let prepared_target = to_prepared_target(target);
    let link_id = state.take_link_id(prepared_target.hint().clone());
    (
        PreparedPart::Link {
            link_id,
            byte_offset,
            text: Arc::from(label),
            style,
            target: prepared_target,
        },
        next,
        len,
    )
}

fn flush_plain_part(
    byte_offset: usize,
    text: &mut String,
    runs: &mut Vec<PreparedRun>,
    parts: &mut Vec<PreparedPart>,
) {
    if text.is_empty() {
        return;
    }
    let taken_text = std::mem::take(text);
    let mut taken_runs = std::mem::take(runs);
    fill_gaps(taken_text.len(), &mut taken_runs);
    parts.push(PreparedPart::Text {
        byte_offset,
        text: Arc::from(taken_text),
        runs: taken_runs,
    });
}

fn to_prepared_target(target: &SpanTarget) -> PreparedLinkTarget {
    match target {
        SpanTarget::WebLink { url } => PreparedLinkTarget::Web {
            url: Arc::from(url.as_str()),
        },
        SpanTarget::InertLink { address } => PreparedLinkTarget::Inert {
            address: Arc::from(address.as_str()),
        },
        SpanTarget::PathReference {
            path, line, hint, ..
        } => PreparedLinkTarget::Path {
            path: Arc::from(path.as_str()),
            line: *line,
            hint: Arc::from(hint.as_str()),
        },
    }
}

fn span_style(style: SpanStyle) -> RunStyle {
    RunStyle {
        token: None,
        code: style.code,
        bold: style.bold,
        italic: style.italic,
        strikethrough: style.strikethrough,
    }
}

fn code_leaf(code: &CodeBlock) -> PreparedLeaf {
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
                        token: Some(token.kind),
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
        parts: Vec::new(),
        has_links: false,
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
