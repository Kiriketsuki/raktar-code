//! Orchestrates the Linux package proof run in picture or startup mode.

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::parse::{
    CLOSE_EXIT_TIMEOUT_SECS, CLOSE_FALLBACK_WAIT_SECS, LEFTOVER_SERVER_TIMEOUT_SECS,
    PICTURE_FILE_NAME, PICTURE_POLL_INTERVAL_MS, PICTURE_WAIT_TIMEOUT_SECS, POLL_INTERVAL_MS,
    SERVER_READY_TIMEOUT_SECS, SUMMARY_FILE_NAME, WindowRect, X11_DISPLAY, has_server_ready_line,
};
use crate::x11::{
    capture_screenshot, click_close_fallback, find_leftover_servers, read_window_geometry,
    request_window_close, start_openbox, start_xvfb, terminate_child, terminate_pid,
    wait_for_child_exit, wait_for_display, wait_for_window, wait_for_wm,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofMode {
    Picture,
    Startup,
}

impl ProofMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Picture => "picture",
            Self::Startup => "startup",
        }
    }
}

pub struct RunConfig {
    pub mode: ProofMode,
    pub app_dir: PathBuf,
    pub check_bin: PathBuf,
    pub out_dir: PathBuf,
    pub work_dir: PathBuf,
}

struct ProofGuard {
    app: Option<Child>,
    openbox: Option<Child>,
    xvfb: Option<Child>,
    app_sid: Option<u32>,
    real_server: PathBuf,
    data_dir: PathBuf,
    log_dir: PathBuf,
}

impl Drop for ProofGuard {
    fn drop(&mut self) {
        terminate_child(&mut self.app);
        if let Some(sid) = self.app_sid {
            for pid in find_leftover_servers(sid, &self.real_server) {
                terminate_pid(pid);
            }
        }
        let _ = copy_server_logs(&self.data_dir, &self.log_dir);
        terminate_child(&mut self.openbox);
        terminate_child(&mut self.xvfb);
    }
}

struct ProofResults {
    win_id: String,
    rect: WindowRect,
    size_line: String,
    welcome_line: Option<String>,
    colors_line: Option<String>,
    logs_line: String,
}

pub fn run_proof(config: &RunConfig) -> Result<(), String> {
    let dirs = prepare_dirs(config)?;
    let app_bin = config.app_dir.join("raktar");
    let server_bin = config.app_dir.join("raktar-server");
    let real_server = fs::canonicalize(&server_bin)
        .map_err(|e| format!("could not resolve {}: {e}", server_bin.display()))?;
    let mut guard = ProofGuard {
        app: None,
        openbox: None,
        xvfb: None,
        app_sid: None,
        real_server,
        data_dir: dirs.data_dir.clone(),
        log_dir: dirs.log_dir.clone(),
    };
    start_display_stack(&mut guard, &dirs.log_dir)?;
    let app_pid = start_app(&mut guard, &app_bin, &dirs)?;
    let results = execute_checks(config, &mut guard, app_pid, &dirs)?;
    write_summary(config, &results)?;
    Ok(())
}

struct WorkDirs {
    log_dir: PathBuf,
    data_dir: PathBuf,
    runtime_dir: PathBuf,
}

fn prepare_dirs(config: &RunConfig) -> Result<WorkDirs, String> {
    let log_dir = config.out_dir.join("logs");
    let data_dir = config.work_dir.join("xdg-data");
    let runtime_dir = config.work_dir.join("xdg-runtime");
    reset_dir(&config.out_dir)?;
    reset_dir(&config.work_dir)?;
    fs::create_dir_all(&log_dir).map_err(|e| format!("could not create log dir: {e}"))?;
    fs::create_dir_all(&data_dir).map_err(|e| format!("could not create data dir: {e}"))?;
    fs::create_dir_all(&runtime_dir).map_err(|e| format!("could not create runtime dir: {e}"))?;
    set_runtime_dir_mode(&runtime_dir)?;
    Ok(WorkDirs {
        log_dir,
        data_dir,
        runtime_dir,
    })
}

fn reset_dir(path: &Path) -> Result<(), String> {
    if path.exists() {
        fs::remove_dir_all(path)
            .map_err(|e| format!("could not remove {}: {e}", path.display()))?;
    }
    fs::create_dir_all(path).map_err(|e| format!("could not create {}: {e}", path.display()))
}

#[cfg(unix)]
fn set_runtime_dir_mode(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    use crate::parse::RUNTIME_DIR_MODE;

    fs::set_permissions(path, fs::Permissions::from_mode(RUNTIME_DIR_MODE))
        .map_err(|e| format!("could not chmod {}: {e}", path.display()))
}

#[cfg(not(unix))]
fn set_runtime_dir_mode(_path: &Path) -> Result<(), String> {
    Ok(())
}

fn start_display_stack(guard: &mut ProofGuard, log_dir: &Path) -> Result<(), String> {
    guard.xvfb = Some(start_xvfb(&log_dir.join("xvfb.log"))?);
    wait_for_display()?;
    guard.openbox = Some(start_openbox(&log_dir.join("openbox.log"))?);
    wait_for_wm()?;
    Ok(())
}

fn start_app(guard: &mut ProofGuard, app_bin: &Path, dirs: &WorkDirs) -> Result<u32, String> {
    let stdout = File::create(dirs.log_dir.join("app-stdout.log"))
        .map_err(|e| format!("could not create app-stdout.log: {e}"))?;
    let stderr = File::create(dirs.log_dir.join("app-stderr.log"))
        .map_err(|e| format!("could not create app-stderr.log: {e}"))?;
    let child = Command::new("setsid")
        .arg(app_bin)
        .env_remove("WAYLAND_DISPLAY")
        .env("DISPLAY", X11_DISPLAY)
        .env("XDG_DATA_HOME", &dirs.data_dir)
        .env("XDG_RUNTIME_DIR", &dirs.runtime_dir)
        .env("XDG_SESSION_TYPE", "x11")
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr))
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", app_bin.display()))?;
    let pid = child.id();
    guard.app_sid = Some(pid);
    guard.app = Some(child);
    Ok(pid)
}

fn execute_checks(
    config: &RunConfig,
    guard: &mut ProofGuard,
    app_pid: u32,
    dirs: &WorkDirs,
) -> Result<ProofResults, String> {
    let app = guard
        .app
        .as_mut()
        .ok_or_else(|| "missing app handle".to_string())?;
    let win_id = wait_for_window(app, app_pid)?;
    let rect = read_window_geometry(&win_id)?;
    let size_line = run_check_command(
        &config.check_bin,
        &[
            "window-size".to_string(),
            rect.width.to_string(),
            rect.height.to_string(),
        ],
    )?;
    println!("Window size check: {size_line}");
    wait_for_server_ready(&dirs.data_dir)?;
    let (welcome_line, colors_line) = if config.mode == ProofMode::Picture {
        let (welcome, colors) = check_picture(config, app, rect, &dirs.log_dir)?;
        (Some(welcome), Some(colors))
    } else {
        (None, None)
    };
    close_and_verify_exit(guard, &win_id, rect, app_pid)?;
    let server_logs = copy_server_logs(&dirs.data_dir, &dirs.log_dir)?;
    let logs_line = check_logs(&config.check_bin, &dirs.log_dir, &server_logs)?;
    println!("Logs check: {logs_line}");
    Ok(ProofResults {
        win_id,
        rect,
        size_line,
        welcome_line,
        colors_line,
        logs_line,
    })
}

fn wait_for_server_ready(data_dir: &Path) -> Result<(), String> {
    let logs_dir = data_dir.join("raktar-code").join("logs");
    let deadline = Instant::now() + Duration::from_secs(SERVER_READY_TIMEOUT_SECS);
    while Instant::now() < deadline {
        if server_dir_has_ready(&logs_dir) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
    }
    Err(format!(
        "local server did not report ready within {SERVER_READY_TIMEOUT_SECS} seconds"
    ))
}

fn server_dir_has_ready(logs_dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(logs_dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.starts_with("server-log-") || !name_str.ends_with(".log") {
            continue;
        }
        if let Ok(text) = fs::read_to_string(entry.path())
            && has_server_ready_line(&text)
        {
            return true;
        }
    }
    false
}

fn check_picture(
    config: &RunConfig,
    app: &mut Child,
    rect: WindowRect,
    log_dir: &Path,
) -> Result<(String, String), String> {
    let picture_path = config.out_dir.join(PICTURE_FILE_NAME);
    let scrot_log = log_dir.join("scrot.log");
    let deadline = Instant::now() + Duration::from_secs(PICTURE_WAIT_TIMEOUT_SECS);
    let mut last_welcome = String::new();
    while Instant::now() < deadline {
        if let Some(status) = app
            .try_wait()
            .map_err(|e| format!("could not poll app while capturing picture: {e}"))?
        {
            return Err(format!("app exited during picture capture ({status})"));
        }
        capture_screenshot(&picture_path, &scrot_log)?;
        let (ok, status_line) = run_welcome_check(&config.check_bin, &picture_path, rect)?;
        last_welcome = status_line;
        if ok {
            println!("Welcome picture check: {last_welcome}");
            let colors_line = run_colors_check(&config.check_bin, &picture_path, rect)?;
            println!("Colors check: {colors_line}");
            return Ok((last_welcome, colors_line));
        }
        thread::sleep(Duration::from_millis(PICTURE_POLL_INTERVAL_MS));
    }
    Err(format!(
        "window_picture_check welcome failed: {last_welcome}"
    ))
}

fn run_welcome_check(
    check_bin: &Path,
    picture_path: &Path,
    rect: WindowRect,
) -> Result<(bool, String), String> {
    let output = Command::new(check_bin)
        .args([
            "welcome",
            &picture_path.to_string_lossy(),
            &rect.x.to_string(),
            &rect.y.to_string(),
            &rect.width.to_string(),
            &rect.height.to_string(),
        ])
        .output()
        .map_err(|e| format!("could not run window_picture_check welcome: {e}"))?;
    let line = String::from_utf8_lossy(&output.stderr)
        .lines()
        .next()
        .unwrap_or("")
        .to_string();
    Ok((output.status.success(), line))
}

fn run_colors_check(
    check_bin: &Path,
    picture_path: &Path,
    rect: WindowRect,
) -> Result<String, String> {
    run_check_command(
        check_bin,
        &[
            "colors".to_string(),
            picture_path.to_string_lossy().into_owned(),
            rect.x.to_string(),
            rect.y.to_string(),
            rect.width.to_string(),
            rect.height.to_string(),
        ],
    )
}

fn close_and_verify_exit(
    guard: &mut ProofGuard,
    win_id: &str,
    rect: WindowRect,
    app_pid: u32,
) -> Result<(), String> {
    let app = guard
        .app
        .as_mut()
        .ok_or_else(|| "missing app handle on close".to_string())?;
    request_window_close(win_id);
    let mut exit_code = wait_for_child_exit(app, CLOSE_FALLBACK_WAIT_SECS)?;
    if exit_code.is_none() {
        click_close_fallback(rect);
        exit_code = wait_for_child_exit(app, CLOSE_EXIT_TIMEOUT_SECS)?;
    }
    let Some(code) = exit_code else {
        return Err("app did not exit cleanly after window close".to_string());
    };
    guard.app = None;
    if code != 0 {
        return Err(format!("app exited with code {code} after close"));
    }
    wait_for_no_leftover_servers(app_pid, &guard.real_server)
}

fn wait_for_no_leftover_servers(app_sid: u32, real_server: &Path) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(LEFTOVER_SERVER_TIMEOUT_SECS);
    while Instant::now() < deadline {
        let leftover = find_leftover_servers(app_sid, real_server);
        if leftover.is_empty() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
    }
    let remaining = find_leftover_servers(app_sid, real_server);
    Err(format!(
        "leftover raktar-server processes after close: {:?}",
        remaining
    ))
}

fn copy_server_logs(data_dir: &Path, log_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let src_dir = data_dir.join("raktar-code").join("logs");
    let dst_dir = log_dir.join("server");
    fs::create_dir_all(&dst_dir).map_err(|e| format!("could not create server log dir: {e}"))?;
    let mut copied = Vec::new();
    let Ok(entries) = fs::read_dir(&src_dir) else {
        return Ok(copied);
    };
    for entry in entries.flatten() {
        let src = entry.path();
        if !src.is_file() {
            continue;
        }
        let dst = dst_dir.join(entry.file_name());
        fs::copy(&src, &dst).map_err(|e| format!("could not copy {}: {e}", src.display()))?;
        copied.push(dst);
    }
    copied.sort();
    Ok(copied)
}

fn check_logs(check_bin: &Path, log_dir: &Path, server_logs: &[PathBuf]) -> Result<String, String> {
    let mut args = vec![
        "logs".to_string(),
        log_dir
            .join("app-stdout.log")
            .to_string_lossy()
            .into_owned(),
        log_dir
            .join("app-stderr.log")
            .to_string_lossy()
            .into_owned(),
    ];
    for path in server_logs {
        args.push(path.to_string_lossy().into_owned());
    }
    run_check_command(check_bin, &args)
}

fn run_check_command(check_bin: &Path, args: &[String]) -> Result<String, String> {
    let output = Command::new(check_bin)
        .args(args)
        .output()
        .map_err(|e| format!("could not run {}: {e}", check_bin.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        return Err(format!("window_picture_check failed: {detail}"));
    }
    Ok(stdout)
}

fn write_summary(config: &RunConfig, results: &ProofResults) -> Result<(), String> {
    let mut lines = vec![
        format!("# Linux package proof ({})", config.mode.as_str()),
        String::new(),
        format!(
            "- Window: {} ({}x{})",
            results.win_id, results.rect.width, results.rect.height
        ),
        "- Local server: ready".to_string(),
        format!("- window-size: {}", results.size_line),
    ];
    if let Some(welcome) = &results.welcome_line {
        lines.push(format!("- Picture: {PICTURE_FILE_NAME}"));
        lines.push(format!("- welcome: {welcome}"));
    }
    if let Some(colors) = &results.colors_line {
        lines.push(format!("- colors: {colors}"));
    }
    lines.push(format!("- logs: {}", results.logs_line));
    let text = format!("{}\n", lines.join("\n"));
    fs::write(config.out_dir.join(SUMMARY_FILE_NAME), &text)
        .map_err(|e| format!("could not write summary: {e}"))?;
    print!("{text}");
    if let Ok(summary_path) = env::var("GITHUB_STEP_SUMMARY")
        && !summary_path.is_empty()
    {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&summary_path)
            .map_err(|e| format!("could not open GITHUB_STEP_SUMMARY: {e}"))?;
        file.write_all(text.as_bytes())
            .map_err(|e| format!("could not write GITHUB_STEP_SUMMARY: {e}"))?;
    }
    Ok(())
}
