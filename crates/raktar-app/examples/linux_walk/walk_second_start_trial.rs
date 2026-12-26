//! Wayland second-start activation token trial for sway and labwc (#750).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use crate::backend::{BackendKind, DisplayBackend, Key, WindowInfo};
use crate::backend_proc::{
    cleanup_failed_start, cleanup_session_only, process_alive, terminate_session_children,
    wait_child_bounded,
};
use crate::load_png;
use crate::picture_checks::{check_workspace_painted, theme_control_points};
use crate::walk_lifecycle::{
    SecondStartVerdict, capture_log_baseline, copy_server_logs_to, evaluate_second_start,
    wait_server_ready, wait_until,
};
use crate::walk_steps::{WalkConfig, WalkEnv, WalkReport};

const CONTROL_SETTLE: Duration = Duration::from_secs(2);
const TOKEN_EXIT_TIMEOUT: Duration = Duration::from_secs(15);
const TOKEN_FOCUS_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_STEP: Duration = Duration::from_millis(250);
const WINDOW_TIMEOUT: Duration = Duration::from_secs(60);
const SERVER_TIMEOUT: Duration = Duration::from_secs(30);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(15);
pub const WAYLAND_KEEP_TEXT: &str = "keep-wayland-text-750";
const WAYLAND_CLIP_SENTINEL: &str = "cleared-before-750";
pub const LABWC_LAUNCH_SCRIPT_NAME: &str = "labwc-second-start.sh";

pub struct SwayTrialConfig {
    pub backend: DisplayBackend,
    pub app_bin: PathBuf,
    pub server_bin: PathBuf,
    pub out_dir: PathBuf,
    pub work_dir: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchProbe {
    pub token_present: bool,
    pub exit_code: i32,
}

pub fn parse_launch_probe(token_text: &str, exit_text: &str) -> Result<LaunchProbe, String> {
    let token_present = match token_text.trim() {
        "token_present=true" => true,
        "token_present=false" => false,
        other => return Err(format!("unexpected token probe line: {other:?}")),
    };
    let exit_code = exit_text
        .trim()
        .strip_prefix("exit_code=")
        .ok_or_else(|| format!("unexpected exit probe line: {:?}", exit_text.trim()))?
        .parse::<i32>()
        .map_err(|e| format!("parse exit code: {e}"))?;
    Ok(LaunchProbe {
        token_present,
        exit_code,
    })
}

pub fn build_token_probe_script(
    app_bin: &Path,
    data_home: &Path,
    wayland_display: &str,
    runtime_dir: &Path,
    path_override: Option<&str>,
    token_probe_file: &Path,
    exit_probe_file: &Path,
) -> String {
    let mut lines = vec![
        "#!/usr/bin/env bash".to_string(),
        "set -u".to_string(),
        format!(
            "if [ -n \"${{XDG_ACTIVATION_TOKEN:-}}\" ]; then printf 'token_present=true\\n' > {}; else printf 'token_present=false\\n' > {}; fi",
            shell_quote(&token_probe_file.to_string_lossy()),
            shell_quote(&token_probe_file.to_string_lossy())
        ),
        "unset DISPLAY DBUS_SESSION_BUS_ADDRESS WLR_BACKENDS WLR_LIBINPUT_NO_DEVICES WLR_RENDERER"
            .to_string(),
        format!(
            "export XDG_DATA_HOME={}",
            shell_quote(&data_home.to_string_lossy())
        ),
        format!(
            "export XDG_RUNTIME_DIR={}",
            shell_quote(&runtime_dir.to_string_lossy())
        ),
        format!("export WAYLAND_DISPLAY={}", shell_quote(wayland_display)),
        "export XDG_SESSION_TYPE='wayland'".to_string(),
    ];
    if let Some(path_val) = path_override {
        lines.push(format!("export PATH={}", shell_quote(path_val)));
    }
    lines.push("rc=0".to_string());
    lines.push(format!(
        "{} || rc=$?",
        shell_quote(&app_bin.to_string_lossy())
    ));
    lines.push(format!(
        "printf 'exit_code=%s\\n' \"$rc\" > {}",
        shell_quote(&exit_probe_file.to_string_lossy())
    ));
    lines.push("exit \"$rc\"".to_string());
    lines.join("\n") + "\n"
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn write_executable_script(path: &Path, content: &str) -> Result<(), String> {
    fs::write(path, content).map_err(|e| format!("write {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod {}: {e}", path.display()))?;
    }
    Ok(())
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
    note_activation_log_lines(&data1.join("raktar-code").join("logs"), "sway", &mut report);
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
    run_sway_token_step(cfg, root, data1, pid1, report);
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
            "sway control (no token) unexpectedly changed focus: {other:?}"
        )),
    }
}

fn run_sway_token_step(
    cfg: &SwayTrialConfig,
    root: &Path,
    data1: &Path,
    pid1: u32,
    report: &mut WalkReport,
) {
    let token_file = root.join("sway-token-probe.txt");
    let exit_file = root.join("sway-exit-probe.txt");
    if let Err(e) = trigger_sway_exec(cfg, root, data1, &token_file, &exit_file) {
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
                "- sway token (swaymsg exec) passed: token_present=true exit_code=0 main window focused (urgent={}).",
                info.urgent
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
    let script = root.join("sway-second-start.sh");
    let _ = fs::remove_file(token_file);
    let _ = fs::remove_file(exit_file);
    let body = build_token_probe_script(&cfg.app_bin, data1, wl, rt, None, token_file, exit_file);
    write_executable_script(&script, &body)?;
    cfg.backend.run_swaymsg_exec(&script.to_string_lossy())
}

/// Run Wayland (labwc) step 6b: type text, minimize, control without token, Execute with token.
pub fn run_labwc_second_start_step(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win1: &WindowInfo,
    pid1: u32,
    report: &mut WalkReport,
) {
    if let Err(e) = prime_wayland_composer_text(cfg, win1, pid1) {
        report.fail(format!("{} step 6b prime text failed: {e}", env.tag));
        return;
    }
    if let Err(e) = cfg.backend.minimize_window(win1, pid1) {
        report.fail(format!("{} step 6b minimize failed: {e}", env.tag));
        return;
    }
    if let Err(e) = wait_until("first window minimized", TOKEN_FOCUS_TIMEOUT, || match cfg
        .backend
        .find_window(
        pid1,
    )? {
        Some(info) if info.minimized && !info.focused => Ok(()),
        other => Err(format!("window state before second start: {other:?}")),
    }) {
        report.fail(format!("{} step 6b minimize did not settle: {e}", env.tag));
        return;
    }
    run_labwc_control_step(cfg, env, pid1, report);
    run_labwc_token_step(cfg, env, pid1, report);
    note_activation_log_lines(&env.state_home.join("logs"), "labwc", report);
}

fn prime_wayland_composer_text(
    cfg: &WalkConfig,
    win1: &WindowInfo,
    pid1: u32,
) -> Result<(), String> {
    let pts = theme_control_points(win1.rect);
    cfg.backend
        .click(win1, pid1, pts.composer_center.0, pts.composer_center.1)?;
    cfg.backend.send_key(win1, pid1, Key::CtrlA)?;
    cfg.backend.send_key(win1, pid1, Key::BackSpace)?;
    cfg.backend.type_text(win1, pid1, WAYLAND_KEEP_TEXT)?;
    cfg.backend.send_key(win1, pid1, Key::CtrlA)?;
    cfg.backend.send_key(win1, pid1, Key::CtrlC)?;
    wait_until(
        "typed text copied before minimize",
        TOKEN_FOCUS_TIMEOUT,
        || {
            let got = cfg.backend.read_clipboard()?;
            if got == WAYLAND_KEEP_TEXT {
                Ok(())
            } else {
                Err(format!("clipboard len {}", got.len()))
            }
        },
    )?;
    cfg.backend.write_clipboard(WAYLAND_CLIP_SENTINEL)
}

fn run_labwc_control_step(cfg: &WalkConfig, env: &WalkEnv, pid1: u32, report: &mut WalkReport) {
    let out2 = env.log_dir.join(format!("{}-control-stdout.log", env.tag));
    let err2 = env.log_dir.join(format!("{}-control-stderr.log", env.tag));
    let mut child2 = match cfg.backend.spawn_app(
        &cfg.app_bin,
        &env.data_home,
        &out2,
        &err2,
        Some(&env.fake_path),
    ) {
        Ok(c) => c,
        Err(e) => {
            report.fail(format!("{} step 6b control spawn failed: {e}", env.tag));
            return;
        }
    };
    report.record_stdio_logs(out2, err2);
    let pid2 = child2.id();
    let Some(status) = wait_child_bounded(&mut child2, TOKEN_EXIT_TIMEOUT) else {
        report.fail(format!("{} step 6b control timed out", env.tag));
        cleanup_session_only(&mut child2);
        return;
    };
    terminate_session_children(pid2);
    if !status.success() {
        report.fail(format!("{} step 6b control exited {status}", env.tag));
        return;
    }
    let after = poll_window_until_front(&cfg.backend, pid1, CONTROL_SETTLE);
    match after {
        Some(ref info) if info.minimized && !info.focused => report.note(format!(
            "- {} step 6b control (no token) passed: exited 0, window stayed minimized.",
            env.tag
        )),
        other => report.fail(format!(
            "{} step 6b control (no token) unexpected state: {other:?}",
            env.tag
        )),
    }
}

fn run_labwc_token_step(cfg: &WalkConfig, env: &WalkEnv, pid1: u32, report: &mut WalkReport) {
    let walk_dir = cfg.work_dir.join(format!("{}-walk", env.tag));
    let token_file = walk_dir.join("labwc-token-probe.txt");
    let exit_file = walk_dir.join("labwc-exit-probe.txt");
    if let Err(e) = trigger_labwc_execute(cfg, env, &token_file, &exit_file) {
        report.fail(format!("{} step 6b {e}", env.tag));
        return;
    }
    let probe = match wait_for_probe(&token_file, &exit_file) {
        Ok(p) => p,
        Err(e) => {
            report.fail(format!("{} step 6b Execute probe failed: {e}", env.tag));
            return;
        }
    };
    report.note(format!(
        "- {} step 6b Execute (C-A-F9): token_present={} exit_code={}.",
        env.tag, probe.token_present, probe.exit_code
    ));
    finish_labwc_token_step(cfg, env, pid1, &probe, report);
}

fn trigger_labwc_execute(
    cfg: &WalkConfig,
    env: &WalkEnv,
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
    let walk_dir = cfg.work_dir.join(format!("{}-walk", env.tag));
    let script = walk_dir.join(LABWC_LAUNCH_SCRIPT_NAME);
    let _ = fs::remove_file(token_file);
    let _ = fs::remove_file(exit_file);
    let body = build_token_probe_script(
        &cfg.app_bin,
        &env.data_home,
        wl,
        rt,
        Some(&env.fake_path),
        token_file,
        exit_file,
    );
    write_executable_script(&script, &body)?;
    cfg.backend.send_wayland_key_raw(&[
        "-s", "180", "-M", "ctrl", "-M", "alt", "-k", "F9", "-m", "alt", "-m", "ctrl", "-s", "80",
    ])
}

fn finish_labwc_token_step(
    cfg: &WalkConfig,
    env: &WalkEnv,
    pid1: u32,
    probe: &LaunchProbe,
    report: &mut WalkReport,
) {
    let final_win = poll_window_until_front(&cfg.backend, pid1, TOKEN_FOCUS_TIMEOUT);
    let png = cfg
        .out_dir
        .join(format!("{}-step6-second-start.png", env.tag));
    let _ = cfg.backend.screenshot(&png);
    let verdict = evaluate_second_start(
        BackendKind::Wayland,
        process_alive(pid1),
        probe.exit_code == 0,
        final_win.as_ref(),
    );
    match verdict {
        SecondStartVerdict::Passed(msg) => {
            if let Some(ref info) = final_win {
                verify_restored_paint_and_text(cfg, env, info, &png, &msg, report);
            }
        }
        SecondStartVerdict::Failed(msg) => {
            report.fail(format!(
                "{} step 6b (token_present={}): {msg}",
                env.tag, probe.token_present
            ));
        }
    }
}

fn verify_restored_paint_and_text(
    cfg: &WalkConfig,
    env: &WalkEnv,
    info: &WindowInfo,
    png: &Path,
    msg: &str,
    report: &mut WalkReport,
) {
    let painted = wait_until(
        "restored wayland window painted",
        TOKEN_FOCUS_TIMEOUT,
        || {
            cfg.backend.screenshot(png)?;
            let img = load_png(png)?;
            check_workspace_painted(&img, info.rect)
        },
    );
    if let Err(e) = painted {
        report.fail(format!("{} step 6b restored paint failed: {e}", env.tag));
        return;
    }
    let text_ok = cfg
        .backend
        .send_wayland_key_raw(&[
            "-s", "120", "-M", "ctrl", "-k", "a", "-m", "ctrl", "-s", "80",
        ])
        .and_then(|()| {
            cfg.backend.send_wayland_key_raw(&[
                "-s", "120", "-M", "ctrl", "-k", "c", "-m", "ctrl", "-s", "80",
            ])
        })
        .and_then(|()| {
            wait_until("typed text kept after restore", TOKEN_FOCUS_TIMEOUT, || {
                let got = cfg.backend.read_clipboard()?;
                if got == WAYLAND_KEEP_TEXT {
                    Ok(())
                } else {
                    Err(format!("got clipboard len {}", got.len()))
                }
            })
        });
    match text_ok {
        Ok(()) => report.note(format!(
            "- {} step 6b passed: {msg}, typed text kept.",
            env.tag
        )),
        Err(e) => report.fail(format!("{} step 6b typed text check failed: {e}", env.tag)),
    }
}

fn wait_for_probe(token_file: &Path, exit_file: &Path) -> Result<LaunchProbe, String> {
    wait_until("second-start launch probe", TOKEN_EXIT_TIMEOUT, || {
        let token_text = fs::read_to_string(token_file)
            .map_err(|_| "waiting for token probe file".to_string())?;
        let exit_text =
            fs::read_to_string(exit_file).map_err(|_| "waiting for exit probe file".to_string())?;
        parse_launch_probe(&token_text, &exit_text)
    })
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

fn poll_window_until_front(
    backend: &DisplayBackend,
    pid: u32,
    timeout: Duration,
) -> Option<WindowInfo> {
    let deadline = Instant::now() + timeout;
    let mut last = None;
    while Instant::now() < deadline {
        if !process_alive(pid) {
            return last;
        }
        if let Ok(found) = backend.find_window(pid) {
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

fn note_activation_log_lines(logs_dir: &Path, label: &str, report: &mut WalkReport) {
    let Ok(entries) = fs::read_dir(logs_dir) else {
        return;
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if let Ok(text) = fs::read_to_string(&path) {
            for line in text.lines() {
                if line.contains("second_start_show")
                    || line.contains("second_start_wayland_activate")
                {
                    found.push(line.to_string());
                }
            }
        }
    }
    if found.is_empty() {
        report.note(format!(
            "- {label} app log: no second_start activation lines."
        ));
    } else {
        for line in found {
            report.note(format!("- {label} app log: {line}"));
        }
    }
}
