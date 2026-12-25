//! Unit tests for error dialog size and picture checks. Spec 08 B5, E3, A2.

use raktar_app::theme::{
    ERROR_DIALOG_HEIGHT, ERROR_DIALOG_WIDTH, LIGHT_PALETTE, WINDOW_DEFAULT_HEIGHT,
    WINDOW_DEFAULT_WIDTH,
};

use crate::checks::{LIGHT_BACKGROUND, LIGHT_BORDER};
use crate::error_dialog_check::{
    ERROR_DIALOG_MIN_HEIGHT_PX, ERROR_DIALOG_MIN_WIDTH_PX, LIGHT_FOCUS_MARK,
    QUIT_BUTTON_MAX_HEIGHT, QUIT_BUTTON_MIN_HEIGHT, check_error_dialog, check_error_dialog_size,
};
use crate::image::{Rgb, RgbImage, WindowRect};
use crate::{EXIT_CHECK_FAILED, EXIT_OK, EXIT_USAGE_ERROR, run_cli};

const SCREEN_W: u32 = 1280;
const SCREEN_H: u32 = 800;
const DIALOG_X: i32 = 430;
const DIALOG_Y: i32 = 310;
const MAIN_WIN_X: i32 = 40;
const MAIN_WIN_Y: i32 = 20;
const QUIT_TOP_OFFSET: u32 = 124;
const QUIT_HEIGHT_NORMAL: u32 = 30;
const QUIT_HALF_WIDTH: u32 = 26;
const UPPER_BOX_TOP_OFFSET: u32 = 44;
const HEADER_INK_X0: u32 = 140;
const HEADER_INK_X1: u32 = 220;
const HEADER_INK_Y0: u32 = 28;
const HEADER_INK_Y1: u32 = 32;
const BUTTON_INK_HALF_W: u32 = 8;
const BUTTON_INK_HALF_H: u32 = 2;
const SIZE_WIDTH_MAX_OK: u32 = (ERROR_DIALOG_WIDTH as u32) + 40;
const SIZE_HEIGHT_MAX_OK: u32 = (ERROR_DIALOG_HEIGHT as u32) + 60;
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

    fn draw_header_ink(&mut self, rect: WindowRect) {
        let left = rect.x as u32;
        let top = rect.y as u32;
        self.fill_rect(
            left + HEADER_INK_X0,
            top + HEADER_INK_Y0,
            left + HEADER_INK_X1,
            top + HEADER_INK_Y1,
            LIGHT_FOREGROUND,
        );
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
fn b5_e3_a2_error_dialog_accepts_valid_dialog_with_text_and_quit_button() {
    let mut canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    canvas.draw_header_ink(ERROR_RECT);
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
    assert_eq!(report.quit_button_center, Some((expected_cx, expected_cy)));
}

#[test]
fn b5_e3_a2_error_dialog_accepts_focused_quit_button_border() {
    let mut canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    canvas.draw_header_ink(ERROR_RECT);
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
fn b5_e3_a2_error_dialog_rejects_missing_text_ink() {
    let mut border_only = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    border_only.draw_box(
        ERROR_RECT,
        QUIT_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        false,
    );
    let report = check_error_dialog(&border_only.into_image(), ERROR_RECT).expect("check");
    assert!(!report.ok);
    assert_eq!(report.quit_button_center, None);

    let mut no_button_ink = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    no_button_ink.draw_header_ink(ERROR_RECT);
    no_button_ink.draw_box(
        ERROR_RECT,
        QUIT_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        false,
    );
    let report = check_error_dialog(&no_button_ink.into_image(), ERROR_RECT).expect("check");
    assert!(!report.ok);

    let mut no_header_ink = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    no_header_ink.draw_box(
        ERROR_RECT,
        QUIT_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        true,
    );
    let report = check_error_dialog(&no_header_ink.into_image(), ERROR_RECT).expect("check");
    assert!(!report.ok);
}

#[test]
fn b5_e3_a2_error_dialog_rejects_wrong_background_color() {
    let mut canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, WRONG_BG);
    canvas.draw_header_ink(ERROR_RECT);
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
    canvas.draw_header_ink(ERROR_RECT);
    canvas.draw_box(
        ERROR_RECT,
        UPPER_BOX_TOP_OFFSET,
        QUIT_HEIGHT_NORMAL,
        LIGHT_BORDER,
        true,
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
        canvas.draw_header_ink(ERROR_RECT);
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
    main_canvas.draw_header_ink(MAIN_RECT);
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
fn b5_e3_a2_error_dialog_cli_codes() {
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
