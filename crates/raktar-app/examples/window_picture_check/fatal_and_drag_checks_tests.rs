//! Unit tests for fatal-startup log verification, drag target points and drag verdicts.

use raktar_app::theme::{TOP_BAR_HEIGHT, WINDOW_CONTROL_WIDTH};

use crate::fatal_and_drag_checks::{
    DragExpectation, check_drag_verdict, check_fatal_startup_logs, compute_drag_points,
    display_file_name,
};
use crate::image::WindowRect;
use crate::{EXIT_CHECK_FAILED, EXIT_OK, EXIT_USAGE_ERROR, run_cli};

const DPI_100: u32 = 96;
const DPI_150: u32 = 144;
const SCALE_150: f64 = 1.5;
const HALF_DIVISOR: f64 = 2.0;
const RECT_X: i32 = 60;
const RECT_Y: i32 = 40;
const RECT_W: u32 = 800;
const RECT_H: u32 = 600;
const START_X: i32 = 52;
const START_Y: i32 = 36;
const MOVED_X: i32 = 92;
const MOVED_Y: i32 = 61;

#[test]
fn b5_e3_a2_fatal_startup_logs_requires_both_markers_on_same_line_and_no_panic() {
    let ok_sources = [
        (
            "server.log",
            "version=0.1.0\nevent=error_window origin=startup\n",
        ),
        ("stdout.log", ""),
        ("stderr.log", ""),
    ];
    let ok = check_fatal_startup_logs(&ok_sources);
    assert!(ok.ok);
    assert_eq!(ok.matched.as_deref(), Some("server.log:2"));
    assert_eq!(ok.panic_hit, None);

    let split_lines = [(
        "server.log",
        "event=error_window origin=running\nother origin=startup\n",
    )];
    let split = check_fatal_startup_logs(&split_lines);
    assert!(!split.ok);
    assert_eq!(split.matched, None);

    let panic_in_stderr = [
        ("server.log", "event=error_window origin=startup\n"),
        ("stderr.log", "thread 'main' panicked at src/main.rs:10:5\n"),
    ];
    let panic = check_fatal_startup_logs(&panic_in_stderr);
    assert!(!panic.ok);
    assert!(panic.panic_hit.is_some());

    let panic_in_log = [(
        "server.log",
        "event=error_window origin=startup\npanic location=main.rs:1\n",
    )];
    assert!(!check_fatal_startup_logs(&panic_in_log).ok);

    assert!(!check_fatal_startup_logs(&[]).ok);
}

#[test]
fn b11_a5_drag_points_derive_from_theme_constants_and_scale_with_dpi() {
    let rect = WindowRect {
        x: RECT_X,
        y: RECT_Y,
        width: RECT_W,
        height: RECT_H,
    };
    let p100 = compute_drag_points(rect, DPI_100).expect("100% dpi");
    assert_eq!(p100.free_x, RECT_X + (RECT_W / 2) as i32);
    assert_eq!(p100.free_y, RECT_Y + (TOP_BAR_HEIGHT / 2.0).round() as i32);
    assert_eq!(
        p100.ctrl_x,
        RECT_X + (WINDOW_CONTROL_WIDTH / 2.0).round() as i32
    );
    assert_eq!(p100.ctrl_y, p100.free_y);
    assert!(p100.delta_x > 0 && p100.delta_y > 0);

    let p150 = compute_drag_points(rect, DPI_150).expect("150% dpi");
    let half_scale_150 = SCALE_150 / HALF_DIVISOR;
    assert_eq!(
        p150.free_y,
        RECT_Y + (f64::from(TOP_BAR_HEIGHT) * half_scale_150).round() as i32
    );
    assert_eq!(
        p150.ctrl_x,
        RECT_X + (f64::from(WINDOW_CONTROL_WIDTH) * half_scale_150).round() as i32
    );

    assert!(compute_drag_points(rect, 0).is_err());
    let zero_rect = WindowRect {
        x: RECT_X,
        y: RECT_Y,
        width: 0,
        height: RECT_H,
    };
    assert!(compute_drag_points(zero_rect, DPI_100).is_err());
}

#[test]
fn b11_a5_drag_verdict_checks_moved_on_both_axes() {
    assert!(
        check_drag_verdict(
            DragExpectation::Moved,
            (START_X, START_Y),
            (MOVED_X, START_Y)
        )
        .ok
    );
    assert!(
        check_drag_verdict(
            DragExpectation::Moved,
            (START_X, START_Y),
            (START_X, MOVED_Y)
        )
        .ok
    );
    assert!(
        check_drag_verdict(
            DragExpectation::Moved,
            (START_X, START_Y),
            (MOVED_X, MOVED_Y)
        )
        .ok
    );
    assert!(
        !check_drag_verdict(
            DragExpectation::Moved,
            (START_X, START_Y),
            (START_X, START_Y)
        )
        .ok
    );
}

#[test]
fn b11_a5_drag_verdict_checks_stayed_on_both_axes() {
    assert!(
        check_drag_verdict(
            DragExpectation::Stayed,
            (START_X, START_Y),
            (START_X, START_Y)
        )
        .ok
    );
    assert!(
        !check_drag_verdict(
            DragExpectation::Stayed,
            (START_X, START_Y),
            (MOVED_X, START_Y)
        )
        .ok
    );
    assert!(
        !check_drag_verdict(
            DragExpectation::Stayed,
            (START_X, START_Y),
            (START_X, MOVED_Y)
        )
        .ok
    );
}

#[test]
fn b5_e3_a2_fatal_startup_logs_label_uses_basename_only() {
    assert_eq!(
        display_file_name("/tmp/work/logs/server-log-1.log"),
        "server-log-1.log"
    );
    assert_eq!(display_file_name("server-log-2.log"), "server-log-2.log");
}

#[test]
fn b5_b11_cli_subcommands_return_expected_exit_codes() {
    let empty_logs = vec!["fatal-startup-logs".to_string()];
    assert_eq!(run_cli(&empty_logs), EXIT_USAGE_ERROR);

    let ok_points = vec![
        "drag-points".to_string(),
        RECT_X.to_string(),
        RECT_Y.to_string(),
        RECT_W.to_string(),
        RECT_H.to_string(),
        DPI_100.to_string(),
    ];
    assert_eq!(run_cli(&ok_points), EXIT_OK);

    let ok_moved = vec![
        "drag-verdict".to_string(),
        "moved".to_string(),
        START_X.to_string(),
        START_Y.to_string(),
        MOVED_X.to_string(),
        MOVED_Y.to_string(),
    ];
    assert_eq!(run_cli(&ok_moved), EXIT_OK);

    let bad_stayed = vec![
        "drag-verdict".to_string(),
        "stayed".to_string(),
        START_X.to_string(),
        START_Y.to_string(),
        MOVED_X.to_string(),
        START_Y.to_string(),
    ];
    assert_eq!(run_cli(&bad_stayed), EXIT_CHECK_FAILED);

    let bad_expect = vec![
        "drag-verdict".to_string(),
        "invalid".to_string(),
        START_X.to_string(),
        START_Y.to_string(),
        START_X.to_string(),
        START_Y.to_string(),
    ];
    assert_eq!(run_cli(&bad_expect), EXIT_USAGE_ERROR);
}
