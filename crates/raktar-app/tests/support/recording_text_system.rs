#![allow(dead_code)]
//! Shared recording PlatformTextSystem for GPUI screen assertions in tests.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use gpui::{
    Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, FontStyle, FontWeight, GlyphId, Hsla,
    LineLayout, Pixels, PlatformTextSystem, Point, RenderGlyphParams, Result, ShapedGlyph,
    ShapedGlyphs, ShapedRun, Size, TestAppContext, TestDispatcher, TextRenderingMode, point, px,
    size,
};

const UNITS_PER_EM: u32 = 1000;
const ASCENT: f32 = 1025.0;
const DESCENT: f32 = -275.0;
const UNDERLINE_POS: f32 = -95.0;
const UNDERLINE_THICK: f32 = 60.0;
const CAP_HEIGHT: f32 = 698.0;
const X_HEIGHT: f32 = 516.0;
const ADVANCE_BMP: f32 = 600.0;
const ADVANCE_WIDE: f32 = 1200.0;
const MAX_BMP_SCALAR: u32 = 0xFFFF;
const MAX_PALETTE_SLOTS: usize = 255;
const COLOR_TOL: f32 = 0.01;
const DISPATCHER_SEED: u64 = 0;

#[derive(Clone, Debug)]
pub struct RecordedFontRun {
    pub text: String,
    pub font_id: FontId,
    pub font: Font,
    pub range: Range<usize>,
}

#[derive(Clone, Debug)]
pub struct RecordedLine {
    pub text: String,
    pub font_size: Pixels,
    pub runs: Vec<RecordedFontRun>,
}

#[derive(Clone, Debug)]
pub struct RecordedGlyph {
    pub ch: Option<char>,
    pub font_id: FontId,
    pub font: Font,
    pub color: Option<Hsla>,
}

#[derive(Default)]
struct RecordingState {
    fonts: Vec<Font>,
    color_palette: Vec<Hsla>,
    lines: Vec<RecordedLine>,
    painted_colors: Vec<Hsla>,
    painted_glyphs: Vec<RecordedGlyph>,
}

/// PlatformTextSystem that records laid-out lines, FontRuns, resolved Fonts, and painted glyph colors.
#[derive(Default)]
pub struct RecordingTextSystem {
    state: Mutex<RecordingState>,
}

/// Build a TestAppContext backed by a fresh shared RecordingTextSystem.
pub fn test_context(name: &'static str) -> (Arc<RecordingTextSystem>, TestAppContext) {
    let recorder = Arc::new(RecordingTextSystem::default());
    let platform_text: Arc<dyn PlatformTextSystem> = recorder.clone();
    let cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(DISPATCHER_SEED),
        Some(name),
        platform_text,
    );
    (recorder, cx)
}

pub fn hsla_near(a: Hsla, b: Hsla) -> bool {
    (a.h - b.h).abs() <= COLOR_TOL
        && (a.s - b.s).abs() <= COLOR_TOL
        && (a.l - b.l).abs() <= COLOR_TOL
        && (a.a - b.a).abs() <= COLOR_TOL
}

impl RecordingTextSystem {
    /// Clear captured lines and painted glyph records while keeping interned FontIds and color slots.
    pub fn clear(&self) {
        let mut state = self.state.lock().expect("recording text state lock");
        state.lines.clear();
        state.painted_colors.clear();
        state.painted_glyphs.clear();
    }

    pub fn lines(&self) -> Vec<RecordedLine> {
        self.state
            .lock()
            .expect("recording text state lock")
            .lines
            .clone()
    }

    pub fn painted_colors(&self) -> Vec<Hsla> {
        self.state
            .lock()
            .expect("recording text state lock")
            .painted_colors
            .clone()
    }

    pub fn painted_glyphs(&self) -> Vec<RecordedGlyph> {
        self.state
            .lock()
            .expect("recording text state lock")
            .painted_glyphs
            .clone()
    }

    pub fn has_line(&self, expected: &str) -> bool {
        self.lines().iter().any(|line| line.text == expected)
    }

    pub fn has_line_containing(&self, needle: &str) -> bool {
        self.lines().iter().any(|line| line.text.contains(needle))
    }

    pub fn has_line_with_min_runs(&self, expected: &str, min_runs: usize) -> bool {
        self.lines()
            .iter()
            .any(|line| line.text == expected && line.runs.len() >= min_runs)
    }

    pub fn has_run_with_style(
        &self,
        snippet: &str,
        weight: Option<FontWeight>,
        style: Option<FontStyle>,
    ) -> bool {
        self.lines().iter().any(|line| {
            line.runs.iter().any(|run| {
                run.text.contains(snippet)
                    && weight.is_none_or(|w| run.font.weight == w)
                    && style.is_none_or(|s| run.font.style == s)
            })
        })
    }

    pub fn has_painted_color(&self, expected: Hsla) -> bool {
        self.painted_colors()
            .into_iter()
            .any(|color| hsla_near(color, expected))
    }

    pub fn has_painted_glyph_color(&self, ch: char, expected: Hsla) -> bool {
        self.painted_glyphs().into_iter().any(|glyph| {
            glyph.ch == Some(ch) && glyph.color.is_some_and(|color| hsla_near(color, expected))
        })
    }

    fn font_for_locked(fonts: &[Font], font_id: FontId) -> Font {
        font_id
            .0
            .checked_sub(1)
            .and_then(|index| fonts.get(index))
            .cloned()
            .unwrap_or_default()
    }
}

fn shape_slice(
    slice: &str,
    base_offset: usize,
    em_width: Pixels,
    position: &mut Pixels,
) -> ShapedGlyphs {
    let mut glyphs = Vec::with_capacity(slice.chars().count());
    for (rel_ix, ch) in slice.char_indices() {
        let wide = ch.len_utf16() == 2;
        glyphs.push(ShapedGlyph {
            id: GlyphId(ch as u32),
            position: point(*position, px(0.0)),
            index: base_offset + rel_ix,
            is_emoji: wide,
        });
        *position += if wide { em_width * 2.0 } else { em_width };
    }
    ShapedGlyphs::from_vec(glyphs)
}

impl PlatformTextSystem for RecordingTextSystem {
    fn add_fonts(&self, _fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        Ok(())
    }

    fn all_font_names(&self) -> Vec<String> {
        Vec::new()
    }

    fn font_id(&self, descriptor: &Font) -> Result<FontId> {
        let mut state = self.state.lock().expect("recording text state lock");
        if let Some(index) = state.fonts.iter().position(|font| font == descriptor) {
            return Ok(FontId(index + 1));
        }
        state.fonts.push(descriptor.clone());
        Ok(FontId(state.fonts.len()))
    }

    fn font_metrics(&self, _font_id: FontId) -> FontMetrics {
        FontMetrics {
            units_per_em: UNITS_PER_EM,
            ascent: ASCENT,
            descent: DESCENT,
            line_gap: 0.0,
            underline_position: UNDERLINE_POS,
            underline_thickness: UNDERLINE_THICK,
            cap_height: CAP_HEIGHT,
            x_height: X_HEIGHT,
            bounding_box: Bounds {
                origin: Point {
                    x: -260.0,
                    y: -245.0,
                },
                size: size(1501.0, 1364.0),
            },
        }
    }

    fn typographic_bounds(&self, _font_id: FontId, _glyph_id: GlyphId) -> Result<Bounds<f32>> {
        Ok(Bounds {
            origin: Point { x: 54.0, y: 0.0 },
            size: size(392.0, 528.0),
        })
    }

    fn advance(&self, _font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        let units = if glyph_id.0 > MAX_BMP_SCALAR {
            ADVANCE_WIDE
        } else {
            ADVANCE_BMP
        };
        Ok(size(units, 0.0))
    }

    fn glyph_for_char(&self, _font_id: FontId, ch: char) -> Option<GlyphId> {
        Some(GlyphId(ch as u32))
    }

    fn glyph_dilation_for_color(&self, color: Hsla) -> u8 {
        let mut state = self.state.lock().expect("recording text state lock");
        state.painted_colors.push(color);
        if let Some(index) = state.color_palette.iter().position(|seen| *seen == color) {
            return u8::try_from(index).unwrap_or(u8::MAX);
        }
        if state.color_palette.len() < MAX_PALETTE_SLOTS {
            let index = state.color_palette.len();
            state.color_palette.push(color);
            return u8::try_from(index).unwrap_or(u8::MAX);
        }
        u8::MAX
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        let mut state = self.state.lock().expect("recording text state lock");
        let font = Self::font_for_locked(&state.fonts, params.font_id);
        let color = state.color_palette.get(params.dilation as usize).copied();
        state.painted_glyphs.push(RecordedGlyph {
            ch: char::from_u32(params.glyph_id.0),
            font_id: params.font_id,
            font,
            color,
        });
        Ok(Default::default())
    }

    fn rasterize_glyph(
        &self,
        _params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        Ok((raster_bounds.size, Vec::new()))
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        let em_width = font_size * (ADVANCE_BMP / UNITS_PER_EM as f32);
        let mut position = px(0.0);
        let mut offset = 0usize;
        let mut shaped_runs = Vec::with_capacity(runs.len());
        let mut recorded_runs = Vec::with_capacity(runs.len());
        let mut state = self.state.lock().expect("recording text state lock");
        for run in runs {
            let end = offset.saturating_add(run.len).min(text.len());
            let slice = text.get(offset..end).unwrap_or("");
            let font = Self::font_for_locked(&state.fonts, run.font_id);
            recorded_runs.push(RecordedFontRun {
                text: slice.to_string(),
                font_id: run.font_id,
                font,
                range: offset..end,
            });
            let glyphs = shape_slice(slice, offset, em_width, &mut position);
            if !glyphs.is_empty() {
                shaped_runs.push(ShapedRun {
                    font_id: run.font_id,
                    glyphs,
                });
            }
            offset = end;
        }
        state.lines.push(RecordedLine {
            text: text.to_string(),
            font_size,
            runs: recorded_runs,
        });
        LineLayout {
            font_size,
            width: if shaped_runs.is_empty() {
                px(0.0)
            } else {
                position
            },
            ascent: font_size * (ASCENT / UNITS_PER_EM as f32),
            descent: font_size * (DESCENT / UNITS_PER_EM as f32),
            runs: shaped_runs,
            len: text.len(),
        }
    }

    fn recommended_rendering_mode(
        &self,
        _font_id: FontId,
        _font_size: Pixels,
    ) -> TextRenderingMode {
        TextRenderingMode::Grayscale
    }
}
