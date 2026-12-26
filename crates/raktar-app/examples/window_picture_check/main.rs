//! Checks Linux window screenshots, window sizes and logs from the command line.

mod checks;
mod checks_shared;
mod error_dialog_check;
#[cfg(test)]
mod error_dialog_check_tests;
mod fatal_and_drag_checks;
#[cfg(test)]
mod fatal_and_drag_checks_tests;
mod image;
mod quiet_wait_check;
#[cfg(test)]
mod quiet_wait_check_tests;
#[cfg(test)]
mod tests;
mod walk_shared;
mod window_checks;
mod window_checks_cli;
#[cfg(test)]
mod window_checks_tests;

use std::fs::{self, File};
use std::io::BufReader;
use std::path::Path;
use std::process::ExitCode;

use crate::checks::{
    check_colors, check_home, check_welcome, check_window_size, find_bad_log_line,
};
use crate::image::{RgbImage, WindowRect};

pub(crate) const EXIT_OK: u8 = 0;
pub(crate) const EXIT_CHECK_FAILED: u8 = 1;
pub(crate) const EXIT_USAGE_ERROR: u8 = 2;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ExitCode::from(run_cli(&args))
}

pub(crate) fn run_cli(args: &[String]) -> u8 {
    let Some((subcommand, rest)) = args.split_first() else {
        eprintln!(
            "usage: window_picture_check <colors|window-size|logs|welcome|home|error-dialog|error-dialog-size|error-dialog-message-bounds|fatal-startup-logs|drag-points|drag-verdict|top-bar-buttons|no-black-border|add-project-button|choose-folder-button|notice-present|log-has-marker|quiet-wait|quiet-wait-kept> ..."
        );
        return EXIT_USAGE_ERROR;
    };
    match subcommand.as_str() {
        "colors" => run_colors(rest),
        "window-size" => run_window_size(rest),
        "logs" => run_logs(rest),
        "welcome" => run_welcome(rest),
        "home" => run_home(rest),
        "error-dialog" => error_dialog_check::run_error_dialog(rest),
        "error-dialog-size" => error_dialog_check::run_error_dialog_size(rest),
        "error-dialog-message-bounds" => error_dialog_check::run_error_message_bounds(rest),
        "fatal-startup-logs" => fatal_and_drag_checks::run_fatal_startup_logs(rest),
        "drag-points" => fatal_and_drag_checks::run_drag_points(rest),
        "drag-verdict" => fatal_and_drag_checks::run_drag_verdict(rest),
        "top-bar-buttons" => window_checks_cli::run_top_bar_buttons(rest),
        "bar-touches-edges" => window_checks_cli::run_bar_touches_edges(rest),
        "no-black-border" => window_checks_cli::run_no_black_border(rest),
        "add-project-button" => window_checks_cli::run_add_project_button(rest),
        "choose-folder-button" => window_checks_cli::run_choose_folder_button(rest),
        "notice-present" => window_checks_cli::run_notice_present(rest),
        "saved-placement" => window_checks_cli::run_saved_placement(rest),
        "log-has-marker" => window_checks_cli::run_log_has_marker(rest),
        "quiet-wait" => quiet_wait_check::run_quiet_wait(rest),
        "quiet-wait-kept" => quiet_wait_check::run_quiet_wait_kept(rest),
        other => {
            eprintln!("unknown subcommand: {other}");
            EXIT_USAGE_ERROR
        }
    }
}

fn run_colors(args: &[String]) -> u8 {
    let [path, rect_args @ ..] = args else {
        eprintln!("usage: window_picture_check colors <png> <wx> <wy> <ww> <wh>");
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
    match check_colors(&image, rect) {
        Ok(report) => {
            println!("{}", report.format_line());
            exit_for_bool(report.ok())
        }
        Err(err) => {
            eprintln!("check_error={err}");
            EXIT_CHECK_FAILED
        }
    }
}

fn run_window_size(args: &[String]) -> u8 {
    let [width_arg, height_arg] = args else {
        eprintln!("usage: window_picture_check window-size <ww> <wh>");
        return EXIT_USAGE_ERROR;
    };
    let width = match parse_u32(width_arg, "window width") {
        Ok(value) => value,
        Err(message) => {
            eprintln!("{message}");
            return EXIT_USAGE_ERROR;
        }
    };
    let height = match parse_u32(height_arg, "window height") {
        Ok(value) => value,
        Err(message) => {
            eprintln!("{message}");
            return EXIT_USAGE_ERROR;
        }
    };
    let report = check_window_size(width, height);
    println!("{}", report.format_line());
    exit_for_bool(report.ok())
}

fn run_logs(args: &[String]) -> u8 {
    for path in args {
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
        if let Some(hit) = find_bad_log_line(&text) {
            println!("bad_log={path}:{} marker={}", hit.line_number, hit.marker);
            return EXIT_CHECK_FAILED;
        }
    }
    println!("logs_clean=true");
    EXIT_OK
}

fn run_welcome(args: &[String]) -> u8 {
    let [path, rect_args @ ..] = args else {
        eprintln!("usage: window_picture_check welcome <png> <wx> <wy> <ww> <wh>");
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
    match check_welcome(&image, rect) {
        Ok(report) => {
            eprintln!("{}", report.format_status_line());
            if let Some(&(bx, by)) = report.button_centers.get(1) {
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

fn run_home(args: &[String]) -> u8 {
    let [before_arg, after_arg, rect_args @ ..] = args else {
        eprintln!("usage: window_picture_check home <welcome.png> <home.png> <wx> <wy> <ww> <wh>");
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
    match check_home(&before, &after, rect) {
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

pub(crate) fn parse_rect(args: &[String]) -> Result<WindowRect, String> {
    let [x_arg, y_arg, w_arg, h_arg] = args else {
        return Err("expected four window bounds: <wx> <wy> <ww> <wh>".to_string());
    };
    Ok(WindowRect {
        x: parse_i32(x_arg, "window x")?,
        y: parse_i32(y_arg, "window y")?,
        width: parse_u32(w_arg, "window width")?,
        height: parse_u32(h_arg, "window height")?,
    })
}

fn parse_i32(text: &str, name: &str) -> Result<i32, String> {
    text.parse::<i32>()
        .map_err(|_| format!("invalid {name}: {text}"))
}

fn parse_u32(text: &str, name: &str) -> Result<u32, String> {
    text.parse::<u32>()
        .map_err(|_| format!("invalid {name}: {text}"))
}

pub(crate) fn load_png(path: &Path) -> Result<RgbImage, String> {
    let meta =
        fs::metadata(path).map_err(|err| format!("missing picture {}: {err}", path.display()))?;
    if meta.len() == 0 {
        return Err(format!("empty picture: {}", path.display()));
    }
    let file =
        File::open(path).map_err(|err| format!("could not open {}: {err}", path.display()))?;
    decode_png(BufReader::new(file))
}

pub(crate) fn decode_png<R: std::io::BufRead + std::io::Seek>(
    reader: R,
) -> Result<RgbImage, String> {
    let decoder = png::Decoder::new(reader);
    let mut png_reader = decoder
        .read_info()
        .map_err(|err| format!("could not read PNG header: {err}"))?;
    let buf_size = png_reader
        .output_buffer_size()
        .ok_or_else(|| "PNG output buffer size overflow".to_string())?;
    let mut buf = vec![0u8; buf_size];
    let info = png_reader
        .next_frame(&mut buf)
        .map_err(|err| format!("could not decode PNG frame: {err}"))?;
    if info.bit_depth != png::BitDepth::Eight {
        return Err(format!(
            "unsupported PNG bit depth {:?}: expected 8-bit RGB or RGBA",
            info.bit_depth
        ));
    }
    let bytes = buf
        .get(..info.buffer_size())
        .ok_or_else(|| "PNG frame exceeded buffer size".to_string())?;
    match info.color_type {
        png::ColorType::Rgb => {
            RgbImage::from_rgb(info.width, info.height, bytes.to_vec()).map_err(|e| e.to_string())
        }
        png::ColorType::Rgba => {
            RgbImage::from_rgba(info.width, info.height, bytes).map_err(|e| e.to_string())
        }
        other => Err(format!(
            "unsupported PNG color type {other:?}: expected 8-bit RGB or RGBA"
        )),
    }
}

pub(crate) const fn exit_for_bool(ok: bool) -> u8 {
    if ok { EXIT_OK } else { EXIT_CHECK_FAILED }
}
