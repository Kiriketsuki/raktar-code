//! App launch, close, restart, second-start, log checks and polling helpers for linux_walk.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::preferences::ClockFormat;

use crate::backend::{BackendKind, Key, WindowInfo};
use crate::backend_proc::{
    cleanup_failed_start, cleanup_session_only, find_leftover_pids, process_alive,
    terminate_session_children, wait_child_bounded,
};
use crate::checks::find_bad_log_line;
use crate::load_png;
use crate::picture_checks::{
    check_control_hovered, check_picture_changed, check_restarted_thread_visible,
    check_settings_open, check_timeline_changed, check_workspace_changed, check_workspace_painted,
    theme_control_points,
};
use crate::store_probe::{
    StoreSnapshot, check_answer_completed, check_approval_resolved, check_device_preferences_json,
    check_project_added, check_run_stopped, format_snapshot_summary, read_store_snapshot,
    read_text_file,
};
use crate::walk_steps::{
    APPROVAL_NO_TEXT, APPROVAL_YES_TEXT, MIN_DIFF_PCT, STATE_TIMEOUT, WalkConfig, WalkEnv,
    WalkReport,
};
use crate::window_checks::text_has_marker;

const WINDOW_TIMEOUT: Duration = Duration::from_secs(60);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(15);
const SECOND_START_TIMEOUT: Duration = Duration::from_secs(15);
const WAYLAND_GAP_SETTLE: Duration = Duration::from_secs(3);
const POLL_STEP: Duration = Duration::from_millis(250);
pub const GAP_750_CLOSED_MSG: &str = "gap #750 is closed, remove it";

#[derive(Clone, Debug, Default)]
pub struct LogBaseline {
    files: HashMap<PathBuf, u64>,
}

pub fn capture_log_baseline(state_home: &Path) -> LogBaseline {
    let mut files = HashMap::new();
    let logs_dir = state_home.join("logs");
    if let Ok(entries) = fs::read_dir(logs_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && let Ok(meta) = fs::metadata(&path)
            {
                files.insert(path, meta.len());
            }
        }
    }
    LogBaseline { files }
}

pub fn has_new_server_ready(logs_dir: &Path, baseline: &LogBaseline) -> Result<bool, String> {
    let entries = fs::read_dir(logs_dir).map_err(|e| format!("read logs dir: {e}"))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let start = baseline.files.get(&path).copied().unwrap_or(0) as usize;
        let bytes = fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        if bytes.len() <= start {
            continue;
        }
        let added = String::from_utf8_lossy(&bytes[start..]);
        if added.contains("\"event\":\"server_ready\"")
            || added.contains("\"message\":\"server is ready\"")
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecondStartVerdict {
    Passed(String),
    KnownGap750(String),
    Failed(String),
}

pub fn evaluate_second_start(
    kind: BackendKind,
    first_alive: bool,
    second_exit_ok: bool,
    window: Option<&WindowInfo>,
) -> SecondStartVerdict {
    if !second_exit_ok {
        return SecondStartVerdict::Failed("second start did not exit with code 0".to_string());
    }
    if !first_alive {
        return SecondStartVerdict::Failed("first app process died after second start".to_string());
    }
    let Some(info) = window else {
        return SecondStartVerdict::Failed(
            "first window disappeared after second start".to_string(),
        );
    };
    let at_front = info.focused && !info.minimized;
    match kind {
        BackendKind::X11 => evaluate_x11_second_start(info, at_front),
        BackendKind::Wayland => evaluate_wayland_second_start(info, at_front),
    }
}

fn evaluate_x11_second_start(info: &WindowInfo, at_front: bool) -> SecondStartVerdict {
    if at_front {
        SecondStartVerdict::Passed(format!(
            "first window restored to front (focused={} minimized={} urgent={})",
            info.focused, info.minimized, info.urgent
        ))
    } else {
        SecondStartVerdict::Failed(format!("first window did not return to front: {info:?}"))
    }
}

fn evaluate_wayland_second_start(info: &WindowInfo, at_front: bool) -> SecondStartVerdict {
    if at_front {
        return SecondStartVerdict::Failed(GAP_750_CLOSED_MSG.to_string());
    }
    if info.minimized && !info.focused {
        return SecondStartVerdict::KnownGap750(
            "known gap #750: second start exited 0, first app alive, window stayed minimized"
                .to_string(),
        );
    }
    SecondStartVerdict::Failed(format!(
        "unexpected window state after second start: {info:?}"
    ))
}

pub fn launch_and_wait(
    cfg: &WalkConfig,
    env: &WalkEnv,
    run_tag: &str,
    path_override: Option<&str>,
    report: &mut WalkReport,
) -> Result<(Child, WindowInfo), String> {
    let baseline = capture_log_baseline(&env.state_home);
    let stdout = env
        .log_dir
        .join(format!("{}-{run_tag}-stdout.log", env.tag));
    let stderr = env
        .log_dir
        .join(format!("{}-{run_tag}-stderr.log", env.tag));
    let mut child = cfg
        .backend
        .spawn_app(
            &cfg.app_bin,
            &env.data_home,
            &stdout,
            &stderr,
            path_override,
        )
        .map_err(|e| {
            report.fail(format!("{} {run_tag}: spawn failed: {e}", env.tag));
            e
        })?;
    report.record_stdio_logs(stdout, stderr);
    let pid = child.id();
    let win = match cfg.backend.wait_for_window(pid, WINDOW_TIMEOUT) {
        Ok(win) => win,
        Err(msg) => {
            report.fail(format!("{} {run_tag}: {msg}", env.tag));
            cleanup_failed_start(&mut child, &env.real_targets);
            return Err(msg);
        }
    };
    if let Err(err) = wait_server_ready(&env.state_home, &baseline, STATE_TIMEOUT) {
        report.fail(format!("{} {run_tag}: {err}", env.tag));
        cleanup_failed_start(&mut child, &env.real_targets);
        return Err(err);
    }
    report.note(format!(
        "- {} {run_tag}: window opened {}x{} at ({},{}), server ready.",
        env.tag, win.rect.width, win.rect.height, win.rect.x, win.rect.y
    ));
    Ok((child, win))
}

pub fn step5_close_and_verify(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    child: &mut Child,
    pid: u32,
    label: &str,
    report: &mut WalkReport,
) {
    if let Err(err) = cfg.backend.close_window(win, pid) {
        report.fail(format!("{} {label} close signal failed: {err}", env.tag));
    }
    match wait_child_bounded(child, CLOSE_TIMEOUT) {
        Some(status) if status.success() => {
            report.note(format!(
                "- {} {label} closed with exit code 0 (08-A6-01).",
                env.tag
            ));
        }
        Some(status) => report.fail(format!(
            "{} {label} exited with {status} on close.",
            env.tag
        )),
        None => {
            report.fail(format!(
                "{} {label} did not exit within {CLOSE_TIMEOUT:?}.",
                env.tag
            ));
            cleanup_failed_start(child, &env.real_targets);
        }
    }
    if let Err(e) = wait_no_leftovers(pid, &env.real_targets) {
        report.fail(format!(
            "{} {label} leftover processes after close: {e}",
            env.tag
        ));
    }
}

fn wait_no_leftovers(app_sid: u32, targets: &[PathBuf]) -> Result<(), String> {
    wait_until(
        "no leftover server or agent",
        Duration::from_secs(10),
        || {
            let left = find_leftover_pids(app_sid, targets);
            if left.is_empty() {
                Ok(())
            } else {
                Err(format!("leftover pids: {left:?}"))
            }
        },
    )
}

pub fn step6_restart_and_second_start(cfg: &WalkConfig, env: &WalkEnv, report: &mut WalkReport) {
    let Ok((mut child1, win1)) = launch_and_wait(cfg, env, "walk2", Some(&env.fake_path), report)
    else {
        return;
    };
    let pid1 = child1.id();
    verify_restarted_state(cfg, env, &win1, pid1, report);
    check_second_start(cfg, env, &win1, pid1, report);
    step5_close_and_verify(cfg, env, &win1, &mut child1, pid1, "walk2", report);
}

fn verify_restarted_state(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win1: &WindowInfo,
    pid1: u32,
    report: &mut WalkReport,
) {
    let pic_ok = open_and_check_restarted_thread(cfg, env, win1, pid1);
    let state_ok = read_store_snapshot(&env.state_home).and_then(|snap| {
        check_project_added(&snap, &env.project_dir.to_string_lossy())?;
        check_answer_completed(&snap)?;
        check_approval_resolved(&snap, "approve", APPROVAL_YES_TEXT, 3)?;
        check_approval_resolved(&snap, "decline", APPROVAL_NO_TEXT, 3)?;
        check_run_stopped(&snap, 4)
    });
    let prefs_ok = read_text_file(&env.state_home.join("device-preferences.json"))
        .and_then(|raw| check_device_preferences_json(&raw, ClockFormat::TwentyFourHour));
    match (pic_ok, state_ok, prefs_ok) {
        (Ok(()), Ok(()), Ok(())) => report.note(format!(
            "- {} step 6a passed: restart kept project, thread, texts and settings without welcome gate (picture + state.db).",
            env.tag
        )),
        (p, s, pr) => report.fail(format!(
            "{} step 6a restart check failed: pic={p:?} store={s:?} prefs={pr:?}",
            env.tag
        )),
    }
}

fn open_and_check_restarted_thread(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win1: &WindowInfo,
    pid1: u32,
) -> Result<(), String> {
    let before_png = cfg
        .out_dir
        .join(format!("{}-step6-restarted-before.png", env.tag));
    let hover_png = cfg
        .out_dir
        .join(format!("{}-step6-thread-hover.png", env.tag));
    let opened_png = cfg
        .out_dir
        .join(format!("{}-step6-thread-opened.png", env.tag));
    let restart_png = cfg.out_dir.join(format!("{}-step6-restarted.png", env.tag));
    wait_until("restarted workspace painted", STATE_TIMEOUT, || {
        cfg.backend.screenshot(&before_png)?;
        let img = load_png(&before_png)?;
        check_workspace_painted(&img, win1.rect)
    })?;
    let pts = theme_control_points(win1.rect);
    click_hovered_control(cfg, win1, pid1, pts.sidebar_first_thread, &hover_png)?;
    wait_workspace_diff(cfg, win1, &before_png, &opened_png, MIN_DIFF_PCT)?;
    cfg.backend
        .click(win1, pid1, pts.composer_center.0, pts.composer_center.1)?;
    cfg.backend.send_key(win1, pid1, Key::Home)?;
    wait_until("restarted thread visible", STATE_TIMEOUT, || {
        cfg.backend.screenshot(&restart_png)?;
        let img = load_png(&restart_png)?;
        check_restarted_thread_visible(&img, win1.rect)
    })
}

fn check_second_start(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win1: &WindowInfo,
    pid1: u32,
    report: &mut WalkReport,
) {
    if let Err(e) = cfg.backend.minimize_window(win1, pid1) {
        report.fail(format!("{} step 6b minimize failed: {e}", env.tag));
        return;
    }
    if let Err(e) = wait_until(
        "first window minimized",
        Duration::from_secs(5),
        || match cfg.backend.find_window(pid1)? {
            Some(info) if info.minimized => Ok(()),
            other => Err(format!("window state before second start: {other:?}")),
        },
    ) {
        report.fail(format!("{} step 6b minimize did not settle: {e}", env.tag));
        return;
    }
    let Some(second_exit_ok) = spawn_and_wait_second_start(cfg, env, report) else {
        return;
    };
    verify_first_window_front(cfg, env, pid1, second_exit_ok, report);
}

fn spawn_and_wait_second_start(
    cfg: &WalkConfig,
    env: &WalkEnv,
    report: &mut WalkReport,
) -> Option<bool> {
    let out2 = env
        .log_dir
        .join(format!("{}-second-start-stdout.log", env.tag));
    let err2 = env
        .log_dir
        .join(format!("{}-second-start-stderr.log", env.tag));
    let mut child2 = match cfg.backend.spawn_app(
        &cfg.app_bin,
        &env.data_home,
        &out2,
        &err2,
        Some(&env.fake_path),
    ) {
        Ok(child) => child,
        Err(e) => {
            report.fail(format!(
                "{} step 6b second start spawn failed: {e}",
                env.tag
            ));
            return None;
        }
    };
    report.record_stdio_logs(out2, err2);
    Some(finish_second_start_child(&mut child2, env, report))
}

fn finish_second_start_child(child2: &mut Child, env: &WalkEnv, report: &mut WalkReport) -> bool {
    let pid2 = child2.id();
    let Some(status) = wait_child_bounded(child2, SECOND_START_TIMEOUT) else {
        report.fail(format!(
            "{} step 6b: second app did not exit in time",
            env.tag
        ));
        cleanup_session_only(child2);
        return false;
    };
    terminate_session_children(pid2);
    if status.success() {
        report.note(format!(
            "- {} step 6b: second start process exited with code 0.",
            env.tag
        ));
        true
    } else {
        report.fail(format!(
            "{} step 6b: second start exited with {status}",
            env.tag
        ));
        false
    }
}

fn verify_first_window_front(
    cfg: &WalkConfig,
    env: &WalkEnv,
    pid1: u32,
    second_exit_ok: bool,
    report: &mut WalkReport,
) {
    let final_win = match cfg.backend.kind() {
        BackendKind::X11 => poll_x11_second_start(cfg, pid1),
        BackendKind::Wayland => poll_wayland_second_start(cfg, pid1),
    };
    let png = cfg
        .out_dir
        .join(format!("{}-step6-second-start.png", env.tag));
    if let Some(ref info) = final_win
        && info.focused
        && !info.minimized
    {
        let painted = wait_until("restored window painted", Duration::from_secs(5), || {
            let current = cfg
                .backend
                .find_window(pid1)?
                .ok_or_else(|| "restored window missing".to_string())?;
            if !current.focused || current.minimized {
                return Err(format!("restored window state changed: {current:?}"));
            }
            cfg.backend.screenshot(&png)?;
            let img = load_png(&png)?;
            check_workspace_painted(&img, current.rect)
        });
        if let Err(err) = painted
            && cfg.backend.kind() == BackendKind::X11
        {
            report.fail(format!("{} step 6b restored paint failed: {err}", env.tag));
            return;
        }
    } else if let Err(err) = cfg.backend.screenshot(&png) {
        report.fail(format!("{} step 6b screenshot failed: {err}", env.tag));
        return;
    }
    if !second_exit_ok {
        return;
    }
    record_second_start_verdict(cfg.backend.kind(), env, pid1, final_win.as_ref(), report);
}

fn record_second_start_verdict(
    kind: BackendKind,
    env: &WalkEnv,
    pid1: u32,
    final_win: Option<&WindowInfo>,
    report: &mut WalkReport,
) {
    match evaluate_second_start(kind, process_alive(pid1), true, final_win) {
        SecondStartVerdict::Passed(msg) => {
            report.note(format!("- {} step 6b passed: {msg}.", env.tag));
        }
        SecondStartVerdict::KnownGap750(msg) => {
            report.note(format!("- {} step 6b: {msg}.", env.tag));
        }
        SecondStartVerdict::Failed(msg) => {
            report.fail(format!("{} step 6b: {msg}", env.tag));
        }
    }
}

fn poll_x11_second_start(cfg: &WalkConfig, pid1: u32) -> Option<WindowInfo> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut last = None;
    while Instant::now() < deadline {
        if let Ok(found) = cfg.backend.find_window(pid1) {
            if let Some(ref info) = found
                && info.focused
                && !info.minimized
            {
                return found;
            }
            last = found;
        }
        thread::sleep(POLL_STEP);
    }
    last
}

fn poll_wayland_second_start(cfg: &WalkConfig, pid1: u32) -> Option<WindowInfo> {
    let deadline = Instant::now() + WAYLAND_GAP_SETTLE;
    let mut last = None;
    while Instant::now() < deadline {
        if !process_alive(pid1) {
            return last;
        }
        if let Ok(found) = cfg.backend.find_window(pid1) {
            match found {
                Some(ref info) if info.focused && !info.minimized => return found,
                None => return None,
                other => last = other,
            }
        }
        thread::sleep(POLL_STEP);
    }
    last
}

pub fn click_hovered_control(
    cfg: &WalkConfig,
    win: &WindowInfo,
    pid: u32,
    center: (u32, u32),
    hover_png: &Path,
) -> Result<(), String> {
    cfg.backend.move_pointer(win, pid, center.0, center.1)?;
    wait_until("control hover fill painted", STATE_TIMEOUT, || {
        cfg.backend.screenshot(hover_png)?;
        let img = load_png(hover_png)?;
        check_control_hovered(&img, win.rect, center)
    })?;
    cfg.backend.click_current(win, pid)
}

pub fn wait_settings_modal(
    cfg: &WalkConfig,
    win: &WindowInfo,
    out_png: &Path,
) -> Result<(), String> {
    wait_until("settings modal open", STATE_TIMEOUT, || {
        cfg.backend.screenshot(out_png)?;
        let img = load_png(out_png)?;
        let rep = check_settings_open(&img, win.rect)?;
        if rep.ok {
            Ok(())
        } else {
            Err(format!(
                "dim={:.2} panel={:.2}",
                rep.dim_ratio, rep.panel_ratio
            ))
        }
    })
}

pub fn wait_picture_diff(
    cfg: &WalkConfig,
    win: &WindowInfo,
    before_png: &Path,
    after_png: &Path,
    min_pct: f64,
) -> Result<(), String> {
    let before = load_png(before_png)?;
    wait_until("picture changed", STATE_TIMEOUT, || {
        cfg.backend.screenshot(after_png)?;
        let after = load_png(after_png)?;
        check_picture_changed(&before, &after, win.rect, min_pct)?;
        Ok(())
    })
}

pub fn wait_workspace_diff(
    cfg: &WalkConfig,
    win: &WindowInfo,
    before_png: &Path,
    after_png: &Path,
    min_pct: f64,
) -> Result<(), String> {
    let before = load_png(before_png)?;
    wait_until("workspace picture changed", STATE_TIMEOUT, || {
        cfg.backend.screenshot(after_png)?;
        let after = load_png(after_png)?;
        check_workspace_changed(&before, &after, win.rect, min_pct)?;
        Ok(())
    })
}

pub fn wait_timeline_diff(
    cfg: &WalkConfig,
    win: &WindowInfo,
    before_png: &Path,
    after_png: &Path,
    min_pct: f64,
) -> Result<(), String> {
    let before = load_png(before_png)?;
    wait_until("timeline picture changed", STATE_TIMEOUT, || {
        cfg.backend.screenshot(after_png)?;
        let after = load_png(after_png)?;
        check_timeline_changed(&before, &after, win.rect, min_pct)?;
        Ok(())
    })
}

pub fn wait_store<F>(
    state_home: &Path,
    label: &str,
    timeout: Duration,
    check: F,
) -> Result<(), String>
where
    F: Fn(&StoreSnapshot) -> Result<(), String>,
{
    wait_until(label, timeout, || {
        let snap = read_store_snapshot(state_home)?;
        check(&snap).map_err(|msg| format!("{msg} [{}]", format_snapshot_summary(&snap)))
    })
}

pub fn wait_server_ready(
    state_home: &Path,
    baseline: &LogBaseline,
    timeout: Duration,
) -> Result<(), String> {
    let logs_dir = state_home.join("logs");
    wait_until("server ready log", timeout, || {
        if has_new_server_ready(&logs_dir, baseline)? {
            Ok(())
        } else {
            Err("no new server_ready marker yet".to_string())
        }
    })
}

pub fn wait_until<T, F>(label: &str, timeout: Duration, mut check: F) -> Result<T, String>
where
    F: FnMut() -> Result<T, String>,
{
    let deadline = Instant::now() + timeout;
    let mut last_err = "never ran".to_string();
    while Instant::now() < deadline {
        match check() {
            Ok(val) => return Ok(val),
            Err(err) => last_err = err,
        }
        thread::sleep(POLL_STEP);
    }
    Err(format!("{label} timed out after {timeout:?}: {last_err}"))
}

pub fn check_logs_clean_in(logs_dir: &Path, extra_logs: &[PathBuf]) -> Result<(), String> {
    let entries = fs::read_dir(logs_dir)
        .map_err(|e| format!("missing logs folder {}: {e}", logs_dir.display()))?;
    let mut server_files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            server_files.push(path);
        }
    }
    if server_files.is_empty() {
        return Err(format!("logs folder is empty: {}", logs_dir.display()));
    }
    for path in server_files.iter().chain(extra_logs.iter()) {
        let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let text = String::from_utf8_lossy(&bytes);
        if let Some(hit) = find_bad_log_line(&text) {
            return Err(format!(
                "bad log marker '{}' at {}:{}",
                hit.marker,
                path.display(),
                hit.line_number
            ));
        }
    }
    Ok(())
}

pub fn collect_app_stdio_logs(log_dir: &Path, prefix: &str) -> Result<Vec<PathBuf>, String> {
    let entries =
        fs::read_dir(log_dir).map_err(|e| format!("read log dir {}: {e}", log_dir.display()))?;
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("read log dir entry: {e}"))?;
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if path.is_file()
            && name_str.starts_with(prefix)
            && (name_str.ends_with("-stdout.log") || name_str.ends_with("-stderr.log"))
        {
            files.push(path);
        }
    }
    Ok(files)
}

pub fn check_logs_clean(env: &WalkEnv, report: &mut WalkReport) {
    let logs_dir = env.state_home.join("logs");
    let extra = report.stdio_logs.clone();
    if let Err(err) = check_logs_clean_in(&logs_dir, &extra) {
        report.fail(format!("{} {err}", env.tag));
    }
}

pub fn copy_server_logs_to(state_home: &Path, dest_dir: &Path) -> Result<(), String> {
    let src = state_home.join("logs");
    fs::create_dir_all(dest_dir).map_err(|e| format!("mkdir {}: {e}", dest_dir.display()))?;
    let entries = fs::read_dir(&src).map_err(|e| format!("read {}: {e}", src.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && let Some(name) = path.file_name()
        {
            fs::copy(&path, dest_dir.join(name))
                .map_err(|e| format!("copy {}: {e}", path.display()))?;
        }
    }
    Ok(())
}

pub fn copy_server_logs(env: &WalkEnv, report: &mut WalkReport) {
    let dest = env.log_dir.join(format!("{}-walk-server", env.tag));
    if let Err(err) = copy_server_logs_to(&env.state_home, &dest) {
        report.fail(format!("{} copy server logs failed: {err}", env.tag));
    }
}

pub fn server_logs_have_new_marker(
    state_home: &Path,
    baseline: &LogBaseline,
    marker: &str,
) -> Result<String, String> {
    let logs_dir = state_home.join("logs");
    let entries = fs::read_dir(&logs_dir).map_err(|e| format!("read logs dir: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("read logs dir entry: {e}"))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let start = baseline.files.get(&path).copied().unwrap_or(0) as usize;
        let bytes = fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        if bytes.len() <= start {
            continue;
        }
        let added = String::from_utf8_lossy(&bytes[start..]);
        if let Some(line) = text_has_marker(&added, marker) {
            return Ok(format!("{}:{line}", path.display()));
        }
    }
    Err(format!("new marker '{marker}' not found in logs"))
}
