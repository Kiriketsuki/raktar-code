//! Unit tests for the window picture checker: the 14 view/log checks, PNG decoding and CLI codes.

use std::io::Cursor;

use crate::checks::{
    BadLogHit, ERROR_DIALOG_HEIGHT_PX, ERROR_DIALOG_WIDTH_PX, LIGHT_BACKGROUND, LIGHT_BORDER,
    LIGHT_PANEL, LIGHT_SIDEBAR, SIDEBAR_WIDTH_PX, TOP_BAR_HEIGHT_PX, check_colors, check_home,
    check_welcome, check_window_size, find_bad_log_line,
};
use crate::image::{Rgb, RgbImage, WindowRect};
use crate::{EXIT_CHECK_FAILED, EXIT_OK, EXIT_USAGE_ERROR, decode_png, run_cli};

const SCREEN_W: u32 = 1280;
const SCREEN_H: u32 = 800;
const X11_RECT: WindowRect = WindowRect {
    x: 1,
    y: 20,
    width: 1100,
    height: 775,
};

struct Canvas {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

impl Canvas {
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

    fn draw_button(&mut self, x0: u32, y0: u32, x1: u32, y1: u32) {
        self.fill_rect(x0, y0, x1, y1, LIGHT_PANEL);
        for x in x0..=x1 {
            self.set_pixel(x, y0, LIGHT_BORDER);
            self.set_pixel(x, y1, LIGHT_BORDER);
        }
        for y in y0..=y1 {
            self.set_pixel(x0, y, LIGHT_BORDER);
            self.set_pixel(x1, y, LIGHT_BORDER);
        }
    }

    fn into_image(self) -> RgbImage {
        RgbImage::from_rgb(self.width, self.height, self.rgb).expect("synthetic image")
    }
}

fn solid_with_wm_bar() -> RgbImage {
    let mut canvas = Canvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    canvas.fill_rect(
        0,
        0,
        1279,
        19,
        Rgb {
            r: 80,
            g: 120,
            b: 180,
        },
    );
    canvas.fill_rect(10, 10, 200, 10, LIGHT_PANEL);
    canvas.into_image()
}

fn one_button_welcome() -> RgbImage {
    let mut canvas = Canvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    canvas.draw_button(300, 260, 850, 296);
    canvas.into_image()
}

fn two_button_welcome() -> RgbImage {
    let mut canvas = Canvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    canvas.draw_button(300, 260, 850, 296);
    canvas.draw_button(300, 305, 850, 341);
    canvas.into_image()
}

fn home_canvas_without_border() -> Canvas {
    let mut canvas = Canvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    canvas.fill_rect(
        1,
        20 + TOP_BAR_HEIGHT_PX,
        SIDEBAR_WIDTH_PX,
        794,
        LIGHT_SIDEBAR,
    );
    canvas.draw_button(500, 350, 620, 386);
    canvas
}

fn home_without_border() -> RgbImage {
    home_canvas_without_border().into_image()
}

fn valid_home() -> RgbImage {
    let mut canvas = home_canvas_without_border();
    for y in (20 + TOP_BAR_HEIGHT_PX)..=794 {
        canvas.set_pixel(SIDEBAR_WIDTH_PX, y, LIGHT_BORDER);
    }
    canvas.into_image()
}

fn encode_test_png(
    width: u32,
    height: u32,
    color_type: png::ColorType,
    bit_depth: png::BitDepth,
    data: &[u8],
) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(color_type);
        encoder.set_depth(bit_depth);
        let mut writer = encoder.write_header().expect("png header");
        writer.write_image_data(data).expect("png data");
    }
    out
}

#[test]
fn s1b_error_window_size_fails() {
    let report = check_window_size(ERROR_DIALOG_WIDTH_PX, ERROR_DIALOG_HEIGHT_PX);
    assert!(!report.ok());
    assert!(report.error_size);
}

#[test]
fn s1b_main_window_size_passes() {
    let report = check_window_size(1100, 775);
    assert!(report.ok());
}

#[test]
fn s1b_error_window_log_fails() {
    let hit = find_bad_log_line("2026-12-25T10:00:00Z event=error_window origin=startup\n");
    assert_eq!(
        hit,
        Some(BadLogHit {
            line_number: 1,
            marker: "event=error_window"
        })
    );
}

#[test]
fn s1b_panic_log_fails() {
    let hit = find_bad_log_line("2026-12-25T10:00:00Z panic location=src/main.rs:10:1\n");
    assert_eq!(
        hit,
        Some(BadLogHit {
            line_number: 1,
            marker: "panic location="
        })
    );
}

#[test]
fn s1b_clean_log_passes() {
    let hit = find_bad_log_line("{\"event\":\"server_ready\",\"message\":\"server is ready\"}\n");
    assert_eq!(hit, None);
}

#[test]
fn s1c_solid_window_with_bar_fails() {
    let report = check_colors(&solid_with_wm_bar(), X11_RECT).expect("crop");
    assert!(!report.ok());
    assert_eq!(report.colors.unique_at_most, 1);
}

#[test]
fn s1d_zero_button_welcome_fails() {
    let report = check_welcome(&solid_with_wm_bar(), X11_RECT).expect("crop");
    assert!(!report.ok);
    assert_eq!(report.button_count, 0);
    assert_eq!(report.button_centers.get(1).copied(), None);
}

#[test]
fn s1d_one_button_welcome_fails() {
    let report = check_welcome(&one_button_welcome(), X11_RECT).expect("crop");
    assert!(!report.ok);
    assert_eq!(report.button_count, 1);
    assert_eq!(report.button_centers.get(1).copied(), None);
}

#[test]
fn s1d_two_button_welcome_passes() {
    let report = check_welcome(&two_button_welcome(), X11_RECT).expect("crop");
    assert!(report.ok);
    assert_eq!(report.button_count, 2);
    assert_eq!(report.button_centers.get(1).copied(), Some((551, 323)));
}

#[test]
fn s1e_welcome_as_home_fails() {
    let welcome = two_button_welcome();
    let report = check_home(&welcome, &welcome, X11_RECT).expect("crop");
    assert!(!report.ok);
}

#[test]
fn s1e_solid_as_home_fails() {
    let welcome = two_button_welcome();
    let solid = solid_with_wm_bar();
    let report = check_home(&welcome, &solid, X11_RECT).expect("crop");
    assert!(!report.ok);
}

#[test]
fn s1e_no_border_as_home_fails() {
    let welcome = two_button_welcome();
    let no_border = home_without_border();
    let report = check_home(&welcome, &no_border, X11_RECT).expect("crop");
    assert!(!report.ok);
}

#[test]
fn s1e_home_as_welcome_fails() {
    let report = check_welcome(&valid_home(), X11_RECT).expect("crop");
    assert!(!report.ok);
}

#[test]
fn s1e_valid_home_passes() {
    let welcome = two_button_welcome();
    let home = valid_home();
    let report = check_home(&welcome, &home, X11_RECT).expect("crop");
    assert!(report.ok);
}

#[test]
fn decodes_eight_bit_rgb_png() {
    let bytes = encode_test_png(
        2,
        1,
        png::ColorType::Rgb,
        png::BitDepth::Eight,
        &[1, 2, 3, 4, 5, 6],
    );
    let img = decode_png(Cursor::new(bytes)).expect("rgb png");
    assert_eq!(img.pixel(0, 0), Some(Rgb { r: 1, g: 2, b: 3 }));
    assert_eq!(img.pixel(1, 0), Some(Rgb { r: 4, g: 5, b: 6 }));
}

#[test]
fn decodes_eight_bit_rgba_png() {
    let bytes = encode_test_png(
        2,
        1,
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        &[10, 20, 30, 255, 40, 50, 60, 0],
    );
    let img = decode_png(Cursor::new(bytes)).expect("rgba png");
    assert_eq!(
        img.pixel(0, 0),
        Some(Rgb {
            r: 10,
            g: 20,
            b: 30
        })
    );
    assert_eq!(
        img.pixel(1, 0),
        Some(Rgb {
            r: 40,
            g: 50,
            b: 60
        })
    );
}

#[test]
fn rejects_grayscale_and_sixteen_bit_png() {
    let gray = encode_test_png(
        1,
        1,
        png::ColorType::Grayscale,
        png::BitDepth::Eight,
        &[128],
    );
    let err = decode_png(Cursor::new(gray)).expect_err("grayscale must fail");
    assert!(err.contains("unsupported PNG color type"));

    let sixteen = encode_test_png(
        1,
        1,
        png::ColorType::Rgb,
        png::BitDepth::Sixteen,
        &[0, 1, 0, 2, 0, 3],
    );
    let err = decode_png(Cursor::new(sixteen)).expect_err("16-bit must fail");
    assert!(err.contains("unsupported PNG bit depth"));
}

#[test]
fn rejects_invalid_png_bytes() {
    let err = decode_png(Cursor::new(b"not a png".to_vec())).expect_err("bad bytes must fail");
    assert!(err.contains("could not read PNG header"));
}

#[test]
fn cli_returns_usage_and_check_exit_codes() {
    assert_eq!(run_cli(&[]), EXIT_USAGE_ERROR);
    assert_eq!(run_cli(&["unknown".to_string()]), EXIT_USAGE_ERROR);
    assert_eq!(
        run_cli(&[
            "window-size".to_string(),
            "420".to_string(),
            "180".to_string()
        ]),
        EXIT_CHECK_FAILED
    );
    assert_eq!(
        run_cli(&[
            "window-size".to_string(),
            "1100".to_string(),
            "775".to_string()
        ]),
        EXIT_OK
    );
    assert_eq!(
        run_cli(&[
            "colors".to_string(),
            "missing.png".to_string(),
            "0".to_string(),
            "0".to_string(),
            "1100".to_string(),
            "775".to_string()
        ]),
        EXIT_CHECK_FAILED
    );
}
