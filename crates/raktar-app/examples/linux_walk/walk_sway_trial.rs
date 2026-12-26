//! Sway Wayland second-start activation token trial (#750).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use crate::backend::{DisplayBackend, WindowInfo};
use crate::backend_proc::{
    cleanup_failed_start, cleanup_session_only, terminate_session_children, wait_child_bounded,
};
use crate::walk_lifecycle::{
    capture_log_baseline, copy_server_logs_to, wait_server_ready, wait_until,
};
use crate::walk_second_start_trial::{
    CONTROL_SETTLE, POLL_STEP, TOKEN_EXIT_TIMEOUT, TOKEN_FOCUS_TIMEOUT, TokenProbeScriptConfig,
    build_token_probe_script, ensure_private_dir, verify_activation_log_lines, wait_for_probe,
    write_executable_script,
};
use crate::walk_steps::WalkReport;
use crate::walk_token_leak::{CAPTURED_TOKENS_DIR_NAME, SWAY_TOKEN_FILE_NAME};

const WINDOW_TIMEOUT: Duration = Duration::from_secs(60);
const SERVER_TIMEOUT: Duration = Duration::from_secs(30);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(15);

pub struct SwayTrialConfig {
    pub backend: DisplayBackend,
    pub app_bin: PathBuf,
    pub server_bin: PathBuf,
    pub out_dir: PathBuf,
    pub work_dir: PathBuf,
}

/// Run the sway Wayland second-start trial with another focused window, control and swaymsg exec.
pub fn run_sway_second_start_trial(cfg: &SwayTrialConfig) -> WalkReport {
    let mut report = WalkReport::new();
    report.note("## Wayland second-start token trial (sway)");
    let root = cfg.work_dir.join("sway-trial");
    let data1 = root.join("data1");
    let data2 = root.join("data2");
    let log_dir = cfg.out_dir.join("logs");
    for dir in [&data1, &data2, &log_dir] {
        if let Err(e) = fs::create_dir_all(dir) {
            report.fail(format!("sway trial mkdir {}: {e}", dir.display()));
            return report;
        }
    }
    let targets =
        vec![fs::canonicalize(&cfg.server_bin).unwrap_or_else(|_| cfg.server_bin.clone())];
    let Some((mut child1, win1)) = spawn_sway_app(
        cfg,
        &data1,
        &log_dir,
        "sway-trial-app1",
        &targets,
        &mut report,
    ) else {
        return report;
    };
    let pid1 = child1.id();
    let Some((mut child2, win2)) = spawn_sway_app(
        cfg,
        &data2,
        &log_dir,
        "sway-trial-app2",
        &targets,
        &mut report,
    ) else {
        close_trial_app(&cfg.backend, &win1, &mut child1, pid1, &targets);
        return report;
    };
    let pid2 = child2.id();
    run_sway_trial_steps(cfg, &root, &data1, &log_dir, pid1, pid2, &mut report);
    let _ = copy_server_logs_to(
        &data1.join("raktar-code"),
        &log_dir.join("sway-trial-server"),
    );
    verify_activation_log_lines(&data1.join("raktar-code").join("logs"), "sway", &mut report);
    close_trial_app(&cfg.backend, &win2, &mut child2, pid2, &targets);
    close_trial_app(&cfg.backend, &win1, &mut child1, pid1, &targets);
    report
}

fn spawn_sway_app(
    cfg: &SwayTrialConfig,
    data_home: &Path,
    log_dir: &Path,
    tag: &str,
    targets: &[PathBuf],
    report: &mut WalkReport,
) -> Option<(Child, WindowInfo)> {
    let state_home = data_home.join("raktar-code");
    let baseline = capture_log_baseline(&state_home);
    let stdout = log_dir.join(format!("{tag}-stdout.log"));
    let stderr = log_dir.join(format!("{tag}-stderr.log"));
    let mut child = match cfg
        .backend
        .spawn_app(&cfg.app_bin, data_home, &stdout, &stderr, None)
    {
        Ok(c) => c,
        Err(e) => {
            report.fail(format!("sway trial {tag} spawn failed: {e}"));
            return None;
        }
    };
    let pid = child.id();
    let win = match cfg.backend.wait_for_window(pid, WINDOW_TIMEOUT) {
        Ok(w) => w,
        Err(e) => {
            report.fail(format!("sway trial {tag} window wait failed: {e}"));
            cleanup_failed_start(&mut child, targets);
            return None;
        }
    };
    if let Err(e) = wait_server_ready(&state_home, &baseline, SERVER_TIMEOUT) {
        report.fail(format!("sway trial {tag} server ready failed: {e}"));
        cleanup_failed_start(&mut child, targets);
        return None;
    }
    Some((child, win))
}

fn run_sway_trial_steps(
    cfg: &SwayTrialConfig,
    root: &Path,
    data1: &Path,
    log_dir: &Path,
    pid1: u32,
    pid2: u32,
    report: &mut WalkReport,
) {
    let focus_shifted = wait_until("second app takes focus", TOKEN_FOCUS_TIMEOUT, || {
        let w1 = cfg.backend.find_window(pid1)?;
        let w2 = cfg.backend.find_window(pid2)?;
        match (w1, w2) {
            (Some(a), Some(b)) if !a.focused && b.focused => Ok(()),
            other => Err(format!("sway focus state: {other:?}")),
        }
    });
    if let Err(e) = focus_shifted {
        report.fail(format!("sway trial setup: {e}"));
        return;
    }
    run_sway_control_step(cfg, data1, log_dir, pid1, report);
    run_sway_token_step(cfg, root, data1, log_dir, pid1, report);
}

fn run_sway_control_step(
    cfg: &SwayTrialConfig,
    data1: &Path,
    log_dir: &Path,
    pid1: u32,
    report: &mut WalkReport,
) {
    let out = log_dir.join("sway-control-stdout.log");
    let err = log_dir.join("sway-control-stderr.log");
    let mut second = match cfg.backend.spawn_app(&cfg.app_bin, data1, &out, &err, None) {
        Ok(c) => c,
        Err(e) => {
            report.fail(format!("sway control spawn failed: {e}"));
            return;
        }
    };
    let pid_sec = second.id();
    let Some(status) = wait_child_bounded(&mut second, TOKEN_EXIT_TIMEOUT) else {
        report.fail("sway control second start timed out");
        cleanup_session_only(&mut second);
        return;
    };
    terminate_session_children(pid_sec);
    if !status.success() {
        report.fail(format!("sway control exited with {status}"));
        return;
    }
    let after = poll_window_until_focused(&cfg.backend, pid1, CONTROL_SETTLE);
    match after {
        Some(ref info) if !info.focused => report.note(format!(
            "- sway control (no token) passed: exited 0, main window stayed unfocused (focused={} urgent={}).",
            info.focused, info.urgent
        )),
        other => report.fail(format!(
            "sway control (no token) unexpectedly took focus: {other:?}"
        )),
    }
}

fn run_sway_token_step(
    cfg: &SwayTrialConfig,
    root: &Path,
    data1: &Path,
    log_dir: &Path,
    pid1: u32,
    report: &mut WalkReport,
) {
    let token_file = root.join("sway-token-probe.txt");
    let exit_file = root.join("sway-exit-probe.txt");
    if let Err(e) = trigger_sway_exec(cfg, root, data1, log_dir, &token_file, &exit_file) {
        report.fail(format!("sway token trigger failed: {e}"));
        return;
    }
    let probe = match wait_for_probe(&token_file, &exit_file) {
        Ok(p) => p,
        Err(e) => {
            report.fail(format!("sway token probe failed: {e}"));
            return;
        }
    };
    let after = poll_window_until_focused(&cfg.backend, pid1, TOKEN_FOCUS_TIMEOUT);
    match after {
        Some(ref info) if probe.token_present && probe.exit_code == 0 && info.focused => {
            report.note(format!(
                "- sway token (swaymsg exec) passed: token_present=true exit_code=0 main window focused (focused={} urgent={}).",
                info.focused, info.urgent
            ));
        }
        other => report.fail(format!(
            "sway token (swaymsg exec) failed: token_present={} exit_code={} win={other:?}",
            probe.token_present, probe.exit_code
        )),
    }
}

fn trigger_sway_exec(
    cfg: &SwayTrialConfig,
    root: &Path,
    data1: &Path,
    log_dir: &Path,
    token_file: &Path,
    exit_file: &Path,
) -> Result<(), String> {
    let wl = cfg
        .backend
        .wayland_display()
        .ok_or_else(|| "missing wayland_display".to_string())?;
    let rt = cfg
        .backend
        .runtime_dir()
        .ok_or_else(|| "missing runtime_dir".to_string())?;
    let capture_dir = cfg.work_dir.join(CAPTURED_TOKENS_DIR_NAME);
    ensure_private_dir(&capture_dir)?;
    let capture_file = capture_dir.join(SWAY_TOKEN_FILE_NAME);
    let _ = fs::remove_file(&capture_file);
    let _ = fs::remove_file(token_file);
    let _ = fs::remove_file(exit_file);
    let stdout_log = log_dir.join("sway-token-second-start-stdout.log");
    let stderr_log = log_dir.join("sway-token-second-start-stderr.log");
    let script = root.join("sway-second-start.sh");
    let body = build_token_probe_script(&TokenProbeScriptConfig {
        app_bin: &cfg.app_bin,
        data_home: data1,
        wayland_display: wl,
        runtime_dir: rt,
        path_override: None,
        token_probe_file: token_file,
        token_capture_file: &capture_file,
        exit_probe_file: exit_file,
        stdout_log: &stdout_log,
        stderr_log: &stderr_log,
    });
    write_executable_script(&script, &body)?;
    cfg.backend.run_swaymsg_exec(&script.to_string_lossy())
}

fn poll_window_until_focused(
    backend: &DisplayBackend,
    pid: u32,
    timeout: Duration,
) -> Option<WindowInfo> {
    let deadline = Instant::now() + timeout;
    let mut last = None;
    while Instant::now() < deadline {
        if let Ok(found) = backend.find_window(pid) {
            if let Some(ref info) = found
                && info.focused
            {
                return found;
            }
            last = found;
        }
        thread::sleep(POLL_STEP);
    }
    last
}

fn close_trial_app(
    backend: &DisplayBackend,
    win: &WindowInfo,
    child: &mut Child,
    pid: u32,
    targets: &[PathBuf],
) {
    let _ = backend.close_window(win, pid);
    if wait_child_bounded(child, CLOSE_TIMEOUT).is_none() {
        cleanup_failed_start(child, targets);
    }
}
