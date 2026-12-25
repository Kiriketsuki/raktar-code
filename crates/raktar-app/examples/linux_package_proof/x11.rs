//! Xvfb, openbox, X11 window query, screenshot capture and process cleanup helpers.

use std::fs::{self, File};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::parse::{
    DISPLAY_READY_TIMEOUT_SECS, EXPECTED_WINDOW_TITLE, POLL_INTERVAL_MS, SIGNAL_WAIT_TIMEOUT_SECS,
    WINDOW_WAIT_TIMEOUT_SECS, WM_READY_TIMEOUT_SECS, WindowRect, X11_DISPLAY, XVFB_SCREEN_SPEC,
    close_button_point, has_supporting_wm_check, parse_proc_stat_session_id, parse_xprop_cardinal,
    parse_xprop_string, parse_xwininfo_geometry,
};

pub fn start_xvfb(log_path: &Path) -> Result<Child, String> {
    let (out, err) = open_log_pair(log_path)?;
    Command::new("Xvfb")
        .args([
            X11_DISPLAY,
            "-screen",
            "0",
            XVFB_SCREEN_SPEC,
            "-ac",
            "+extension",
            "GLX",
            "+render",
            "-noreset",
        ])
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .spawn()
        .map_err(|e| format!("could not start Xvfb: {e}"))
}

pub fn wait_for_display() -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(DISPLAY_READY_TIMEOUT_SECS);
    while Instant::now() < deadline {
        if let Ok(status) = Command::new("xdpyinfo")
            .env("DISPLAY", X11_DISPLAY)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            && status.success()
        {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
    }
    Err(format!(
        "Xvfb did not become ready within {DISPLAY_READY_TIMEOUT_SECS} seconds"
    ))
}

pub fn start_openbox(log_path: &Path) -> Result<Child, String> {
    let (out, err) = open_log_pair(log_path)?;
    Command::new("openbox")
        .arg("--sm-disable")
        .env_remove("WAYLAND_DISPLAY")
        .env("DISPLAY", X11_DISPLAY)
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .spawn()
        .map_err(|e| format!("could not start openbox: {e}"))
}

pub fn wait_for_wm() -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(WM_READY_TIMEOUT_SECS);
    while Instant::now() < deadline {
        if let Ok(output) = Command::new("xprop")
            .args(["-root", "_NET_SUPPORTING_WM_CHECK"])
            .env("DISPLAY", X11_DISPLAY)
            .output()
            && output.status.success()
            && has_supporting_wm_check(&String::from_utf8_lossy(&output.stdout))
        {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
    }
    Err(format!(
        "openbox did not register within {WM_READY_TIMEOUT_SECS} seconds"
    ))
}

pub fn wait_for_window(app: &mut Child, app_pid: u32) -> Result<String, String> {
    let deadline = Instant::now() + Duration::from_secs(WINDOW_WAIT_TIMEOUT_SECS);
    while Instant::now() < deadline {
        if let Some(status) = app
            .try_wait()
            .map_err(|e| format!("could not poll app process: {e}"))?
        {
            return Err(format!(
                "app exited before opening a window (status {status})"
            ));
        }
        if let Some(win_id) = find_matching_window(app_pid)? {
            return Ok(win_id);
        }
        thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
    }
    Err(format!(
        "window did not appear within {WINDOW_WAIT_TIMEOUT_SECS} seconds"
    ))
}

fn find_matching_window(app_pid: u32) -> Result<Option<String>, String> {
    let output = Command::new("xdotool")
        .args(["search", "--onlyvisible", "--pid", &app_pid.to_string()])
        .env("DISPLAY", X11_DISPLAY)
        .output()
        .map_err(|e| format!("could not run xdotool search: {e}"))?;
    if !output.status.success() {
        return Ok(None);
    }
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Ok(dec_id) = line.trim().parse::<u64>() else {
            continue;
        };
        let hex_id = format!("0x{dec_id:x}");
        if window_matches(&hex_id, app_pid)? {
            return Ok(Some(hex_id));
        }
    }
    Ok(None)
}

fn window_matches(win_id: &str, app_pid: u32) -> Result<bool, String> {
    let pid_text = read_xprop(win_id, "_NET_WM_PID")?;
    if parse_xprop_cardinal(&pid_text) != Some(app_pid) {
        return Ok(false);
    }
    let utf8_title = read_xprop(win_id, "_NET_WM_NAME")?;
    let title = parse_xprop_string(&utf8_title).or_else(|| {
        read_xprop(win_id, "WM_NAME")
            .ok()
            .and_then(|text| parse_xprop_string(&text))
    });
    Ok(title.as_deref() == Some(EXPECTED_WINDOW_TITLE))
}

fn read_xprop(win_id: &str, prop: &str) -> Result<String, String> {
    let output = Command::new("xprop")
        .args(["-id", win_id, prop])
        .env("DISPLAY", X11_DISPLAY)
        .output()
        .map_err(|e| format!("could not run xprop {prop}: {e}"))?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn read_window_geometry(win_id: &str) -> Result<WindowRect, String> {
    let output = Command::new("xwininfo")
        .args(["-id", win_id])
        .env("DISPLAY", X11_DISPLAY)
        .output()
        .map_err(|e| format!("could not run xwininfo: {e}"))?;
    if !output.status.success() {
        return Err(format!("xwininfo failed for window {win_id}"));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_xwininfo_geometry(&text)
        .ok_or_else(|| format!("could not parse xwininfo geometry for {win_id}"))
}

pub fn capture_screenshot(picture_path: &Path, log_path: &Path) -> Result<(), String> {
    if picture_path.exists() {
        fs::remove_file(picture_path)
            .map_err(|e| format!("could not clear {}: {e}", picture_path.display()))?;
    }
    let (out, err) = open_log_pair(log_path)?;
    let status = Command::new("scrot")
        .arg(picture_path)
        .env("DISPLAY", X11_DISPLAY)
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .status()
        .map_err(|e| format!("could not run scrot: {e}"))?;
    if !status.success() {
        return Err(format!("scrot exited with status {status}"));
    }
    Ok(())
}

pub fn request_window_close(win_id: &str) {
    let _ = Command::new("xdotool")
        .args(["windowactivate", "--sync", win_id])
        .env("DISPLAY", X11_DISPLAY)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("xdotool")
        .args(["key", "--clearmodifiers", "Alt+F4"])
        .env("DISPLAY", X11_DISPLAY)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn click_close_fallback(rect: WindowRect) {
    let (x, y) = close_button_point(rect);
    let _ = Command::new("xdotool")
        .args([
            "mousemove",
            "--sync",
            &x.to_string(),
            &y.to_string(),
            "click",
            "1",
        ])
        .env("DISPLAY", X11_DISPLAY)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn wait_for_child_exit(child: &mut Child, timeout_secs: u64) -> Result<Option<i32>, String> {
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    while Instant::now() < deadline {
        if let Some(status) = child
            .try_wait()
            .map_err(|e| format!("could not poll child exit: {e}"))?
        {
            return Ok(Some(status.code().unwrap_or(-1)));
        }
        thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
    }
    Ok(None)
}

pub fn terminate_child(child: &mut Option<Child>) {
    let Some(mut proc_handle) = child.take() else {
        return;
    };
    let pid = proc_handle.id();
    send_signal(pid, "-TERM");
    if matches!(
        wait_for_child_exit(&mut proc_handle, SIGNAL_WAIT_TIMEOUT_SECS),
        Ok(Some(_))
    ) {
        return;
    }
    let _ = proc_handle.kill();
    let _ = proc_handle.wait();
}

pub fn find_leftover_servers(app_sid: u32, real_server: &Path) -> Vec<u32> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        if proc_matches_server(pid, app_sid, real_server) {
            found.push(pid);
        }
    }
    found
}

fn proc_matches_server(pid: u32, app_sid: u32, real_server: &Path) -> bool {
    let proc_dir = Path::new("/proc").join(pid.to_string());
    let Ok(stat) = fs::read_to_string(proc_dir.join("stat")) else {
        return false;
    };
    let Some(sid) = parse_proc_stat_session_id(&stat) else {
        return false;
    };
    if let Ok(exe) = fs::read_link(proc_dir.join("exe"))
        && exe == real_server
    {
        return true;
    }
    sid == app_sid && pid != app_sid
}

pub fn terminate_pid(pid: u32) {
    send_signal(pid, "-TERM");
    let deadline = Instant::now() + Duration::from_secs(SIGNAL_WAIT_TIMEOUT_SECS);
    while Instant::now() < deadline {
        if !proc_is_live(pid) {
            return;
        }
        thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
    }
    send_signal(pid, "-KILL");
}

fn proc_is_live(pid: u32) -> bool {
    let stat_path = Path::new("/proc").join(pid.to_string()).join("stat");
    let Ok(stat) = fs::read_to_string(stat_path) else {
        return false;
    };
    parse_proc_stat_session_id(&stat).is_some()
}

fn send_signal(pid: u32, signal_flag: &str) {
    let _ = Command::new("sh")
        .args([
            "-c",
            "kill \"$1\" \"$2\" 2>/dev/null || true",
            "--",
            signal_flag,
            &pid.to_string(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn open_log_pair(path: &Path) -> Result<(File, File), String> {
    let out =
        File::create(path).map_err(|e| format!("could not create log {}: {e}", path.display()))?;
    let err = out
        .try_clone()
        .map_err(|e| format!("could not clone log {}: {e}", path.display()))?;
    Ok((out, err))
}
