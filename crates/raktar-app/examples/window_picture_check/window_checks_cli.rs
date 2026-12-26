//! CLI subcommands for the Step 2 Linux window checks.

use std::fs;
use std::path::Path;

use crate::image::{CheckError, RgbImage, WindowRect};
use crate::window_checks::{
    ButtonLookupReport, ButtonsExpectation, SavedPlacementMode, check_bar_touches_edges,
    check_no_black_border, check_notice_present, check_saved_placement_json, check_top_bar_buttons,
    find_add_project_button, find_choose_folder_button, text_has_marker,
};
use crate::{EXIT_CHECK_FAILED, EXIT_OK, EXIT_USAGE_ERROR, exit_for_bool, load_png, parse_rect};

fn load_image_and_rect(
    path: &str,
    rect_args: &[String],
) -> Result<(RgbImage, WindowRect), (u8, String)> {
    let rect = parse_rect(rect_args).map_err(|m| (EXIT_USAGE_ERROR, m))?;
    let image =
        load_png(Path::new(path)).map_err(|m| (EXIT_CHECK_FAILED, format!("check_error={m}")))?;
    Ok((image, rect))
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
    let (image, rect) = match load_image_and_rect(path, rect_args) {
        Ok(pair) => pair,
        Err((code, msg)) => {
            eprintln!("{msg}");
            return code;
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

pub fn run_bar_touches_edges(args: &[String]) -> u8 {
    let [path, rect_args @ ..] = args else {
        eprintln!("usage: window_picture_check bar-touches-edges <png> <wx> <wy> <ww> <wh>");
        return EXIT_USAGE_ERROR;
    };
    let (image, rect) = match load_image_and_rect(path, rect_args) {
        Ok(pair) => pair,
        Err((code, msg)) => {
            eprintln!("{msg}");
            return code;
        }
    };
    match check_bar_touches_edges(&image, rect) {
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
    let (image, rect) = match load_image_and_rect(path, rect_args) {
        Ok(pair) => pair,
        Err((code, msg)) => {
            eprintln!("{msg}");
            return code;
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
    let (image, rect) = match load_image_and_rect(path, rect_args) {
        Ok(pair) => pair,
        Err((code, msg)) => {
            eprintln!("{msg}");
            return code;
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
    let (before, rect) = match load_image_and_rect(before_arg, rect_args) {
        Ok(pair) => pair,
        Err((code, msg)) => {
            eprintln!("{msg}");
            return code;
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

pub fn run_saved_placement(args: &[String]) -> u8 {
    let [path, mode_arg, w_arg, h_arg, max_arg, tol_arg] = args else {
        eprintln!(
            "usage: window_picture_check saved-placement <json> <size-only|with-pos> <w> <h> <true|false> <tol>"
        );
        return EXIT_USAGE_ERROR;
    };
    let Ok(mode) = parse_placement_mode(mode_arg) else {
        eprintln!("invalid placement mode: {mode_arg}");
        return EXIT_USAGE_ERROR;
    };
    let (Ok(w), Ok(h), Ok(maximized), Ok(tol)) = (
        w_arg.parse::<i32>(),
        h_arg.parse::<i32>(),
        max_arg.parse::<bool>(),
        tol_arg.parse::<i32>(),
    ) else {
        eprintln!("invalid saved-placement numeric or bool argument");
        return EXIT_USAGE_ERROR;
    };
    let raw = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("check_error=could not read {path}: {err}");
            return EXIT_CHECK_FAILED;
        }
    };
    match check_saved_placement_json(&raw, mode, w, h, maximized, tol) {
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

fn parse_placement_mode(text: &str) -> Result<SavedPlacementMode, String> {
    match text {
        "size-only" => Ok(SavedPlacementMode::SizeOnly),
        "with-pos" => Ok(SavedPlacementMode::WithPos),
        other => Err(format!("invalid placement mode '{other}'")),
    }
}
