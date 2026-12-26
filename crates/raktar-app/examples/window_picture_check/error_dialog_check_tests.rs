//! Unit tests for error dialog size, text blocks, message bounds and picture checks. Spec 08 B5, E3, A2.

use raktar_app::error_window::ERROR_MESSAGE_MIN_HEIGHT;
use raktar_app::theme::{
    ERROR_DIALOG_HEIGHT, ERROR_DIALOG_WIDTH, LIGHT_PALETTE, WINDOW_DEFAULT_HEIGHT,
    WINDOW_DEFAULT_WIDTH,
};

use crate::checks::{
    ERROR_DIALOG_HEIGHT_MARGIN, ERROR_DIALOG_WIDTH_MARGIN, LIGHT_BACKGROUND, LIGHT_BORDER,
};
use crate::error_dialog_check::{
    BoxBounds, CAUSE_BLOCK_MIN_LINE_HEIGHT_PX, ERROR_DIALOG_MIN_HEIGHT_PX,
    ERROR_DIALOG_MIN_WIDTH_PX, LIGHT_FOCUS_MARK, QUIT_BUTTON_MAX_HEIGHT, QUIT_BUTTON_MIN_HEIGHT,
    WindowFrameBounds, check_error_dialog, check_error_dialog_size, check_error_message_bounds,
};
use crate::image::{Rgb, RgbImage, WindowRect};
use crate::{EXIT_CHECK_FAILED, EXIT_OK, EXIT_USAGE_ERROR, run_cli};

const SCREEN_W: u32 = 1280;
const SCREEN_H: u32 = 800;
const DIALOG_X: i32 = 380;
const DIALOG_Y: i32 = 270;
const MAIN_WIN_X: i32 = 40;
const MAIN_WIN_Y: i32 = 20;
const QUIT_TOP_OFFSET: u32 = 196;
const QUIT_HEIGHT_NORMAL: u32 = 30;
const QUIT_HALF_WIDTH: u32 = 26;
const UPPER_BOX_TOP_OFFSET: u32 = 10;
const TEXT_INK_X0: u32 = 120;
const TEXT_INK_X1: u32 = 340;
const HEADING_TOP_OFFSET: u32 = 46;
const HEADING_HEIGHT: u32 = 18;
const CAUSE_TOP_OFFSET: u32 = 82;
const CAUSE_HEIGHT_READABLE: u32 = 14;
const CAUSE_HEIGHT_CRUSHED: u32 = 4;
const LOG_LINE_1_TOP_OFFSET: u32 = 134;
const LOG_LINE_2_TOP_OFFSET: u32 = 157;
const LOG_LINE_HEIGHT: u32 = 14;
const SHORT_SPAN_LOG_TOP_OFFSET: u32 = 112;
const BUTTON_INK_HALF_W: u32 = 8;
const BUTTON_INK_HALF_H: u32 = 2;
const SIZE_WIDTH_MAX_OK: u32 = (ERROR_DIALOG_WIDTH as u32) + ERROR_DIALOG_WIDTH_MARGIN;
const SIZE_HEIGHT_MAX_OK: u32 = (ERROR_DIALOG_HEIGHT as u32) + ERROR_DIALOG_HEIGHT_MARGIN;
const DPI_100: u32 = 96;
const DPI_150: u32 = 144;
const SCALE_150: f64 = 1.5;
const ONE_PX: f64 = 1.0;
const ZERO_PX: f64 = 0.0;
const CRUSHED_MESSAGE_HEIGHT_PX: f64 = 4.0;
const MSG_BOX_LEFT: f64 = 400.0;
const MSG_BOX_TOP: f64 = 330.0;
const MSG_BOX_WIDTH: f64 = 480.0;
const OUTSIDE_SHIFT_PX: f64 = 5.0;
const LIGHT_FOREGROUND: Rgb = Rgb::from_hex(LIGHT_PALETTE.foreground);
const WRONG_BG: Rgb = Rgb {
    r: 120,
    g: 120,
    b: 120,
};

const ERROR_RECT: WindowRect = WindowRect {
    x: DIALOG_X,
    y: DIALOG_Y,
    width: ERROR_DIALOG_WIDTH as u32,
    height: ERROR_DIALOG_HEIGHT as u32,
};

const WIN_FRAME: WindowFrameBounds = WindowFrameBounds {
    left: DIALOG_X as f64,
    top: DIALOG_Y as f64,
    right: (DIALOG_X as f64) + (ERROR_DIALOG_WIDTH as f64),
    bottom: (DIALOG_Y as f64) + (ERROR_DIALOG_HEIGHT as f64),
};

const MAIN_RECT: WindowRect = WindowRect {
    x: MAIN_WIN_X,
    y: MAIN_WIN_Y,
    width: WINDOW_DEFAULT_WIDTH as u32,
    height: WINDOW_DEFAULT_HEIGHT as u32,
};

struct DialogCanvas {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

impl DialogCanvas {
    fn solid(width: u32, height: u32, color: Rgb) -> Self {
        let mut rgb = Vec::with_capacity((width * height * 3) as usize);
        for _ in 0..(width * height) {
            rgb.push(color.r);
            rgb.push(color.g);
            rgb.push(color.b);
        }
        Self { width, height, rgb }
    }

    fn set_pixel(&mut self, x: u32, y: u32, color: Rgb) {
        if x < self.width && y < self.height {
            let idx = ((y * self.width + x) * 3) as usize;
            if let Some(slot) = self.rgb.get_mut(idx..idx + 3) {
                slot.copy_from_slice(&[color.r, color.g, color.b]);
            }
        }
    }

    fn fill_rect(&mut self, x0: u32, y0: u32, x1: u32, y1: u32, color: Rgb) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.set_pixel(x, y, color);
            }
        }
    }

    fn draw_text_band(&mut self, rect: WindowRect, top_offset: u32, height: u32) {
        let left = rect.x as u32;
        let top = rect.y as u32 + top_offset;
        let bottom = top + height.saturating_sub(1);
        self.fill_rect(
            left + TEXT_INK_X0,
            top,
            left + TEXT_INK_X1,
            bottom,
            LIGHT_FOREGROUND,
        );
    }

    fn draw_three_text_blocks(&mut self, rect: WindowRect) {
        self.draw_text_band(rect, HEADING_TOP_OFFSET, HEADING_HEIGHT);
        self.draw_text_band(rect, CAUSE_TOP_OFFSET, CAUSE_HEIGHT_READABLE);
        self.draw_text_band(rect, LOG_LINE_1_TOP_OFFSET, LOG_LINE_HEIGHT);
        self.draw_text_band(rect, LOG_LINE_2_TOP_OFFSET, LOG_LINE_HEIGHT);
    }

    fn draw_box(&mut self, rect: WindowRect, top_offset: u32, height: u32, border: Rgb, ink: bool) {
        let cx = rect.x as u32 + rect.width / 2;
        let top = rect.y as u32 + top_offset;
        let bottom = top + height;
        for x in (cx - QUIT_HALF_WIDTH)..=(cx + QUIT_HALF_WIDTH) {
            self.set_pixel(x, top, border);
            self.set_pixel(x, bottom, border);
        }
        for y in top..=bottom {
            self.set_pixel(cx - QUIT_HALF_WIDTH, y, border);
            self.set_pixel(cx + QUIT_HALF_WIDTH, y, border);
        }
        if ink {
            let cy = (top + bottom) / 2;
            self.fill_rect(
                cx - BUTTON_INK_HALF_W,
                cy - BUTTON_INK_HALF_H,
                cx + BUTTON_INK_HALF_W,
                cy + BUTTON_INK_HALF_H,
                LIGHT_FOREGROUND,
            );
        }
    }

    fn into_image(self) -> RgbImage {
        RgbImage::from_rgb(self.width, self.height, self.rgb).expect("dialog image")
    }
}

#[test]
fn b5_e3_a2_error_dialog_accepts_valid_three_block_dialog_and_quit_button() {
    let mut canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    canvas.draw_three_text_blocks(ERROR_RECT);
    canvas.draw_box(
        ERROR_RECT,
        QUIT_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        true,
    );
    let report = check_error_dialog(&canvas.into_image(), ERROR_RECT).expect("check");
    let expected_cx = (DIALOG_X as u32) + (ERROR_DIALOG_WIDTH as u32) / 2;
    let expected_cy = (DIALOG_Y as u32) + QUIT_TOP_OFFSET + QUIT_HEIGHT_NORMAL / 2;
    assert!(report.ok);
    assert!(report.size_ok);
    assert_eq!(report.button_count, 1);
    assert_eq!(report.text_blocks, 3);
    assert_eq!(report.cause_height, CAUSE_HEIGHT_READABLE);
    assert_eq!(
        report.cause_to_log_span,
        LOG_LINE_1_TOP_OFFSET - CAUSE_TOP_OFFSET
    );
    assert_eq!(report.quit_button_center, Some((expected_cx, expected_cy)));
}

#[test]
fn b5_e3_a2_error_dialog_accepts_focused_quit_button_border() {
    let mut canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    canvas.draw_three_text_blocks(ERROR_RECT);
    canvas.draw_box(
        ERROR_RECT,
        QUIT_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_FOCUS_MARK,
        true,
    );
    let report = check_error_dialog(&canvas.into_image(), ERROR_RECT).expect("check");
    assert!(report.ok);
}

#[test]
fn b5_e3_a2_error_dialog_rejects_two_block_dialog_without_cause_text() {
    let mut canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    canvas.draw_text_band(ERROR_RECT, HEADING_TOP_OFFSET, HEADING_HEIGHT);
    canvas.draw_text_band(ERROR_RECT, LOG_LINE_1_TOP_OFFSET, LOG_LINE_HEIGHT);
    canvas.draw_text_band(ERROR_RECT, LOG_LINE_2_TOP_OFFSET, LOG_LINE_HEIGHT);
    canvas.draw_box(
        ERROR_RECT,
        QUIT_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        true,
    );
    let report = check_error_dialog(&canvas.into_image(), ERROR_RECT).expect("check");
    assert!(!report.ok);
    assert_eq!(report.text_blocks, 2);
    assert_eq!(report.quit_button_center, None);
}

#[test]
fn b5_e3_a2_error_dialog_rejects_four_px_crushed_cause_block() {
    let mut canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    canvas.draw_text_band(ERROR_RECT, HEADING_TOP_OFFSET, HEADING_HEIGHT);
    canvas.draw_text_band(ERROR_RECT, CAUSE_TOP_OFFSET, CAUSE_HEIGHT_CRUSHED);
    canvas.draw_text_band(ERROR_RECT, LOG_LINE_1_TOP_OFFSET, LOG_LINE_HEIGHT);
    canvas.draw_box(
        ERROR_RECT,
        QUIT_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        true,
    );
    let report = check_error_dialog(&canvas.into_image(), ERROR_RECT).expect("check");
    assert!(!report.ok);
    assert_eq!(report.text_blocks, 3);
    assert_eq!(report.cause_height, CAUSE_HEIGHT_CRUSHED);
    assert!(report.cause_height < CAUSE_BLOCK_MIN_LINE_HEIGHT_PX);
}

#[test]
fn b5_e3_a2_error_dialog_rejects_short_cause_to_log_span() {
    let mut canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    canvas.draw_text_band(ERROR_RECT, HEADING_TOP_OFFSET, HEADING_HEIGHT);
    canvas.draw_text_band(ERROR_RECT, CAUSE_TOP_OFFSET, CAUSE_HEIGHT_READABLE);
    canvas.draw_text_band(ERROR_RECT, SHORT_SPAN_LOG_TOP_OFFSET, LOG_LINE_HEIGHT);
    canvas.draw_box(
        ERROR_RECT,
        QUIT_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        true,
    );
    let report = check_error_dialog(&canvas.into_image(), ERROR_RECT).expect("check");
    assert!(!report.ok);
    assert_eq!(report.text_blocks, 3);
    assert!(report.cause_to_log_span < ERROR_MESSAGE_MIN_HEIGHT as u32);
}

#[test]
fn b5_e3_a2_error_dialog_rejects_missing_text_ink() {
    let mut border_only = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    border_only.draw_box(
        ERROR_RECT,
        QUIT_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        false,
    );
    assert!(
        !check_error_dialog(&border_only.into_image(), ERROR_RECT)
            .expect("check")
            .ok
    );

    let mut no_button_ink = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    no_button_ink.draw_three_text_blocks(ERROR_RECT);
    no_button_ink.draw_box(
        ERROR_RECT,
        QUIT_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        false,
    );
    assert!(
        !check_error_dialog(&no_button_ink.into_image(), ERROR_RECT)
            .expect("check")
            .ok
    );

    let mut no_header_ink = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    no_header_ink.draw_box(
        ERROR_RECT,
        QUIT_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        true,
    );
    assert!(
        !check_error_dialog(&no_header_ink.into_image(), ERROR_RECT)
            .expect("check")
            .ok
    );
}

#[test]
fn b5_e3_a2_error_dialog_rejects_wrong_background_color() {
    let mut canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, WRONG_BG);
    canvas.draw_three_text_blocks(ERROR_RECT);
    canvas.draw_box(
        ERROR_RECT,
        QUIT_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        true,
    );
    let report = check_error_dialog(&canvas.into_image(), ERROR_RECT).expect("check");
    assert!(!report.ok);
    assert_eq!(report.quit_button_center, None);
}

#[test]
fn b5_e3_a2_error_dialog_picks_last_box_when_multiple_boxes_exist() {
    let mut canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    canvas.draw_three_text_blocks(ERROR_RECT);
    canvas.draw_box(
        ERROR_RECT,
        UPPER_BOX_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        false,
    );
    canvas.draw_box(
        ERROR_RECT,
        QUIT_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        true,
    );
    let report = check_error_dialog(&canvas.into_image(), ERROR_RECT).expect("check");
    let expected_cx = (DIALOG_X as u32) + (ERROR_DIALOG_WIDTH as u32) / 2;
    let expected_cy = (DIALOG_Y as u32) + QUIT_TOP_OFFSET + QUIT_HEIGHT_NORMAL / 2;
    assert!(report.ok);
    assert_eq!(report.button_count, 2);
    assert_eq!(report.quit_button_center, Some((expected_cx, expected_cy)));
}

#[test]
fn b5_e3_a2_error_dialog_rejects_out_of_range_button_heights() {
    for bad_height in [QUIT_BUTTON_MIN_HEIGHT - 1, QUIT_BUTTON_MAX_HEIGHT + 1] {
        let mut canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
        canvas.draw_three_text_blocks(ERROR_RECT);
        canvas.draw_box(ERROR_RECT, QUIT_TOP_OFFSET, bad_height, LIGHT_BORDER, true);
        let report = check_error_dialog(&canvas.into_image(), ERROR_RECT).expect("check");
        assert!(!report.ok);
        assert_eq!(report.button_count, 0);
    }
}

#[test]
fn b5_e3_a2_error_dialog_size_enforces_lower_and_upper_bounds() {
    assert!(check_error_dialog_size(ERROR_DIALOG_WIDTH as u32, ERROR_DIALOG_HEIGHT as u32).ok);
    assert!(check_error_dialog_size(ERROR_DIALOG_MIN_WIDTH_PX, ERROR_DIALOG_MIN_HEIGHT_PX).ok);
    assert!(check_error_dialog_size(SIZE_WIDTH_MAX_OK, SIZE_HEIGHT_MAX_OK).ok);
    assert!(!check_error_dialog_size(0, 0).ok);
    assert!(!check_error_dialog_size(ERROR_DIALOG_MIN_WIDTH_PX - 1, ERROR_DIALOG_HEIGHT as u32).ok);
    assert!(!check_error_dialog_size(ERROR_DIALOG_WIDTH as u32, ERROR_DIALOG_MIN_HEIGHT_PX - 1).ok);
    assert!(!check_error_dialog_size(SIZE_WIDTH_MAX_OK + 1, ERROR_DIALOG_HEIGHT as u32).ok);
    assert!(!check_error_dialog_size(ERROR_DIALOG_WIDTH as u32, SIZE_HEIGHT_MAX_OK + 1).ok);
    assert!(!check_error_dialog_size(MAIN_RECT.width, MAIN_RECT.height).ok);
}

#[test]
fn b5_e3_a2_error_dialog_rejects_main_window_and_blank_dialog() {
    let mut main_canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    main_canvas.draw_three_text_blocks(MAIN_RECT);
    main_canvas.draw_box(
        MAIN_RECT,
        QUIT_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        true,
    );
    let report = check_error_dialog(&main_canvas.into_image(), MAIN_RECT).expect("check");
    assert!(!report.ok);
    assert!(!report.size_ok);

    let blank = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    let report = check_error_dialog(&blank.into_image(), ERROR_RECT).expect("check");
    assert!(!report.ok);
    assert_eq!(report.button_count, 0);
}

#[test]
fn b5_e3_a2_error_dialog_size_and_usage_cli_codes() {
    let bad_args = vec!["error-dialog".to_string(), "only-path.png".to_string()];
    assert_eq!(run_cli(&bad_args), EXIT_USAGE_ERROR);

    let ok_size = vec![
        "error-dialog-size".to_string(),
        (ERROR_DIALOG_WIDTH as u32).to_string(),
        (ERROR_DIALOG_HEIGHT as u32).to_string(),
    ];
    assert_eq!(run_cli(&ok_size), EXIT_OK);

    let bad_size = vec![
        "error-dialog-size".to_string(),
        MAIN_RECT.width.to_string(),
        MAIN_RECT.height.to_string(),
    ];
    assert_eq!(run_cli(&bad_size), EXIT_CHECK_FAILED);
}

#[test]
fn b5_e3_a2_error_message_bounds_cli_codes() {
    let ok_msg = vec![
        "error-dialog-message-bounds".to_string(),
        MSG_BOX_LEFT.to_string(),
        MSG_BOX_TOP.to_string(),
        MSG_BOX_WIDTH.to_string(),
        ERROR_MESSAGE_MIN_HEIGHT.to_string(),
        WIN_FRAME.left.to_string(),
        WIN_FRAME.top.to_string(),
        WIN_FRAME.right.to_string(),
        WIN_FRAME.bottom.to_string(),
        DPI_100.to_string(),
    ];
    assert_eq!(run_cli(&ok_msg), EXIT_OK);

    let crushed_msg = vec![
        "error-dialog-message-bounds".to_string(),
        MSG_BOX_LEFT.to_string(),
        MSG_BOX_TOP.to_string(),
        MSG_BOX_WIDTH.to_string(),
        CRUSHED_MESSAGE_HEIGHT_PX.to_string(),
        WIN_FRAME.left.to_string(),
        WIN_FRAME.top.to_string(),
        WIN_FRAME.right.to_string(),
        WIN_FRAME.bottom.to_string(),
        DPI_100.to_string(),
    ];
    assert_eq!(run_cli(&crushed_msg), EXIT_CHECK_FAILED);

    let bad_msg_args = vec!["error-dialog-message-bounds".to_string(), "1".to_string()];
    assert_eq!(run_cli(&bad_msg_args), EXIT_USAGE_ERROR);
}

#[test]
fn b5_e3_a2_error_message_bounds_rejects_4px_and_accepts_minimum() {
    let min_h = f64::from(ERROR_MESSAGE_MIN_HEIGHT);
    let crushed = BoxBounds {
        left: MSG_BOX_LEFT,
        top: MSG_BOX_TOP,
        width: MSG_BOX_WIDTH,
        height: CRUSHED_MESSAGE_HEIGHT_PX,
    };
    let report = check_error_message_bounds(crushed, WIN_FRAME, DPI_100).expect("4px check");
    assert!(!report.ok);
    assert!(!report.height_ok);
    assert!(report.inside_window);

    let just_below = BoxBounds {
        height: min_h - ONE_PX,
        ..crushed
    };
    assert!(
        !check_error_message_bounds(just_below, WIN_FRAME, DPI_100)
            .expect("below min")
            .ok
    );

    let exact_min = BoxBounds {
        height: min_h,
        ..crushed
    };
    let ok = check_error_message_bounds(exact_min, WIN_FRAME, DPI_100).expect("exact min");
    assert!(ok.ok);
    assert!(ok.height_ok);
    assert!(ok.inside_window);
}

#[test]
fn b5_e3_a2_error_message_bounds_scales_minimum_with_dpi() {
    let min_h = f64::from(ERROR_MESSAGE_MIN_HEIGHT);
    let scaled_win = WindowFrameBounds {
        left: WIN_FRAME.left,
        top: WIN_FRAME.top,
        right: WIN_FRAME.left + f64::from(ERROR_DIALOG_WIDTH) * SCALE_150,
        bottom: WIN_FRAME.top + f64::from(ERROR_DIALOG_HEIGHT) * SCALE_150,
    };
    let unscaled = BoxBounds {
        left: MSG_BOX_LEFT,
        top: MSG_BOX_TOP,
        width: MSG_BOX_WIDTH,
        height: min_h,
    };
    let scaled_min = BoxBounds {
        height: min_h * SCALE_150,
        ..unscaled
    };
    assert!(
        check_error_message_bounds(scaled_min, scaled_win, DPI_150)
            .expect("150% dpi")
            .ok
    );
    assert!(
        !check_error_message_bounds(unscaled, scaled_win, DPI_150)
            .expect("150% dpi too short")
            .ok
    );
}

#[test]
fn b5_e3_a2_error_message_bounds_rejects_outside_window_and_invalid_inputs() {
    let min_h = f64::from(ERROR_MESSAGE_MIN_HEIGHT);
    let outside_cases = [
        BoxBounds {
            left: WIN_FRAME.left - OUTSIDE_SHIFT_PX,
            top: MSG_BOX_TOP,
            width: MSG_BOX_WIDTH,
            height: min_h,
        },
        BoxBounds {
            left: MSG_BOX_LEFT,
            top: WIN_FRAME.top - OUTSIDE_SHIFT_PX,
            width: MSG_BOX_WIDTH,
            height: min_h,
        },
        BoxBounds {
            left: WIN_FRAME.right - MSG_BOX_WIDTH + OUTSIDE_SHIFT_PX,
            top: MSG_BOX_TOP,
            width: MSG_BOX_WIDTH,
            height: min_h,
        },
        BoxBounds {
            left: MSG_BOX_LEFT,
            top: WIN_FRAME.bottom - min_h + OUTSIDE_SHIFT_PX,
            width: MSG_BOX_WIDTH,
            height: min_h,
        },
    ];
    for outside in outside_cases {
        let report = check_error_message_bounds(outside, WIN_FRAME, DPI_100).expect("outside");
        assert!(!report.ok);
        assert!(!report.inside_window);
    }

    let zero_width = BoxBounds {
        left: MSG_BOX_LEFT,
        top: MSG_BOX_TOP,
        width: ZERO_PX,
        height: min_h,
    };
    assert!(
        !check_error_message_bounds(zero_width, WIN_FRAME, DPI_100)
            .expect("zero width")
            .ok
    );
    assert!(check_error_message_bounds(zero_width, WIN_FRAME, 0).is_err());
}
