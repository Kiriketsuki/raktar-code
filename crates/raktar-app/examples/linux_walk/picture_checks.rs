//! Picture checks and theme-backed control locations for linux_walk.

use raktar_app::theme::{
    COMPOSER_ROW_HEIGHT, LIGHT_PALETTE, SIDEBAR_PART_HEIGHT, SIDEBAR_PART_PADDING_X,
    SIDEBAR_ROW_HEIGHT, SIDEBAR_WIDTH, TEXT_FIELD_LINE_HEIGHT, TOP_BAR_HEIGHT,
    WINDOW_DEFAULT_HEIGHT, WINDOW_DEFAULT_WIDTH,
};

use crate::checks::{LIGHT_BACKGROUND, LIGHT_BORDER, LIGHT_SIDEBAR, check_welcome};
use crate::image::{Rgb, RgbImage, WindowRect, count_colors, measure_window_diff};
use crate::window_checks::LIGHT_PANEL;

const COLOR_TOLERANCE: u8 = 4;
const FRACTIONAL_BORDER_TOLERANCE: u8 = 20;
const NON_BLACK_THRESHOLD: u8 = 12;
const ACCENT_TOLERANCE: u8 = 28;
const DANGER_TOLERANCE: u8 = 24;
const LINK_CLUSTER_GAP: u32 = 16;
const LINK_LINE_HEIGHT: u32 = 20;
const SIDEBAR_SETTINGS_INSET_X: u32 = 36;
const MIN_WORKSPACE_LIGHT_RATIO: f64 = 0.20;
const MAX_ALLOWED_DANGER_PIXELS: usize = 20;
const DIM_MAX_CHANNEL: u8 = 180;
const DARK_INK_MAX_CHANNEL: u8 = 120;
const BUTTON_MIN_HEIGHT_1X: u32 = 22;
const BUTTON_MAX_HEIGHT_1X: u32 = 54;
const BUTTON_SCAN_TOP_1X: u32 = 100;
const BUTTON_SCAN_BOTTOM_1X: u32 = 620;
const BUTTON_HALF_SPAN_1X: i32 = 90;
const BUTTON_SAMPLE_STEP_1X: i32 = 10;
const BUTTON_MIN_HITS: usize = 14;
const MIN_SCALE_INK_PIXELS: usize = 40;
const MIN_LINK_CLUSTER_PIXELS: usize = 10;
const SETTINGS_DIM_MIN_RATIO: f64 = 0.60;
const SETTINGS_PANEL_MIN_RATIO: f64 = 0.40;
const SCALED_HOME_SIDEBAR_MIN: f64 = 0.65;
const SCALED_HOME_DIFF_MIN: f64 = 1.0;

pub const LIGHT_ACCENT: Rgb = Rgb::from_hex(LIGHT_PALETTE.accent);
pub const LIGHT_DANGER: Rgb = Rgb::from_hex(LIGHT_PALETTE.danger);

/// Control points computed from raktar_app::theme constants and current window bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeControlPoints {
    pub sidebar_settings: (u32, u32),
    pub sidebar_first_thread: (u32, u32),
    pub composer_center: (u32, u32),
}

pub fn theme_control_points(rect: WindowRect) -> ThemeControlPoints {
    let left = rect.x.max(0) as u32;
    let top = rect.y.max(0) as u32;
    let sidebar_w = SIDEBAR_WIDTH as u32;
    let top_h = TOP_BAR_HEIGHT as u32;
    let part_h = SIDEBAR_PART_HEIGHT as u32;
    let row_h = SIDEBAR_ROW_HEIGHT as u32;
    let composer_row_h = COMPOSER_ROW_HEIGHT as u32;
    let line_h = TEXT_FIELD_LINE_HEIGHT as u32;
    let main_cx = left + sidebar_w + rect.width.saturating_sub(sidebar_w) / 2;
    ThemeControlPoints {
        sidebar_settings: (
            left + SIDEBAR_PART_PADDING_X as u32 + SIDEBAR_SETTINGS_INSET_X,
            top + rect.height.saturating_sub(part_h / 2),
        ),
        sidebar_first_thread: (left + sidebar_w / 2, top + top_h + part_h + row_h / 2),
        composer_center: (
            main_cx,
            top + rect
                .height
                .saturating_sub(composer_row_h + line_h + line_h / 2),
        ),
    }
}

pub fn check_picture_changed(
    before: &RgbImage,
    after: &RgbImage,
    rect: WindowRect,
    min_percent: f64,
) -> Result<f64, String> {
    let (crop_before, _, _) = before.crop_window(rect).map_err(|e| e.to_string())?;
    let (crop_after, _, _) = after.crop_window(rect).map_err(|e| e.to_string())?;
    let (percent, _) = measure_window_diff(&crop_before, &crop_after);
    if percent < min_percent {
        return Err(format!(
            "picture changed by {percent:.2}%, below required {min_percent:.2}%"
        ));
    }
    Ok(percent)
}

pub fn check_no_welcome_gate(image: &RgbImage, rect: WindowRect) -> Result<(), String> {
    let report = check_welcome(image, rect).map_err(|e| e.to_string())?;
    if report.ok {
        return Err("window still shows the welcome gate".to_string());
    }
    Ok(())
}

/// Check that the workspace window is genuinely painted (not blank/black) and past the welcome gate.
pub fn check_workspace_painted(image: &RgbImage, rect: WindowRect) -> Result<(), String> {
    check_no_welcome_gate(image, rect)?;
    let (crop, _, _) = image.crop_window(rect).map_err(|e| e.to_string())?;
    let colors = count_colors(&crop);
    if !colors.has_multiple() {
        return Err("workspace window appears single-color or black".to_string());
    }
    let mut light_hits = 0usize;
    let mut total = 0usize;
    for y in (0..crop.height()).step_by(8) {
        for x in (0..crop.width()).step_by(8) {
            total += 1;
            if crop.pixel(x, y).is_some_and(|p| {
                p.is_close(LIGHT_BACKGROUND, COLOR_TOLERANCE)
                    || p.is_close(LIGHT_PANEL, COLOR_TOLERANCE)
                    || p.is_close(LIGHT_SIDEBAR, COLOR_TOLERANCE)
            }) {
                light_hits += 1;
            }
        }
    }
    let light_ratio = ratio(light_hits, total);
    if light_ratio < MIN_WORKSPACE_LIGHT_RATIO {
        return Err(format!(
            "workspace window not painted yet (light_ratio={light_ratio:.2})"
        ));
    }
    Ok(())
}

/// Check that no red danger error banner appeared in the top timeline band after a copy.
pub fn check_no_copy_error_banner(image: &RgbImage, rect: WindowRect) -> Result<(), String> {
    let (crop, _, _) = image.crop_window(rect).map_err(|e| e.to_string())?;
    let x0 = (SIDEBAR_WIDTH as u32 + 12).min(crop.width());
    let x1 = crop.width().saturating_sub(12);
    let y0 = (TOP_BAR_HEIGHT as u32 + 36).min(crop.height());
    let y1 = (y0 + 96).min(crop.height());
    let mut danger_pixels = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            if crop
                .pixel(x, y)
                .is_some_and(|p| p.is_close(LIGHT_DANGER, DANGER_TOLERANCE))
            {
                danger_pixels += 1;
            }
        }
    }
    if danger_pixels >= MAX_ALLOWED_DANGER_PIXELS {
        return Err(format!(
            "copy error banner appeared after timeline copy ({danger_pixels} danger pixels)"
        ));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingsOpenReport {
    pub ok: bool,
    pub dim_ratio: f64,
    pub panel_ratio: f64,
}

pub fn check_settings_open(
    image: &RgbImage,
    rect: WindowRect,
) -> Result<SettingsOpenReport, String> {
    let (crop, _, _) = image.crop_window(rect).map_err(|e| e.to_string())?;
    let dim_ratio = sample_dim_margin(&crop);
    let panel_ratio = sample_center_panel(&crop);
    let ok = dim_ratio >= SETTINGS_DIM_MIN_RATIO && panel_ratio >= SETTINGS_PANEL_MIN_RATIO;
    Ok(SettingsOpenReport {
        ok,
        dim_ratio,
        panel_ratio,
    })
}

fn sample_dim_margin(crop: &RgbImage) -> f64 {
    let top = (TOP_BAR_HEIGHT as u32 + 12).min(crop.height().saturating_sub(1));
    let bot = crop.height().saturating_sub(24).max(top + 1);
    let mut hits = 0usize;
    let mut total = 0usize;
    let mut y = top;
    while y < bot {
        for x in [8u32, crop.width().saturating_sub(9)] {
            total += 1;
            if crop.pixel(x, y).is_some_and(is_dim_pixel) {
                hits += 1;
            }
        }
        y += 12;
    }
    ratio(hits, total)
}

fn sample_center_panel(crop: &RgbImage) -> f64 {
    let x0 = crop.width() / 3;
    let x1 = (crop.width() * 2) / 3;
    let y0 = crop.height() / 3;
    let y1 = (crop.height() * 2) / 3;
    let mut hits = 0usize;
    let mut total = 0usize;
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            total += 1;
            if crop
                .pixel(x, y)
                .is_some_and(|p| p.is_close(LIGHT_PANEL, COLOR_TOLERANCE))
            {
                hits += 1;
            }
            x += 12;
        }
        y += 12;
    }
    ratio(hits, total)
}

/// Find button `button_index` (0 = Configure agent, 1 = Start without an agent) on Welcome Gate
/// at any display scale percentage (100, 125, 150, 200).
pub fn find_welcome_button_scaled(
    image: &RgbImage,
    rect: WindowRect,
    scale_percent: u32,
    button_index: usize,
) -> Result<(u32, u32), String> {
    let (crop, left, top) = image.crop_window(rect).map_err(|e| e.to_string())?;
    let scale = f64::from(scale_percent) / 100.0;
    let cx = crop.width() / 2;
    let y_start = scaled_u32(TOP_BAR_HEIGHT as u32 + BUTTON_SCAN_TOP_1X, scale).min(crop.height());
    let y_end = scaled_u32(BUTTON_SCAN_BOTTOM_1X, scale).min(crop.height());
    let half_span = (f64::from(BUTTON_HALF_SPAN_1X) * scale).round() as i32;
    let step = ((f64::from(BUTTON_SAMPLE_STEP_1X) * scale).round() as i32).max(1);
    let tolerance = if scale_percent.is_multiple_of(100) {
        COLOR_TOLERANCE
    } else {
        FRACTIONAL_BORDER_TOLERANCE
    };
    let mut lines = Vec::new();
    for y in y_start..y_end {
        if has_scaled_border_line(&crop, cx, y, half_span, step, tolerance) {
            lines.push(y);
        }
    }
    let min_h = scaled_u32(BUTTON_MIN_HEIGHT_1X, scale);
    let max_h = scaled_u32(BUTTON_MAX_HEIGHT_1X, scale);
    let boxes = pair_lines(&lines, min_h, max_h);
    let Some(&(btn_top, btn_bottom)) = boxes.get(button_index) else {
        return Err(format!(
            "welcome button index {button_index} not found at scale {scale_percent}% (found {} boxes)",
            boxes.len()
        ));
    };
    Ok((left + cx, top + (btn_top + btn_bottom) / 2))
}

fn has_scaled_border_line(
    crop: &RgbImage,
    cx: u32,
    y: u32,
    half_span: i32,
    step: i32,
    tolerance: u8,
) -> bool {
    let mut hits = 0usize;
    let mut dx = -half_span;
    while dx <= half_span {
        if let Ok(x) = u32::try_from(cx as i32 + dx)
            && crop.pixel(x, y).is_some_and(|p| {
                p.is_close(LIGHT_BORDER, tolerance)
                    && !p.is_close(LIGHT_BACKGROUND, COLOR_TOLERANCE)
                    && !p.is_close(LIGHT_PANEL, COLOR_TOLERANCE)
            })
        {
            hits += 1;
        }
        dx += step;
    }
    hits >= BUTTON_MIN_HITS
}

/// Find the bounding rectangle of the non-black window on a headless black compositor canvas.
pub fn find_non_black_window_rect(image: &RgbImage) -> Result<WindowRect, String> {
    let (mut min_x, mut min_y) = (image.width(), image.height());
    let (mut max_x, mut max_y) = (0u32, 0u32);
    let mut found = false;
    for y in (0..image.height()).step_by(2) {
        for x in (0..image.width()).step_by(2) {
            if image.pixel(x, y).is_some_and(|p| {
                p.r > NON_BLACK_THRESHOLD || p.g > NON_BLACK_THRESHOLD || p.b > NON_BLACK_THRESHOLD
            }) {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                found = true;
            }
        }
    }
    if !found || max_x <= min_x || max_y <= min_y {
        return Err("no non-black window pixels found on screen".to_string());
    }
    Ok(WindowRect {
        x: min_x as i32,
        y: min_y as i32,
        width: (max_x - min_x + 2).min(image.width() - min_x),
        height: (max_y - min_y + 2).min(image.height() - min_y),
    })
}

fn pair_lines(lines: &[u32], min_h: u32, max_h: u32) -> Vec<(u32, u32)> {
    let mut boxes = Vec::new();
    let mut idx = 0usize;
    while let (Some(&top), Some(&bottom)) = (lines.get(idx), lines.get(idx + 1)) {
        let height = bottom.saturating_sub(top);
        if (min_h..=max_h).contains(&height) {
            boxes.push((top, bottom));
            idx += 2;
        } else {
            idx += 1;
        }
    }
    boxes
}

/// Check that the Home view opened after clicking a scaled Welcome button.
pub fn check_home_scaled(
    before: &RgbImage,
    after: &RgbImage,
    rect: WindowRect,
    scale_percent: u32,
) -> Result<f64, String> {
    let (crop_before, _, _) = before.crop_window(rect).map_err(|e| e.to_string())?;
    let (crop_after, _, _) = after.crop_window(rect).map_err(|e| e.to_string())?;
    let scale = f64::from(scale_percent) / 100.0;
    let sidebar_w = scaled_u32(SIDEBAR_WIDTH as u32, scale).min(crop_after.width());
    let top_h = scaled_u32(TOP_BAR_HEIGHT as u32 + 60, scale).min(crop_after.height());
    let bot_h = crop_after.height().saturating_sub(40).max(top_h + 1);
    let mut hits = 0usize;
    let mut total = 0usize;
    let mut y = top_h;
    while y < bot_h {
        let mut x = scaled_u32(16, scale);
        let x_limit = sidebar_w.saturating_sub(scaled_u32(16, scale));
        while x < x_limit {
            total += 1;
            if crop_after
                .pixel(x, y)
                .is_some_and(|p| p.is_close(LIGHT_SIDEBAR, COLOR_TOLERANCE))
            {
                hits += 1;
            }
            x += 10;
        }
        y += 10;
    }
    let sidebar_ratio = ratio(hits, total);
    let (diff_pct, _) = measure_window_diff(&crop_before, &crop_after);
    if sidebar_ratio < SCALED_HOME_SIDEBAR_MIN || diff_pct < SCALED_HOME_DIFF_MIN {
        return Err(format!(
            "scaled home check failed at {scale_percent}%: sidebar={sidebar_ratio:.2} diff={diff_pct:.2}%"
        ));
    }
    Ok(diff_pct)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharpnessReport {
    pub ok: bool,
    pub ink_pixels: usize,
    pub width: u32,
    pub height: u32,
}

/// Check that a scaled capture is multi-colored, sharp (dark text ink on light bg) and properly sized.
pub fn check_scaled_sharpness(
    image: &RgbImage,
    rect: WindowRect,
    scale_percent: u32,
) -> Result<SharpnessReport, String> {
    let (crop, _, _) = image.crop_window(rect).map_err(|e| e.to_string())?;
    let colors = count_colors(&crop);
    let mut ink_pixels = 0usize;
    let mut bg_pixels = 0usize;
    for y in (0..crop.height()).step_by(2) {
        for x in (0..crop.width()).step_by(2) {
            if let Some(p) = crop.pixel(x, y) {
                if p.r <= DARK_INK_MAX_CHANNEL
                    && p.g <= DARK_INK_MAX_CHANNEL
                    && p.b <= DARK_INK_MAX_CHANNEL
                {
                    ink_pixels += 1;
                } else if p.is_close(LIGHT_BACKGROUND, COLOR_TOLERANCE)
                    || p.is_close(LIGHT_PANEL, COLOR_TOLERANCE)
                {
                    bg_pixels += 1;
                }
            }
        }
    }
    let scale = f64::from(scale_percent) / 100.0;
    let min_expected_w = scaled_u32((WINDOW_DEFAULT_WIDTH as u32) / 2, scale);
    let min_expected_h = scaled_u32((WINDOW_DEFAULT_HEIGHT as u32) / 2, scale);
    let size_ok = crop.width() >= min_expected_w && crop.height() >= min_expected_h;
    let ok =
        colors.has_multiple() && ink_pixels >= MIN_SCALE_INK_PIXELS && bg_pixels > 0 && size_ok;
    Ok(SharpnessReport {
        ok,
        ink_pixels,
        width: crop.width(),
        height: crop.height(),
    })
}

/// Find the center of the first contiguous accent-colored link cluster on the bottom-most link row.
pub fn find_timeline_link_point(image: &RgbImage, rect: WindowRect) -> Result<(u32, u32), String> {
    let (crop, left, top) = image.crop_window(rect).map_err(|e| e.to_string())?;
    let x0 = (SIDEBAR_WIDTH as u32 + 24).min(crop.width());
    let x1 = crop.width().saturating_sub(24);
    let y0 = (TOP_BAR_HEIGHT as u32 + 24).min(crop.height());
    let y1 = crop
        .height()
        .saturating_sub(COMPOSER_ROW_HEIGHT as u32 + 80)
        .max(y0);
    let mut points: Vec<(u32, u32)> = Vec::new();
    let mut last_y: Option<u32> = None;
    for y in (y0..y1).rev() {
        if let Some(ly) = last_y
            && ly.saturating_sub(y) > LINK_LINE_HEIGHT
        {
            break;
        }
        for x in x0..x1 {
            if crop
                .pixel(x, y)
                .is_some_and(|p| p.is_close(LIGHT_ACCENT, ACCENT_TOLERANCE))
            {
                if last_y.is_none() {
                    last_y = Some(y);
                }
                points.push((x, y));
            }
        }
    }
    points.sort_unstable_by_key(|&(x, y)| (x, y));
    let mut sum_x = 0u64;
    let mut sum_y = 0u64;
    let mut count = 0usize;
    let mut prev_x: Option<u32> = None;
    for (x, y) in points {
        if let Some(px) = prev_x
            && x > px + LINK_CLUSTER_GAP
        {
            break;
        }
        prev_x = Some(x);
        sum_x += u64::from(x);
        sum_y += u64::from(y);
        count += 1;
    }
    if count < MIN_LINK_CLUSTER_PIXELS {
        return Err(format!(
            "no accent-colored web link found in timeline (only {count} accent pixels)"
        ));
    }
    let cx = (sum_x / count as u64) as u32;
    let cy = (sum_y / count as u64) as u32;
    Ok((left + cx, top + cy))
}

fn scaled_u32(base: u32, scale: f64) -> u32 {
    (f64::from(base) * scale).round().max(1.0) as u32
}

const fn is_dim_pixel(pixel: Rgb) -> bool {
    pixel.r <= DIM_MAX_CHANNEL && pixel.g <= DIM_MAX_CHANNEL && pixel.b <= DIM_MAX_CHANNEL
}

fn ratio(hits: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        hits as f64 / total as f64
    }
}
