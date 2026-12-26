//! Open point 10: HiDPI scale run (125, 150 and 200 percent on Wayland and Xft.dpi on X11).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::theme::{WINDOW_DEFAULT_HEIGHT, WINDOW_DEFAULT_WIDTH};

use crate::backend::{BackendKind, DisplayBackend, WindowInfo};
use crate::backend_proc::{cleanup_failed_start, find_leftover_pids, read_proc_close_diagnostics};
use crate::image::WindowRect;
use crate::load_png;
use crate::picture_checks::{
    check_home_scaled, check_scaled_sharpness, find_welcome_button_scaled,
};
use crate::walk_lifecycle::{
    capture_log_baseline, check_logs_clean_in, collect_app_stdio_logs, copy_server_logs_to,
    wait_server_ready,
};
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

struct ScalePaths {
    tag: String,
    data_home: PathBuf,
    state_home: PathBuf,
    log_dir: PathBuf,
    real_server: PathBuf,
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
    let log_dir = cfg.out_dir.join("logs");
    if let Err(err) = fs::create_dir_all(&data_home).and_then(|()| fs::create_dir_all(&log_dir)) {
        out.failures
            .push(format!("{tag}: setup dirs failed: {err}"));
        return out;
    }
    let paths = ScalePaths {
        state_home: data_home.join("raktar-code"),
        real_server: fs::canonicalize(&cfg.server_bin).unwrap_or_else(|_| cfg.server_bin.clone()),
        tag,
        data_home,
        log_dir,
    };
    run_initial_scale_launch(cfg, &paths, &mut out);
    verify_scaled_placement(&paths.data_home, cfg.backend.kind(), &paths.tag, &mut out);
    verify_scaled_restart(cfg, &paths, &mut out);
    check_and_copy_scale_logs(&paths.state_home, &paths.log_dir, &paths.tag, &mut out);
    out
}

fn run_initial_scale_launch(cfg: &ScaleConfig, paths: &ScalePaths, out: &mut ScaleOutcome) {
    let stdout = paths.log_dir.join(format!("{}-stdout.log", paths.tag));
    let stderr = paths.log_dir.join(format!("{}-stderr.log", paths.tag));
    let Some((mut child, win)) = spawn_scale_app(cfg, paths, &stdout, &stderr, "launch", out)
    else {
        return;
    };
    let pid = child.id();
    check_expected_scaled_size(cfg, &win, &paths.tag, "initial", out);
    let pic_rect = capture_rect_for_scale(
        cfg.backend.kind(),
        win.rect,
        cfg.scale_percent,
        cfg.backend.uses_physical_rect(),
    );
    out.summary.push(format!(
        "- {}: window rect={}x{} at ({},{}) capture_rect={}x{}",
        paths.tag,
        win.rect.width,
        win.rect.height,
        win.rect.x,
        win.rect.y,
        pic_rect.width,
        pic_rect.height
    ));
    exercise_scaled_welcome(cfg, &win, pid, pic_rect, &paths.tag, out);
    close_and_verify_scale_exit(cfg, &win, &mut child, paths, "initial", out);
}

fn spawn_scale_app(
    cfg: &ScaleConfig,
    paths: &ScalePaths,
    stdout_log: &Path,
    stderr_log: &Path,
    phase: &str,
    out: &mut ScaleOutcome,
) -> Option<(Child, WindowInfo)> {
    let baseline = capture_log_baseline(&paths.state_home);
    let mut child =
        match cfg
            .backend
            .spawn_app(&cfg.app_bin, &paths.data_home, stdout_log, stderr_log, None)
        {
            Ok(c) => c,
            Err(msg) => {
                out.failures
                    .push(format!("{} {phase}: spawn failed: {msg}", paths.tag));
                return None;
            }
        };
    let pid = child.id();
    let targets = [paths.real_server.clone()];
    let win = match cfg.backend.wait_for_window(pid, WINDOW_TIMEOUT) {
        Ok(w) => w,
        Err(msg) => {
            out.failures.push(format!("{} {phase}: {msg}", paths.tag));
            cleanup_failed_start(&mut child, &targets);
            return None;
        }
    };
    if let Err(msg) = wait_server_ready(&paths.state_home, &baseline, VIEW_TIMEOUT) {
        out.failures.push(format!(
            "{} {phase}: server_ready missing: {msg}",
            paths.tag
        ));
        cleanup_failed_start(&mut child, &targets);
        return None;
    }
    Some((child, win))
}

fn exercise_scaled_welcome(
    cfg: &ScaleConfig,
    win: &WindowInfo,
    pid: u32,
    pic_rect: WindowRect,
    tag: &str,
    out: &mut ScaleOutcome,
) {
    let welcome_png = cfg.out_dir.join(format!("{tag}-welcome.png"));
    let Some((px_x, px_y)) = wait_scaled_welcome(cfg, &welcome_png, pic_rect, out) else {
        return;
    };
    let (click_x, click_y) =
        click_point_for_scale(cfg.backend.kind(), px_x, px_y, cfg.scale_percent);
    let home_png = cfg.out_dir.join(format!("{tag}-home.png"));
    if let Err(msg) = cfg.backend.click(win, pid, click_x, click_y) {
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

fn check_expected_scaled_size(
    cfg: &ScaleConfig,
    win: &WindowInfo,
    tag: &str,
    phase: &str,
    out: &mut ScaleOutcome,
) {
    let (exp_w, exp_h) = expected_window_size(
        cfg.backend.kind(),
        cfg.scale_percent,
        cfg.backend.uses_physical_rect(),
    );
    let dw = (win.rect.width as i32 - exp_w).abs();
    let dh = (win.rect.height as i32 - exp_h).abs();
    if dw <= PLACEMENT_TOLERANCE_PX && dh <= PLACEMENT_TOLERANCE_PX {
        out.summary.push(format!(
            "- {tag}: {phase} window size {}x{} matches expected ~{exp_w}x{exp_h}.",
            win.rect.width, win.rect.height
        ));
    } else {
        out.failures.push(format!(
            "{tag}: {phase} window size {}x{} drifted from ~{exp_w}x{exp_h}",
            win.rect.width, win.rect.height
        ));
    }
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
        let attempt = cfg
            .backend
            .screenshot(welcome_png)
            .and_then(|()| load_png(welcome_png))
            .and_then(|img| {
                let pt = find_welcome_button_scaled(&img, pic_rect, cfg.scale_percent, 1)?;
                Ok((img, pt))
            });
        match attempt {
            Ok((img, pt)) => {
                record_welcome_sharpness(cfg, &img, pic_rect, out);
                return Some(pt);
            }
            Err(e) => last_err = e,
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

fn record_welcome_sharpness(
    cfg: &ScaleConfig,
    img: &crate::image::RgbImage,
    pic_rect: WindowRect,
    out: &mut ScaleOutcome,
) {
    match check_scaled_sharpness(img, pic_rect, cfg.scale_percent) {
        Ok(rep) if rep.ok => out.summary.push(format!(
            "- {}-scale-{}: sharp welcome ({}x{}, ink={}).",
            cfg.backend.kind().tag(),
            cfg.scale_percent,
            rep.width,
            rep.height,
            rep.ink_pixels
        )),
        Ok(rep) => out.failures.push(format!(
            "{}-scale-{}: sharpness check failed ({rep:?})",
            cfg.backend.kind().tag(),
            cfg.scale_percent
        )),
        Err(e) => out.failures.push(format!("sharpness error: {e}")),
    }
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
        let attempt = cfg
            .backend
            .screenshot(home_png)
            .and_then(|()| load_png(home_png))
            .and_then(|after| check_home_scaled(&before, &after, pic_rect, cfg.scale_percent));
        match attempt {
            Ok(_) => return Ok(()),
            Err(e) => last_err = e,
        }
        thread::sleep(POLL_STEP);
    }
    Err(last_err)
}

fn close_and_verify_scale_exit(
    cfg: &ScaleConfig,
    win: &WindowInfo,
    child: &mut Child,
    paths: &ScalePaths,
    phase: &str,
    out: &mut ScaleOutcome,
) {
    let pid = child.id();
    let tag = paths.tag.as_str();
    // Scale checks test scaling, not the WM key binding, so send a direct close request.
    if let Err(err) = cfg.backend.request_close_window(win, pid) {
        out.failures
            .push(format!("{tag} {phase}: close request failed: {err}"));
    }
    let targets = [paths.real_server.clone()];
    let deadline = Instant::now() + CLOSE_TIMEOUT;
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            if !status.success() {
                out.failures
                    .push(format!("{tag} {phase}: app exited with {status} on close"));
            }
            if let Err(left) = wait_no_leftovers(pid, &targets) {
                out.failures.push(format!(
                    "{tag} {phase}: leftover server after close: {left}"
                ));
            }
            return;
        }
        thread::sleep(POLL_STEP);
    }
    let detail = collect_scale_close_timeout_info(cfg, win, pid, tag, phase);
    out.failures.push(format!(
        "{tag} {phase}: app did not exit within {CLOSE_TIMEOUT:?} ({detail})"
    ));
    cleanup_failed_start(child, &targets);
}

fn collect_scale_close_timeout_info(
    cfg: &ScaleConfig,
    win: &WindowInfo,
    pid: u32,
    tag: &str,
    phase: &str,
) -> String {
    let pic_name = format!("{tag}-{phase}-close-timeout.png");
    let pic_path = cfg.out_dir.join(&pic_name);
    let pic_info = match cfg.backend.screenshot(&pic_path) {
        Ok(()) => pic_name,
        Err(err) => format!("screenshot_err={err}"),
    };
    let active_win = cfg.backend.active_window_id();
    let proc_info = read_proc_close_diagnostics(pid);
    format!(
        "picture={pic_info}, win={}, active_win={active_win}, {proc_info}",
        win.id
    )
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
        Ok(rep) if rep.ok => out.summary.push(format!(
            "- {tag}: saved logical placement ok ({}).",
            rep.format_line()
        )),
        Ok(rep) => out.failures.push(format!(
            "{tag}: saved placement drifted from logical {}x{}: {}",
            WINDOW_DEFAULT_WIDTH,
            WINDOW_DEFAULT_HEIGHT,
            rep.format_line()
        )),
        Err(e) => out
            .failures
            .push(format!("{tag}: placement parse error: {e}")),
    }
}

fn verify_scaled_restart(cfg: &ScaleConfig, paths: &ScalePaths, out: &mut ScaleOutcome) {
    let stdout = paths
        .log_dir
        .join(format!("{}-restart-stdout.log", paths.tag));
    let stderr = paths
        .log_dir
        .join(format!("{}-restart-stderr.log", paths.tag));
    let Some((mut child, win)) = spawn_scale_app(cfg, paths, &stdout, &stderr, "restart", out)
    else {
        return;
    };
    let pid = child.id();
    check_expected_scaled_size(cfg, &win, &paths.tag, "restart", out);
    if let Err(err) = wait_scaled_restart_painted(cfg, &win, &paths.tag) {
        out.failures.push(format!(
            "{}: restart did not paint sharp frame: {err}",
            paths.tag
        ));
    }
    if cfg.backend.kind() == BackendKind::X11 {
        let cx = win.rect.x.max(0) as u32 + win.rect.width / 2;
        let cy = win.rect.y.max(0) as u32 + 12;
        if let Err(err) = cfg.backend.click(&win, pid, cx, cy) {
            out.failures
                .push(format!("{}: restart focus click failed: {err}", paths.tag));
        }
    }
    close_and_verify_scale_exit(cfg, &win, &mut child, paths, "restart", out);
}

fn wait_scaled_restart_painted(
    cfg: &ScaleConfig,
    win: &WindowInfo,
    tag: &str,
) -> Result<(), String> {
    let restart_png = cfg.out_dir.join(format!("{tag}-restart.png"));
    let pic_rect = capture_rect_for_scale(
        cfg.backend.kind(),
        win.rect,
        cfg.scale_percent,
        cfg.backend.uses_physical_rect(),
    );
    let paint_deadline = Instant::now() + VIEW_TIMEOUT;
    let mut last_err = "no restart screenshot".to_string();
    while Instant::now() < paint_deadline {
        match cfg
            .backend
            .screenshot(&restart_png)
            .and_then(|()| load_png(&restart_png))
            .and_then(|img| check_scaled_sharpness(&img, pic_rect, cfg.scale_percent))
        {
            Ok(rep) if rep.ok => return Ok(()),
            Ok(rep) => last_err = format!("sharpness not ok: {rep:?}"),
            Err(err) => last_err = err,
        }
        thread::sleep(POLL_STEP);
    }
    Err(last_err)
}

fn check_and_copy_scale_logs(state_home: &Path, log_dir: &Path, tag: &str, out: &mut ScaleOutcome) {
    let logs_dir = state_home.join("logs");
    let prefix = format!("{tag}-");
    match collect_app_stdio_logs(log_dir, &prefix) {
        Ok(extra) => {
            if let Err(err) = check_logs_clean_in(&logs_dir, &extra) {
                out.failures.push(format!("{tag}: {err}"));
            }
        }
        Err(err) => out.failures.push(format!("{tag}: {err}")),
    }
    let dest = log_dir.join(format!("{tag}-server"));
    if let Err(err) = copy_server_logs_to(state_home, &dest) {
        out.failures
            .push(format!("{tag}: copy server logs failed: {err}"));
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

pub fn expected_window_size(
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

fn wait_no_leftovers(app_sid: u32, targets: &[PathBuf]) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let left = find_leftover_pids(app_sid, targets);
        if left.is_empty() {
            return Ok(());
        }
        thread::sleep(POLL_STEP);
    }
    let left = find_leftover_pids(app_sid, targets);
    if left.is_empty() {
        Ok(())
    } else {
        Err(format!("{left:?}"))
    }
}
