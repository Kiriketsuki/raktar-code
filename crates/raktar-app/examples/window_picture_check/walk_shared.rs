//! Shared Step 2 checks used by both window_picture_check and linux_walk.

use raktar_app::theme::{LIGHT_PALETTE, NOTICE_MAX_WIDTH, NOTICE_RIGHT_GAP, NOTICE_TOP};
use raktar_app::window_placement::SavedPlacement;

use crate::checks::{
    LIGHT_BORDER, SIDEBAR_WIDTH_PX, TOP_BAR_HEIGHT_PX, bool_label, measure_sidebar, ratio,
};
use crate::image::{CheckError, Rgb, RgbImage, WindowRect, measure_window_diff};

const COLOR_TOLERANCE: u8 = 3;
const PANEL_TOLERANCE: u8 = 8;
const BUTTON_MIN_HEIGHT: u32 = 24;
const BUTTON_MAX_HEIGHT: u32 = 50;
const ADD_PROJECT_HALF_SPAN: i32 = 35;
const ADD_PROJECT_STEP: i32 = 5;
const ADD_PROJECT_MIN_HITS: usize = 12;
const SIDEBAR_PRESENT_MIN: f64 = 0.80;
const NOTICE_SCAN_HEIGHT: u32 = 120;
const NOTICE_DIFF_MIN_PERCENT: f64 = 5.0;
const NOTICE_PANEL_MIN_RATIO: f64 = 0.15;
const NOTICE_MIN_BORDER_PIXELS: usize = 20;
const NOTICE_MIN_INK_PIXELS: usize = 10;
const NOTICE_INK_MAX_CHANNEL: u8 = 180;

pub const LIGHT_PANEL: Rgb = Rgb::from_hex(LIGHT_PALETTE.panel);
pub const NOTICE_TOP_PX: u32 = NOTICE_TOP as u32;
pub const NOTICE_RIGHT_GAP_PX: u32 = NOTICE_RIGHT_GAP as u32;
pub const NOTICE_MAX_WIDTH_PX: u32 = NOTICE_MAX_WIDTH as u32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonLookupReport {
    pub ok: bool,
    pub box_count: usize,
    pub center: Option<(u32, u32)>,
}

impl ButtonLookupReport {
    pub fn format_status_line(self, name: &str) -> String {
        format!("{name}_ok={} boxes={}", bool_label(self.ok), self.box_count)
    }
}

pub fn find_add_project_button(
    image: &RgbImage,
    rect: WindowRect,
) -> Result<ButtonLookupReport, CheckError> {
    let (crop, left, top) = image.crop_window(rect)?;
    if measure_sidebar(&crop).fill_ratio < SIDEBAR_PRESENT_MIN {
        return Ok(ButtonLookupReport {
            ok: false,
            box_count: 0,
            center: None,
        });
    }
    let cx = SIDEBAR_WIDTH_PX + crop.width().saturating_sub(SIDEBAR_WIDTH_PX) / 2;
    let y_start = (TOP_BAR_HEIGHT_PX + 10).min(crop.height());
    let y_end = crop.height().saturating_sub(10);
    let mut lines = Vec::new();
    for y in y_start..y_end {
        if has_centered_border_line(&crop, cx, y) {
            lines.push(y);
        }
    }
    let boxes = pair_box_lines(&lines);
    let center = boxes
        .first()
        .map(|&(btn_top, btn_bottom)| (left + cx, top + (btn_top + btn_bottom) / 2));
    Ok(ButtonLookupReport {
        ok: center.is_some(),
        box_count: boxes.len(),
        center,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoticePresentReport {
    pub ok: bool,
    pub changed_percent: f64,
    pub panel_ratio: f64,
    pub border_pixels: usize,
    pub ink_pixels: usize,
}

impl NoticePresentReport {
    pub fn format_line(self) -> String {
        format!(
            "notice_ok={} changed_percent={:.2} panel_ratio={:.2} border_pixels={} ink_pixels={}",
            bool_label(self.ok),
            self.changed_percent,
            self.panel_ratio,
            self.border_pixels,
            self.ink_pixels
        )
    }
}

pub fn check_notice_present(
    before: &RgbImage,
    after: &RgbImage,
    rect: WindowRect,
) -> Result<NoticePresentReport, CheckError> {
    let (before_crop, _, _) = before.crop_window(rect)?;
    let (after_crop, _, _) = after.crop_window(rect)?;
    let (x0, y0, slot_w, slot_h) = notice_slot_bounds(after_crop.width(), after_crop.height())?;
    let before_slot = before_crop.crop_region(x0, y0, slot_w, slot_h)?;
    let after_slot = after_crop.crop_region(x0, y0, slot_w, slot_h)?;
    let (changed_percent, _) = measure_window_diff(&before_slot, &after_slot);
    let (panel_ratio, border_pixels, ink_pixels) = measure_notice_pixels(&after_slot);
    let ok = changed_percent >= NOTICE_DIFF_MIN_PERCENT
        && panel_ratio >= NOTICE_PANEL_MIN_RATIO
        && border_pixels >= NOTICE_MIN_BORDER_PIXELS
        && ink_pixels >= NOTICE_MIN_INK_PIXELS;
    Ok(NoticePresentReport {
        ok,
        changed_percent,
        panel_ratio,
        border_pixels,
        ink_pixels,
    })
}

fn notice_slot_bounds(width: u32, height: u32) -> Result<(u32, u32, u32, u32), CheckError> {
    let margin = NOTICE_RIGHT_GAP_PX.saturating_mul(2);
    let slot_w = NOTICE_MAX_WIDTH_PX.min(width.saturating_sub(margin));
    let x0 = width.saturating_sub(NOTICE_RIGHT_GAP_PX.saturating_add(slot_w));
    let y0 = NOTICE_TOP_PX.min(height.saturating_sub(1));
    let slot_h = NOTICE_SCAN_HEIGHT.min(height.saturating_sub(y0));
    if slot_w == 0 || slot_h == 0 {
        return Err(CheckError::new("notice slot is empty for window size"));
    }
    Ok((x0, y0, slot_w, slot_h))
}

fn measure_notice_pixels(slot: &RgbImage) -> (f64, usize, usize) {
    let mut panel_pixels = 0usize;
    let mut border_pixels = 0usize;
    let mut ink_pixels = 0usize;
    let total = (slot.width() as usize).saturating_mul(slot.height() as usize);
    for y in 0..slot.height() {
        for x in 0..slot.width() {
            let Some(pixel) = slot.pixel(x, y) else {
                continue;
            };
            if pixel.is_close(LIGHT_PANEL, PANEL_TOLERANCE) {
                panel_pixels += 1;
            }
            if pixel.is_close(LIGHT_BORDER, COLOR_TOLERANCE) {
                border_pixels += 1;
            }
            if is_dark_pixel(pixel, NOTICE_INK_MAX_CHANNEL) {
                ink_pixels += 1;
            }
        }
    }
    (ratio(panel_pixels, total), border_pixels, ink_pixels)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedPlacementMode {
    SizeOnly,
    WithPos,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedPlacementReport {
    pub ok: bool,
    pub has_xy: bool,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

impl SavedPlacementReport {
    pub fn format_line(self) -> String {
        format!(
            "saved_placement_ok={} has_xy={} size={}x{} maximized={}",
            bool_label(self.ok),
            bool_label(self.has_xy),
            self.width,
            self.height,
            bool_label(self.maximized)
        )
    }
}

pub fn check_saved_placement_json(
    raw: &str,
    mode: SavedPlacementMode,
    expected_w: i32,
    expected_h: i32,
    expected_max: bool,
    tolerance: i32,
) -> Result<SavedPlacementReport, CheckError> {
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|err| CheckError::new(format!("invalid JSON: {err}")))?;
    let obj = value
        .as_object()
        .ok_or_else(|| CheckError::new("placement JSON must be an object"))?;
    let has_xy = obj.contains_key("x") || obj.contains_key("y");
    let record: SavedPlacement = serde_json::from_str(raw)
        .map_err(|err| CheckError::new(format!("invalid placement fields: {err}")))?;
    let mode_ok = match mode {
        SavedPlacementMode::SizeOnly => !has_xy && record.x.is_none() && record.y.is_none(),
        SavedPlacementMode::WithPos => {
            obj.contains_key("x")
                && obj.contains_key("y")
                && record.x.is_some()
                && record.y.is_some()
        }
    };
    let size_ok = (record.width - expected_w).abs() <= tolerance
        && (record.height - expected_h).abs() <= tolerance;
    let ok = record.is_valid() && mode_ok && size_ok && record.maximized == expected_max;
    Ok(SavedPlacementReport {
        ok,
        has_xy,
        width: record.width,
        height: record.height,
        maximized: record.maximized,
    })
}

pub fn text_has_marker(text: &str, marker: &str) -> Option<usize> {
    if marker.is_empty() {
        return None;
    }
    text.lines()
        .enumerate()
        .find(|(_, line)| line.contains(marker))
        .map(|(idx, _)| idx + 1)
}

fn has_centered_border_line(crop: &RgbImage, cx: u32, y: u32) -> bool {
    let mut hits = 0usize;
    let mut dx = -ADD_PROJECT_HALF_SPAN;
    while dx <= ADD_PROJECT_HALF_SPAN {
        if let Ok(x) = u32::try_from(cx as i32 + dx)
            && crop
                .pixel(x, y)
                .is_some_and(|p| p.is_close(LIGHT_BORDER, COLOR_TOLERANCE))
        {
            hits += 1;
        }
        dx += ADD_PROJECT_STEP;
    }
    hits >= ADD_PROJECT_MIN_HITS
}

pub(crate) fn pair_box_lines(lines: &[u32]) -> Vec<(u32, u32)> {
    let mut boxes = Vec::new();
    let mut idx = 0usize;
    while let (Some(&top), Some(&bottom)) = (lines.get(idx), lines.get(idx + 1)) {
        let height = bottom.saturating_sub(top);
        if (BUTTON_MIN_HEIGHT..=BUTTON_MAX_HEIGHT).contains(&height) {
            boxes.push((top, bottom));
            idx += 2;
        } else {
            idx += 1;
        }
    }
    boxes
}

pub(crate) const fn is_dark_pixel(pixel: Rgb, max_channel: u8) -> bool {
    pixel.r <= max_channel && pixel.g <= max_channel && pixel.b <= max_channel
}
