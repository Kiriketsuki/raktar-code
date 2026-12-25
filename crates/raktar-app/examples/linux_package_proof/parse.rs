//! Pure parsing, verification rules and named constants for Linux package proof runs.

use raktar_app::theme::{TOP_BAR_HEIGHT, WINDOW_CONTROL_WIDTH};

pub const X11_DISPLAY: &str = ":99";
pub const XVFB_SCREEN_SPEC: &str = "1280x800x24";
pub const EXPECTED_WINDOW_TITLE: &str = "Raktar Code";
pub const PICTURE_FILE_NAME: &str = "linux-package-window.png";
pub const SUMMARY_FILE_NAME: &str = "summary.md";

pub const POLL_INTERVAL_MS: u64 = 250;
pub const PICTURE_POLL_INTERVAL_MS: u64 = 500;
pub const DISPLAY_READY_TIMEOUT_SECS: u64 = 10;
pub const WM_READY_TIMEOUT_SECS: u64 = 10;
pub const WINDOW_WAIT_TIMEOUT_SECS: u64 = 60;
pub const SERVER_READY_TIMEOUT_SECS: u64 = 30;
pub const PICTURE_WAIT_TIMEOUT_SECS: u64 = 25;
pub const CLOSE_FALLBACK_WAIT_SECS: u64 = 5;
pub const CLOSE_EXIT_TIMEOUT_SECS: u64 = 15;
pub const LEFTOVER_SERVER_TIMEOUT_SECS: u64 = 5;
pub const SIGNAL_WAIT_TIMEOUT_SECS: u64 = 3;

#[cfg(unix)]
pub const RUNTIME_DIR_MODE: u32 = 0o700;
const HALF_DIVISOR: i32 = 2;
const PROC_STAT_SESSION_FIELD_INDEX: usize = 3;
const PROC_STAT_ZOMBIE_STATE: &str = "Z";

pub const EXPECTED_ARCHIVE_ENTRIES: [&str; 6] = [
    "LICENSE",
    "THIRD-PARTY-LICENSES.txt",
    "raktar",
    "raktar-code.desktop",
    "raktar-code.png",
    "raktar-server",
];

pub const EXPECTED_EXECUTABLES: [&str; 2] = ["raktar", "raktar-server"];
pub const EXPECTED_DATA_FILES: [&str; 4] = [
    "LICENSE",
    "THIRD-PARTY-LICENSES.txt",
    "raktar-code.desktop",
    "raktar-code.png",
];
pub const DESKTOP_FILE_NAME: &str = "raktar-code.desktop";
pub const REQUIRED_DESKTOP_LINES: [&str; 2] = ["StartupWMClass=raktar-code", "Icon=raktar-code"];

const SERVER_READY_MARKERS: [&str; 2] = [
    "\"event\":\"server_ready\"",
    "\"message\":\"server is ready\"",
];
const SUPPORTING_WM_MARKER: &str = "window id # 0x";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Computes the fallback click target for the top-right close button from theme constants.
pub fn close_button_point(rect: WindowRect) -> (i32, i32) {
    let inset_x = (WINDOW_CONTROL_WIDTH as i32) / HALF_DIVISOR;
    let inset_y = (TOP_BAR_HEIGHT as i32) / HALF_DIVISOR;
    (rect.x + rect.width as i32 - inset_x, rect.y + inset_y)
}

pub fn parse_xprop_cardinal(output: &str) -> Option<u32> {
    let (_, value) = output.split_once("= ")?;
    value.split_whitespace().next()?.parse::<u32>().ok()
}

pub fn parse_xprop_string(output: &str) -> Option<String> {
    let (_, value) = output.split_once("= ")?;
    let trimmed = value.trim();
    let inner = trimmed.strip_prefix('"')?.strip_suffix('"')?;
    Some(inner.to_string())
}

pub fn parse_xwininfo_geometry(output: &str) -> Option<WindowRect> {
    let mut x = None;
    let mut y = None;
    let mut width = None;
    let mut height = None;
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Absolute upper-left X:") {
            x = rest.trim().parse::<i32>().ok();
        } else if let Some(rest) = trimmed.strip_prefix("Absolute upper-left Y:") {
            y = rest.trim().parse::<i32>().ok();
        } else if let Some(rest) = trimmed.strip_prefix("Width:") {
            width = rest.trim().parse::<u32>().ok();
        } else if let Some(rest) = trimmed.strip_prefix("Height:") {
            height = rest.trim().parse::<u32>().ok();
        }
    }
    let width = width.filter(|&w| w > 0)?;
    let height = height.filter(|&h| h > 0)?;
    Some(WindowRect {
        x: x?,
        y: y?,
        width,
        height,
    })
}

/// Reads the session id of a live (non-zombie) process from `/proc/<pid>/stat`.
pub fn parse_proc_stat_session_id(stat: &str) -> Option<u32> {
    let close_paren = stat.rfind(')')?;
    let rest = stat.get(close_paren + 1..)?.trim_start();
    let mut fields = rest.split_whitespace();
    let state = fields.next()?;
    if state == PROC_STAT_ZOMBIE_STATE {
        return None;
    }
    let session = fields.nth(PROC_STAT_SESSION_FIELD_INDEX - 1)?;
    session.parse::<u32>().ok()
}

pub fn has_supporting_wm_check(output: &str) -> bool {
    output.contains(SUPPORTING_WM_MARKER)
}

pub fn has_server_ready_line(text: &str) -> bool {
    text.lines().any(|line| {
        SERVER_READY_MARKERS
            .iter()
            .any(|marker| line.contains(marker))
    })
}

pub fn verify_archive_entries(entries: &[String]) -> Result<(), String> {
    let mut actual: Vec<String> = entries
        .iter()
        .map(|entry| entry.trim().trim_start_matches("./").to_string())
        .filter(|entry| !entry.is_empty())
        .collect();
    actual.sort();
    let mut expected: Vec<String> = EXPECTED_ARCHIVE_ENTRIES
        .iter()
        .map(|entry| (*entry).to_string())
        .collect();
    expected.sort();
    if actual != expected {
        return Err(format!(
            "archive entries mismatch: expected {:?}, got {:?}",
            expected, actual
        ));
    }
    Ok(())
}

pub fn verify_desktop_entry(contents: &str) -> Result<(), String> {
    for required in REQUIRED_DESKTOP_LINES {
        if !contents.lines().any(|line| line.trim() == required) {
            return Err(format!("missing desktop entry line: {required}"));
        }
    }
    Ok(())
}
