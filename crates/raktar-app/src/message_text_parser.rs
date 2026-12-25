//! Markdown events to the blocks and spans of a message text.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

pub use crate::message_text_fence::fence_info;
use crate::message_text_links::{
    LinkClassification, LinkParseOptions, PathTarget, PlainTextPiece, classify_markdown_link,
    parse_inline_code_path, scan_plain_text, words_look_like_path,
};
use crate::message_text_path_labels::{PathLabelInput, compute_path_labels};
use crate::message_text_table_source::pad_table_headers;

pub const MAX_BLOCK_DEPTH: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedText {
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Paragraph(Vec<Span>),
    Heading { level: u8, spans: Vec<Span> },
    CodeBlock(CodeBlock),
    Quote(Vec<Block>),
    List(ListBlock),
    Table(Table),
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpanTarget {
    WebLink {
        url: String,
    },
    InertLink {
        address: String,
    },
    PathReference {
        path: String,
        line: Option<u32>,
        line_suffix: String,
        hint: String,
        custom_words: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Span {
    pub text: String,
    pub style: SpanStyle,
    pub link: Option<String>,
    pub target: Option<SpanTarget>,
    pub link_group: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpanStyle {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub code: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeBlock {
    pub language: String,
    pub title: Option<String>,
    pub code: String,
}

impl CodeBlock {
    pub fn copy_text(&self) -> &str {
        strip_one_line_end(&self.code)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListBlock {
    pub ordered: bool,
    pub start: Option<u64>,
    pub items: Vec<ListItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListItem {
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Table {
    pub headers: Vec<Vec<Span>>,
    pub rows: Vec<Vec<Vec<Span>>>,
}

pub fn parse_message_text(input: &str, preserve_line_breaks: bool) -> ParsedText {
    parse_message_text_with_options(input, preserve_line_breaks, LinkParseOptions::default())
}

pub(crate) fn markdown_options() -> Options {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options
}

pub fn parse_message_text_with_options(
    input: &str,
    preserve_line_breaks: bool,
    link_options: LinkParseOptions,
) -> ParsedText {
    let options = markdown_options();
    let normalized = pad_table_headers(input, options);
    let mut events = Parser::new_ext(&normalized, options);
    let mut blocks = parse_blocks(&mut events, preserve_line_breaks, link_options, None, 0);
    apply_path_labels(&mut blocks);
    ParsedText { blocks }
}

fn parse_blocks<'a>(
    events: &mut impl Iterator<Item = Event<'a>>,
    preserve: bool,
    options: LinkParseOptions,
    end: Option<TagEnd>,
    depth: usize,
) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut inline = InlineCollector::new(options);
    while let Some(event) = events.next() {
        match event {
            Event::Start(tag) if is_inline_tag(&tag) => inline.on_start(tag),
            Event::End(tag_end) if Some(tag_end) == end => break,
            Event::End(tag_end) if is_inline_tag_end(tag_end) => inline.on_end(tag_end),
            Event::Start(tag) => {
                flush_inline(&mut blocks, &mut inline);
                if let Some(block) = parse_started_block(tag, events, preserve, options, depth) {
                    blocks.push(block);
                }
            }
            Event::Rule => {
                flush_inline(&mut blocks, &mut inline);
                blocks.push(Block::Rule);
            }
            other => inline.on_leaf_event(other, preserve),
        }
    }
    flush_inline(&mut blocks, &mut inline);
    blocks
}

fn is_inline_tag(tag: &Tag<'_>) -> bool {
    matches!(
        tag,
        Tag::Strong | Tag::Emphasis | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. }
    )
}

fn is_inline_tag_end(tag_end: TagEnd) -> bool {
    matches!(
        tag_end,
        TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image
    )
}

fn flush_inline(blocks: &mut Vec<Block>, inline: &mut InlineCollector) {
    let spans = inline.take_spans();
    if let Some(block) = paragraph_block(spans) {
        blocks.push(block);
    }
}

fn parse_started_block<'a>(
    tag: Tag<'a>,
    events: &mut impl Iterator<Item = Event<'a>>,
    preserve: bool,
    options: LinkParseOptions,
    depth: usize,
) -> Option<Block> {
    let end = tag.to_end();
    match tag {
        Tag::Paragraph => paragraph_block(collect_inline(events, preserve, options, end)),
        Tag::Heading { level, .. } => Some(Block::Heading {
            level: heading_level(level),
            spans: collect_inline(events, preserve, options, end),
        }),
        Tag::CodeBlock(kind) => Some(Block::CodeBlock(parse_code_block(kind, events))),
        Tag::BlockQuote(_) if depth >= MAX_BLOCK_DEPTH => flatten_block(events, preserve, end),
        Tag::BlockQuote(_) => Some(Block::Quote(parse_blocks(
            events,
            preserve,
            options,
            Some(end),
            depth.saturating_add(1),
        ))),
        Tag::List(_) if depth >= MAX_BLOCK_DEPTH => flatten_block(events, preserve, end),
        Tag::List(start) => Some(Block::List(parse_list(
            start,
            events,
            preserve,
            options,
            end,
            depth.saturating_add(1),
        ))),
        Tag::Table(_) => Some(Block::Table(parse_table(events, preserve, options))),
        Tag::HtmlBlock => parse_html_block(events, end),
        _ => {
            skip_to_end(events, end);
            None
        }
    }
}

fn flatten_block<'a>(
    events: &mut impl Iterator<Item = Event<'a>>,
    preserve: bool,
    end: TagEnd,
) -> Option<Block> {
    let mut text = String::new();
    let mut depth = 0usize;
    for event in events.by_ref() {
        match event {
            Event::Start(_) => depth = depth.saturating_add(1),
            Event::End(tag_end) => {
                if depth == 0 && tag_end == end {
                    break;
                }
                depth = depth.saturating_sub(1);
            }
            Event::Text(value)
            | Event::Html(value)
            | Event::InlineHtml(value)
            | Event::Code(value)
            | Event::InlineMath(value)
            | Event::DisplayMath(value) => text.push_str(&value),
            Event::SoftBreak => text.push(if preserve { '\n' } else { ' ' }),
            Event::HardBreak => text.push('\n'),
            Event::TaskListMarker(checked) => {
                text.push_str(if checked { "☑ " } else { "☐ " });
            }
            _ => {}
        }
    }
    if text.is_empty() {
        None
    } else {
        Some(Block::Paragraph(vec![Span {
            text,
            ..Span::default()
        }]))
    }
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn paragraph_block(spans: Vec<Span>) -> Option<Block> {
    if spans.is_empty() {
        None
    } else {
        Some(Block::Paragraph(spans))
    }
}

fn parse_code_block<'a>(
    kind: CodeBlockKind<'a>,
    events: &mut impl Iterator<Item = Event<'a>>,
) -> CodeBlock {
    let info = match kind {
        CodeBlockKind::Fenced(info) => info.to_string(),
        CodeBlockKind::Indented => String::new(),
    };
    let (language, title) = fence_info(&info);
    let mut code = String::new();
    for event in events.by_ref() {
        match event {
            Event::Text(text) => code.push_str(&text),
            Event::End(TagEnd::CodeBlock) => break,
            _ => {}
        }
    }
    CodeBlock {
        language,
        title,
        code,
    }
}

fn parse_list<'a>(
    start: Option<u64>,
    events: &mut impl Iterator<Item = Event<'a>>,
    preserve: bool,
    options: LinkParseOptions,
    end: TagEnd,
    depth: usize,
) -> ListBlock {
    let mut items = Vec::new();
    while let Some(event) = events.next() {
        match event {
            Event::Start(Tag::Item) => {
                let blocks = parse_blocks(events, preserve, options, Some(TagEnd::Item), depth);
                items.push(ListItem { blocks });
            }
            Event::End(tag_end) if tag_end == end => break,
            _ => {}
        }
    }
    ListBlock {
        ordered: start.is_some(),
        start,
        items,
    }
}

fn parse_table<'a>(
    events: &mut impl Iterator<Item = Event<'a>>,
    preserve: bool,
    options: LinkParseOptions,
) -> Table {
    let mut table = Table::default();
    let mut row: Vec<Vec<Span>> = Vec::new();
    let mut in_head = false;
    while let Some(event) = events.next() {
        match event {
            Event::Start(Tag::TableHead) => {
                in_head = true;
                row = Vec::new();
            }
            Event::Start(Tag::TableRow) => row = Vec::new(),
            Event::Start(Tag::TableCell) => {
                row.push(collect_inline(events, preserve, options, TagEnd::TableCell));
            }
            Event::End(TagEnd::TableHead) => {
                in_head = false;
                table.headers = std::mem::take(&mut row);
            }
            Event::End(TagEnd::TableRow) => {
                if !in_head && !row.is_empty() {
                    table.rows.push(std::mem::take(&mut row));
                }
            }
            Event::End(TagEnd::Table) => break,
            _ => {}
        }
    }
    table
}

fn parse_html_block<'a>(
    events: &mut impl Iterator<Item = Event<'a>>,
    end: TagEnd,
) -> Option<Block> {
    let mut raw = String::new();
    for event in events.by_ref() {
        match event {
            Event::Html(text) | Event::InlineHtml(text) | Event::Text(text) => {
                raw.push_str(&text);
            }
            Event::End(tag_end) if tag_end == end => break,
            _ => {}
        }
    }
    let text = strip_one_line_end(&raw);
    if text.is_empty() {
        None
    } else {
        Some(Block::Paragraph(vec![Span {
            text: text.to_string(),
            ..Span::default()
        }]))
    }
}

fn skip_to_end<'a>(events: &mut impl Iterator<Item = Event<'a>>, end: TagEnd) {
    let mut depth = 0usize;
    for event in events {
        match event {
            Event::Start(_) => depth = depth.saturating_add(1),
            Event::End(tag_end) => {
                if depth == 0 && tag_end == end {
                    break;
                }
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
}

struct PendingLink {
    dest_url: String,
    spans: Vec<Span>,
}

struct InlineCollector {
    options: LinkParseOptions,
    spans: Vec<Span>,
    bold: usize,
    italic: usize,
    strike: usize,
    pending_links: Vec<PendingLink>,
    images: usize,
    next_group: usize,
}

impl InlineCollector {
    fn new(options: LinkParseOptions) -> Self {
        Self {
            options,
            spans: Vec::new(),
            bold: 0,
            italic: 0,
            strike: 0,
            pending_links: Vec::new(),
            images: 0,
            next_group: 1,
        }
    }

    fn take_spans(&mut self) -> Vec<Span> {
        while let Some(pending) = self.pending_links.pop() {
            self.finish_link(pending);
        }
        std::mem::take(&mut self.spans)
    }

    fn take_group(&mut self) -> usize {
        let group = self.next_group;
        self.next_group = self.next_group.saturating_add(1);
        group
    }

    fn style(&self, code: bool) -> SpanStyle {
        SpanStyle {
            bold: self.bold > 0,
            italic: self.italic > 0,
            strikethrough: self.strike > 0,
            code,
        }
    }

    fn target_vec(&mut self) -> &mut Vec<Span> {
        if let Some(pending) = self.pending_links.last_mut() {
            &mut pending.spans
        } else {
            &mut self.spans
        }
    }

    fn push_plain(&mut self, text: &str, code: bool) {
        let style = self.style(code);
        push_plain_span(self.target_vec(), text, style);
    }

    fn push_scanned_text(&mut self, text: &str) {
        if self.images > 0 || !self.pending_links.is_empty() {
            self.push_plain(text, false);
            return;
        }
        let style = self.style(false);
        for piece in scan_plain_text(text, self.options) {
            match piece {
                PlainTextPiece::Text(chunk) => push_plain_span(&mut self.spans, &chunk, style),
                PlainTextPiece::WebLink(url) => {
                    let group = self.take_group();
                    self.spans.push(web_link_span(url, style, group));
                }
                PlainTextPiece::Path(target) => {
                    let group = self.take_group();
                    self.spans.push(path_span(target, style, false, group));
                }
            }
        }
    }

    fn push_code(&mut self, code: &str) {
        if self.images > 0 || !self.pending_links.is_empty() {
            self.push_plain(code, true);
            return;
        }
        let style = self.style(true);
        if let Some(target) = parse_inline_code_path(code, self.options) {
            let group = self.take_group();
            self.spans.push(path_span(target, style, false, group));
        } else {
            push_plain_span(&mut self.spans, code, style);
        }
    }

    fn on_start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Strong => self.bold = self.bold.saturating_add(1),
            Tag::Emphasis => self.italic = self.italic.saturating_add(1),
            Tag::Strikethrough => self.strike = self.strike.saturating_add(1),
            Tag::Link { dest_url, .. } => self.pending_links.push(PendingLink {
                dest_url: dest_url.to_string(),
                spans: Vec::new(),
            }),
            Tag::Image { .. } => self.images = self.images.saturating_add(1),
            _ => {}
        }
    }

    fn on_end(&mut self, tag_end: TagEnd) {
        match tag_end {
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                if let Some(pending) = self.pending_links.pop() {
                    self.finish_link(pending);
                }
            }
            TagEnd::Image => self.images = self.images.saturating_sub(1),
            _ => {}
        }
    }

    fn on_leaf_event(&mut self, event: Event<'_>, preserve: bool) {
        match event {
            Event::Text(text) => self.push_scanned_text(&text),
            Event::Code(code) => self.push_code(&code),
            Event::Html(text) | Event::InlineHtml(text) => self.push_plain(&text, false),
            Event::SoftBreak => self.push_plain(if preserve { "\n" } else { " " }, false),
            Event::HardBreak => self.push_plain("\n", false),
            Event::TaskListMarker(checked) => {
                self.push_plain(if checked { "☑ " } else { "☐ " }, false);
            }
            Event::FootnoteReference(label) => {
                let text = format!("[^{label}]");
                self.push_plain(&text, false);
            }
            Event::InlineMath(text) | Event::DisplayMath(text) => self.push_plain(&text, false),
            Event::Rule | Event::Start(_) | Event::End(_) => {}
        }
    }

    fn finish_link(&mut self, pending: PendingLink) {
        if pending.spans.is_empty() {
            return;
        }
        if self.images > 0 {
            let dest = self.target_vec();
            for span in pending.spans {
                push_plain_span(dest, &span.text, span.style);
            }
            return;
        }
        match classify_markdown_link(&pending.dest_url, self.options) {
            LinkClassification::Web { url } => {
                let group = self.take_group();
                self.emit_link_spans(
                    pending.spans,
                    url.clone(),
                    SpanTarget::WebLink { url },
                    group,
                );
            }
            LinkClassification::Inert { address } => {
                let group = self.take_group();
                self.emit_link_spans(
                    pending.spans,
                    address.clone(),
                    SpanTarget::InertLink { address },
                    group,
                );
            }
            LinkClassification::Path(target) => self.emit_path_link(pending.spans, target),
            LinkClassification::PlainText => {
                let dest = self.target_vec();
                for span in pending.spans {
                    push_plain_span(dest, &span.text, span.style);
                }
            }
        }
    }

    fn emit_link_spans(
        &mut self,
        spans: Vec<Span>,
        link: String,
        target: SpanTarget,
        group: usize,
    ) {
        let dest = self.target_vec();
        for mut span in spans {
            span.link = Some(link.clone());
            span.target = Some(target.clone());
            span.link_group = Some(group);
            dest.push(span);
        }
    }

    fn emit_path_link(&mut self, spans: Vec<Span>, target: PathTarget) {
        let combined: String = spans.iter().map(|span| span.text.as_str()).collect();
        let style = spans.first().map(|span| span.style).unwrap_or_default();
        let custom_words = !words_look_like_path(&combined, self.options);
        let group = self.take_group();
        let mut span = path_span(target, style, custom_words, group);
        span.text = combined;
        self.target_vec().push(span);
    }
}

fn web_link_span(url: String, style: SpanStyle, group: usize) -> Span {
    Span {
        text: url.clone(),
        style,
        link: Some(url.clone()),
        target: Some(SpanTarget::WebLink { url }),
        link_group: Some(group),
    }
}

fn path_span(target: PathTarget, style: SpanStyle, custom_words: bool, group: usize) -> Span {
    Span {
        text: target.hint.clone(),
        style,
        link: Some(target.hint.clone()),
        target: Some(SpanTarget::PathReference {
            path: target.path,
            line: target.line,
            line_suffix: target.line_suffix,
            hint: target.hint,
            custom_words,
        }),
        link_group: Some(group),
    }
}

fn collect_inline<'a>(
    events: &mut impl Iterator<Item = Event<'a>>,
    preserve: bool,
    options: LinkParseOptions,
    end: TagEnd,
) -> Vec<Span> {
    let mut collector = InlineCollector::new(options);
    for event in events.by_ref() {
        match event {
            Event::Start(tag) => collector.on_start(tag),
            Event::End(tag_end) if tag_end == end => break,
            Event::End(tag_end) => collector.on_end(tag_end),
            other => collector.on_leaf_event(other, preserve),
        }
    }
    collector.take_spans()
}

fn push_plain_span(spans: &mut Vec<Span>, text: &str, style: SpanStyle) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.style == style
        && last.target.is_none()
        && last.link.is_none()
    {
        last.text.push_str(text);
        return;
    }
    spans.push(Span {
        text: text.to_string(),
        style,
        link: None,
        target: None,
        link_group: None,
    });
}

fn apply_path_labels(blocks: &mut [Block]) {
    let mut inputs = Vec::new();
    collect_path_inputs(blocks, &mut inputs);
    if inputs.is_empty() {
        return;
    }
    let labels = compute_path_labels(&inputs);
    let mut cursor = 0usize;
    assign_path_labels(blocks, &labels, &mut cursor);
}

fn collect_path_inputs(blocks: &[Block], out: &mut Vec<PathLabelInput>) {
    for block in blocks {
        match block {
            Block::Paragraph(spans) | Block::Heading { spans, .. } => {
                collect_span_path_inputs(spans, out);
            }
            Block::Quote(inner) => collect_path_inputs(inner, out),
            Block::List(list) => {
                for item in &list.items {
                    collect_path_inputs(&item.blocks, out);
                }
            }
            Block::Table(table) => {
                for cell in &table.headers {
                    collect_span_path_inputs(cell, out);
                }
                for row in &table.rows {
                    for cell in row {
                        collect_span_path_inputs(cell, out);
                    }
                }
            }
            Block::CodeBlock(_) | Block::Rule => {}
        }
    }
}

fn collect_span_path_inputs(spans: &[Span], out: &mut Vec<PathLabelInput>) {
    for span in spans {
        if let Some(SpanTarget::PathReference {
            path,
            line_suffix,
            custom_words,
            ..
        }) = &span.target
        {
            out.push(PathLabelInput {
                path: path.clone(),
                line_suffix: line_suffix.clone(),
                custom_words: custom_words.then(|| span.text.clone()),
            });
        }
    }
}

fn assign_path_labels(blocks: &mut [Block], labels: &[String], cursor: &mut usize) {
    for block in blocks {
        match block {
            Block::Paragraph(spans) | Block::Heading { spans, .. } => {
                assign_span_path_labels(spans, labels, cursor);
            }
            Block::Quote(inner) => assign_path_labels(inner, labels, cursor),
            Block::List(list) => {
                for item in &mut list.items {
                    assign_path_labels(&mut item.blocks, labels, cursor);
                }
            }
            Block::Table(table) => {
                for cell in &mut table.headers {
                    assign_span_path_labels(cell, labels, cursor);
                }
                for row in &mut table.rows {
                    for cell in row {
                        assign_span_path_labels(cell, labels, cursor);
                    }
                }
            }
            Block::CodeBlock(_) | Block::Rule => {}
        }
    }
}

fn assign_span_path_labels(spans: &mut [Span], labels: &[String], cursor: &mut usize) {
    for span in spans {
        if matches!(span.target, Some(SpanTarget::PathReference { .. })) {
            if let Some(label) = labels.get(*cursor) {
                span.text = label.clone();
            }
            *cursor = cursor.saturating_add(1);
        }
    }
}

fn strip_one_line_end(text: &str) -> &str {
    if let Some(rest) = text.strip_suffix("\r\n") {
        rest
    } else if let Some(rest) = text.strip_suffix('\n') {
        rest
    } else if let Some(rest) = text.strip_suffix('\r') {
        rest
    } else {
        text
    }
}
