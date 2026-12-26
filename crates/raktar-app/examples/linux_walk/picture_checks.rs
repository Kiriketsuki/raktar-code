//! Picture checks and theme-backed control locations for linux_walk.

use raktar_app::theme::{
    COMPOSER_ROW_HEIGHT, LIGHT_PALETTE, SIDEBAR_PART_HEIGHT, SIDEBAR_PART_PADDING_X,
    SIDEBAR_ROW_HEIGHT, SIDEBAR_WIDTH, TEXT_FIELD_LINE_HEIGHT, TOP_BAR_HEIGHT,
    WINDOW_DEFAULT_HEIGHT, WINDOW_DEFAULT_WIDTH,
};

use crate::checks::{
    LIGHT_BACKGROUND, LIGHT_BORDER, LIGHT_SIDEBAR, check_welcome, measure_sidebar,
};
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
const MIN_PAINTED_LIGHT_RATIO: f64 = 0.05;
const MIN_WORKSPACE_SIDEBAR_FILL: f64 = 0.50;
const MIN_WORKSPACE_SIDEBAR_BORDER: f64 = 0.50;
const MIN_WORKSPACE_INK_PIXELS: usize = 40;
const OUTER_BORDER_SKIP_PX: u32 = 4;
const TIMELINE_BOTTOM_RESERVE: u32 = COMPOSER_ROW_HEIGHT as u32 + 80;
const HOVER_BOX_HALF_W: u32 = 24;
const HOVER_BOX_HALF_H: u32 = 10;
const MIN_HOVER_PIXELS: usize = 40;
const MAX_ALLOWED_DANGER_PIXELS: usize = 20;
const COPY_BANNER_SCAN_HEIGHT: u32 = 132;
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
const SCALED_HOME_MAIN_LIGHT_MIN: f64 = 0.50;
const SCALED_HOME_DIFF_MIN: f64 = 1.0;

pub const LIGHT_ACCENT: Rgb = Rgb::from_hex(LIGHT_PALETTE.accent);
pub const LIGHT_DANGER: Rgb = Rgb::from_hex(LIGHT_PALETTE.danger);
pub const LIGHT_FOCUS_MARK: Rgb = Rgb::from_hex(LIGHT_PALETTE.focus_mark);
pub const LIGHT_HOVER_BACKGROUND: Rgb = Rgb::from_hex(LIGHT_PALETTE.hover_background);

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
    check_non_blank_crop(&crop_after, MIN_PAINTED_LIGHT_RATIO)?;
    let (percent, _) = measure_window_diff(&crop_before, &crop_after);
    if percent < min_percent {
        return Err(format!(
            "picture changed by {percent:.2}%, below required {min_percent:.2}%"
        ));
    }
    Ok(percent)
}

pub fn check_workspace_changed(
    before: &RgbImage,
    after: &RgbImage,
    rect: WindowRect,
    min_percent: f64,
) -> Result<f64, String> {
    check_workspace_painted(after, rect)?;
    check_picture_changed(before, after, rect, min_percent)
}

/// Check that the timeline area above the composer changed on a painted workspace.
pub fn check_timeline_changed(
    before: &RgbImage,
    after: &RgbImage,
    rect: WindowRect,
    min_percent: f64,
) -> Result<f64, String> {
    check_workspace_painted(after, rect)?;
    let (crop_before, _, _) = before.crop_window(rect).map_err(|e| e.to_string())?;
    let (crop_after, _, _) = after.crop_window(rect).map_err(|e| e.to_string())?;
    let (x0, y0, w, h) = timeline_subrect(crop_after.width(), crop_after.height())?;
    let tl_before = crop_before
        .crop_region(x0, y0, w, h)
        .map_err(|e| e.to_string())?;
    let tl_after = crop_after
        .crop_region(x0, y0, w, h)
        .map_err(|e| e.to_string())?;
    let (percent, _) = measure_window_diff(&tl_before, &tl_after);
    if percent < min_percent {
        return Err(format!(
            "timeline area changed by {percent:.2}%, below required {min_percent:.2}%"
        ));
    }
    Ok(percent)
}

fn timeline_subrect(width: u32, height: u32) -> Result<(u32, u32, u32, u32), String> {
    let x0 = (SIDEBAR_WIDTH as u32 + 8).min(width.saturating_sub(1));
    let x1 = width.saturating_sub(8);
    let y0 = (TOP_BAR_HEIGHT as u32 + 8).min(height.saturating_sub(1));
    let y1 = height.saturating_sub(TIMELINE_BOTTOM_RESERVE);
    if x1 <= x0 || y1 <= y0 {
        return Err(format!("timeline subrect empty for {width}x{height}"));
    }
    Ok((x0, y0, x1 - x0, y1 - y0))
}

pub fn check_no_welcome_gate(image: &RgbImage, rect: WindowRect) -> Result<(), String> {
    check_workspace_painted(image, rect)
}

/// Check that the workspace window is painted with sidebar, divider, light surface and dark ink.
pub fn check_workspace_painted(image: &RgbImage, rect: WindowRect) -> Result<(), String> {
    let report = check_welcome(image, rect).map_err(|e| e.to_string())?;
    if report.ok {
        return Err("window still shows the welcome gate".to_string());
    }
    let (crop, _, _) = image.crop_window(rect).map_err(|e| e.to_string())?;
    check_non_blank_crop(&crop, MIN_WORKSPACE_LIGHT_RATIO)?;
    let sidebar = measure_sidebar(&crop);
    if sidebar.fill_ratio < MIN_WORKSPACE_SIDEBAR_FILL
        || sidebar.border_ratio < MIN_WORKSPACE_SIDEBAR_BORDER
    {
        return Err(format!(
            "workspace sidebar missing (fill={:.2} border={:.2})",
            sidebar.fill_ratio, sidebar.border_ratio
        ));
    }
    Ok(())
}

/// Check that Settings modal closed cleanly back to the painted workspace.
pub fn check_settings_closed_to_workspace(
    image: &RgbImage,
    rect: WindowRect,
) -> Result<(), String> {
    if check_settings_open(image, rect)?.ok {
        return Err("settings modal still open".to_string());
    }
    check_workspace_painted(image, rect)
}

/// Check that Settings modal closed cleanly back to Welcome Gate (unready or ready) or workspace.
pub fn check_settings_closed_to_welcome_or_workspace(
    image: &RgbImage,
    rect: WindowRect,
) -> Result<(), String> {
    if check_settings_open(image, rect)?.ok {
        return Err("settings modal still open".to_string());
    }
    if check_welcome(image, rect).map_err(|e| e.to_string())?.ok {
        return Ok(());
    }
    if check_welcome_ready(image, rect).is_ok() {
        return Ok(());
    }
    check_workspace_painted(image, rect)
}

fn check_welcome_ready(image: &RgbImage, rect: WindowRect) -> Result<(), String> {
    let (crop, _, _) = image.crop_window(rect).map_err(|e| e.to_string())?;
    check_non_blank_crop(&crop, MIN_WORKSPACE_LIGHT_RATIO)?;
    let cx = crop.width() / 2;
    let y_start = (TOP_BAR_HEIGHT as u32 + BUTTON_SCAN_TOP_1X).min(crop.height());
    let y_end = BUTTON_SCAN_BOTTOM_1X.min(crop.height());
    let mut lines = Vec::new();
    for y in y_start..y_end {
        if has_welcome_button_line(&crop, cx, y) {
            lines.push(y);
        }
    }
    let boxes = pair_lines(&lines, BUTTON_MIN_HEIGHT_1X, BUTTON_MAX_HEIGHT_1X);
    if boxes.is_empty() {
        return Err("ready welcome gate Start button not found".to_string());
    }
    Ok(())
}

fn has_welcome_button_line(crop: &RgbImage, cx: u32, y: u32) -> bool {
    let mut hits = 0usize;
    let mut dx = -BUTTON_HALF_SPAN_1X;
    while dx <= BUTTON_HALF_SPAN_1X {
        if let Ok(x) = u32::try_from(cx as i32 + dx)
            && crop.pixel(x, y).is_some_and(|p| {
                p.is_close(LIGHT_BORDER, COLOR_TOLERANCE)
                    || p.is_close(LIGHT_FOCUS_MARK, ACCENT_TOLERANCE)
            })
        {
            hits += 1;
        }
        dx += BUTTON_SAMPLE_STEP_1X;
    }
    hits >= BUTTON_MIN_HITS
}

/// Check that a restarted workspace shows the sidebar and a visible thread link.
pub fn check_restarted_thread_visible(image: &RgbImage, rect: WindowRect) -> Result<(), String> {
    check_no_welcome_gate(image, rect)?;
    find_timeline_link_point(image, rect)?;
    Ok(())
}

/// Check that a control at screen point `center` is painted with the light hover background.
pub fn check_control_hovered(
    image: &RgbImage,
    rect: WindowRect,
    center: (u32, u32),
) -> Result<(), String> {
    let (crop, left, top) = image.crop_window(rect).map_err(|e| e.to_string())?;
    let rel_x = center.0.saturating_sub(left);
    let rel_y = center.1.saturating_sub(top);
    let x0 = rel_x.saturating_sub(HOVER_BOX_HALF_W);
    let x1 = rel_x.saturating_add(HOVER_BOX_HALF_W + 1).min(crop.width());
    let y0 = rel_y.saturating_sub(HOVER_BOX_HALF_H);
    let y1 = rel_y
        .saturating_add(HOVER_BOX_HALF_H + 1)
        .min(crop.height());
    let mut hits = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            if crop
                .pixel(x, y)
                .is_some_and(|p| p.is_close(LIGHT_HOVER_BACKGROUND, COLOR_TOLERANCE))
            {
                hits += 1;
            }
        }
    }
    if hits < MIN_HOVER_PIXELS {
        return Err(format!(
            "control hover fill not painted at ({},{}) (hits={hits})",
            center.0, center.1
        ));
    }
    Ok(())
}

/// Check that no red danger error banner appeared below the top bar on a painted workspace.
pub fn check_no_copy_error_banner(image: &RgbImage, rect: WindowRect) -> Result<(), String> {
    check_workspace_painted(image, rect)?;
    let (crop, _, _) = image.crop_window(rect).map_err(|e| e.to_string())?;
    let x0 = (SIDEBAR_WIDTH as u32 + 12).min(crop.width());
    let x1 = crop.width().saturating_sub(12);
    let y0 = (TOP_BAR_HEIGHT as u32).min(crop.height());
    let y1 = (y0 + COPY_BANNER_SCAN_HEIGHT).min(crop.height());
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

fn check_non_blank_crop(crop: &RgbImage, min_light_ratio: f64) -> Result<(), String> {
    let colors = count_colors(crop);
    if !colors.has_multiple() {
        return Err("window appears single-color or black".to_string());
    }
    let (light_ratio, ink_pixels) = sample_light_and_ink(crop);
    if light_ratio < min_light_ratio {
        return Err(format!(
            "window not painted yet (light_ratio={light_ratio:.2})"
        ));
    }
    if ink_pixels < MIN_WORKSPACE_INK_PIXELS {
        return Err(format!(
            "window has no painted text or ink (ink_pixels={ink_pixels})"
        ));
    }
    Ok(())
}

fn sample_light_and_ink(crop: &RgbImage) -> (f64, usize) {
    let mut light_hits = 0usize;
    let mut total = 0usize;
    let mut ink_pixels = 0usize;
    for y in (0..crop.height()).step_by(2) {
        for x in (0..crop.width()).step_by(2) {
            total += 1;
            let Some(p) = crop.pixel(x, y) else {
                continue;
            };
            if is_light_surface(p) {
                light_hits += 1;
            } else if is_dark_ink(p) {
                ink_pixels += 1;
            }
        }
    }
    (ratio(light_hits, total), ink_pixels)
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

/// Find button `button_index` on Welcome Gate at any display scale percentage.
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
    if !count_colors(&crop_after).has_multiple() {
        return Err(format!(
            "scaled home check failed at {scale_percent}%: single-color image"
        ));
    }
    let scale = f64::from(scale_percent) / 100.0;
    let sidebar_ratio = measure_scaled_sidebar(&crop_after, scale);
    let main_light = measure_scaled_main_light(&crop_after, scale);
    let (_, ink_pixels) = sample_light_and_interior_ink(&crop_after);
    let (diff_pct, _) = measure_window_diff(&crop_before, &crop_after);
    if sidebar_ratio < SCALED_HOME_SIDEBAR_MIN
        || main_light < SCALED_HOME_MAIN_LIGHT_MIN
        || ink_pixels < MIN_WORKSPACE_INK_PIXELS
        || diff_pct < SCALED_HOME_DIFF_MIN
    {
        return Err(format!(
            "scaled home check failed at {scale_percent}%: sidebar={sidebar_ratio:.2} main_light={main_light:.2} ink={ink_pixels} diff={diff_pct:.2}%"
        ));
    }
    Ok(diff_pct)
}

fn measure_scaled_sidebar(crop: &RgbImage, scale: f64) -> f64 {
    let sidebar_w = scaled_u32(SIDEBAR_WIDTH as u32, scale).min(crop.width());
    let top_h = scaled_u32(TOP_BAR_HEIGHT as u32 + 60, scale).min(crop.height());
    let bot_h = crop.height().saturating_sub(40).max(top_h + 1);
    let inset = scaled_u32(16, scale);
    let x_limit = sidebar_w.saturating_sub(inset);
    let mut hits = 0usize;
    let mut total = 0usize;
    let mut y = top_h;
    while y < bot_h {
        let mut x = inset;
        while x < x_limit {
            total += 1;
            if crop
                .pixel(x, y)
                .is_some_and(|p| p.is_close(LIGHT_SIDEBAR, COLOR_TOLERANCE))
            {
                hits += 1;
            }
            x += 10;
        }
        y += 10;
    }
    ratio(hits, total)
}

fn measure_scaled_main_light(crop: &RgbImage, scale: f64) -> f64 {
    let inset = scaled_u32(16, scale);
    let x0 = (scaled_u32(SIDEBAR_WIDTH as u32, scale) + inset).min(crop.width());
    let x1 = crop.width().saturating_sub(inset);
    let y0 = scaled_u32(TOP_BAR_HEIGHT as u32 + 16, scale).min(crop.height());
    let y1 = crop.height().saturating_sub(inset);
    let mut hits = 0usize;
    let mut total = 0usize;
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            total += 1;
            if crop.pixel(x, y).is_some_and(|p| {
                p.is_close(LIGHT_BACKGROUND, COLOR_TOLERANCE)
                    || p.is_close(LIGHT_PANEL, COLOR_TOLERANCE)
            }) {
                hits += 1;
            }
            x += 10;
        }
        y += 10;
    }
    ratio(hits, total)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharpnessReport {
    pub ok: bool,
    pub ink_pixels: usize,
    pub width: u32,
    pub height: u32,
}

/// Check that a scaled capture is multi-colored, light-surfaced, sharp inside the border and properly sized.
pub fn check_scaled_sharpness(
    image: &RgbImage,
    rect: WindowRect,
    scale_percent: u32,
) -> Result<SharpnessReport, String> {
    let (crop, _, _) = image.crop_window(rect).map_err(|e| e.to_string())?;
    let colors = count_colors(&crop);
    let (light_ratio, ink_pixels) = sample_light_and_interior_ink(&crop);
    let scale = f64::from(scale_percent) / 100.0;
    let min_expected_w = scaled_u32((WINDOW_DEFAULT_WIDTH as u32) / 2, scale);
    let min_expected_h = scaled_u32((WINDOW_DEFAULT_HEIGHT as u32) / 2, scale);
    let size_ok = crop.width() >= min_expected_w && crop.height() >= min_expected_h;
    let ok = colors.has_multiple()
        && ink_pixels >= MIN_SCALE_INK_PIXELS
        && light_ratio >= MIN_WORKSPACE_LIGHT_RATIO
        && size_ok;
    Ok(SharpnessReport {
        ok,
        ink_pixels,
        width: crop.width(),
        height: crop.height(),
    })
}

fn sample_light_and_interior_ink(crop: &RgbImage) -> (f64, usize) {
    let mut light_hits = 0usize;
    let mut total = 0usize;
    let mut ink_pixels = 0usize;
    let w = crop.width();
    let h = crop.height();
    for y in (0..h).step_by(2) {
        let inside_y = y >= OUTER_BORDER_SKIP_PX && y + OUTER_BORDER_SKIP_PX < h;
        for x in (0..w).step_by(2) {
            total += 1;
            let Some(p) = crop.pixel(x, y) else {
                continue;
            };
            if is_light_surface(p) {
                light_hits += 1;
            } else if inside_y
                && x >= OUTER_BORDER_SKIP_PX
                && x + OUTER_BORDER_SKIP_PX < w
                && is_dark_ink(p)
            {
                ink_pixels += 1;
            }
        }
    }
    (ratio(light_hits, total), ink_pixels)
}

/// Find the center of the first contiguous accent link cluster on the bottom-most link row.
pub fn find_timeline_link_point(image: &RgbImage, rect: WindowRect) -> Result<(u32, u32), String> {
    let (crop, left, top) = image.crop_window(rect).map_err(|e| e.to_string())?;
    let mut points = collect_bottom_link_points(&crop);
    points.sort_unstable_by_key(|&(x, y)| (x, y));
    let Some((cx, cy)) = first_cluster_center(&points) else {
        return Err(format!(
            "no accent-colored web link found in timeline (only {} accent pixels)",
            points.len()
        ));
    };
    Ok((left + cx, top + cy))
}

fn collect_bottom_link_points(crop: &RgbImage) -> Vec<(u32, u32)> {
    let x0 = (SIDEBAR_WIDTH as u32 + 24).min(crop.width());
    let x1 = crop.width().saturating_sub(24);
    let y0 = (TOP_BAR_HEIGHT as u32 + 24).min(crop.height());
    let y1 = crop
        .height()
        .saturating_sub(COMPOSER_ROW_HEIGHT as u32 + 80)
        .max(y0);
    let mut points = Vec::new();
    let mut last_y: Option<u32> = None;
    for y in (y0..y1).rev() {
        if let Some(ly) = last_y
            && ly.saturating_sub(y) > LINK_LINE_HEIGHT
        {
            break;
        }
        for x in x0..x1 {
            if crop.pixel(x, y).is_some_and(is_timeline_link_pixel) {
                if last_y.is_none() {
                    last_y = Some(y);
                }
                points.push((x, y));
            }
        }
    }
    points
}

fn first_cluster_center(points: &[(u32, u32)]) -> Option<(u32, u32)> {
    let mut sum_x = 0u64;
    let mut sum_y = 0u64;
    let mut count = 0usize;
    let mut prev_x: Option<u32> = None;
    for &(x, y) in points {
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
        return None;
    }
    Some(((sum_x / count as u64) as u32, (sum_y / count as u64) as u32))
}

fn is_timeline_link_pixel(pixel: Rgb) -> bool {
    pixel.is_close(LIGHT_ACCENT, ACCENT_TOLERANCE)
        && color_dist_sq(pixel, LIGHT_ACCENT) < color_dist_sq(pixel, LIGHT_FOCUS_MARK)
}

fn color_dist_sq(a: Rgb, b: Rgb) -> u32 {
    let dr = i32::from(a.r) - i32::from(b.r);
    let dg = i32::from(a.g) - i32::from(b.g);
    let db = i32::from(a.b) - i32::from(b.b);
    (dr * dr + dg * dg + db * db) as u32
}

const fn is_light_surface(p: Rgb) -> bool {
    p.is_close(LIGHT_BACKGROUND, COLOR_TOLERANCE)
        || p.is_close(LIGHT_PANEL, COLOR_TOLERANCE)
        || p.is_close(LIGHT_SIDEBAR, COLOR_TOLERANCE)
}

const fn is_dark_ink(p: Rgb) -> bool {
    p.r <= DARK_INK_MAX_CHANNEL && p.g <= DARK_INK_MAX_CHANNEL && p.b <= DARK_INK_MAX_CHANNEL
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
