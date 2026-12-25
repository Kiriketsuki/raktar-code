//! Checks a fatal startup error dialog screenshot, size and Quit button. Spec 08 B5, E3, A2.

use std::path::Path;

use raktar_app::error_window::ERROR_MESSAGE_MIN_HEIGHT;
use raktar_app::theme::{ERROR_DIALOG_PADDING, LIGHT_PALETTE, WINDOW_MIN_HEIGHT};

use crate::checks::{LIGHT_BACKGROUND, LIGHT_BORDER, check_window_size};
use crate::image::{CheckError, ColorCount, Rgb, RgbImage, WindowRect, count_colors};
use crate::{EXIT_CHECK_FAILED, EXIT_OK, EXIT_USAGE_ERROR, exit_for_bool, load_png, parse_rect};

const BASE_DPI: f64 = 96.0;
const COLOR_TOLERANCE: u8 = 3;
pub(crate) const ERROR_DIALOG_MIN_WIDTH_PX: u32 = 200;
pub(crate) const ERROR_DIALOG_MIN_HEIGHT_PX: u32 = 100;
const WINDOW_MIN_HEIGHT_PX: u32 = WINDOW_MIN_HEIGHT as u32;
const BG_SAMPLE_STEP: u32 = 8;
const BG_PRESENT_MIN_RATIO: f64 = 0.40;
const QUIT_HALF_SPAN: i32 = 16;
const QUIT_SAMPLE_STEP: i32 = 2;
const QUIT_MIN_HITS: usize = 12;
pub(crate) const QUIT_BUTTON_MIN_HEIGHT: u32 = 20;
pub(crate) const QUIT_BUTTON_MAX_HEIGHT: u32 = 48;
const QUIT_SCAN_TOP_INSET: u32 = (ERROR_DIALOG_PADDING as u32) / 2;
const TEXT_INK_MAX_CHANNEL: u8 = 180;
const HEADER_MIN_INK_PIXELS: usize = 40;
const BUTTON_MIN_INK_PIXELS: usize = 12;
const BOX_INNER_INSET_PX: u32 = 2;
const TEXT_BLOCK_MIN_ROW_INK: usize = 4;
const TEXT_BLOCK_MERGE_GAP_PX: u32 = 12;
const REQUIRED_TEXT_BLOCKS: usize = 3;
pub(crate) const CAUSE_BLOCK_MIN_LINE_HEIGHT_PX: u32 = 10;
const CAUSE_BLOCK_MIN_INK_PIXELS: usize = 40;
const CAUSE_TO_LOG_MIN_SPAN_PX: u32 = ERROR_MESSAGE_MIN_HEIGHT as u32;
pub(crate) const LIGHT_FOCUS_MARK: Rgb = Rgb::from_hex(LIGHT_PALETTE.focus_mark);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ErrorDialogSizeReport {
    pub ok: bool,
    pub width: u32,
    pub height: u32,
}

impl ErrorDialogSizeReport {
    pub fn format_line(self) -> String {
        format!(
            "error_dialog_size_ok={} window_size={}x{}",
            bool_label(self.ok),
            self.width,
            self.height
        )
    }
}

pub fn check_error_dialog_size(width: u32, height: u32) -> ErrorDialogSizeReport {
    let size_report = check_window_size(width, height);
    let ok = size_report.error_size
        && width >= ERROR_DIALOG_MIN_WIDTH_PX
        && (ERROR_DIALOG_MIN_HEIGHT_PX..WINDOW_MIN_HEIGHT_PX).contains(&height);
    ErrorDialogSizeReport { ok, width, height }
}

pub fn run_error_dialog_size(args: &[String]) -> u8 {
    let [width_arg, height_arg] = args else {
        eprintln!("usage: window_picture_check error-dialog-size <ww> <wh>");
        return EXIT_USAGE_ERROR;
    };
    let (Ok(width), Ok(height)) = (width_arg.parse::<u32>(), height_arg.parse::<u32>()) else {
        eprintln!("invalid error-dialog-size dimensions");
        return EXIT_USAGE_ERROR;
    };
    let report = check_error_dialog_size(width, height);
    println!("{}", report.format_line());
    exit_for_bool(report.ok)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxBounds {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowFrameBounds {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ErrorMessageBoundsReport {
    pub ok: bool,
    pub height_ok: bool,
    pub inside_window: bool,
    pub logical_height: f64,
    pub min_logical_height: f64,
    pub width: f64,
    pub height: f64,
}

impl ErrorMessageBoundsReport {
    pub fn format_line(self) -> String {
        format!(
            "error_message_bounds_ok={} height_ok={} inside_window={} size={:.0}x{:.0} logical_height={:.1} min_height={:.1}",
            bool_label(self.ok),
            bool_label(self.height_ok),
            bool_label(self.inside_window),
            self.width,
            self.height,
            self.logical_height,
            self.min_logical_height
        )
    }
}

pub fn check_error_message_bounds(
    msg: BoxBounds,
    window: WindowFrameBounds,
    dpi: u32,
) -> Result<ErrorMessageBoundsReport, String> {
    let all_finite = [
        msg.left,
        msg.top,
        msg.width,
        msg.height,
        window.left,
        window.top,
        window.right,
        window.bottom,
    ]
    .iter()
    .all(|v| v.is_finite());
    if !all_finite {
        return Err("bounds must be finite numbers".to_string());
    }
    if dpi == 0 {
        return Err("dpi must be greater than zero".to_string());
    }
    if window.right <= window.left || window.bottom <= window.top {
        return Err("window frame bounds must have positive size".to_string());
    }
    let scale = f64::from(dpi) / BASE_DPI;
    let logical_height = msg.height / scale;
    let min_logical_height = f64::from(ERROR_MESSAGE_MIN_HEIGHT);
    let height_ok = msg.width > 0.0 && msg.height > 0.0 && logical_height >= min_logical_height;
    let msg_right = msg.left + msg.width;
    let msg_bottom = msg.top + msg.height;
    let inside_window = msg.left >= window.left
        && msg.top >= window.top
        && msg_right <= window.right
        && msg_bottom <= window.bottom;
    Ok(ErrorMessageBoundsReport {
        ok: height_ok && inside_window,
        height_ok,
        inside_window,
        logical_height,
        min_logical_height,
        width: msg.width,
        height: msg.height,
    })
}

pub fn run_error_message_bounds(args: &[String]) -> u8 {
    let [ml, mt, mw, mh, wl, wt, wr, wb, dpi_arg] = args else {
        eprintln!(
            "usage: window_picture_check error-dialog-message-bounds <msg_left> <msg_top> <msg_w> <msg_h> <win_left> <win_top> <win_right> <win_bottom> <dpi>"
        );
        return EXIT_USAGE_ERROR;
    };
    let (Ok(left), Ok(top), Ok(width), Ok(height), Ok(wl), Ok(wt), Ok(wr), Ok(wb), Ok(dpi)) = (
        ml.parse::<f64>(),
        mt.parse::<f64>(),
        mw.parse::<f64>(),
        mh.parse::<f64>(),
        wl.parse::<f64>(),
        wt.parse::<f64>(),
        wr.parse::<f64>(),
        wb.parse::<f64>(),
        dpi_arg.parse::<u32>(),
    ) else {
        eprintln!("invalid error-dialog-message-bounds numeric argument");
        return EXIT_USAGE_ERROR;
    };
    let msg = BoxBounds {
        left,
        top,
        width,
        height,
    };
    let window = WindowFrameBounds {
        left: wl,
        top: wt,
        right: wr,
        bottom: wb,
    };
    match check_error_message_bounds(msg, window, dpi) {
        Ok(report) => {
            println!("{}", report.format_line());
            exit_for_bool(report.ok)
        }
        Err(message) => {
            eprintln!("check_error={message}");
            EXIT_CHECK_FAILED
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextBlock {
    pub top: u32,
    pub bottom: u32,
    pub ink_pixels: usize,
}

impl TextBlock {
    pub const fn height(self) -> u32 {
        self.bottom.saturating_sub(self.top).saturating_add(1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ErrorDialogReport {
    pub ok: bool,
    pub size_ok: bool,
    pub width: u32,
    pub height: u32,
    pub bg_ratio: f64,
    pub colors: ColorCount,
    pub button_count: usize,
    pub text_blocks: usize,
    pub cause_height: u32,
    pub cause_to_log_span: u32,
    pub header_ink_pixels: usize,
    pub button_ink_pixels: usize,
    pub quit_button_center: Option<(u32, u32)>,
}

impl ErrorDialogReport {
    pub fn format_status_line(self) -> String {
        format!(
            "error_dialog_ok={} size_ok={} window_size={}x{} bg_ratio={:.2} unique_colors={} buttons={} text_blocks={} cause_height={} cause_span={} header_ink={} button_ink={}",
            bool_label(self.ok),
            bool_label(self.size_ok),
            self.width,
            self.height,
            self.bg_ratio,
            self.colors.display_text(),
            self.button_count,
            self.text_blocks,
            self.cause_height,
            self.cause_to_log_span,
            self.header_ink_pixels,
            self.button_ink_pixels
        )
    }
}

pub fn run_error_dialog(args: &[String]) -> u8 {
    let [path, rect_args @ ..] = args else {
        eprintln!("usage: window_picture_check error-dialog <png> <wx> <wy> <ww> <wh>");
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
    match check_error_dialog(&image, rect) {
        Ok(report) => {
            eprintln!("{}", report.format_status_line());
            if let Some((bx, by)) = report.quit_button_center {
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

pub fn check_error_dialog(
    image: &RgbImage,
    rect: WindowRect,
) -> Result<ErrorDialogReport, CheckError> {
    let size_ok = check_error_dialog_size(rect.width, rect.height).ok;
    let (crop, left, top) =
        image.crop_window_min(rect, ERROR_DIALOG_MIN_WIDTH_PX, ERROR_DIALOG_MIN_HEIGHT_PX)?;
    let colors = count_colors(&crop);
    let bg_ratio = measure_background_ratio(&crop);
    let (cx, boxes) = find_quit_buttons(&crop);
    let text = measure_dialog_text(&crop, cx, boxes.last().copied());
    let ok = size_ok
        && colors.has_multiple()
        && bg_ratio >= BG_PRESENT_MIN_RATIO
        && !boxes.is_empty()
        && text.ok;
    let quit_button_center = if ok {
        boxes
            .last()
            .map(|(btn_top, btn_bottom)| (left + cx, top + (btn_top + btn_bottom) / 2))
    } else {
        None
    };
    Ok(ErrorDialogReport {
        ok,
        size_ok,
        width: crop.width(),
        height: crop.height(),
        bg_ratio,
        colors,
        button_count: boxes.len(),
        text_blocks: text.block_count,
        cause_height: text.cause_height,
        cause_to_log_span: text.cause_to_log_span,
        header_ink_pixels: text.header_ink_pixels,
        button_ink_pixels: text.button_ink_pixels,
        quit_button_center,
    })
}

#[derive(Clone, Copy, Debug, Default)]
struct DialogTextMetrics {
    ok: bool,
    block_count: usize,
    cause_height: u32,
    cause_to_log_span: u32,
    header_ink_pixels: usize,
    button_ink_pixels: usize,
}

fn measure_dialog_text(
    crop: &RgbImage,
    cx: u32,
    quit_box: Option<(u32, u32)>,
) -> DialogTextMetrics {
    let Some((btn_top, btn_bottom)) = quit_box else {
        return DialogTextMetrics::default();
    };
    let header_end = btn_top.saturating_sub(BOX_INNER_INSET_PX);
    let header_ink_pixels = count_dark_ink(crop, 0, crop.width(), BOX_INNER_INSET_PX, header_end);
    let btn_x0 = cx.saturating_sub(QUIT_HALF_SPAN as u32);
    let btn_x1 = (cx + QUIT_HALF_SPAN as u32 + 1).min(crop.width());
    let btn_y0 = btn_top.saturating_add(BOX_INNER_INSET_PX);
    let btn_y1 = btn_bottom.saturating_sub(BOX_INNER_INSET_PX);
    let button_ink_pixels = count_dark_ink(crop, btn_x0, btn_x1, btn_y0, btn_y1);
    let blocks = find_text_blocks_above(crop, header_end);
    let (blocks_ok, cause_height, cause_to_log_span) = evaluate_text_blocks(&blocks);
    let ok = blocks_ok
        && header_ink_pixels >= HEADER_MIN_INK_PIXELS
        && button_ink_pixels >= BUTTON_MIN_INK_PIXELS;
    DialogTextMetrics {
        ok,
        block_count: blocks.len(),
        cause_height,
        cause_to_log_span,
        header_ink_pixels,
        button_ink_pixels,
    }
}

fn find_text_blocks_above(crop: &RgbImage, limit_y: u32) -> Vec<TextBlock> {
    let mut blocks: Vec<TextBlock> = Vec::new();
    for y in BOX_INNER_INSET_PX..limit_y {
        let row_ink = count_dark_ink(crop, 0, crop.width(), y, y.saturating_add(1));
        if row_ink < TEXT_BLOCK_MIN_ROW_INK {
            continue;
        }
        if let Some(last) = blocks.last_mut()
            && y.saturating_sub(last.bottom).saturating_sub(1) <= TEXT_BLOCK_MERGE_GAP_PX
        {
            last.bottom = y;
            last.ink_pixels += row_ink;
        } else {
            blocks.push(TextBlock {
                top: y,
                bottom: y,
                ink_pixels: row_ink,
            });
        }
    }
    blocks
}

fn evaluate_text_blocks(blocks: &[TextBlock]) -> (bool, u32, u32) {
    let (Some(cause), Some(log_folder)) = (blocks.get(1), blocks.last()) else {
        return (false, 0, 0);
    };
    if blocks.len() < REQUIRED_TEXT_BLOCKS {
        return (false, 0, 0);
    }
    let cause_height = cause.height();
    let cause_to_log_span = log_folder.top.saturating_sub(cause.top);
    let ok = cause_height >= CAUSE_BLOCK_MIN_LINE_HEIGHT_PX
        && cause.ink_pixels >= CAUSE_BLOCK_MIN_INK_PIXELS
        && cause_to_log_span >= CAUSE_TO_LOG_MIN_SPAN_PX;
    (ok, cause_height, cause_to_log_span)
}

fn count_dark_ink(crop: &RgbImage, x0: u32, x1: u32, y0: u32, y1: u32) -> usize {
    let mut ink = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            if crop.pixel(x, y).is_some_and(is_text_ink) {
                ink += 1;
            }
        }
    }
    ink
}

const fn is_text_ink(pixel: Rgb) -> bool {
    pixel.r <= TEXT_INK_MAX_CHANNEL
        && pixel.g <= TEXT_INK_MAX_CHANNEL
        && pixel.b <= TEXT_INK_MAX_CHANNEL
}

fn measure_background_ratio(crop: &RgbImage) -> f64 {
    let mut hits = 0usize;
    let mut total = 0usize;
    let mut y = 0u32;
    while y < crop.height() {
        let mut x = 0u32;
        while x < crop.width() {
            total += 1;
            if crop
                .pixel(x, y)
                .is_some_and(|p| p.is_close(LIGHT_BACKGROUND, COLOR_TOLERANCE))
            {
                hits += 1;
            }
            x += BG_SAMPLE_STEP;
        }
        y += BG_SAMPLE_STEP;
    }
    if total == 0 {
        0.0
    } else {
        hits as f64 / total as f64
    }
}

fn find_quit_buttons(crop: &RgbImage) -> (u32, Vec<(u32, u32)>) {
    let cx = crop.width() / 2;
    let y_start = QUIT_SCAN_TOP_INSET.min(crop.height());
    let mut lines = Vec::new();
    for y in y_start..crop.height() {
        if has_quit_border_line(crop, cx, y) {
            lines.push(y);
        }
    }
    (cx, pair_quit_lines(&lines))
}

fn has_quit_border_line(crop: &RgbImage, cx: u32, y: u32) -> bool {
    let mut hits = 0usize;
    let mut dx = -QUIT_HALF_SPAN;
    while dx <= QUIT_HALF_SPAN {
        if let Ok(x) = u32::try_from(cx as i32 + dx)
            && crop.pixel(x, y).is_some_and(|p| {
                p.is_close(LIGHT_BORDER, COLOR_TOLERANCE)
                    || p.is_close(LIGHT_FOCUS_MARK, COLOR_TOLERANCE)
            })
        {
            hits += 1;
        }
        dx += QUIT_SAMPLE_STEP;
    }
    hits >= QUIT_MIN_HITS
}

fn pair_quit_lines(lines: &[u32]) -> Vec<(u32, u32)> {
    let mut boxes = Vec::new();
    let mut idx = 0usize;
    while let (Some(&top), Some(&bottom)) = (lines.get(idx), lines.get(idx + 1)) {
        let height = bottom.saturating_sub(top);
        if (QUIT_BUTTON_MIN_HEIGHT..=QUIT_BUTTON_MAX_HEIGHT).contains(&height) {
            boxes.push((top, bottom));
            idx += 2;
        } else {
            idx += 1;
        }
    }
    boxes
}

const fn bool_label(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}
