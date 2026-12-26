//! Picture checks proving bold, italic and monospace font rendering in step 2.

use std::path::Path;

use raktar_app::theme::{COMPOSER_ROW_HEIGHT, LIGHT_PALETTE, SIDEBAR_WIDTH, TOP_BAR_HEIGHT};

use crate::checks::LIGHT_BORDER;
use crate::image::{Rgb, RgbImage, WindowRect};
use crate::load_png;

const LIGHT_CODE_BACKGROUND: Rgb = Rgb::from_hex(LIGHT_PALETTE.code_background);

const TIMELINE_INSET_X: u32 = 16;
const TIMELINE_INSET_TOP: u32 = 16;
const TIMELINE_BOTTOM_PAD: u32 = COMPOSER_ROW_HEIGHT as u32 + 80;

const BORDER_TOLERANCE: u8 = 4;
const CODE_BG_TOLERANCE: u8 = 4;
const MIN_CODE_BOX_WIDTH: u32 = 300;
const MIN_CODE_BOX_HEIGHT: u32 = 70;
const MIN_CODE_BG_MATCH_RATIO: f64 = 0.70;
const CODE_INTERIOR_PAD_X: u32 = 4;
const CODE_INTERIOR_PAD_Y: u32 = 4;
const CODE_BG_STEP_X: u32 = 16;
const CODE_BG_STEP_Y: u32 = 8;
const CODE_HEADER_SKIP_PX: u32 = 50;
const CODE_INK_DIFF_MIN: u8 = 30;
const FONT_PROOF_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

const LINE_INK_LUM_MAX: f64 = 215.0;
const MAX_BORDER_PIXELS_IN_TEXT_ROW: usize = 400;
const BAND_MERGE_GAP: u32 = 3;
const WORD_GAP_MIN: u32 = 3;
const MIN_LINE1_WORDS: usize = 9;

const DARKNESS_LUM_BASE: f64 = 245.0;
const DARKNESS_FLOOR: f64 = 0.10;
const X_HEIGHT_ROW_FRACTION: f64 = 0.55;
const STEM_EDGE_THRESHOLD: f64 = 0.25;

const SLANT_SHIFT_Y_MIN: usize = 5;
const SLANT_SHIFT_Y_MAX: usize = 8;
const SLANT_SHIFT_X_MIN: usize = 1;
const SLANT_SHIFT_X_MAX: usize = 2;

const BOLD_WORD_INDEX: usize = 3;
const ITALIC_WORD_INDEX: usize = 4;
const BOLD_NORMAL_INDICES: [usize; 3] = [0, 1, 2];
const ITALIC_NORMAL_INDICES: [usize; 4] = [0, 1, 2, 7];

const MIN_BOLD_INK_RATIO: f64 = 1.35;
const MIN_BOLD_STEM_RATIO: f64 = 1.30;
const MIN_ITALIC_SLANT: f64 = 0.08;
const MIN_ITALIC_SLANT_DELTA: f64 = 0.10;
const MIN_CODE_INDENT_RATIO: f64 = 0.32;
const MIN_CODE_EXTENT_RATIO: f64 = 1.90;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step2FontReport {
    pub bold_ink_ratio: f64,
    pub bold_stem_ratio: f64,
    pub italic_slant: f64,
    pub normal_slant: f64,
    pub code_indent_ratio: f64,
    pub code_extent_ratio: f64,
}

impl Step2FontReport {
    pub fn format_summary(&self) -> String {
        let slant_delta = self.italic_slant - self.normal_slant;
        format!(
            "bold_ink_ratio={:.2} bold_stem_ratio={:.2} italic_slant={:+.3} normal_slant={:+.3} slant_delta={:+.3} code_indent_ratio={:.3} code_extent_ratio={:.3}",
            self.bold_ink_ratio,
            self.bold_stem_ratio,
            self.italic_slant,
            self.normal_slant,
            slant_delta,
            self.code_indent_ratio,
            self.code_extent_ratio,
        )
    }
}

#[derive(Clone, Copy, Debug)]
struct Region {
    x0: u32,
    x1: u32,
    y0: u32,
    y1: u32,
}

fn word_at(words: &[WordSpan], idx: usize) -> Result<WordSpan, String> {
    words
        .get(idx)
        .copied()
        .ok_or_else(|| format!("missing word index {idx}"))
}

#[derive(Clone, Copy, Debug)]
struct HorizontalSpan {
    y: u32,
    x0: u32,
    x1: u32,
}

#[derive(Clone, Copy, Debug)]
struct VerticalBand {
    y0: u32,
    y1: u32,
}

#[derive(Clone, Copy, Debug)]
struct WordSpan {
    x0: u32,
    x1: u32,
}

struct DarknessGrid {
    width: usize,
    height: usize,
    values: Vec<f64>,
}

impl DarknessGrid {
    fn from_word(crop: &RgbImage, band: VerticalBand, word: WordSpan) -> Self {
        let width = (word.x1.saturating_sub(word.x0) + 1) as usize;
        let height = (band.y1.saturating_sub(band.y0) + 1) as usize;
        let mut values = Vec::with_capacity(width.saturating_mul(height));
        for y in band.y0..=band.y1 {
            for x in word.x0..=word.x1 {
                let darkness = crop.pixel(x, y).map_or(0.0, pixel_darkness);
                values.push(darkness);
            }
        }
        Self {
            width,
            height,
            values,
        }
    }

    fn get(&self, x: usize, y: usize) -> f64 {
        if x >= self.width || y >= self.height {
            return 0.0;
        }
        let idx = y.saturating_mul(self.width).saturating_add(x);
        self.values.get(idx).copied().unwrap_or(0.0)
    }

    fn total_ink(&self) -> f64 {
        self.values.iter().sum()
    }
}

struct BoldMetrics {
    ink_per_col: f64,
    stem_width: f64,
}

struct Line1Words {
    band: VerticalBand,
    words: Vec<WordSpan>,
}

pub fn verify_step2_answer_fonts(path: &Path, rect: WindowRect) -> Result<String, String> {
    let image = load_png(path)?;
    let report = check_step2_answer_fonts(&image, rect)?;
    Ok(report.format_summary())
}

pub fn wait_step2_answer_fonts(
    cfg: &crate::walk_steps::WalkConfig,
    win: &crate::backend::WindowInfo,
    answer_png: &Path,
) -> Result<String, String> {
    if let Ok(summary) = verify_step2_answer_fonts(answer_png, win.rect) {
        return Ok(summary);
    }
    crate::walk_lifecycle::wait_until("step 2 answer fonts painted", FONT_PROOF_TIMEOUT, || {
        cfg.backend.screenshot(answer_png)?;
        verify_step2_answer_fonts(answer_png, win.rect)
    })
}

fn record_check(res: Result<(f64, f64), String>, errors: &mut Vec<String>) -> Option<(f64, f64)> {
    match res {
        Ok(pair) => Some(pair),
        Err(msg) => {
            errors.push(msg);
            None
        }
    }
}

pub fn check_step2_answer_fonts(
    image: &RgbImage,
    rect: WindowRect,
) -> Result<Step2FontReport, String> {
    let (crop, code_box) = locate_code_block(image, rect)?;
    let line1 = find_line1_words(&crop, timeline_region(&crop)?, code_box.y0)?;
    let mut errors = Vec::new();
    let bold = record_check(eval_bold_text(&crop, &line1), &mut errors);
    let italic = record_check(eval_italic_text(&crop, &line1), &mut errors);
    let code = record_check(eval_monospace_code(&crop, code_box), &mut errors);
    match (bold, italic, code) {
        (Some((bi, bs)), Some((is, ns)), Some((ci, ce))) => Ok(Step2FontReport {
            bold_ink_ratio: bi,
            bold_stem_ratio: bs,
            italic_slant: is,
            normal_slant: ns,
            code_indent_ratio: ci,
            code_extent_ratio: ce,
        }),
        _ => Err(errors.join(" | ")),
    }
}

#[cfg(test)]
pub fn check_answer_bold_text(image: &RgbImage, rect: WindowRect) -> Result<(f64, f64), String> {
    let (crop, code_box) = locate_code_block(image, rect)?;
    let line1 = find_line1_words(&crop, timeline_region(&crop)?, code_box.y0)?;
    eval_bold_text(&crop, &line1)
}

#[cfg(test)]
pub fn check_answer_italic_text(image: &RgbImage, rect: WindowRect) -> Result<(f64, f64), String> {
    let (crop, code_box) = locate_code_block(image, rect)?;
    let line1 = find_line1_words(&crop, timeline_region(&crop)?, code_box.y0)?;
    eval_italic_text(&crop, &line1)
}

#[cfg(test)]
pub fn check_answer_monospace_code(
    image: &RgbImage,
    rect: WindowRect,
) -> Result<(f64, f64), String> {
    let (crop, code_box) = locate_code_block(image, rect)?;
    eval_monospace_code(&crop, code_box)
}

fn locate_code_block(image: &RgbImage, rect: WindowRect) -> Result<(RgbImage, Region), String> {
    let (crop, _, _) = image.crop_window(rect).map_err(|e| e.to_string())?;
    let region = timeline_region(&crop)?;
    let code_box = find_code_block_box(&crop, region)?;
    Ok((crop, code_box))
}

fn timeline_region(crop: &RgbImage) -> Result<Region, String> {
    let x0 = (SIDEBAR_WIDTH as u32 + TIMELINE_INSET_X).min(crop.width());
    let x1 = crop.width().saturating_sub(TIMELINE_INSET_X);
    let y0 = (TOP_BAR_HEIGHT as u32 + TIMELINE_INSET_TOP).min(crop.height());
    let y1 = crop.height().saturating_sub(TIMELINE_BOTTOM_PAD);
    if x1 <= x0 || y1 <= y0 {
        return Err(format!(
            "timeline region empty for {}x{}",
            crop.width(),
            crop.height()
        ));
    }
    Ok(Region { x0, x1, y0, y1 })
}

fn find_code_block_box(crop: &RgbImage, region: Region) -> Result<Region, String> {
    let mut spans = Vec::new();
    for y in region.y0..region.y1 {
        if let Some(span) = longest_border_span(crop, y, region.x0, region.x1) {
            spans.push(span);
        }
    }
    for (idx, &top) in spans.iter().enumerate() {
        for &bot in spans.iter().skip(idx + 1) {
            let height = bot.y.saturating_sub(top.y);
            if height < MIN_CODE_BOX_HEIGHT {
                continue;
            }
            let x0 = top.x0.max(bot.x0);
            let x1 = top.x1.min(bot.x1);
            if x1.saturating_sub(x0) + 1 < MIN_CODE_BOX_WIDTH {
                continue;
            }
            let candidate = Region {
                x0,
                x1,
                y0: top.y,
                y1: bot.y,
            };
            if interior_matches_code_bg(crop, candidate) {
                return Ok(candidate);
            }
        }
    }
    Err(format!(
        "code block box not found in timeline (border_spans={})",
        spans.len()
    ))
}

fn longest_border_span(crop: &RgbImage, y: u32, x0: u32, x1: u32) -> Option<HorizontalSpan> {
    let mut best: Option<(u32, u32)> = None;
    let mut run_start: Option<u32> = None;
    for x in x0..x1 {
        let is_border = crop
            .pixel(x, y)
            .is_some_and(|p| p.is_close(LIGHT_BORDER, BORDER_TOLERANCE));
        if is_border {
            if run_start.is_none() {
                run_start = Some(x);
            }
        } else if let Some(start) = run_start.take() {
            best = pick_wider_span(best, start, x.saturating_sub(1));
        }
    }
    if let Some(start) = run_start {
        best = pick_wider_span(best, start, x1.saturating_sub(1));
    }
    let (bx0, bx1) = best?;
    if bx1.saturating_sub(bx0) + 1 >= MIN_CODE_BOX_WIDTH {
        Some(HorizontalSpan {
            y,
            x0: bx0,
            x1: bx1,
        })
    } else {
        None
    }
}

fn pick_wider_span(best: Option<(u32, u32)>, start: u32, end: u32) -> Option<(u32, u32)> {
    let new_len = end.saturating_sub(start) + 1;
    match best {
        Some((bx0, bx1)) if bx1.saturating_sub(bx0) + 1 >= new_len => Some((bx0, bx1)),
        _ => Some((start, end)),
    }
}

fn interior_matches_code_bg(crop: &RgbImage, box_region: Region) -> bool {
    let x_start = box_region.x0.saturating_add(CODE_INTERIOR_PAD_X);
    let x_end = box_region.x1.saturating_sub(CODE_INTERIOR_PAD_X);
    let y_start = box_region.y0.saturating_add(CODE_INTERIOR_PAD_Y);
    let y_end = box_region.y1.saturating_sub(CODE_INTERIOR_PAD_Y);
    let mut hits = 0usize;
    let mut total = 0usize;
    let mut y = y_start;
    while y < y_end {
        let mut x = x_start;
        while x < x_end {
            total += 1;
            if crop
                .pixel(x, y)
                .is_some_and(|p| p.is_close(LIGHT_CODE_BACKGROUND, CODE_BG_TOLERANCE))
            {
                hits += 1;
            }
            x = x.saturating_add(CODE_BG_STEP_X);
        }
        y = y.saturating_add(CODE_BG_STEP_Y);
    }
    total > 0 && (hits as f64 / total as f64) >= MIN_CODE_BG_MATCH_RATIO
}

fn find_line1_words(crop: &RgbImage, region: Region, code_top: u32) -> Result<Line1Words, String> {
    let mut ink_rows = Vec::new();
    for y in region.y0..code_top {
        if row_has_text_ink(crop, y, region.x0, region.x1) {
            ink_rows.push(y);
        }
    }
    let bands = merge_bands(&ink_rows, BAND_MERGE_GAP);
    for band in bands {
        let words = split_words(crop, band, region.x0, region.x1);
        if words.len() >= MIN_LINE1_WORDS {
            return Ok(Line1Words { band, words });
        }
    }
    Err(format!(
        "answer line 1 with at least {MIN_LINE1_WORDS} words not found above y={code_top}"
    ))
}

fn row_has_text_ink(crop: &RgbImage, y: u32, x0: u32, x1: u32) -> bool {
    let mut border_pixels = 0usize;
    let mut has_dark = false;
    for x in x0..x1 {
        let Some(p) = crop.pixel(x, y) else {
            continue;
        };
        if p.is_close(LIGHT_BORDER, BORDER_TOLERANCE) {
            border_pixels += 1;
        }
        if luminance(p) < LINE_INK_LUM_MAX {
            has_dark = true;
        }
    }
    has_dark && border_pixels < MAX_BORDER_PIXELS_IN_TEXT_ROW
}

fn merge_bands(rows: &[u32], max_blank_gap: u32) -> Vec<VerticalBand> {
    let mut bands: Vec<VerticalBand> = Vec::new();
    for &y in rows {
        if let Some(last) = bands.last_mut()
            && y <= last.y1.saturating_add(max_blank_gap).saturating_add(1)
        {
            last.y1 = y;
        } else {
            bands.push(VerticalBand { y0: y, y1: y });
        }
    }
    bands
}

fn split_words(crop: &RgbImage, band: VerticalBand, x0: u32, x1: u32) -> Vec<WordSpan> {
    let mut words: Vec<WordSpan> = Vec::new();
    for x in x0..x1 {
        let has_ink = (band.y0..=band.y1).any(|y| {
            crop.pixel(x, y)
                .is_some_and(|p| luminance(p) < LINE_INK_LUM_MAX)
        });
        if !has_ink {
            continue;
        }
        if let Some(last) = words.last_mut()
            && x <= last.x1.saturating_add(WORD_GAP_MIN)
        {
            last.x1 = x;
        } else {
            words.push(WordSpan { x0: x, x1: x });
        }
    }
    words
}

fn eval_bold_text(crop: &RgbImage, line1: &Line1Words) -> Result<(f64, f64), String> {
    let bold = measure_bold_metrics(crop, line1.band, word_at(&line1.words, BOLD_WORD_INDEX)?)?;
    let (mut normal_ink_sum, mut normal_stem_sum) = (0.0, 0.0);
    for idx in BOLD_NORMAL_INDICES {
        let metrics = measure_bold_metrics(crop, line1.band, word_at(&line1.words, idx)?)?;
        normal_ink_sum += metrics.ink_per_col;
        normal_stem_sum += metrics.stem_width;
    }
    let count = BOLD_NORMAL_INDICES.len() as f64;
    let normal_ink = normal_ink_sum / count;
    let normal_stem = normal_stem_sum / count;
    if normal_ink <= f64::EPSILON || normal_stem <= f64::EPSILON {
        return Err(format!(
            "bold baseline invalid normal_ink={normal_ink:.3} normal_stem={normal_stem:.3}"
        ));
    }
    let ink_ratio = bold.ink_per_col / normal_ink;
    let stem_ratio = bold.stem_width / normal_stem;
    if ink_ratio < MIN_BOLD_INK_RATIO || stem_ratio < MIN_BOLD_STEM_RATIO {
        return Err(format!(
            "bold check failed ink_ratio={ink_ratio:.2} (min {MIN_BOLD_INK_RATIO:.2}) stem_ratio={stem_ratio:.2} (min {MIN_BOLD_STEM_RATIO:.2}) bold_ink={:.2} normal_ink={normal_ink:.2} bold_stem={:.2} normal_stem={normal_stem:.2}",
            bold.ink_per_col, bold.stem_width,
        ));
    }
    Ok((ink_ratio, stem_ratio))
}

fn measure_bold_metrics(
    crop: &RgbImage,
    band: VerticalBand,
    word: WordSpan,
) -> Result<BoldMetrics, String> {
    let grid = DarknessGrid::from_word(crop, band, word);
    if grid.width == 0 || grid.height == 0 {
        return Err("empty word grid for bold check".to_string());
    }
    let ink_per_col = grid.total_ink() / grid.width as f64;
    let row_totals: Vec<f64> = (0..grid.height)
        .map(|y| (0..grid.width).map(|x| grid.get(x, y)).sum())
        .collect();
    let max_row = row_totals.iter().copied().fold(0.0_f64, f64::max);
    let threshold = X_HEIGHT_ROW_FRACTION * max_row;
    let (mut xh_ink, mut xh_runs) = (0.0, 0usize);
    for (y, &row_total) in row_totals.iter().enumerate() {
        if row_total < threshold || row_total <= 0.0 {
            continue;
        }
        xh_ink += row_total;
        xh_runs += count_rising_runs(&grid, y);
    }
    if xh_runs == 0 {
        return Err("bold check found zero x-height stroke runs".to_string());
    }
    Ok(BoldMetrics {
        ink_per_col,
        stem_width: xh_ink / xh_runs as f64,
    })
}

fn count_rising_runs(grid: &DarknessGrid, y: usize) -> usize {
    let mut runs = 0usize;
    let mut prev = 0.0;
    for x in 0..grid.width {
        let cur = grid.get(x, y);
        if cur >= STEM_EDGE_THRESHOLD && prev < STEM_EDGE_THRESHOLD {
            runs += 1;
        }
        prev = cur;
    }
    runs
}

fn eval_italic_text(crop: &RgbImage, line1: &Line1Words) -> Result<(f64, f64), String> {
    let italic_slant =
        measure_slant_asym(crop, line1.band, word_at(&line1.words, ITALIC_WORD_INDEX)?)?;
    let mut normal_sum = 0.0;
    for idx in ITALIC_NORMAL_INDICES {
        normal_sum += measure_slant_asym(crop, line1.band, word_at(&line1.words, idx)?)?;
    }
    let normal_slant = normal_sum / ITALIC_NORMAL_INDICES.len() as f64;
    let delta = italic_slant - normal_slant;
    if italic_slant < MIN_ITALIC_SLANT || delta < MIN_ITALIC_SLANT_DELTA {
        return Err(format!(
            "italic check failed italic_slant={italic_slant:+.3} (min {MIN_ITALIC_SLANT:.2}) normal_slant={normal_slant:+.3} delta={delta:+.3} (min {MIN_ITALIC_SLANT_DELTA:.2})"
        ));
    }
    Ok((italic_slant, normal_slant))
}

fn measure_slant_asym(crop: &RgbImage, band: VerticalBand, word: WordSpan) -> Result<f64, String> {
    let grid = DarknessGrid::from_word(crop, band, word);
    let mut right_corr = 0.0;
    let mut left_corr = 0.0;
    for shift_y in SLANT_SHIFT_Y_MIN..=SLANT_SHIFT_Y_MAX {
        let y_limit = grid.height.saturating_sub(shift_y);
        for shift_x in SLANT_SHIFT_X_MIN..=SLANT_SHIFT_X_MAX {
            for y in 0..y_limit {
                for x in 0..grid.width {
                    let bottom = grid.get(x, y + shift_y);
                    if x + shift_x < grid.width {
                        right_corr += grid.get(x + shift_x, y) * bottom;
                    }
                    if x >= shift_x {
                        left_corr += grid.get(x - shift_x, y) * bottom;
                    }
                }
            }
        }
    }
    let denom = right_corr + left_corr;
    if denom <= f64::EPSILON {
        return Err(format!(
            "italic check has zero slant correlation for word x={}..{}",
            word.x0, word.x1
        ));
    }
    Ok((right_corr - left_corr) / denom)
}

fn eval_monospace_code(crop: &RgbImage, code_box: Region) -> Result<(f64, f64), String> {
    let x0 = code_box.x0.saturating_add(CODE_INTERIOR_PAD_X);
    let x1 = code_box.x1.saturating_sub(CODE_INTERIOR_PAD_X);
    let y_start = code_box.y0.saturating_add(CODE_HEADER_SKIP_PX);
    let mut ink_rows = Vec::new();
    for y in y_start..code_box.y1 {
        if row_has_code_ink(crop, y, x0, x1) {
            ink_rows.push(y);
        }
    }
    let bands = merge_bands(&ink_rows, BAND_MERGE_GAP);
    let (Some(&band1), Some(&band2)) = (bands.first(), bands.get(1)) else {
        return Err(format!(
            "code block body needs at least 2 text lines below y={y_start} (found {})",
            bands.len()
        ));
    };
    let (l1_x0, l1_x1) = band_horizontal_bounds(crop, band1, x0, x1)?;
    let (l2_x0, l2_x1) = band_horizontal_bounds(crop, band2, x0, x1)?;
    let line1_width = l1_x1.saturating_sub(l1_x0) + 1;
    let indent = l2_x0.saturating_sub(l1_x0);
    let line2_extent = l2_x1.saturating_sub(l1_x0) + 1;
    let indent_ratio = indent as f64 / line1_width as f64;
    let extent_ratio = line2_extent as f64 / line1_width as f64;
    if indent_ratio < MIN_CODE_INDENT_RATIO || extent_ratio < MIN_CODE_EXTENT_RATIO {
        return Err(format!(
            "monospace check failed indent={indent} line1_width={line1_width} line2_extent={line2_extent} indent_ratio={indent_ratio:.3} (min {MIN_CODE_INDENT_RATIO:.2}) extent_ratio={extent_ratio:.3} (min {MIN_CODE_EXTENT_RATIO:.2})"
        ));
    }
    Ok((indent_ratio, extent_ratio))
}

fn row_has_code_ink(crop: &RgbImage, y: u32, x0: u32, x1: u32) -> bool {
    (x0..x1).any(|x| {
        crop.pixel(x, y)
            .is_some_and(|p| max_channel_diff(p, LIGHT_CODE_BACKGROUND) >= CODE_INK_DIFF_MIN)
    })
}

fn band_horizontal_bounds(
    crop: &RgbImage,
    band: VerticalBand,
    x0: u32,
    x1: u32,
) -> Result<(u32, u32), String> {
    let mut min_x = u32::MAX;
    let mut max_x = 0u32;
    let mut found = false;
    for y in band.y0..=band.y1 {
        for x in x0..x1 {
            if crop
                .pixel(x, y)
                .is_some_and(|p| max_channel_diff(p, LIGHT_CODE_BACKGROUND) >= CODE_INK_DIFF_MIN)
            {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                found = true;
            }
        }
    }
    if !found {
        return Err(format!(
            "code text band y={}..{} contains no ink",
            band.y0, band.y1
        ));
    }
    Ok((min_x, max_x))
}

fn max_channel_diff(a: Rgb, b: Rgb) -> u8 {
    a.r.abs_diff(b.r)
        .max(a.g.abs_diff(b.g))
        .max(a.b.abs_diff(b.b))
}

fn luminance(p: Rgb) -> f64 {
    0.299 * f64::from(p.r) + 0.587 * f64::from(p.g) + 0.114 * f64::from(p.b)
}

fn pixel_darkness(p: Rgb) -> f64 {
    let raw = ((DARKNESS_LUM_BASE - luminance(p)) / DARKNESS_LUM_BASE).max(0.0);
    if raw < DARKNESS_FLOOR { 0.0 } else { raw }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{DARK_INK, RECT_1X, paint_rect, painted_workspace_image};

    const GLYPH_HEIGHT: u32 = 12;
    const WORD_SPACING: u32 = 6;
    const CODE_BOX_WIDTH: u32 = 600;
    const CODE_BOX_HEIGHT: u32 = 140;

    fn build_scene(bold_word: bool, italic_word: bool, monospace_code: bool) -> RgbImage {
        let mut img = painted_workspace_image();
        let line_y = TOP_BAR_HEIGHT as u32 + 100;
        let mut cursor_x = SIDEBAR_WIDTH as u32 + 40;
        for idx in 0..11usize {
            let width = if idx == BOLD_WORD_INDEX && bold_word {
                draw_bold_word(&mut img, cursor_x, line_y);
                11
            } else if idx == ITALIC_WORD_INDEX && italic_word {
                draw_slanted_word(&mut img, cursor_x, line_y);
                12
            } else {
                draw_normal_word(&mut img, cursor_x, line_y);
                10
            };
            cursor_x += width + WORD_SPACING;
        }
        draw_code_block(&mut img, monospace_code);
        img
    }

    fn draw_normal_word(img: &mut RgbImage, x0: u32, y0: u32) {
        for stem_dx in [0u32, 3, 6, 9] {
            paint_rect(img, x0 + stem_dx, y0, 1, GLYPH_HEIGHT, DARK_INK);
        }
        // Symmetric serifs keep slant correlation nonzero and centered at zero.
        for serif_dx in [2u32, 4] {
            paint_rect(img, x0 + serif_dx, y0, 1, 1, DARK_INK);
            paint_rect(img, x0 + serif_dx, y0 + GLYPH_HEIGHT - 1, 1, 1, DARK_INK);
        }
    }

    fn draw_bold_word(img: &mut RgbImage, x0: u32, y0: u32) {
        for stem_dx in [0u32, 3, 6, 9] {
            paint_rect(img, x0 + stem_dx, y0, 2, GLYPH_HEIGHT, DARK_INK);
        }
    }

    fn draw_slanted_word(img: &mut RgbImage, x0: u32, y0: u32) {
        for stem_dx in [0u32, 3, 6, 9] {
            for dy in 0..GLYPH_HEIGHT {
                let lean = (GLYPH_HEIGHT - 1 - dy) / 5;
                paint_rect(img, x0 + stem_dx + lean, y0 + dy, 1, 1, DARK_INK);
            }
        }
    }

    fn draw_code_block(img: &mut RgbImage, monospace: bool) {
        let bx = SIDEBAR_WIDTH as u32 + 40;
        let by = TOP_BAR_HEIGHT as u32 + 200;
        let (w, h) = (CODE_BOX_WIDTH, CODE_BOX_HEIGHT);
        paint_rect(img, bx, by, w, h, LIGHT_CODE_BACKGROUND);
        paint_rect(img, bx, by, w, 1, LIGHT_BORDER);
        paint_rect(img, bx, by + h - 1, w, 1, LIGHT_BORDER);
        paint_rect(img, bx, by, 1, h, LIGHT_BORDER);
        paint_rect(img, bx + w - 1, by, 1, h, LIGHT_BORDER);
        // Header strip inside top 40 pixels must be skipped by body scanner.
        paint_rect(img, bx + 16, by + 16, 40, 10, DARK_INK);
        let (line1_w, indent, line2_w) = if monospace {
            (79u32, 30u32, 132u32)
        } else {
            // Broken proportional ratios: indent 18 / 73 = 0.247, extent 128 / 73 = 1.753.
            (73u32, 18u32, 110u32)
        };
        paint_rect(img, bx + 16, by + 54, line1_w, 10, DARK_INK);
        paint_rect(img, bx + 16 + indent, by + 78, line2_w, 10, DARK_INK);
    }

    #[test]
    fn good_scene_passes_all_font_checks() {
        let img = build_scene(true, true, true);
        let (ink_ratio, stem_ratio) = check_answer_bold_text(&img, RECT_1X).expect("bold pass");
        assert!(ink_ratio >= MIN_BOLD_INK_RATIO && stem_ratio >= MIN_BOLD_STEM_RATIO);
        let (italic_slant, normal_slant) =
            check_answer_italic_text(&img, RECT_1X).expect("italic pass");
        assert!(italic_slant >= MIN_ITALIC_SLANT);
        assert!(italic_slant - normal_slant >= MIN_ITALIC_SLANT_DELTA);
        let (indent_ratio, extent_ratio) =
            check_answer_monospace_code(&img, RECT_1X).expect("monospace pass");
        assert!(indent_ratio >= MIN_CODE_INDENT_RATIO && extent_ratio >= MIN_CODE_EXTENT_RATIO);
        let summary = check_step2_answer_fonts(&img, RECT_1X)
            .expect("full font proof pass")
            .format_summary();
        assert!(summary.contains("bold_ink_ratio=") && summary.contains("italic_slant="));
        assert!(summary.contains("code_indent_ratio="));
    }

    #[test]
    fn missing_bold_fails_bold_and_full_check() {
        let img = build_scene(false, true, true);
        let err = check_answer_bold_text(&img, RECT_1X).expect_err("must reject missing bold");
        assert!(err.contains("ink_ratio=") && err.contains("stem_ratio="));
        assert!(check_step2_answer_fonts(&img, RECT_1X).is_err());
    }

    #[test]
    fn upright_italic_fails_italic_and_full_check() {
        let img = build_scene(true, false, true);
        let err = check_answer_italic_text(&img, RECT_1X).expect_err("must reject upright italic");
        assert!(err.contains("italic_slant=") && err.contains("delta="));
        assert!(check_step2_answer_fonts(&img, RECT_1X).is_err());
    }

    #[test]
    fn proportional_code_fails_monospace_and_full_check() {
        let img = build_scene(true, true, false);
        let err =
            check_answer_monospace_code(&img, RECT_1X).expect_err("must reject proportional code");
        assert!(err.contains("indent_ratio=0.247") && err.contains("extent_ratio=1.753"));
        assert!(check_step2_answer_fonts(&img, RECT_1X).is_err());
    }

    #[test]
    fn blank_workspace_fails_all_font_checks() {
        let blank = painted_workspace_image();
        assert!(check_answer_bold_text(&blank, RECT_1X).is_err());
        assert!(check_answer_italic_text(&blank, RECT_1X).is_err());
        assert!(check_answer_monospace_code(&blank, RECT_1X).is_err());
        assert!(check_step2_answer_fonts(&blank, RECT_1X).is_err());
    }
}
