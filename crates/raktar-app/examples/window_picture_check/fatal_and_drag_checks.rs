//! Pure fatal-startup log checks and top-bar drag rules backed by raktar_app::theme.

use std::fs;
use std::path::Path;

use raktar_app::theme::{TOP_BAR_HEIGHT, WINDOW_CONTROL_WIDTH};

use crate::image::WindowRect;
use crate::{EXIT_CHECK_FAILED, EXIT_OK, EXIT_USAGE_ERROR, exit_for_bool, parse_rect};

const BASE_DPI: f64 = 96.0;
const DRAG_DELTA_X_LOGICAL: f64 = 40.0;
const DRAG_DELTA_Y_LOGICAL: f64 = 25.0;
const ERROR_WINDOW_MARKER: &str = "event=error_window";
const STARTUP_ORIGIN_MARKER: &str = "origin=startup";
const PANIC_MARKERS: [&str; 2] = ["panic location=", "panicked at"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FatalStartupLogsReport {
    pub ok: bool,
    pub files_checked: usize,
    pub matched: Option<String>,
    pub panic_hit: Option<String>,
}

impl FatalStartupLogsReport {
    pub fn format_line(&self) -> String {
        let matched = self.matched.as_deref().unwrap_or("none");
        let panic = self.panic_hit.as_deref().unwrap_or("none");
        format!(
            "fatal_startup_logs_ok={} files={} matched={} panic={}",
            bool_label(self.ok),
            self.files_checked,
            matched,
            panic
        )
    }
}

pub fn check_fatal_startup_logs(sources: &[(&str, &str)]) -> FatalStartupLogsReport {
    let mut matched = None;
    let mut panic_hit = None;
    for &(label, text) in sources {
        for (idx, line) in text.lines().enumerate() {
            let line_no = idx + 1;
            if matched.is_none()
                && line.contains(ERROR_WINDOW_MARKER)
                && line.contains(STARTUP_ORIGIN_MARKER)
            {
                matched = Some(format!("{label}:{line_no}"));
            }
            if panic_hit.is_none()
                && let Some(marker) = PANIC_MARKERS.iter().find(|&&m| line.contains(m))
            {
                panic_hit = Some(format!("{label}:{line_no}({marker})"));
            }
        }
    }
    let ok = !sources.is_empty() && matched.is_some() && panic_hit.is_none();
    FatalStartupLogsReport {
        ok,
        files_checked: sources.len(),
        matched,
        panic_hit,
    }
}

pub fn run_fatal_startup_logs(args: &[String]) -> u8 {
    if args.is_empty() {
        eprintln!("usage: window_picture_check fatal-startup-logs <file> [...]");
        return EXIT_USAGE_ERROR;
    }
    let mut owned = Vec::with_capacity(args.len());
    for path in args {
        let file_path = Path::new(path);
        if !file_path.is_file() {
            eprintln!("check_error=missing log file: {path}");
            return EXIT_CHECK_FAILED;
        }
        let bytes = match fs::read(file_path) {
            Ok(bytes) => bytes,
            Err(err) => {
                eprintln!("check_error=could not read {path}: {err}");
                return EXIT_CHECK_FAILED;
            }
        };
        owned.push((
            display_file_name(path),
            String::from_utf8_lossy(&bytes).into_owned(),
        ));
    }
    let refs: Vec<(&str, &str)> = owned
        .iter()
        .map(|(name, text)| (*name, text.as_str()))
        .collect();
    let report = check_fatal_startup_logs(&refs);
    println!("{}", report.format_line());
    exit_for_bool(report.ok)
}

pub(crate) fn display_file_name(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragPoints {
    pub free_x: i32,
    pub free_y: i32,
    pub ctrl_x: i32,
    pub ctrl_y: i32,
    pub delta_x: i32,
    pub delta_y: i32,
}

impl DragPoints {
    pub fn format_line(self) -> String {
        format!(
            "{} {} {} {} {} {}",
            self.free_x, self.free_y, self.ctrl_x, self.ctrl_y, self.delta_x, self.delta_y
        )
    }
}

pub fn compute_drag_points(rect: WindowRect, dpi: u32) -> Result<DragPoints, String> {
    if rect.width == 0 || rect.height == 0 {
        return Err("window dimensions must be greater than zero".to_string());
    }
    if dpi == 0 {
        return Err("dpi must be greater than zero".to_string());
    }
    let scale = f64::from(dpi) / BASE_DPI;
    let bar_mid_y = (f64::from(TOP_BAR_HEIGHT) / 2.0 * scale).round() as i32;
    let ctrl_mid_x = (f64::from(WINDOW_CONTROL_WIDTH) / 2.0 * scale).round() as i32;
    let delta_x = (DRAG_DELTA_X_LOGICAL * scale).round() as i32;
    let delta_y = (DRAG_DELTA_Y_LOGICAL * scale).round() as i32;
    Ok(DragPoints {
        free_x: rect.x + (rect.width / 2) as i32,
        free_y: rect.y + bar_mid_y,
        ctrl_x: rect.x + ctrl_mid_x,
        ctrl_y: rect.y + bar_mid_y,
        delta_x,
        delta_y,
    })
}

pub fn run_drag_points(args: &[String]) -> u8 {
    let [wx, wy, ww, wh, dpi_arg] = args else {
        eprintln!("usage: window_picture_check drag-points <wx> <wy> <ww> <wh> <dpi>");
        return EXIT_USAGE_ERROR;
    };
    let rect = match parse_rect(&[wx.clone(), wy.clone(), ww.clone(), wh.clone()]) {
        Ok(rect) => rect,
        Err(message) => {
            eprintln!("{message}");
            return EXIT_USAGE_ERROR;
        }
    };
    let Ok(dpi) = dpi_arg.parse::<u32>() else {
        eprintln!("invalid dpi: {dpi_arg}");
        return EXIT_USAGE_ERROR;
    };
    match compute_drag_points(rect, dpi) {
        Ok(points) => {
            println!("{}", points.format_line());
            EXIT_OK
        }
        Err(message) => {
            eprintln!("check_error={message}");
            EXIT_CHECK_FAILED
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragExpectation {
    Moved,
    Stayed,
}

impl DragExpectation {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "moved" => Ok(Self::Moved),
            "stayed" => Ok(Self::Stayed),
            other => Err(format!("invalid drag expectation '{other}'")),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Moved => "moved",
            Self::Stayed => "stayed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragVerdictReport {
    pub ok: bool,
    pub expected: DragExpectation,
    pub moved: bool,
    pub before: (i32, i32),
    pub after: (i32, i32),
}

impl DragVerdictReport {
    pub fn format_line(self) -> String {
        let dx = self.after.0 - self.before.0;
        let dy = self.after.1 - self.before.1;
        format!(
            "drag_verdict_ok={} expected={} moved={} from={},{} to={},{} delta={},{}",
            bool_label(self.ok),
            self.expected.label(),
            bool_label(self.moved),
            self.before.0,
            self.before.1,
            self.after.0,
            self.after.1,
            dx,
            dy
        )
    }
}

pub const fn check_drag_verdict(
    expected: DragExpectation,
    before: (i32, i32),
    after: (i32, i32),
) -> DragVerdictReport {
    let moved = after.0 != before.0 || after.1 != before.1;
    let ok = match expected {
        DragExpectation::Moved => moved,
        DragExpectation::Stayed => !moved,
    };
    DragVerdictReport {
        ok,
        expected,
        moved,
        before,
        after,
    }
}

pub fn run_drag_verdict(args: &[String]) -> u8 {
    let [expect_arg, bx_arg, by_arg, ax_arg, ay_arg] = args else {
        eprintln!(
            "usage: window_picture_check drag-verdict <moved|stayed> <before_x> <before_y> <after_x> <after_y>"
        );
        return EXIT_USAGE_ERROR;
    };
    let expected = match DragExpectation::parse(expect_arg) {
        Ok(value) => value,
        Err(message) => {
            eprintln!("{message}");
            return EXIT_USAGE_ERROR;
        }
    };
    let (Ok(bx), Ok(by), Ok(ax), Ok(ay)) = (
        bx_arg.parse::<i32>(),
        by_arg.parse::<i32>(),
        ax_arg.parse::<i32>(),
        ay_arg.parse::<i32>(),
    ) else {
        eprintln!("invalid drag-verdict coordinate");
        return EXIT_USAGE_ERROR;
    };
    let report = check_drag_verdict(expected, (bx, by), (ax, ay));
    println!("{}", report.format_line());
    exit_for_bool(report.ok)
}

const fn bool_label(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}
