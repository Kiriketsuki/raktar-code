//! Extra Linux window checks for Step 2: top-bar buttons, borders, add-step controls, notices and logs.

use std::fs;
use std::path::Path;

use raktar_app::theme::{
    ADD_STEP_PANEL_WIDTH, LIGHT_PALETTE, MAIN_CONTENT_PADDING, NOTICE_MAX_WIDTH, NOTICE_RIGHT_GAP,
    NOTICE_TOP, WINDOW_CONTROL_WIDTH,
};

use crate::checks::{LIGHT_BORDER, SIDEBAR_WIDTH_PX, TOP_BAR_HEIGHT_PX, measure_sidebar};
use crate::image::{CheckError, Rgb, RgbImage, WindowRect, measure_window_diff};
use crate::{EXIT_CHECK_FAILED, EXIT_OK, EXIT_USAGE_ERROR, exit_for_bool, load_png, parse_rect};

const COLOR_TOLERANCE: u8 = 3;
const PANEL_TOLERANCE: u8 = 8;
const BAR_SCAN_MAX_INSET: u32 = 14;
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
            other => Err(format!(
                "invalid button expectation '{other}': expected present or absent"
            )),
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
            .is_some_and(|p| p.is_close(LIGHT_PANEL, PANEL_TOLERANCE))
    })?;
    let sample_y = (bar_top + TOP_BAR_HEIGHT_PX / 2).min(crop.height().saturating_sub(1));
    let min_x = crop.width().saturating_sub(BAR_SCAN_MAX_INSET + 1);
    let bar_right = (min_x..crop.width()).rev().find(|&x| {
        crop.pixel(x, sample_y)
            .is_some_and(|p| p.is_close(LIGHT_PANEL, PANEL_TOLERANCE))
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
    let w = crop.width();
    let h = crop.height();
    let mut dark_pixels = 0usize;
    let mut checked_pixels = 0usize;
    for y in 0..h {
        let on_top_or_bottom = y < BORDER_RING_PX || y >= h.saturating_sub(BORDER_RING_PX);
        for x in 0..w {
            let on_left_or_right = x < BORDER_RING_PX || x >= w.saturating_sub(BORDER_RING_PX);
            if !on_top_or_bottom && !on_left_or_right {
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
    let sidebar = measure_sidebar(&crop);
    if sidebar.fill_ratio < SIDEBAR_PRESENT_MIN {
        return Ok(ButtonLookupReport {
            ok: false,
            box_count: 0,
            center: None,
        });
    }
    let main_w = crop.width().saturating_sub(SIDEBAR_WIDTH_PX);
    let cx = SIDEBAR_WIDTH_PX + main_w / 2;
    let y_start = (TOP_BAR_HEIGHT_PX + 10).min(crop.height());
    let y_end = crop.height().saturating_sub(10);
    let mut lines = Vec::new();
    for y in y_start..y_end {
        if has_centered_border_line(
            &crop,
            cx,
            y,
            ADD_PROJECT_HALF_SPAN,
            ADD_PROJECT_STEP,
            ADD_PROJECT_MIN_HITS,
        ) {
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
        if has_span_border_line(
            &crop,
            x_start,
            x_end,
            y,
            CHOOSE_FOLDER_STEP,
            CHOOSE_FOLDER_MIN_HITS,
        ) {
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

pub fn text_has_marker(text: &str, marker: &str) -> Option<usize> {
    if marker.is_empty() {
        return None;
    }
    text.lines()
        .enumerate()
        .find(|(_, line)| line.contains(marker))
        .map(|(idx, _)| idx + 1)
}

pub fn run_top_bar_buttons(args: &[String]) -> u8 {
    let [path, expected_arg, rect_args @ ..] = args else {
        eprintln!(
            "usage: window_picture_check top-bar-buttons <png> <present|absent> <wx> <wy> <ww> <wh>"
        );
        return EXIT_USAGE_ERROR;
    };
    let expected = match ButtonsExpectation::parse(expected_arg) {
        Ok(value) => value,
        Err(message) => {
            eprintln!("{message}");
            return EXIT_USAGE_ERROR;
        }
    };
    let rect = match parse_rect(rect_args) {
        Ok(rect) => rect,
        Err(message) => {
            eprintln!("{message}");
            return EXIT_USAGE_ERROR;
        }
    };
    let image = match load_png(Path::new(path)) {
        Ok(image) => image,
        Err(message) => {
            eprintln!("check_error={message}");
            return EXIT_CHECK_FAILED;
        }
    };
    match check_top_bar_buttons(&image, rect, expected) {
        Ok(report) => {
            println!("{}", report.format_line());
            exit_for_bool(report.ok)
        }
        Err(err) => {
            eprintln!("check_error={err}");
            EXIT_CHECK_FAILED
        }
    }
}

pub fn run_no_black_border(args: &[String]) -> u8 {
    let [path, rect_args @ ..] = args else {
        eprintln!("usage: window_picture_check no-black-border <png> <wx> <wy> <ww> <wh>");
        return EXIT_USAGE_ERROR;
    };
    let rect = match parse_rect(rect_args) {
        Ok(rect) => rect,
        Err(message) => {
            eprintln!("{message}");
            return EXIT_USAGE_ERROR;
        }
    };
    let image = match load_png(Path::new(path)) {
        Ok(image) => image,
        Err(message) => {
            eprintln!("check_error={message}");
            return EXIT_CHECK_FAILED;
        }
    };
    match check_no_black_border(&image, rect) {
        Ok(report) => {
            println!("{}", report.format_line());
            exit_for_bool(report.ok)
        }
        Err(err) => {
            eprintln!("check_error={err}");
            EXIT_CHECK_FAILED
        }
    }
}

pub fn run_add_project_button(args: &[String]) -> u8 {
    run_button_lookup(
        args,
        "add-project-button",
        "add_project",
        find_add_project_button,
    )
}

pub fn run_choose_folder_button(args: &[String]) -> u8 {
    run_button_lookup(
        args,
        "choose-folder-button",
        "choose_folder",
        find_choose_folder_button,
    )
}

fn run_button_lookup(
    args: &[String],
    command: &str,
    label: &str,
    finder: fn(&RgbImage, WindowRect) -> Result<ButtonLookupReport, CheckError>,
) -> u8 {
    let [path, rect_args @ ..] = args else {
        eprintln!("usage: window_picture_check {command} <png> <wx> <wy> <ww> <wh>");
        return EXIT_USAGE_ERROR;
    };
    let rect = match parse_rect(rect_args) {
        Ok(rect) => rect,
        Err(message) => {
            eprintln!("{message}");
            return EXIT_USAGE_ERROR;
        }
    };
    let image = match load_png(Path::new(path)) {
        Ok(image) => image,
        Err(message) => {
            eprintln!("check_error={message}");
            return EXIT_CHECK_FAILED;
        }
    };
    match finder(&image, rect) {
        Ok(report) => {
            eprintln!("{}", report.format_status_line(label));
            if let Some((bx, by)) = report.center {
                println!("{bx} {by}");
                EXIT_OK
            } else {
                EXIT_CHECK_FAILED
            }
        }
        Err(err) => {
            eprintln!("check_error={err}");
            EXIT_CHECK_FAILED
        }
    }
}

pub fn run_notice_present(args: &[String]) -> u8 {
    let [before_arg, after_arg, rect_args @ ..] = args else {
        eprintln!(
            "usage: window_picture_check notice-present <before.png> <after.png> <wx> <wy> <ww> <wh>"
        );
        return EXIT_USAGE_ERROR;
    };
    let rect = match parse_rect(rect_args) {
        Ok(rect) => rect,
        Err(message) => {
            eprintln!("{message}");
            return EXIT_USAGE_ERROR;
        }
    };
    let before = match load_png(Path::new(before_arg)) {
        Ok(image) => image,
        Err(message) => {
            eprintln!("check_error={message}");
            return EXIT_CHECK_FAILED;
        }
    };
    let after = match load_png(Path::new(after_arg)) {
        Ok(image) => image,
        Err(message) => {
            eprintln!("check_error={message}");
            return EXIT_CHECK_FAILED;
        }
    };
    match check_notice_present(&before, &after, rect) {
        Ok(report) => {
            println!("{}", report.format_line());
            exit_for_bool(report.ok)
        }
        Err(err) => {
            eprintln!("check_error={err}");
            EXIT_CHECK_FAILED
        }
    }
}

pub fn run_log_has_marker(args: &[String]) -> u8 {
    let Some((marker, paths)) = args.split_first() else {
        eprintln!("usage: window_picture_check log-has-marker <marker> <file> [...]");
        return EXIT_USAGE_ERROR;
    };
    if marker.is_empty() || paths.is_empty() {
        eprintln!("usage: window_picture_check log-has-marker <marker> <file> [...]");
        return EXIT_USAGE_ERROR;
    }
    for path in paths {
        let file_path = Path::new(path);
        if !file_path.is_file() {
            continue;
        }
        let bytes = match fs::read(file_path) {
            Ok(bytes) => bytes,
            Err(err) => {
                eprintln!("check_error=could not read {path}: {err}");
                return EXIT_CHECK_FAILED;
            }
        };
        let text = String::from_utf8_lossy(&bytes);
        if let Some(line_number) = text_has_marker(&text, marker) {
            println!("marker_found=True marker={marker} file={path}:{line_number}");
            return EXIT_OK;
        }
    }
    println!("marker_found=False marker={marker}");
    EXIT_CHECK_FAILED
}

fn has_centered_border_line(
    crop: &RgbImage,
    cx: u32,
    y: u32,
    half_span: i32,
    step: i32,
    min_hits: usize,
) -> bool {
    let mut hits = 0usize;
    let mut dx = -half_span;
    while dx <= half_span {
        if let Ok(x) = u32::try_from(cx as i32 + dx)
            && crop
                .pixel(x, y)
                .is_some_and(|p| p.is_close(LIGHT_BORDER, COLOR_TOLERANCE))
        {
            hits += 1;
        }
        dx += step;
    }
    hits >= min_hits
}

fn has_span_border_line(
    crop: &RgbImage,
    x_start: u32,
    x_end: u32,
    y: u32,
    step: u32,
    min_hits: usize,
) -> bool {
    let mut hits = 0usize;
    let mut x = x_start;
    while x <= x_end {
        if crop
            .pixel(x, y)
            .is_some_and(|p| p.is_close(LIGHT_BORDER, COLOR_TOLERANCE))
        {
            hits += 1;
        }
        x = x.saturating_add(step);
    }
    hits >= min_hits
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
