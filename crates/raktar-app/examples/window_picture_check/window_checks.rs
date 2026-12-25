//! Extra Linux window checks for Step 2: top-bar buttons, borders, add-step controls, notices, saved placement and logs.

use raktar_app::theme::{
    ADD_STEP_PANEL_WIDTH, LIGHT_PALETTE, MAIN_CONTENT_PADDING, NOTICE_MAX_WIDTH, NOTICE_RIGHT_GAP,
    NOTICE_TOP, WINDOW_CONTROL_WIDTH,
};
use raktar_app::window_placement::SavedPlacement;

use crate::checks::{LIGHT_BORDER, SIDEBAR_WIDTH_PX, TOP_BAR_HEIGHT_PX, measure_sidebar};
use crate::image::{CheckError, Rgb, RgbImage, WindowRect, measure_window_diff};

const COLOR_TOLERANCE: u8 = 3;
const PANEL_TOLERANCE: u8 = 8;
const BAR_SCAN_MAX_INSET: u32 = 4;
const SLOT_INSET_X: u32 = 6;
const SLOT_INSET_Y: u32 = 4;
const BUTTON_INK_MAX_CHANNEL: u8 = 200;
const BUTTON_MIN_INK_PIXELS: usize = 4;
const BUTTON_PRESENT_PANEL_MIN: f64 = 0.50;
const BUTTON_ABSENT_PANEL_MIN: f64 = 0.90;
const BORDER_RING_PX: u32 = 2;
const BLACK_BORDER_MAX_CHANNEL: u8 = 48;
const BUTTON_MIN_HEIGHT: u32 = 24;
const BUTTON_MAX_HEIGHT: u32 = 50;
const ADD_PROJECT_HALF_SPAN: i32 = 35;
const ADD_PROJECT_STEP: i32 = 5;
const ADD_PROJECT_MIN_HITS: usize = 12;
const SIDEBAR_PRESENT_MIN: f64 = 0.80;
const CHOOSE_FOLDER_OFFSET_START: u32 = 10;
const CHOOSE_FOLDER_OFFSET_END: u32 = 70;
const CHOOSE_FOLDER_STEP: u32 = 5;
const CHOOSE_FOLDER_MIN_HITS: usize = 11;
const CHOOSE_FOLDER_CLICK_OFFSET: u32 = 40;
const DIM_BACKDROP_MAX_CHANNEL: u8 = 180;
const DIM_BACKDROP_MIN_MARGIN: u32 = 20;
const NOTICE_SCAN_HEIGHT: u32 = 120;
const NOTICE_DIFF_MIN_PERCENT: f64 = 5.0;
const NOTICE_PANEL_MIN_RATIO: f64 = 0.15;
const NOTICE_MIN_BORDER_PIXELS: usize = 20;
const NOTICE_MIN_INK_PIXELS: usize = 10;
const NOTICE_INK_MAX_CHANNEL: u8 = 180;

pub const LIGHT_PANEL: Rgb = Rgb::from_hex(LIGHT_PALETTE.panel);
pub const WINDOW_CONTROL_WIDTH_PX: u32 = WINDOW_CONTROL_WIDTH as u32;
pub const ADD_STEP_PANEL_WIDTH_PX: u32 = ADD_STEP_PANEL_WIDTH as u32;
pub const MAIN_CONTENT_PADDING_PX: u32 = MAIN_CONTENT_PADDING as u32;
pub const NOTICE_TOP_PX: u32 = NOTICE_TOP as u32;
pub const NOTICE_RIGHT_GAP_PX: u32 = NOTICE_RIGHT_GAP as u32;
pub const NOTICE_MAX_WIDTH_PX: u32 = NOTICE_MAX_WIDTH as u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonsExpectation {
    Present,
    Absent,
}

impl ButtonsExpectation {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "present" => Ok(Self::Present),
            "absent" => Ok(Self::Absent),
            other => Err(format!("invalid button expectation '{other}'")),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Present => "present",
            Self::Absent => "absent",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotMetrics {
    pub ink_pixels: usize,
    pub panel_ratio: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TopBarButtonsReport {
    pub ok: bool,
    pub expected: ButtonsExpectation,
    pub bar_found: bool,
    pub slots: [SlotMetrics; 3],
}

impl TopBarButtonsReport {
    pub fn format_line(self) -> String {
        let [s0, s1, s2] = self.slots;
        format!(
            "top_bar_buttons_ok={} expected={} bar_found={} slots={},{},{}",
            bool_label(self.ok),
            self.expected.label(),
            bool_label(self.bar_found),
            s0.ink_pixels,
            s1.ink_pixels,
            s2.ink_pixels
        )
    }
}

const fn missing_bar_report(expected: ButtonsExpectation) -> TopBarButtonsReport {
    TopBarButtonsReport {
        ok: false,
        expected,
        bar_found: false,
        slots: [SlotMetrics {
            ink_pixels: 0,
            panel_ratio: 0.0,
        }; 3],
    }
}

pub fn check_top_bar_buttons(
    image: &RgbImage,
    rect: WindowRect,
    expected: ButtonsExpectation,
) -> Result<TopBarButtonsReport, CheckError> {
    let (crop, _, _) = image.crop_window(rect)?;
    let Some((bar_top, bar_right)) = find_top_bar_right_edge(&crop) else {
        return Ok(missing_bar_report(expected));
    };
    let right_bound = bar_right + 1;
    let total_width = WINDOW_CONTROL_WIDTH_PX.saturating_mul(3);
    if right_bound < total_width || bar_top + TOP_BAR_HEIGHT_PX > crop.height() {
        return Ok(missing_bar_report(expected));
    }
    let slots = [
        measure_button_slot(&crop, right_bound - total_width, bar_top),
        measure_button_slot(&crop, right_bound - WINDOW_CONTROL_WIDTH_PX * 2, bar_top),
        measure_button_slot(&crop, right_bound - WINDOW_CONTROL_WIDTH_PX, bar_top),
    ];
    let ok = match expected {
        ButtonsExpectation::Present => slots.iter().all(|slot| {
            slot.ink_pixels >= BUTTON_MIN_INK_PIXELS && slot.panel_ratio >= BUTTON_PRESENT_PANEL_MIN
        }),
        ButtonsExpectation::Absent => slots
            .iter()
            .all(|slot| slot.ink_pixels == 0 && slot.panel_ratio >= BUTTON_ABSENT_PANEL_MIN),
    };
    Ok(TopBarButtonsReport {
        ok,
        expected,
        bar_found: true,
        slots,
    })
}

fn find_top_bar_right_edge(crop: &RgbImage) -> Option<(u32, u32)> {
    let mid_x = crop.width() / 2;
    let y_limit = BAR_SCAN_MAX_INSET.min(crop.height().saturating_sub(1));
    let bar_top = (0..=y_limit).find(|&y| {
        crop.pixel(mid_x, y)
            .is_some_and(|p| p.is_close(LIGHT_PANEL, COLOR_TOLERANCE))
    })?;
    let sample_y = (bar_top + TOP_BAR_HEIGHT_PX / 2).min(crop.height().saturating_sub(1));
    let min_x = crop.width().saturating_sub(BAR_SCAN_MAX_INSET + 1);
    let bar_right = (min_x..crop.width()).rev().find(|&x| {
        crop.pixel(x, sample_y)
            .is_some_and(|p| p.is_close(LIGHT_PANEL, COLOR_TOLERANCE))
    })?;
    Some((bar_top, bar_right))
}

fn measure_button_slot(crop: &RgbImage, slot_x: u32, bar_top: u32) -> SlotMetrics {
    let x0 = slot_x.saturating_add(SLOT_INSET_X);
    let x1 = slot_x
        .saturating_add(WINDOW_CONTROL_WIDTH_PX)
        .saturating_sub(SLOT_INSET_X);
    let y0 = bar_top.saturating_add(SLOT_INSET_Y);
    let y1 = bar_top
        .saturating_add(TOP_BAR_HEIGHT_PX)
        .saturating_sub(SLOT_INSET_Y);
    let mut ink_pixels = 0usize;
    let mut panel_pixels = 0usize;
    let mut total = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let Some(pixel) = crop.pixel(x, y) else {
                continue;
            };
            total += 1;
            if pixel.is_close(LIGHT_PANEL, PANEL_TOLERANCE) {
                panel_pixels += 1;
            }
            if is_dark_pixel(pixel, BUTTON_INK_MAX_CHANNEL) {
                ink_pixels += 1;
            }
        }
    }
    SlotMetrics {
        ink_pixels,
        panel_ratio: ratio(panel_pixels, total),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarEdgesReport {
    pub ok: bool,
    pub top_panel: bool,
    pub left_panel: bool,
    pub right_panel: bool,
}

impl BarEdgesReport {
    pub fn format_line(self) -> String {
        format!(
            "bar_touches_edges_ok={} top={} left={} right={}",
            bool_label(self.ok),
            bool_label(self.top_panel),
            bool_label(self.left_panel),
            bool_label(self.right_panel)
        )
    }
}

pub fn check_bar_touches_edges(
    image: &RgbImage,
    rect: WindowRect,
) -> Result<BarEdgesReport, CheckError> {
    let (crop, _, _) = image.crop_window(rect)?;
    let mid_x = crop.width() / 2;
    let mid_y = (TOP_BAR_HEIGHT_PX / 2).min(crop.height().saturating_sub(1));
    let top_panel = crop
        .pixel(mid_x, 0)
        .is_some_and(|p| p.is_close(LIGHT_PANEL, COLOR_TOLERANCE));
    let left_panel = crop
        .pixel(0, mid_y)
        .is_some_and(|p| p.is_close(LIGHT_PANEL, COLOR_TOLERANCE));
    let right_panel = crop
        .pixel(crop.width().saturating_sub(1), mid_y)
        .is_some_and(|p| p.is_close(LIGHT_PANEL, COLOR_TOLERANCE));
    Ok(BarEdgesReport {
        ok: top_panel && left_panel && right_panel,
        top_panel,
        left_panel,
        right_panel,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackBorderReport {
    pub ok: bool,
    pub dark_pixels: usize,
    pub checked_pixels: usize,
}

impl BlackBorderReport {
    pub fn format_line(self) -> String {
        format!(
            "no_black_border_ok={} dark_pixels={} checked_pixels={}",
            bool_label(self.ok),
            self.dark_pixels,
            self.checked_pixels
        )
    }
}

pub fn check_no_black_border(
    image: &RgbImage,
    rect: WindowRect,
) -> Result<BlackBorderReport, CheckError> {
    let (crop, _, _) = image.crop_window(rect)?;
    let (w, h) = (crop.width(), crop.height());
    let mut dark_pixels = 0usize;
    let mut checked_pixels = 0usize;
    for y in 0..h {
        let on_tb = y < BORDER_RING_PX || y >= h.saturating_sub(BORDER_RING_PX);
        for x in 0..w {
            let on_lr = x < BORDER_RING_PX || x >= w.saturating_sub(BORDER_RING_PX);
            if !on_tb && !on_lr {
                continue;
            }
            if let Some(pixel) = crop.pixel(x, y) {
                checked_pixels += 1;
                if is_dark_pixel(pixel, BLACK_BORDER_MAX_CHANNEL) {
                    dark_pixels += 1;
                }
            }
        }
    }
    Ok(BlackBorderReport {
        ok: checked_pixels > 0 && dark_pixels == 0,
        dark_pixels,
        checked_pixels,
    })
}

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

pub fn find_choose_folder_button(
    image: &RgbImage,
    rect: WindowRect,
) -> Result<ButtonLookupReport, CheckError> {
    let (crop, left, top) = image.crop_window(rect)?;
    let panel_w = ADD_STEP_PANEL_WIDTH_PX.min(crop.width());
    let panel_left = crop.width().saturating_sub(panel_w) / 2;
    if !has_dimmed_backdrop(&crop, panel_left) {
        return Ok(ButtonLookupReport {
            ok: false,
            box_count: 0,
            center: None,
        });
    }
    let x_start = panel_left + MAIN_CONTENT_PADDING_PX + CHOOSE_FOLDER_OFFSET_START;
    let x_end = panel_left + MAIN_CONTENT_PADDING_PX + CHOOSE_FOLDER_OFFSET_END;
    let y_start = TOP_BAR_HEIGHT_PX.min(crop.height());
    let y_end = crop.height().saturating_sub(10);
    let mut lines = Vec::new();
    for y in y_start..y_end {
        if has_span_border_line(&crop, x_start, x_end, y) {
            lines.push(y);
        }
    }
    let boxes = pair_box_lines(&lines);
    let click_x = panel_left + MAIN_CONTENT_PADDING_PX + CHOOSE_FOLDER_CLICK_OFFSET;
    let center = boxes
        .last()
        .map(|&(btn_top, btn_bottom)| (left + click_x, top + (btn_top + btn_bottom) / 2));
    Ok(ButtonLookupReport {
        ok: center.is_some(),
        box_count: boxes.len(),
        center,
    })
}

fn has_dimmed_backdrop(crop: &RgbImage, panel_left: u32) -> bool {
    if panel_left < DIM_BACKDROP_MIN_MARGIN {
        return true;
    }
    crop.pixel(panel_left / 2, crop.height() / 2)
        .is_some_and(|pixel| is_dark_pixel(pixel, DIM_BACKDROP_MAX_CHANNEL))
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

impl SavedPlacementMode {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "size-only" => Ok(Self::SizeOnly),
            "with-pos" => Ok(Self::WithPos),
            other => Err(format!("invalid placement mode '{other}'")),
        }
    }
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

fn has_span_border_line(crop: &RgbImage, x_start: u32, x_end: u32, y: u32) -> bool {
    let mut hits = 0usize;
    let mut x = x_start;
    while x <= x_end {
        if crop
            .pixel(x, y)
            .is_some_and(|p| p.is_close(LIGHT_BORDER, COLOR_TOLERANCE))
        {
            hits += 1;
        }
        x = x.saturating_add(CHOOSE_FOLDER_STEP);
    }
    hits >= CHOOSE_FOLDER_MIN_HITS
}

fn pair_box_lines(lines: &[u32]) -> Vec<(u32, u32)> {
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

const fn is_dark_pixel(pixel: Rgb, max_channel: u8) -> bool {
    pixel.r <= max_channel && pixel.g <= max_channel && pixel.b <= max_channel
}

fn ratio(hits: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        hits as f64 / total as f64
    }
}

const fn bool_label(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}
