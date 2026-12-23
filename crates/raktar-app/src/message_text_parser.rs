//! Markdown events to the blocks and spans of a message text.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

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

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Span {
    pub text: String,
    pub style: SpanStyle,
    pub link: Option<String>,
    pub path: Option<String>,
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
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    let mut events = Parser::new_ext(input, options);
    ParsedText {
        blocks: parse_blocks(&mut events, preserve_line_breaks, None, 0),
    }
}

fn parse_blocks<'a>(
    events: &mut impl Iterator<Item = Event<'a>>,
    preserve: bool,
    end: Option<TagEnd>,
    depth: usize,
) -> Vec<Block> {
    let mut blocks = Vec::new();
    while let Some(event) = events.next() {
        match event {
            Event::Start(tag) => {
                if let Some(block) = parse_started_block(tag, events, preserve, depth) {
                    blocks.push(block);
                }
            }
            Event::End(tag_end) => {
                if Some(tag_end) == end {
                    break;
                }
            }
            Event::Rule => blocks.push(Block::Rule),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) | Event::Code(text) => {
                push_top_span(&mut blocks, &text)
            }
            Event::SoftBreak => push_top_span(&mut blocks, if preserve { "\n" } else { " " }),
            Event::HardBreak => push_top_span(&mut blocks, "\n"),
            Event::TaskListMarker(checked) => {
                push_top_span(&mut blocks, if checked { "☑ " } else { "☐ " });
            }
            _ => {}
        }
    }
    blocks
}

fn parse_started_block<'a>(
    tag: Tag<'a>,
    events: &mut impl Iterator<Item = Event<'a>>,
    preserve: bool,
    depth: usize,
) -> Option<Block> {
    let end = tag.to_end();
    match tag {
        Tag::Paragraph => {
            let spans = collect_inline(events, preserve, end);
            paragraph_block(spans)
        }
        Tag::Heading { level, .. } => {
            let spans = collect_inline(events, preserve, end);
            Some(Block::Heading {
                level: heading_level(level),
                spans,
            })
        }
        Tag::CodeBlock(kind) => Some(Block::CodeBlock(parse_code_block(kind, events))),
        Tag::BlockQuote(_) => {
            if depth >= MAX_BLOCK_DEPTH {
                flatten_block(events, preserve, end)
            } else {
                Some(Block::Quote(parse_blocks(
                    events,
                    preserve,
                    Some(end),
                    depth.saturating_add(1),
                )))
            }
        }
        Tag::List(start) => {
            if depth >= MAX_BLOCK_DEPTH {
                flatten_block(events, preserve, end)
            } else {
                Some(Block::List(parse_list(
                    start,
                    events,
                    preserve,
                    end,
                    depth.saturating_add(1),
                )))
            }
        }
        Tag::Table(_) => Some(Block::Table(parse_table(events, preserve))),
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

fn push_top_span(blocks: &mut Vec<Block>, text: &str) {
    if text.is_empty() {
        return;
    }
    let span = Span {
        text: text.to_string(),
        ..Span::default()
    };
    if let Some(Block::Paragraph(spans)) = blocks.last_mut() {
        spans.push(span);
    } else {
        blocks.push(Block::Paragraph(vec![span]));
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
    end: TagEnd,
    depth: usize,
) -> ListBlock {
    let mut items = Vec::new();
    while let Some(event) = events.next() {
        match event {
            Event::Start(Tag::Item) => {
                let blocks = parse_blocks(events, preserve, Some(TagEnd::Item), depth);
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

fn parse_table<'a>(events: &mut impl Iterator<Item = Event<'a>>, preserve: bool) -> Table {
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
                row.push(collect_inline(events, preserve, TagEnd::TableCell));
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

#[derive(Default)]
struct InlineCollector {
    spans: Vec<Span>,
    bold: usize,
    italic: usize,
    strike: usize,
    links: Vec<String>,
    images: usize,
}

impl InlineCollector {
    fn style(&self, code: bool) -> SpanStyle {
        SpanStyle {
            bold: self.bold > 0,
            italic: self.italic > 0,
            strikethrough: self.strike > 0,
            code,
        }
    }

    fn link(&self) -> Option<String> {
        if self.images > 0 {
            None
        } else {
            self.links.last().cloned()
        }
    }

    fn push_text(&mut self, text: &str, code: bool) {
        let style = self.style(code);
        let link = self.link();
        push_span(&mut self.spans, text, style, link);
    }

    fn on_start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Strong => self.bold = self.bold.saturating_add(1),
            Tag::Emphasis => self.italic = self.italic.saturating_add(1),
            Tag::Strikethrough => self.strike = self.strike.saturating_add(1),
            Tag::Link { dest_url, .. } => self.links.push(dest_url.to_string()),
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
                let _ = self.links.pop();
            }
            TagEnd::Image => self.images = self.images.saturating_sub(1),
            _ => {}
        }
    }
}

fn collect_inline<'a>(
    events: &mut impl Iterator<Item = Event<'a>>,
    preserve: bool,
    end: TagEnd,
) -> Vec<Span> {
    let mut collector = InlineCollector::default();
    for event in events.by_ref() {
        match event {
            Event::Start(tag) => collector.on_start(tag),
            Event::End(tag_end) => {
                if tag_end == end {
                    break;
                }
                collector.on_end(tag_end);
            }
            Event::Text(text) => collector.push_text(&text, false),
            Event::Code(code) => collector.push_text(&code, true),
            Event::Html(text) | Event::InlineHtml(text) => collector.push_text(&text, false),
            Event::SoftBreak => collector.push_text(if preserve { "\n" } else { " " }, false),
            Event::HardBreak => collector.push_text("\n", false),
            Event::TaskListMarker(checked) => {
                collector.push_text(if checked { "☑ " } else { "☐ " }, false);
            }
            Event::FootnoteReference(label) => {
                let text = format!("[^{label}]");
                collector.push_text(&text, false);
            }
            Event::InlineMath(text) | Event::DisplayMath(text) => {
                collector.push_text(&text, false);
            }
            Event::Rule => {}
        }
    }
    collector.spans
}

fn push_span(spans: &mut Vec<Span>, text: &str, style: SpanStyle, link: Option<String>) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.style == style
        && last.link.as_deref() == link.as_deref()
    {
        last.text.push_str(text);
        return;
    }
    spans.push(Span {
        text: text.to_string(),
        style,
        link,
        path: None,
    });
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

pub fn fence_info(info: &str) -> (String, Option<String>) {
    let trimmed = info.trim_start();
    let (first, rest) = split_first_word(trimmed);
    let language = if first.is_empty() {
        "text".to_string()
    } else {
        first.to_string()
    };
    if first.is_empty() || is_path_like(first) {
        return (language, None);
    }
    let mut field = None;
    let mut file = None;
    scan_fence_words(rest, &mut field, &mut file);
    (language, field.or(file))
}

fn split_first_word(text: &str) -> (&str, &str) {
    match text.find(char::is_whitespace) {
        Some(index) => (
            text.get(..index).unwrap_or(""),
            text.get(index..).unwrap_or(""),
        ),
        None => (text, ""),
    }
}

fn is_path_like(word: &str) -> bool {
    word.contains('/') || word.contains('\\') || is_file_name_word(word)
}

fn scan_fence_words(rest: &str, field: &mut Option<String>, file: &mut Option<String>) {
    let mut pos = 0usize;
    while pos < rest.len() {
        let untrimmed = rest.get(pos..).unwrap_or("");
        let trimmed = untrimmed.trim_start();
        pos += untrimmed.len() - trimmed.len();
        if trimmed.is_empty() {
            break;
        }
        if let Some(prefix_len) = field_prefix_len(trimmed) {
            let value_start = pos + prefix_len;
            let after_eq = rest.get(value_start..).unwrap_or("");
            pos = scan_field_value(rest, value_start, after_eq, field);
            if pos == value_start && after_eq.is_empty() {
                break;
            }
            continue;
        }
        let token_len = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
        let word = trimmed.get(..token_len).unwrap_or("");
        if file.is_none() && is_file_name_word(word) {
            *file = Some(word.to_string());
        }
        pos += token_len.max(1);
    }
}

fn field_prefix_len(word: &str) -> Option<usize> {
    for name in ["filename=", "file=", "title="] {
        if word
            .get(..name.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(name))
        {
            return Some(name.len());
        }
    }
    None
}

fn scan_field_value(
    rest: &str,
    value_start: usize,
    after_eq: &str,
    field: &mut Option<String>,
) -> usize {
    let Some(first) = after_eq.chars().next() else {
        return value_start;
    };
    if first == '"' || first == '\'' {
        let Some(close) = after_eq.get(1..).and_then(|tail| tail.find(first)) else {
            return rest.len();
        };
        let value = after_eq.get(1..1 + close).unwrap_or("");
        if !value.trim().is_empty() && field.is_none() {
            *field = Some(value.to_string());
        }
        return value_start + 1 + close + first.len_utf8();
    }
    let end = after_eq.find(char::is_whitespace).unwrap_or(after_eq.len());
    let value = after_eq.get(..end).unwrap_or("");
    if !value.is_empty() && field.is_none() {
        *field = Some(value.to_string());
    }
    value_start + end
}

fn is_file_name_word(word: &str) -> bool {
    if word.is_empty() || word.starts_with('/') || word.starts_with('\\') {
        return false;
    }
    if !word.chars().all(is_file_name_char) {
        return false;
    }
    let Some(dot) = word.rfind('.') else {
        return false;
    };
    let extension = word.get(dot + 1..).unwrap_or("");
    !extension.is_empty() && extension.chars().all(|ch| ch.is_alphanumeric())
}

fn is_file_name_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '@' | '.' | '/' | '-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::code_tokenizer::{CodeLanguage, language_from_info};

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
        assert!(parsed.blocks.iter().any(|block| matches!(block, Block::Table(table) if table.headers.len() == 2 && table.rows.len() == 1)));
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
        assert!(
            matches!(&strike.blocks[0], Block::Paragraph(spans) if spans[0].style.strikethrough)
        );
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
}
