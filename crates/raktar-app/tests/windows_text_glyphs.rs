#![cfg(target_os = "windows")]

//! Checks real Windows text shaping for fallback fonts and empty boxes.

use std::sync::{Arc, Mutex};

use gpui::{Font, FontId, GlyphId, Hsla, Pixels, TextRun, TextSystem, WindowTextSystem, px};
use raktar_app::message_text_parser::{Block, Span, SpanStyle, parse_message_text};
use raktar_app::theme::{self, TEXT_SIZE_BODY, WINDOW_DEFAULT_WIDTH};

const CHINESE_SIGNS: &str = "\u{4e2d}\u{6587}\u{6d4b}\u{8bd5}";
const EMOJI_SIGN: &str = "\u{1f600}";
const ANSWER_UNICODE_LINE: &str = "\u{4e2d}\u{6587}\u{6d4b}\u{8bd5} \u{1f600}";
const MIXED_LINE: &str = "Answer: \u{4e2d}\u{6587}\u{6d4b}\u{8bd5} \u{1f600} ok";
const UNMAPPED_SIGN: &str = "\u{3fffd}";
const EMPTY_BOX_GLYPH: GlyphId = GlyphId(0);
const EXPECTED_WINDOWS_FONT: &str = "Segoe UI";
const LONG_LINE_REPEAT_COUNT: usize = 40;
const FIRST_LATIN_BYTE: usize = 0;
const FIRST_CHINESE_IN_MIXED_BYTE: usize = "Answer: ".len();
const EMOJI_IN_ANSWER_BYTE: usize = "\u{4e2d}\u{6587}\u{6d4b}\u{8bd5} ".len();
const EMOJI_IN_MIXED_BYTE: usize = "Answer: \u{4e2d}\u{6587}\u{6d4b}\u{8bd5} ".len();
const MARKDOWN_ANSWER: &str = concat!(
    "This answer shows **bold**, *slanted*, and ~~struck~~ words with `inline code`.\n\n",
    "> This is a quote.\n\n",
    "| Step | Result |\n",
    "| --- | --- |\n",
    "| One | Ready |\n",
    "| Two | Done |\n\n",
    "- [x] Ticked box\n",
    "- [ ] Open box\n\n",
    "```rust\n",
    "fn main() {\n",
    "    println!(\"hello\");\n",
    "}\n",
    "```\n\n",
    "See [the example site](https://example.com) and the note in `notes.md:3`.\n",
    "Answer: \u{4e2d}\u{6587}\u{6d4b}\u{8bd5} \u{1f600} ok\n",
);

// Serializes OLE initialization and hidden window class setup on Windows.
static PLATFORM_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GlyphRecord {
    font_id: FontId,
    glyph_id: GlyphId,
    byte_index: usize,
    is_emoji: bool,
}

#[derive(Debug, Clone)]
struct LineGlyphReport {
    width: Pixels,
    glyphs: Vec<GlyphRecord>,
}

fn with_windows_text_system<R>(check: impl FnOnce(&WindowTextSystem) -> R) -> R {
    let _guard = PLATFORM_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let platform = gpui_platform::current_platform(false);
    let text_system = WindowTextSystem::new(Arc::new(TextSystem::new(platform.text_system())));
    let result = check(&text_system);
    drop(text_system);
    drop(platform);
    result
}

fn check_line_glyphs(
    text_system: &WindowTextSystem,
    text: &str,
    font: Font,
    font_size: Pixels,
) -> Result<LineGlyphReport, String> {
    let run = TextRun {
        len: text.len(),
        font,
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let layout = text_system.layout_line(text, font_size, &[run], None);
    if layout.runs.is_empty() {
        return Err(format!("no shaped runs for text {text:?}"));
    }
    let mut glyphs = Vec::new();
    for shaped_run in &layout.runs {
        for glyph in shaped_run.glyphs.iter() {
            if glyph.id == EMPTY_BOX_GLYPH {
                let sign = text.get(glyph.index..).and_then(|tail| tail.chars().next());
                return Err(format!(
                    "empty box glyph {EMPTY_BOX_GLYPH:?} at byte {} ({sign:?}) in font {:?}",
                    glyph.index, shaped_run.font_id
                ));
            }
            glyphs.push(GlyphRecord {
                font_id: shaped_run.font_id,
                glyph_id: glyph.id,
                byte_index: glyph.index,
                is_emoji: glyph.is_emoji,
            });
        }
    }
    check_non_whitespace_coverage(text, &glyphs)?;
    Ok(LineGlyphReport {
        width: layout.width,
        glyphs,
    })
}

fn check_non_whitespace_coverage(text: &str, glyphs: &[GlyphRecord]) -> Result<(), String> {
    for (byte_index, ch) in text.char_indices() {
        if ch.is_whitespace() {
            continue;
        }
        if !glyphs.iter().any(|glyph| glyph.byte_index == byte_index) {
            return Err(format!("missing glyph for {ch:?} at byte {byte_index}"));
        }
    }
    Ok(())
}

fn glyph_at(report: &LineGlyphReport, byte_index: usize) -> Result<&GlyphRecord, String> {
    report
        .glyphs
        .iter()
        .find(|glyph| glyph.byte_index == byte_index)
        .ok_or_else(|| format!("missing glyph record at byte {byte_index}"))
}

fn assert_fallback_range(
    report: &LineGlyphReport,
    base_font_id: FontId,
    start_byte: usize,
    segment: &str,
) -> Result<(), String> {
    for (offset, ch) in segment.char_indices() {
        let byte_index = start_byte + offset;
        let glyph = glyph_at(report, byte_index)?;
        if glyph.glyph_id == EMPTY_BOX_GLYPH {
            return Err(format!("empty box glyph for {ch:?} at byte {byte_index}"));
        }
        if glyph.font_id == base_font_id {
            return Err(format!(
                "expected fallback font for {ch:?} at byte {byte_index}, got base font {base_font_id:?}"
            ));
        }
    }
    Ok(())
}

fn assert_emoji_fallback(
    report: &LineGlyphReport,
    base_font_id: FontId,
    byte_index: usize,
) -> Result<(), String> {
    let glyph = glyph_at(report, byte_index)?;
    if glyph.glyph_id == EMPTY_BOX_GLYPH {
        return Err(format!("empty box glyph for emoji at byte {byte_index}"));
    }
    if !glyph.is_emoji {
        return Err(format!("expected color emoji glyph at byte {byte_index}"));
    }
    if glyph.font_id == base_font_id {
        return Err(format!(
            "expected fallback font for emoji at byte {byte_index}, got base font {base_font_id:?}"
        ));
    }
    Ok(())
}

fn mixed_test_fonts() -> [Font; 4] {
    [
        Font::default(),
        Font::default().bold(),
        Font::default().italic(),
        theme::default_code_font(),
    ]
}

fn check_mixed_line_for_font(text_system: &WindowTextSystem, font: Font) -> Result<(), String> {
    let base_font_id = text_system.resolve_font(&font);
    let unicode_report = check_line_glyphs(
        text_system,
        ANSWER_UNICODE_LINE,
        font.clone(),
        px(TEXT_SIZE_BODY),
    )?;
    assert_fallback_range(&unicode_report, base_font_id, 0, CHINESE_SIGNS)?;
    assert_emoji_fallback(&unicode_report, base_font_id, EMOJI_IN_ANSWER_BYTE)?;

    let mixed_report = check_line_glyphs(text_system, MIXED_LINE, font, px(TEXT_SIZE_BODY))?;
    let latin = glyph_at(&mixed_report, FIRST_LATIN_BYTE)?;
    if latin.font_id != base_font_id {
        return Err(format!(
            "expected base font {base_font_id:?} for Latin sign, got {:?}",
            latin.font_id
        ));
    }
    assert_fallback_range(
        &mixed_report,
        base_font_id,
        FIRST_CHINESE_IN_MIXED_BYTE,
        CHINESE_SIGNS,
    )?;
    assert_emoji_fallback(&mixed_report, base_font_id, EMOJI_IN_MIXED_BYTE)
}

fn font_for_style(style: SpanStyle) -> Font {
    let mut font = if style.code {
        theme::default_code_font()
    } else {
        Font::default()
    };
    if style.bold {
        font = font.bold();
    }
    if style.italic {
        font = font.italic();
    }
    font
}

fn push_non_empty_lines(text: &str, font: &Font, out: &mut Vec<(String, Font)>) {
    for line in text.lines() {
        if line.chars().any(|ch| !ch.is_whitespace()) {
            out.push((line.to_string(), font.clone()));
        }
    }
}

fn collect_span_lines(spans: &[Span], out: &mut Vec<(String, Font)>) {
    let combined: String = spans.iter().map(|span| span.text.as_str()).collect();
    push_non_empty_lines(&combined, &Font::default(), out);
    for span in spans {
        push_non_empty_lines(&span.text, &font_for_style(span.style), out);
    }
}

fn collect_block_lines(blocks: &[Block], out: &mut Vec<(String, Font)>) {
    for block in blocks {
        match block {
            Block::Paragraph(spans) | Block::Heading { spans, .. } => {
                collect_span_lines(spans, out);
            }
            Block::CodeBlock(code_block) => {
                push_non_empty_lines(&code_block.code, &theme::default_code_font(), out);
            }
            Block::Quote(inner) => collect_block_lines(inner, out),
            Block::List(list) => {
                for item in &list.items {
                    collect_block_lines(&item.blocks, out);
                }
            }
            Block::Table(table) => {
                for cell in &table.headers {
                    collect_span_lines(cell, out);
                }
                for row in &table.rows {
                    for cell in row {
                        collect_span_lines(cell, out);
                    }
                }
            }
            Block::Rule => {}
        }
    }
}

#[test]
fn b69_real_windows_text_system_loads_system_fonts() {
    with_windows_text_system(|text_system| {
        let names = text_system.all_font_names();
        assert!(!names.is_empty(), "system font list must not be empty");
        assert!(
            names.iter().any(|name| name == EXPECTED_WINDOWS_FONT),
            "expected system font {EXPECTED_WINDOWS_FONT} in real text system"
        );
    });
}

#[test]
fn b69_missing_sign_produces_empty_box_glyph_zero() {
    with_windows_text_system(|text_system| {
        let result = check_line_glyphs(
            text_system,
            UNMAPPED_SIGN,
            Font::default(),
            px(TEXT_SIZE_BODY),
        );
        let err = match result {
            Ok(report) => panic!("expected empty box error for unmapped sign, got {report:?}"),
            Err(error) => error,
        };
        assert!(
            err.contains("GlyphId(0)"),
            "expected GlyphId(0) in error message, got: {err}"
        );
    });
}

#[test]
fn b69_a36_chinese_signs_resolve_from_fallback_font() -> Result<(), String> {
    with_windows_text_system(|text_system| {
        let base_font = Font::default();
        let base_font_id = text_system.resolve_font(&base_font);
        let report = check_line_glyphs(text_system, CHINESE_SIGNS, base_font, px(TEXT_SIZE_BODY))?;
        assert_fallback_range(&report, base_font_id, 0, CHINESE_SIGNS)
    })
}

#[test]
fn b69_a36_emoji_resolves_from_color_fallback_font() -> Result<(), String> {
    with_windows_text_system(|text_system| {
        let base_font = Font::default();
        let base_font_id = text_system.resolve_font(&base_font);
        let report = check_line_glyphs(text_system, EMOJI_SIGN, base_font, px(TEXT_SIZE_BODY))?;
        assert_emoji_fallback(&report, base_font_id, 0)
    })
}

#[test]
fn b69_a36_mixed_line_with_latin_chinese_and_emoji() -> Result<(), String> {
    with_windows_text_system(|text_system| {
        for font in mixed_test_fonts() {
            check_mixed_line_for_font(text_system, font)?;
        }
        Ok(())
    })
}

#[test]
fn b69_a36_long_mixed_line_wider_than_window_has_no_empty_box() -> Result<(), String> {
    with_windows_text_system(|text_system| {
        let long_line = [MIXED_LINE; LONG_LINE_REPEAT_COUNT].join(" ");
        let report =
            check_line_glyphs(text_system, &long_line, Font::default(), px(TEXT_SIZE_BODY))?;
        let window_width = px(WINDOW_DEFAULT_WIDTH as f32);
        if report.width <= window_width {
            return Err(format!(
                "expected line width {:?} above window width {window_width:?}",
                report.width
            ));
        }
        Ok(())
    })
}

#[test]
fn b69_a36_parsed_answer_markdown_lines_have_no_empty_box() -> Result<(), String> {
    with_windows_text_system(|text_system| {
        let parsed = parse_message_text(MARKDOWN_ANSWER, false);
        let mut lines = Vec::new();
        collect_block_lines(&parsed.blocks, &mut lines);
        let has_unicode_line = lines
            .iter()
            .any(|(line, _)| line.contains(CHINESE_SIGNS) && line.contains(EMOJI_SIGN));
        if !has_unicode_line {
            return Err("parsed markdown answer missed the Chinese and emoji line".to_string());
        }
        for (line, font) in lines {
            check_line_glyphs(text_system, &line, font, px(TEXT_SIZE_BODY))?;
        }
        Ok(())
    })
}
