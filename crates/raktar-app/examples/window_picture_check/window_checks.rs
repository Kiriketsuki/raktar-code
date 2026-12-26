//! Extra Linux window checks used only by window_picture_check.

use raktar_app::theme::{ADD_STEP_PANEL_WIDTH, MAIN_CONTENT_PADDING, WINDOW_CONTROL_WIDTH};

use crate::checks::{LIGHT_BORDER, TOP_BAR_HEIGHT_PX, bool_label, ratio};
use crate::image::{CheckError, RgbImage, WindowRect};
pub use crate::walk_shared::{
    ButtonLookupReport, LIGHT_PANEL, SavedPlacementMode, check_notice_present,
    check_saved_placement_json, find_add_project_button, text_has_marker,
};
#[cfg(test)]
pub use crate::walk_shared::{NOTICE_MAX_WIDTH_PX, NOTICE_RIGHT_GAP_PX, NOTICE_TOP_PX};
use crate::walk_shared::{is_dark_pixel, pair_box_lines};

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
const CHOOSE_FOLDER_OFFSET_START: u32 = 10;
const CHOOSE_FOLDER_OFFSET_END: u32 = 70;
const CHOOSE_FOLDER_STEP: u32 = 5;
const CHOOSE_FOLDER_MIN_HITS: usize = 11;
const CHOOSE_FOLDER_CLICK_OFFSET: u32 = 40;
const DIM_BACKDROP_MAX_CHANNEL: u8 = 180;
const DIM_BACKDROP_MIN_MARGIN: u32 = 20;

pub const WINDOW_CONTROL_WIDTH_PX: u32 = WINDOW_CONTROL_WIDTH as u32;
pub const ADD_STEP_PANEL_WIDTH_PX: u32 = ADD_STEP_PANEL_WIDTH as u32;
pub const MAIN_CONTENT_PADDING_PX: u32 = MAIN_CONTENT_PADDING as u32;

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
