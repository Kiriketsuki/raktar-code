//! Labwc Wayland second-start activation check and shared helpers (#750).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::second_start::SHOW_TOKEN_FILE;
use serde_json::Value;

use crate::backend::{BackendKind, DisplayBackend, Key, WindowInfo};
use crate::backend_proc::{
    cleanup_session_only, kill_and_reap_bounded, process_alive, terminate_session_children,
    wait_child_bounded,
};
use crate::load_png;
use crate::picture_checks::{
    check_workspace_painted, find_non_black_window_rect, theme_control_points,
};
use crate::store_probe::read_text_file;
use crate::walk_lifecycle::{SecondStartVerdict, evaluate_second_start, wait_until};
use crate::walk_steps::{WalkConfig, WalkEnv, WalkReport};
use crate::walk_token_leak::{CAPTURED_TOKENS_DIR_NAME, LABWC_TOKEN_FILE_NAME};

pub const CONTROL_SETTLE: Duration = Duration::from_secs(2);
pub const TOKEN_EXIT_TIMEOUT: Duration = Duration::from_secs(15);
pub const TOKEN_FOCUS_TIMEOUT: Duration = Duration::from_secs(5);
const LOG_FLUSH_TIMEOUT: Duration = Duration::from_secs(5);
const FUZZEL_MAP_TIMEOUT: Duration = Duration::from_secs(10);
const FUZZEL_EXIT_TIMEOUT: Duration = Duration::from_secs(10);
const FUZZEL_POPULATE_SETTLE: Duration = Duration::from_millis(500);
const CLEAR_CLIP_SETTLE: Duration = Duration::from_millis(250);
pub const POLL_STEP: Duration = Duration::from_millis(250);
pub const WAYLAND_KEEP_TEXT: &str = "keep-wayland-text-750";
const WAYLAND_CLIP_SENTINEL: &str = "cleared-before-750";
const WAYLAND_EMPTY_SENTINEL: &str = "composer-empty-check-750";
const WL_PASTE_EMPTY_TEXT: &str = "Nothing is copied";
pub const LABWC_LAUNCH_SCRIPT_NAME: &str = "labwc-second-start.sh";
const DESKTOP_ENTRY_FILE_NAME: &str = "raktar-code.desktop";
const FUZZEL_ARGS: [&str; 7] = [
    "--config=/dev/null",
    "--no-icons",
    "--cache=/dev/null",
    "--keyboard-focus=exclusive",
    "--layer=overlay",
    "--log-level=info",
    "--log-no-syslog",
];
const EXPECTED_LOG_ABSENT: &str = "event=second_start_show token=absent";
const EXPECTED_LOG_PRESENT: &str = "event=second_start_show token=present";
const ACTIVATE_EVENT_TAG: &str = "event=second_start_wayland_activate";
const EXPECTED_LOG_SENT: &str = "event=second_start_wayland_activate result=sent";

pub struct TokenProbeScriptConfig<'a> {
    pub app_bin: &'a Path,
    pub data_home: &'a Path,
    pub wayland_display: &'a str,
    pub runtime_dir: &'a Path,
    pub path_override: Option<&'a str>,
    pub token_probe_file: &'a Path,
    pub token_capture_file: &'a Path,
    pub exit_probe_file: &'a Path,
    pub stdout_log: &'a Path,
    pub stderr_log: &'a Path,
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

pub fn build_desktop_entry(script_path: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Raktar Code\nExec={}\n",
        script_path.display()
    )
}

pub fn build_token_probe_script(cfg: &TokenProbeScriptConfig<'_>) -> String {
    let probe_q = shell_quote(&cfg.token_probe_file.to_string_lossy());
    let capture_q = shell_quote(&cfg.token_capture_file.to_string_lossy());
    let mut lines = vec![
        "#!/usr/bin/env bash".to_string(),
        "set -u".to_string(),
        format!(
            "if [ -n \"${{XDG_ACTIVATION_TOKEN:-}}\" ]; then printf 'token_present=true\\n' > {probe_q}; (umask 077; printf '%s' \"$XDG_ACTIVATION_TOKEN\" > {capture_q}); else printf 'token_present=false\\n' > {probe_q}; fi"
        ),
        "unset DISPLAY DBUS_SESSION_BUS_ADDRESS WLR_BACKENDS WLR_LIBINPUT_NO_DEVICES WLR_RENDERER"
            .to_string(),
        format!(
            "export XDG_DATA_HOME={}",
            shell_quote(&cfg.data_home.to_string_lossy())
        ),
        format!(
            "export XDG_RUNTIME_DIR={}",
            shell_quote(&cfg.runtime_dir.to_string_lossy())
        ),
        format!(
            "export WAYLAND_DISPLAY={}",
            shell_quote(cfg.wayland_display)
        ),
        "export XDG_SESSION_TYPE='wayland'".to_string(),
    ];
    if let Some(path_val) = cfg.path_override {
        lines.push(format!("export PATH={}", shell_quote(path_val)));
    }
    lines.push("rc=0".to_string());
    lines.push(format!(
        "{} >{} 2>{} || rc=$?",
        shell_quote(&cfg.app_bin.to_string_lossy()),
        shell_quote(&cfg.stdout_log.to_string_lossy()),
        shell_quote(&cfg.stderr_log.to_string_lossy()),
    ));
    lines.push(format!(
        "printf 'exit_code=%s\\n' \"$rc\" > {}",
        shell_quote(&cfg.exit_probe_file.to_string_lossy())
    ));
    lines.push("exit \"$rc\"".to_string());
    lines.join("\n") + "\n"
}

/// Confirm persisted thread-texts JSON contains no leftover composer text.
pub fn check_thread_texts_cleared(raw: &str, forbidden: &str) -> Result<(), String> {
    if raw.contains(forbidden) {
        return Err("forbidden composer text still present in thread-texts.json".to_string());
    }
    let val: Value =
        serde_json::from_str(raw).map_err(|e| format!("parse thread-texts.json: {e}"))?;
    let Some(map) = val
        .get("data")
        .and_then(Value::as_object)
        .or_else(|| val.as_object())
    else {
        return Ok(());
    };
    for entry in map.values() {
        if let Some(text) = entry.get("text").and_then(Value::as_str)
            && !text.is_empty()
        {
            return Err(format!(
                "thread-texts.json still has non-empty composer text ({} bytes)",
                text.len()
            ));
        }
    }
    Ok(())
}

/// Distinguish an empty clipboard from a real wl-paste failure after clearing the composer.
pub fn check_cleared_clipboard_result(
    res: Result<String, String>,
    sentinel: &str,
) -> Result<(), String> {
    match res {
        Ok(text) if text == sentinel || text.is_empty() => Ok(()),
        Ok(other) => Err(format!(
            "composer field not empty after clear (copied {} bytes)",
            other.len()
        )),
        Err(err) if err.contains(WL_PASTE_EMPTY_TEXT) => Ok(()),
        Err(err) => Err(format!("clipboard read error after clear: {err}")),
    }
}

/// Validate collected second_start log lines: require expected markers and reject non-sent results.
pub fn check_activation_log_lines(lines: &[String]) -> Result<(), Vec<String>> {
    let mut problems = Vec::new();
    for marker in [EXPECTED_LOG_ABSENT, EXPECTED_LOG_PRESENT, EXPECTED_LOG_SENT] {
        if !lines.iter().any(|line| line.contains(marker)) {
            problems.push(format!("missing expected marker: {marker}"));
        }
    }
    for line in lines {
        if line.contains(ACTIVATE_EVENT_TAG) && !line.contains(EXPECTED_LOG_SENT) {
            problems.push(format!("unexpected activation result: {line}"));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

pub fn ensure_private_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|e| format!("mkdir {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("chmod {}: {e}", path.display()))?;
    }
    Ok(())
}

pub fn write_executable_script(path: &Path, content: &str) -> Result<(), String> {
    fs::write(path, content).map_err(|e| format!("write {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod {}: {e}", path.display()))?;
    }
    Ok(())
}

pub struct ControlSecondStart<'a> {
    pub backend: &'a DisplayBackend,
    pub app_bin: &'a Path,
    pub data_home: &'a Path,
    pub out_log: PathBuf,
    pub err_log: PathBuf,
    pub path_override: Option<&'a str>,
    pub label: &'a str,
}

/// Run a second start without a token and wait for it to exit 0 cleanly.
pub fn run_control_second_start(spec: ControlSecondStart<'_>, report: &mut WalkReport) -> bool {
    let mut child = match spec.backend.spawn_app(
        spec.app_bin,
        spec.data_home,
        &spec.out_log,
        &spec.err_log,
        spec.path_override,
    ) {
        Ok(c) => c,
        Err(e) => {
            report.fail(format!("{} control spawn failed: {e}", spec.label));
            return false;
        }
    };
    report.record_stdio_logs(spec.out_log, spec.err_log);
    let pid = child.id();
    let Some(status) = wait_child_bounded(&mut child, TOKEN_EXIT_TIMEOUT) else {
        report.fail(format!("{} control timed out", spec.label));
        cleanup_session_only(&mut child);
        return false;
    };
    terminate_session_children(pid);
    if !status.success() {
        report.fail(format!("{} control exited {status}", spec.label));
        return false;
    }
    true
}

/// Verify second-start.token and any second-start.token.* temp files are gone from state_home.
pub fn verify_token_files_gone(state_home: &Path, label: &str, report: &mut WalkReport) {
    let token_path = state_home.join(SHOW_TOKEN_FILE);
    if fs::symlink_metadata(&token_path).is_ok() {
        report.fail(format!("{label}: {SHOW_TOKEN_FILE} was left in state home"));
    }
    let temp_prefix = format!("{SHOW_TOKEN_FILE}.");
    let Ok(entries) = fs::read_dir(state_home) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with(&temp_prefix) {
            report.fail(format!("{label}: leftover temp token file {name_str}"));
        }
    }
}

/// Poll a window until `ready` holds or `timeout` elapses, returning the last seen state.
pub fn poll_window_until(
    backend: &DisplayBackend,
    pid: u32,
    timeout: Duration,
    ready: impl Fn(&WindowInfo) -> bool,
) -> Option<WindowInfo> {
    let deadline = Instant::now() + timeout;
    let mut last = None;
    while Instant::now() < deadline {
        if !process_alive(pid) {
            return last;
        }
        if let Ok(found) = backend.find_window(pid) {
            if let Some(ref info) = found
                && ready(info)
            {
                return found;
            }
            last = found;
        }
        thread::sleep(POLL_STEP);
    }
    last
}

/// Run Wayland (labwc) step 6b: type text, minimize, control without token, fuzzel with token.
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
    verify_activation_log_lines(&env.state_home.join("logs"), "labwc", report);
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
    let label = format!("{} step 6b", env.tag);
    if !run_control_second_start(
        ControlSecondStart {
            backend: &cfg.backend,
            app_bin: &cfg.app_bin,
            data_home: &env.data_home,
            out_log: out2,
            err_log: err2,
            path_override: Some(&env.fake_path),
            label: &label,
        },
        report,
    ) {
        return;
    }
    let after = poll_window_until(&cfg.backend, pid1, CONTROL_SETTLE, |info| {
        info.focused && !info.minimized
    });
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
    verify_token_files_gone(&env.state_home, "labwc control", report);
}

fn run_labwc_token_step(cfg: &WalkConfig, env: &WalkEnv, pid1: u32, report: &mut WalkReport) {
    let walk_dir = cfg.work_dir.join(format!("{}-walk", env.tag));
    let token_file = walk_dir.join("labwc-token-probe.txt");
    let exit_file = walk_dir.join("labwc-exit-probe.txt");
    if let Err(e) = trigger_labwc_fuzzel(cfg, env, &token_file, &exit_file, report) {
        report.fail(format!("{} step 6b fuzzel trigger failed: {e}", env.tag));
        return;
    }
    let probe = match wait_for_probe(&token_file, &exit_file) {
        Ok(p) => p,
        Err(e) => {
            report.fail(format!("{} step 6b fuzzel probe failed: {e}", env.tag));
            return;
        }
    };
    report.note(format!(
        "- {} step 6b launcher (fuzzel): token_present={} exit_code={}.",
        env.tag, probe.token_present, probe.exit_code
    ));
    finish_labwc_token_step(cfg, env, pid1, &probe, report);
    verify_token_files_gone(&env.state_home, "labwc launcher", report);
}

fn trigger_labwc_fuzzel(
    cfg: &WalkConfig,
    env: &WalkEnv,
    token_file: &Path,
    exit_file: &Path,
    report: &mut WalkReport,
) -> Result<(), String> {
    let wl = cfg
        .backend
        .wayland_display()
        .ok_or_else(|| "missing wayland_display".to_string())?;
    let rt = cfg
        .backend
        .runtime_dir()
        .ok_or_else(|| "missing runtime_dir".to_string())?;
    let launcher_xdg = prepare_fuzzel_desktop_dir(cfg, env, wl, rt, token_file, exit_file, report)?;
    let mut fuzzel = spawn_fuzzel_process(wl, rt, &launcher_xdg, env, report)?;
    let fuzzel_png = cfg.out_dir.join(format!("{}-step6-fuzzel.png", env.tag));
    wait_for_fuzzel_painted(cfg, &mut fuzzel, &fuzzel_png)?;
    thread::sleep(FUZZEL_POPULATE_SETTLE);
    cfg.backend
        .send_wayland_key_raw(&["-s", "180", "-k", "Return", "-s", "80"])?;
    let Some(status) = wait_child_bounded(&mut fuzzel, FUZZEL_EXIT_TIMEOUT) else {
        kill_and_reap_bounded(&mut fuzzel);
        return Err("fuzzel did not exit after Return".to_string());
    };
    if !status.success() {
        return Err(format!("fuzzel exited with {status}"));
    }
    Ok(())
}

fn prepare_fuzzel_desktop_dir(
    cfg: &WalkConfig,
    env: &WalkEnv,
    wl: &str,
    rt: &Path,
    token_file: &Path,
    exit_file: &Path,
    report: &mut WalkReport,
) -> Result<PathBuf, String> {
    let walk_dir = cfg.work_dir.join(format!("{}-walk", env.tag));
    let capture_dir = cfg.work_dir.join(CAPTURED_TOKENS_DIR_NAME);
    ensure_private_dir(&capture_dir)?;
    let capture_file = capture_dir.join(LABWC_TOKEN_FILE_NAME);
    let _ = fs::remove_file(&capture_file);
    let _ = fs::remove_file(token_file);
    let _ = fs::remove_file(exit_file);
    let stdout_log = env
        .log_dir
        .join(format!("{}-launcher-second-start-stdout.log", env.tag));
    let stderr_log = env
        .log_dir
        .join(format!("{}-launcher-second-start-stderr.log", env.tag));
    report.record_stdio_logs(stdout_log.clone(), stderr_log.clone());
    let script = walk_dir.join(LABWC_LAUNCH_SCRIPT_NAME);
    let body = build_token_probe_script(&TokenProbeScriptConfig {
        app_bin: &cfg.app_bin,
        data_home: &env.data_home,
        wayland_display: wl,
        runtime_dir: rt,
        path_override: Some(&env.fake_path),
        token_probe_file: token_file,
        token_capture_file: &capture_file,
        exit_probe_file: exit_file,
        stdout_log: &stdout_log,
        stderr_log: &stderr_log,
    });
    write_executable_script(&script, &body)?;
    let launcher_xdg = walk_dir.join("launcher-xdg");
    let apps_dir = launcher_xdg.join("applications");
    fs::create_dir_all(&apps_dir).map_err(|e| format!("mkdir {}: {e}", apps_dir.display()))?;
    let desktop_path = apps_dir.join(DESKTOP_ENTRY_FILE_NAME);
    fs::write(&desktop_path, build_desktop_entry(&script))
        .map_err(|e| format!("write {}: {e}", desktop_path.display()))?;
    Ok(launcher_xdg)
}

fn spawn_fuzzel_process(
    wl: &str,
    rt: &Path,
    launcher_xdg: &Path,
    env: &WalkEnv,
    report: &mut WalkReport,
) -> Result<Child, String> {
    let out_path = env.log_dir.join(format!("{}-fuzzel-stdout.log", env.tag));
    let err_path = env.log_dir.join(format!("{}-fuzzel-stderr.log", env.tag));
    let out = fs::File::create(&out_path).map_err(|e| format!("create fuzzel stdout: {e}"))?;
    let err = fs::File::create(&err_path).map_err(|e| format!("create fuzzel stderr: {e}"))?;
    report.record_stdio_logs(out_path, err_path);
    Command::new("fuzzel")
        .args(FUZZEL_ARGS)
        .env_remove("DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env_remove("XDG_ACTIVATION_TOKEN")
        .env("WAYLAND_DISPLAY", wl)
        .env("XDG_RUNTIME_DIR", rt)
        .env("XDG_SESSION_TYPE", "wayland")
        .env("XDG_DATA_HOME", launcher_xdg)
        .env("XDG_DATA_DIRS", launcher_xdg)
        .env("XDG_CONFIG_HOME", launcher_xdg)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .spawn()
        .map_err(|e| format!("spawn fuzzel: {e}"))
}

fn wait_for_fuzzel_painted(
    cfg: &WalkConfig,
    fuzzel: &mut Child,
    png_path: &Path,
) -> Result<(), String> {
    let deadline = Instant::now() + FUZZEL_MAP_TIMEOUT;
    let mut last_err = "fuzzel did not paint".to_string();
    while Instant::now() < deadline {
        if let Ok(Some(status)) = fuzzel.try_wait() {
            return Err(format!("fuzzel exited before Return with {status}"));
        }
        match cfg
            .backend
            .screenshot(png_path)
            .and_then(|()| load_png(png_path))
            .and_then(|img| find_non_black_window_rect(&img))
        {
            Ok(_) => return Ok(()),
            Err(err) => last_err = err,
        }
        thread::sleep(POLL_STEP);
    }
    kill_and_reap_bounded(fuzzel);
    Err(format!(
        "fuzzel layer surface wait timed out after {FUZZEL_MAP_TIMEOUT:?}: {last_err}"
    ))
}

fn finish_labwc_token_step(
    cfg: &WalkConfig,
    env: &WalkEnv,
    pid1: u32,
    probe: &LaunchProbe,
    report: &mut WalkReport,
) {
    let final_win = poll_window_until(&cfg.backend, pid1, TOKEN_FOCUS_TIMEOUT, |info| {
        info.focused && !info.minimized
    });
    let png = cfg
        .out_dir
        .join(format!("{}-step6-second-start.png", env.tag));
    let _ = cfg.backend.screenshot(&png);
    if !probe.token_present {
        report.fail(format!(
            "{} step 6b launcher did not pass XDG_ACTIVATION_TOKEN (win={final_win:?})",
            env.tag
        ));
        return;
    }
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
    let text_ok = copy_focused_composer_text(cfg).and_then(|()| {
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
        Ok(()) => {
            report.note(format!(
                "- {} step 6b passed: {msg}, typed text kept.",
                env.tag
            ));
            clear_wayland_composer_and_verify_empty(cfg, env, report);
        }
        Err(e) => report.fail(format!("{} step 6b typed text check failed: {e}", env.tag)),
    }
}

fn copy_focused_composer_text(cfg: &WalkConfig) -> Result<(), String> {
    cfg.backend
        .send_wayland_key_raw(&[
            "-s", "120", "-M", "ctrl", "-k", "a", "-m", "ctrl", "-s", "80",
        ])
        .and_then(|()| {
            cfg.backend.send_wayland_key_raw(&[
                "-s", "120", "-M", "ctrl", "-k", "c", "-m", "ctrl", "-s", "80",
            ])
        })
}

fn clear_wayland_composer_and_verify_empty(
    cfg: &WalkConfig,
    env: &WalkEnv,
    report: &mut WalkReport,
) {
    let texts_path = env.state_home.join("thread-texts.json");
    let clear_keys = cfg
        .backend
        .send_wayland_key_raw(&[
            "-s", "120", "-M", "ctrl", "-k", "a", "-m", "ctrl", "-s", "80",
        ])
        .and_then(|()| {
            cfg.backend
                .send_wayland_key_raw(&["-s", "120", "-k", "BackSpace", "-s", "80"])
        });
    if let Err(e) = clear_keys {
        report.fail(format!(
            "{} step 6b clear composer keys failed: {e}",
            env.tag
        ));
        return;
    }
    let file_cleared = wait_until(
        "thread-texts.json cleared after step 6b",
        TOKEN_FOCUS_TIMEOUT,
        || {
            if !texts_path.is_file() {
                return Ok(());
            }
            let raw = read_text_file(&texts_path)?;
            check_thread_texts_cleared(&raw, WAYLAND_KEEP_TEXT)
        },
    );
    if let Err(e) = file_cleared {
        report.fail(format!("{} step 6b clear persistence failed: {e}", env.tag));
        return;
    }
    verify_composer_clipboard_empty(cfg, env, report);
}

fn verify_composer_clipboard_empty(cfg: &WalkConfig, env: &WalkEnv, report: &mut WalkReport) {
    let field_empty = cfg
        .backend
        .write_clipboard(WAYLAND_EMPTY_SENTINEL)
        .and_then(|()| copy_focused_composer_text(cfg))
        .and_then(|()| {
            thread::sleep(CLEAR_CLIP_SETTLE);
            check_cleared_clipboard_result(cfg.backend.read_clipboard(), WAYLAND_EMPTY_SENTINEL)
        });
    match field_empty {
        Ok(()) => report.note(format!(
            "- {} step 6b composer cleared and verified empty.",
            env.tag
        )),
        Err(e) => report.fail(format!(
            "{} step 6b composer clear check failed: {e}",
            env.tag
        )),
    }
}

pub fn wait_for_probe(token_file: &Path, exit_file: &Path) -> Result<LaunchProbe, String> {
    wait_until("second-start launch probe", TOKEN_EXIT_TIMEOUT, || {
        let token_text = fs::read_to_string(token_file)
            .map_err(|_| "waiting for token probe file".to_string())?;
        let exit_text =
            fs::read_to_string(exit_file).map_err(|_| "waiting for exit probe file".to_string())?;
        parse_launch_probe(&token_text, &exit_text)
    })
}

pub fn verify_activation_log_lines(logs_dir: &Path, label: &str, report: &mut WalkReport) {
    let _ = wait_until("second_start activation logs", LOG_FLUSH_TIMEOUT, || {
        let lines = read_activation_log_lines(logs_dir);
        check_activation_log_lines(&lines).map_err(|errs| errs.join(", "))
    });
    let found = read_activation_log_lines(logs_dir);
    for line in &found {
        report.note(format!("- {label} app log: {line}"));
    }
    if let Err(problems) = check_activation_log_lines(&found) {
        for problem in problems {
            report.fail(format!("{label} app log: {problem}"));
        }
    }
}

fn read_activation_log_lines(logs_dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(logs_dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && let Ok(text) = fs::read_to_string(&path)
        {
            for line in text.lines() {
                if line.contains("second_start_show") || line.contains(ACTIVATE_EVENT_TAG) {
                    found.push(line.to_string());
                }
            }
        }
    }
    found
}
