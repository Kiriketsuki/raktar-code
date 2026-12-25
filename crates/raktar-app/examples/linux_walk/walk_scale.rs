//! Open point 10: HiDPI scale run (125, 150 and 200 percent on Wayland and Xft.dpi on X11).

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::theme::{WINDOW_DEFAULT_HEIGHT, WINDOW_DEFAULT_WIDTH};

use crate::backend::{BackendKind, DisplayBackend, WindowInfo, find_leftover_pids};
use crate::image::WindowRect;
use crate::load_png;
use crate::picture_checks::{
    check_home_scaled, check_scaled_sharpness, find_welcome_button_scaled,
};
use crate::walk_lifecycle::wait_server_ready;
use crate::window_checks::{SavedPlacementMode, check_saved_placement_json};

const WINDOW_TIMEOUT: Duration = Duration::from_secs(45);
const VIEW_TIMEOUT: Duration = Duration::from_secs(20);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_STEP: Duration = Duration::from_millis(250);
const PLACEMENT_TOLERANCE_PX: i32 = 12;

pub struct ScaleConfig {
    pub backend: DisplayBackend,
    pub app_bin: PathBuf,
    pub server_bin: PathBuf,
    pub out_dir: PathBuf,
    pub work_dir: PathBuf,
    pub scale_percent: u32,
}

pub struct ScaleOutcome {
    pub summary: Vec<String>,
    pub failures: Vec<String>,
}

pub fn run_scale_check(cfg: &ScaleConfig) -> ScaleOutcome {
    let mut out = ScaleOutcome {
        summary: Vec::new(),
        failures: Vec::new(),
    };
    let tag = format!("{}-scale-{}", cfg.backend.kind().tag(), cfg.scale_percent);
    out.summary
        .push(format!("### Scale check {tag} ({}%)", cfg.scale_percent));
    let data_home = cfg.work_dir.join(format!("{tag}-data"));
    let _ = fs::create_dir_all(&data_home);
    let log_dir = cfg.out_dir.join("logs");
    let _ = fs::create_dir_all(&log_dir);
    let real_server = fs::canonicalize(&cfg.server_bin).unwrap_or_else(|_| cfg.server_bin.clone());

    let mut child = match cfg.backend.spawn_app(
        &cfg.app_bin,
        &data_home,
        &log_dir.join(format!("{tag}-stdout.log")),
        &log_dir.join(format!("{tag}-stderr.log")),
        None,
    ) {
        Ok(c) => c,
        Err(msg) => {
            out.failures.push(format!("{tag}: spawn failed: {msg}"));
            return out;
        }
    };
    let pid = child.id();
    let win = match cfg.backend.wait_for_window(pid, WINDOW_TIMEOUT) {
        Ok(w) => w,
        Err(msg) => {
            out.failures.push(format!("{tag}: {msg}"));
            let _ = child.kill();
            let _ = child.wait();
            return out;
        }
    };
    let pic_rect = capture_rect_for_scale(
        cfg.backend.kind(),
        win.rect,
        cfg.scale_percent,
        cfg.backend.uses_physical_rect(),
    );
    out.summary.push(format!(
        "- {tag}: window rect={}x{} at ({},{}) capture_rect={}x{}",
        win.rect.width, win.rect.height, win.rect.x, win.rect.y, pic_rect.width, pic_rect.height
    ));

    let welcome_png = cfg.out_dir.join(format!("{tag}-welcome.png"));
    let btn = wait_scaled_welcome(cfg, &welcome_png, pic_rect, &mut out);
    if let Some((px_x, px_y)) = btn {
        let (click_x, click_y) =
            click_point_for_scale(cfg.backend.kind(), px_x, px_y, cfg.scale_percent);
        let home_png = cfg.out_dir.join(format!("{tag}-home.png"));
        if let Err(msg) = cfg.backend.click(&win, pid, click_x, click_y) {
            out.failures.push(format!("{tag}: click failed: {msg}"));
        } else if let Err(msg) = wait_scaled_home(cfg, &welcome_png, &home_png, pic_rect) {
            out.failures.push(format!(
                "{tag}: scaled click at ({click_x},{click_y}) failed: {msg}"
            ));
        } else {
            out.summary.push(format!(
                "- {tag}: scaled click at ({click_x},{click_y}) opened Home view."
            ));
        }
    }

    close_and_verify_scale_exit(cfg, &win, &mut child, pid, &real_server, &tag, &mut out);
    verify_scaled_placement(&data_home, cfg.backend.kind(), &tag, &mut out);
    verify_scaled_restart(cfg, &data_home, &real_server, &tag, &mut out);
    out
}

fn wait_scaled_welcome(
    cfg: &ScaleConfig,
    welcome_png: &Path,
    pic_rect: WindowRect,
    out: &mut ScaleOutcome,
) -> Option<(u32, u32)> {
    let deadline = Instant::now() + VIEW_TIMEOUT;
    let mut last_err = "no screenshot".to_string();
    while Instant::now() < deadline {
        if cfg.backend.screenshot(welcome_png).is_ok()
            && let Ok(img) = load_png(welcome_png)
        {
            match find_welcome_button_scaled(&img, pic_rect, cfg.scale_percent, 1) {
                Ok(pt) => {
                    match check_scaled_sharpness(&img, pic_rect, cfg.scale_percent) {
                        Ok(rep) if rep.ok => {
                            out.summary.push(format!(
                                "- {}-scale-{}: sharp welcome ({}x{}, ink={}).",
                                cfg.backend.kind().tag(),
                                cfg.scale_percent,
                                rep.width,
                                rep.height,
                                rep.ink_pixels
                            ));
                        }
                        Ok(rep) => {
                            out.failures.push(format!(
                                "{}-scale-{}: sharpness check failed ({:?})",
                                cfg.backend.kind().tag(),
                                cfg.scale_percent,
                                rep
                            ));
                        }
                        Err(e) => out.failures.push(format!("sharpness error: {e}")),
                    }
                    return Some(pt);
                }
                Err(e) => last_err = e,
            }
        }
        thread::sleep(POLL_STEP);
    }
    out.failures.push(format!(
        "{}-scale-{}: welcome button not found: {last_err}",
        cfg.backend.kind().tag(),
        cfg.scale_percent
    ));
    None
}

fn wait_scaled_home(
    cfg: &ScaleConfig,
    welcome_png: &Path,
    home_png: &Path,
    pic_rect: WindowRect,
) -> Result<(), String> {
    let before = load_png(welcome_png)?;
    let deadline = Instant::now() + VIEW_TIMEOUT;
    let mut last_err = "no screenshot".to_string();
    while Instant::now() < deadline {
        if cfg.backend.screenshot(home_png).is_ok()
            && let Ok(after) = load_png(home_png)
        {
            match check_home_scaled(&before, &after, pic_rect, cfg.scale_percent) {
                Ok(_) => return Ok(()),
                Err(e) => last_err = e,
            }
        }
        thread::sleep(POLL_STEP);
    }
    Err(last_err)
}

fn close_and_verify_scale_exit(
    cfg: &ScaleConfig,
    win: &WindowInfo,
    child: &mut std::process::Child,
    pid: u32,
    real_server: &Path,
    tag: &str,
    out: &mut ScaleOutcome,
) {
    let _ = cfg.backend.close_window(win, pid);
    let deadline = Instant::now() + CLOSE_TIMEOUT;
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            if !status.success() {
                out.failures
                    .push(format!("{tag}: app exited with {status} on close"));
            }
            let _ = wait_no_leftovers(pid, &[real_server.to_path_buf()]);
            return;
        }
        thread::sleep(POLL_STEP);
    }
    let _ = child.kill();
    let _ = child.wait();
    out.failures
        .push(format!("{tag}: app did not exit within {CLOSE_TIMEOUT:?}"));
}

fn verify_scaled_placement(data_home: &Path, kind: BackendKind, tag: &str, out: &mut ScaleOutcome) {
    let file = data_home.join("raktar-code").join("window-placement.json");
    let Ok(raw) = fs::read_to_string(&file) else {
        out.failures
            .push(format!("{tag}: missing window-placement.json after close"));
        return;
    };
    let mode = match kind {
        BackendKind::Wayland => SavedPlacementMode::SizeOnly,
        BackendKind::X11 => SavedPlacementMode::WithPos,
    };
    match check_saved_placement_json(
        &raw,
        mode,
        WINDOW_DEFAULT_WIDTH,
        WINDOW_DEFAULT_HEIGHT,
        false,
        PLACEMENT_TOLERANCE_PX,
    ) {
        Ok(rep) if rep.ok => {
            out.summary.push(format!(
                "- {tag}: saved logical placement ok ({}).",
                rep.format_line()
            ));
        }
        Ok(rep) => {
            out.failures.push(format!(
                "{tag}: saved placement drifted from logical {}x{}: {}",
                WINDOW_DEFAULT_WIDTH,
                WINDOW_DEFAULT_HEIGHT,
                rep.format_line()
            ));
        }
        Err(e) => out
            .failures
            .push(format!("{tag}: placement parse error: {e}")),
    }
}

fn verify_scaled_restart(
    cfg: &ScaleConfig,
    data_home: &Path,
    real_server: &Path,
    tag: &str,
    out: &mut ScaleOutcome,
) {
    let log_dir = cfg.out_dir.join("logs");
    let Ok(mut child) = cfg.backend.spawn_app(
        &cfg.app_bin,
        data_home,
        &log_dir.join(format!("{tag}-restart-stdout.log")),
        &log_dir.join(format!("{tag}-restart-stderr.log")),
        None,
    ) else {
        out.failures.push(format!("{tag}: restart spawn failed"));
        return;
    };
    let pid = child.id();
    match cfg.backend.wait_for_window(pid, WINDOW_TIMEOUT) {
        Ok(win) => {
            let (exp_w, exp_h) = expected_window_size(
                cfg.backend.kind(),
                cfg.scale_percent,
                cfg.backend.uses_physical_rect(),
            );
            let dw = (win.rect.width as i32 - exp_w).abs();
            let dh = (win.rect.height as i32 - exp_h).abs();
            if dw <= PLACEMENT_TOLERANCE_PX && dh <= PLACEMENT_TOLERANCE_PX {
                out.summary.push(format!(
                    "- {tag}: restart kept window size {}x{} (expected ~{exp_w}x{exp_h}).",
                    win.rect.width, win.rect.height
                ));
            } else {
                out.failures.push(format!(
                    "{tag}: restart window size {}x{} drifted from ~{exp_w}x{exp_h}",
                    win.rect.width, win.rect.height
                ));
            }
            let state_home = data_home.join("raktar-code");
            let _ = wait_server_ready(&state_home, VIEW_TIMEOUT);
            wait_scaled_restart_painted(cfg, &win, tag);
            if cfg.backend.kind() == BackendKind::X11 {
                let cx = win.rect.x.max(0) as u32 + win.rect.width / 2;
                let cy = win.rect.y.max(0) as u32 + 12;
                let _ = cfg.backend.click(&win, pid, cx, cy);
            }
            close_and_verify_scale_exit(cfg, &win, &mut child, pid, real_server, tag, out);
        }
        Err(msg) => {
            out.failures
                .push(format!("{tag}: restart window missing: {msg}"));
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn wait_scaled_restart_painted(cfg: &ScaleConfig, win: &WindowInfo, tag: &str) {
    let restart_png = cfg.out_dir.join(format!("{tag}-restart.png"));
    let pic_rect = capture_rect_for_scale(
        cfg.backend.kind(),
        win.rect,
        cfg.scale_percent,
        cfg.backend.uses_physical_rect(),
    );
    let paint_deadline = Instant::now() + VIEW_TIMEOUT;
    while Instant::now() < paint_deadline {
        if cfg.backend.screenshot(&restart_png).is_ok()
            && let Ok(img) = load_png(&restart_png)
            && check_scaled_sharpness(&img, pic_rect, cfg.scale_percent).is_ok_and(|rep| rep.ok)
        {
            break;
        }
        thread::sleep(POLL_STEP);
    }
}

pub fn capture_rect_for_scale(
    kind: BackendKind,
    rect: WindowRect,
    scale_percent: u32,
    already_physical: bool,
) -> WindowRect {
    if already_physical || kind == BackendKind::X11 {
        return rect;
    }
    let s = f64::from(scale_percent) / 100.0;
    WindowRect {
        x: (f64::from(rect.x) * s).round() as i32,
        y: (f64::from(rect.y) * s).round() as i32,
        width: (f64::from(rect.width) * s).round() as u32,
        height: (f64::from(rect.height) * s).round() as u32,
    }
}

pub fn click_point_for_scale(
    kind: BackendKind,
    px_x: u32,
    px_y: u32,
    scale_percent: u32,
) -> (u32, u32) {
    match kind {
        BackendKind::X11 => (px_x, px_y),
        BackendKind::Wayland => {
            let s = f64::from(scale_percent) / 100.0;
            (
                (f64::from(px_x) / s).round() as u32,
                (f64::from(px_y) / s).round() as u32,
            )
        }
    }
}

fn expected_window_size(
    kind: BackendKind,
    scale_percent: u32,
    already_physical: bool,
) -> (i32, i32) {
    if !already_physical && kind == BackendKind::Wayland {
        return (WINDOW_DEFAULT_WIDTH, WINDOW_DEFAULT_HEIGHT);
    }
    let s = f64::from(scale_percent) / 100.0;
    (
        (f64::from(WINDOW_DEFAULT_WIDTH) * s).round() as i32,
        (f64::from(WINDOW_DEFAULT_HEIGHT) * s).round() as i32,
    )
}

fn wait_no_leftovers(app_sid: u32, targets: &[PathBuf]) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if find_leftover_pids(app_sid, targets).is_empty() {
            return true;
        }
        thread::sleep(POLL_STEP);
    }
    false
}
