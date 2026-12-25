//! Checks a fatal startup error dialog screenshot and locates its Quit button. Spec 08 B5, E3, A2.

use std::path::Path;

use raktar_app::theme::{ERROR_DIALOG_PADDING, LIGHT_PALETTE, WINDOW_MIN_HEIGHT};

use crate::checks::{LIGHT_BACKGROUND, LIGHT_BORDER, check_window_size};
use crate::image::{CheckError, ColorCount, Rgb, RgbImage, WindowRect, count_colors};
use crate::{EXIT_CHECK_FAILED, EXIT_OK, EXIT_USAGE_ERROR, load_png, parse_rect};

const COLOR_TOLERANCE: u8 = 3;
const ERROR_DIALOG_MIN_WIDTH_PX: u32 = 200;
const ERROR_DIALOG_MIN_HEIGHT_PX: u32 = 100;
const WINDOW_MIN_HEIGHT_PX: u32 = WINDOW_MIN_HEIGHT as u32;
const BG_SAMPLE_STEP: u32 = 8;
const BG_PRESENT_MIN_RATIO: f64 = 0.40;
const QUIT_HALF_SPAN: i32 = 16;
const QUIT_SAMPLE_STEP: i32 = 2;
const QUIT_MIN_HITS: usize = 12;
const QUIT_BUTTON_MIN_HEIGHT: u32 = 20;
const QUIT_BUTTON_MAX_HEIGHT: u32 = 48;
const QUIT_SCAN_TOP_INSET: u32 = (ERROR_DIALOG_PADDING as u32) / 2;
const LIGHT_FOCUS_MARK: Rgb = Rgb::from_hex(LIGHT_PALETTE.focus_mark);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ErrorDialogReport {
    pub ok: bool,
    pub size_ok: bool,
    pub width: u32,
    pub height: u32,
    pub bg_ratio: f64,
    pub colors: ColorCount,
    pub button_count: usize,
    pub quit_button_center: Option<(u32, u32)>,
}

impl ErrorDialogReport {
    pub fn format_status_line(self) -> String {
        format!(
            "error_dialog_ok={} size_ok={} window_size={}x{} bg_ratio={:.2} unique_colors={} buttons={}",
            bool_label(self.ok),
            bool_label(self.size_ok),
            self.width,
            self.height,
            self.bg_ratio,
            self.colors.display_text(),
            self.button_count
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
    let size_report = check_window_size(rect.width, rect.height);
    let size_ok = size_report.error_size
        && rect.width >= ERROR_DIALOG_MIN_WIDTH_PX
        && rect.height >= ERROR_DIALOG_MIN_HEIGHT_PX
        && rect.height < WINDOW_MIN_HEIGHT_PX;
    let (crop, left, top) =
        image.crop_window_min(rect, ERROR_DIALOG_MIN_WIDTH_PX, ERROR_DIALOG_MIN_HEIGHT_PX)?;
    let colors = count_colors(&crop);
    let bg_ratio = measure_background_ratio(&crop);
    let (cx, boxes) = find_quit_buttons(&crop);
    let ok =
        size_ok && colors.has_multiple() && bg_ratio >= BG_PRESENT_MIN_RATIO && !boxes.is_empty();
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
        quit_button_center,
    })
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

#[cfg(test)]
mod tests {
    use raktar_app::theme::{ERROR_DIALOG_HEIGHT, ERROR_DIALOG_WIDTH};

    use super::*;
    use crate::run_cli;

    const SCREEN_W: u32 = 1280;
    const SCREEN_H: u32 = 800;
    const ERROR_RECT: WindowRect = WindowRect {
        x: 430,
        y: 310,
        width: ERROR_DIALOG_WIDTH as u32,
        height: ERROR_DIALOG_HEIGHT as u32,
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

        fn draw_quit_box(&mut self, rect: WindowRect, border: Rgb) {
            let cx = rect.x as u32 + rect.width / 2;
            let top = rect.y as u32 + 124;
            let bottom = top + 30;
            for x in (cx - 26)..=(cx + 26) {
                self.set_pixel(x, top, border);
                self.set_pixel(x, bottom, border);
            }
            for y in top..=bottom {
                self.set_pixel(cx - 26, y, border);
                self.set_pixel(cx + 26, y, border);
            }
        }

        fn into_image(self) -> RgbImage {
            RgbImage::from_rgb(self.width, self.height, self.rgb).expect("dialog image")
        }
    }

    #[test]
    fn b5_e3_a2_error_dialog_accepts_valid_dialog_and_returns_quit_center() {
        let mut canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
        canvas.draw_quit_box(ERROR_RECT, LIGHT_BORDER);
        let report = check_error_dialog(&canvas.into_image(), ERROR_RECT).expect("check");
        assert!(report.ok);
        assert!(report.size_ok);
        assert_eq!(report.button_count, 1);
        assert_eq!(report.quit_button_center, Some((640, 449)));
    }

    #[test]
    fn b5_e3_a2_error_dialog_accepts_focused_quit_button_border() {
        let mut canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
        canvas.draw_quit_box(ERROR_RECT, LIGHT_FOCUS_MARK);
        let report = check_error_dialog(&canvas.into_image(), ERROR_RECT).expect("check");
        assert!(report.ok);
        assert_eq!(report.quit_button_center, Some((640, 449)));
    }

    #[test]
    fn b5_e3_a2_error_dialog_rejects_main_window_size() {
        let main_rect = WindowRect {
            x: 40,
            y: 20,
            width: 1100,
            height: 780,
        };
        let mut canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
        canvas.draw_quit_box(main_rect, LIGHT_BORDER);
        let report = check_error_dialog(&canvas.into_image(), main_rect).expect("check");
        assert!(!report.ok);
        assert!(!report.size_ok);
        assert_eq!(report.quit_button_center, None);
    }

    #[test]
    fn b5_e3_a2_error_dialog_rejects_blank_dialog_without_quit_button() {
        let canvas = DialogCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
        let report = check_error_dialog(&canvas.into_image(), ERROR_RECT).expect("check");
        assert!(!report.ok);
        assert!(report.size_ok);
        assert_eq!(report.button_count, 0);
        assert_eq!(report.quit_button_center, None);
    }

    #[test]
    fn b5_e3_a2_error_dialog_cli_validates_arguments() {
        let args = vec!["error-dialog".to_string(), "only-path.png".to_string()];
        assert_eq!(run_cli(&args), EXIT_USAGE_ERROR);
    }
}
