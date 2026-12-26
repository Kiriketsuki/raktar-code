//! Process inspection, cleanup and X11/Sway output parsers for linux_walk.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::backend::WindowInfo;
use crate::image::WindowRect;

const TERM_WAIT: Duration = Duration::from_secs(3);
const KILL_WAIT: Duration = Duration::from_secs(2);
const CLEANUP_CHILD_WAIT: Duration = Duration::from_secs(5);
const PROC_POLL: Duration = Duration::from_millis(100);
const MAX_DIAGNOSTIC_THREADS: usize = 32;

pub fn parse_xwininfo(text: &str) -> Result<WindowRect, String> {
    let mut x = None;
    let mut y = None;
    let mut w = None;
    let mut h = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Absolute upper-left X:") {
            x = rest.trim().parse::<i32>().ok();
        } else if let Some(rest) = trimmed.strip_prefix("Absolute upper-left Y:") {
            y = rest.trim().parse::<i32>().ok();
        } else if let Some(rest) = trimmed.strip_prefix("Width:") {
            w = rest.trim().parse::<u32>().ok();
        } else if let Some(rest) = trimmed.strip_prefix("Height:") {
            h = rest.trim().parse::<u32>().ok();
        }
    }
    match (x, y, w, h) {
        (Some(x), Some(y), Some(width), Some(height)) => Ok(WindowRect {
            x,
            y,
            width,
            height,
        }),
        _ => Err("incomplete xwininfo output".to_string()),
    }
}

pub fn parse_x11_pid(prop_text: &str) -> Option<u32> {
    let (_, rhs) = prop_text.split_once('=')?;
    rhs.trim().parse::<u32>().ok()
}

pub fn parse_x11_window_id(text: &str) -> Option<u64> {
    let token = text.trim();
    if let Some(hex) = token
        .strip_prefix("0x")
        .or_else(|| token.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16).ok()
    } else {
        token.parse::<u64>().ok()
    }
}

pub fn parse_x11_name_prop(prop_text: &str) -> Option<String> {
    let (_, rhs) = prop_text.split_once('=')?;
    let trimmed = rhs.trim();
    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed)
        .trim();
    if unquoted.is_empty() {
        None
    } else {
        Some(unquoted.to_string())
    }
}

pub fn x11_has_real_name(net_wm_name: &str, wm_name: &str) -> bool {
    parse_x11_name_prop(net_wm_name).is_some() || parse_x11_name_prop(wm_name).is_some()
}

pub fn x11_active_window_matches(prop_text: &str, wid: &str) -> bool {
    let Some(expected) = parse_x11_window_id(wid) else {
        return false;
    };
    let rhs = prop_text
        .split_once('#')
        .or_else(|| prop_text.split_once('='))
        .map(|(_, value)| value)
        .unwrap_or(prop_text);
    let first = rhs.split(',').next().unwrap_or_default();
    parse_x11_window_id(first) == Some(expected)
}

pub fn parse_x11_active_window_id(prop_text: &str) -> String {
    let rhs = prop_text
        .split_once('#')
        .or_else(|| prop_text.split_once('='))
        .map(|(_, value)| value)
        .unwrap_or(prop_text);
    let first = rhs.split(',').next().unwrap_or_default();
    match parse_x11_window_id(first) {
        Some(id) => format!("0x{id:x}"),
        None => "none".to_string(),
    }
}

pub fn parse_proc_status_state_and_threads(status_text: &str) -> (Option<String>, Option<String>) {
    let mut state = None;
    let mut threads = None;
    for line in status_text.lines() {
        if let Some(rest) = line.strip_prefix("State:") {
            let val = rest.trim();
            if !val.is_empty() {
                state = Some(val.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("Threads:") {
            let val = rest.trim();
            if !val.is_empty() {
                threads = Some(val.to_string());
            }
        }
    }
    (state, threads)
}

pub fn read_proc_close_diagnostics(pid: u32) -> String {
    read_proc_close_diagnostics_in(Path::new("/proc"), pid)
}

pub fn read_proc_close_diagnostics_in(proc_root: &Path, pid: u32) -> String {
    let pid_dir = proc_root.join(pid.to_string());
    // Read only State and Threads from status and thread wchan files, never environ.
    let status_text = fs::read_to_string(pid_dir.join("status")).ok();
    let (state, threads) = status_text
        .as_deref()
        .map(parse_proc_status_state_and_threads)
        .unwrap_or((None, None));
    let state_str = state.as_deref().unwrap_or("unavailable");
    let threads_str = threads.as_deref().unwrap_or("unavailable");
    let wchans = read_thread_wchans(&pid_dir.join("task"));
    format!("State={state_str} Threads={threads_str} wchan=[{wchans}]")
}

fn read_thread_wchans(task_dir: &Path) -> String {
    let Ok(entries) = fs::read_dir(task_dir) else {
        return "unavailable".to_string();
    };
    let mut tids: Vec<u32> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_string_lossy().parse::<u32>().ok())
        .collect();
    tids.sort_unstable();
    let total = tids.len();
    let mut items: Vec<String> = tids
        .into_iter()
        .take(MAX_DIAGNOSTIC_THREADS)
        .map(|tid| {
            let wchan_path = task_dir.join(tid.to_string()).join("wchan");
            let raw = fs::read_to_string(wchan_path).unwrap_or_else(|_| "unavailable".to_string());
            let trimmed = raw.trim();
            let val = if trimmed.is_empty() { "empty" } else { trimmed };
            format!("{tid}={val}")
        })
        .collect();
    if total > MAX_DIAGNOSTIC_THREADS {
        items.push(format!("+{}more", total - MAX_DIAGNOSTIC_THREADS));
    }
    items.join(",")
}

pub fn find_sway_node(val: &Value, pid: u32, app_id: &str) -> Option<WindowInfo> {
    let Value::Object(map) = val else {
        return None;
    };
    if let Some(info) = sway_window_from_map(map, pid, app_id) {
        return Some(info);
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(items) = map.get(key).and_then(Value::as_array) {
            for item in items {
                if let Some(found) = find_sway_node(item, pid, app_id) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn sway_window_from_map(
    map: &serde_json::Map<String, Value>,
    pid: u32,
    app_id: &str,
) -> Option<WindowInfo> {
    let node_pid = map.get("pid").and_then(Value::as_u64);
    let node_app = map
        .get("app_id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let node_type = map.get("type").and_then(Value::as_str).unwrap_or_default();
    if node_pid != Some(u64::from(pid))
        || node_app != app_id
        || (node_type != "con" && node_type != "floating_con")
    {
        return None;
    }
    let rect_obj = map.get("rect").and_then(Value::as_object)?;
    let rect = WindowRect {
        x: rect_obj.get("x").and_then(Value::as_i64).unwrap_or(0) as i32,
        y: rect_obj.get("y").and_then(Value::as_i64).unwrap_or(0) as i32,
        width: rect_obj.get("width").and_then(Value::as_u64).unwrap_or(0) as u32,
        height: rect_obj.get("height").and_then(Value::as_u64).unwrap_or(0) as u32,
    };
    let focused = map.get("focused").and_then(Value::as_bool).unwrap_or(false);
    let urgent = map.get("urgent").and_then(Value::as_bool).unwrap_or(false);
    let visible = map.get("visible").and_then(Value::as_bool).unwrap_or(true);
    let id = map
        .get("id")
        .and_then(Value::as_i64)
        .map(|n| n.to_string())
        .unwrap_or_default();
    Some(WindowInfo {
        id,
        rect,
        focused,
        urgent,
        minimized: !visible,
    })
}

pub fn parse_proc_state_alive(stat: &str) -> bool {
    let Some((_, rest)) = stat.rsplit_once(") ") else {
        return false;
    };
    let Some(state) = rest.split_whitespace().next() else {
        return false;
    };
    !matches!(state, "Z" | "X" | "x")
}

pub fn parse_proc_sid(stat: &str) -> Option<u32> {
    let (_, rest) = stat.rsplit_once(") ")?;
    let mut parts = rest.split_whitespace();
    let _state = parts.next()?;
    let _ppid = parts.next()?;
    let _pgrp = parts.next()?;
    parts.next()?.parse::<u32>().ok()
}

pub fn process_alive(pid: u32) -> bool {
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    parse_proc_state_alive(&stat)
}

pub fn find_leftover_pids(app_sid: u32, targets: &[PathBuf]) -> Vec<(u32, String)> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return found;
    };
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        if !parse_proc_state_alive(&stat) {
            continue;
        }
        if let Ok(exe) = fs::read_link(entry.path().join("exe"))
            && targets.iter().any(|t| t == &exe)
        {
            found.push((pid, exe.display().to_string()));
            continue;
        }
        if pid != app_sid && parse_proc_sid(&stat) == Some(app_sid) {
            found.push((pid, format!("session-child-{app_sid}")));
        }
    }
    found
}

pub fn terminate_pid(pid: u32) {
    if !process_alive(pid) {
        return;
    }
    // Cleanup runs after an already reported failure, so signal errors are not secondary failures.
    let _ = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if wait_pid_dead(pid, TERM_WAIT) {
        return;
    }
    // Escalate to SIGKILL during failure cleanup; any failure is already reported.
    let _ = Command::new("kill")
        .args(["-KILL", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = wait_pid_dead(pid, KILL_WAIT);
}

pub fn wait_child_bounded(
    child: &mut Child,
    timeout: Duration,
) -> Option<std::process::ExitStatus> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            return Some(status);
        }
        thread::sleep(PROC_POLL);
    }
    child.try_wait().ok().flatten()
}

pub fn kill_and_reap_bounded(child: &mut Child) {
    // Cleanup runs only after a primary failure is already recorded.
    let _ = child.kill();
    let _ = wait_child_bounded(child, CLEANUP_CHILD_WAIT);
}

pub fn cleanup_failed_start(child: &mut Child, targets: &[PathBuf]) {
    let pid = child.id();
    kill_and_reap_bounded(child);
    for (left_pid, _) in find_leftover_pids(pid, targets) {
        terminate_pid(left_pid);
    }
}

/// End a second-start process and only its own session children, never the first app session.
pub fn cleanup_session_only(child: &mut Child) {
    let pid = child.id();
    kill_and_reap_bounded(child);
    terminate_session_children(pid);
}

pub fn terminate_session_children(app_sid: u32) {
    for (left_pid, _) in find_leftover_pids(app_sid, &[]) {
        terminate_pid(left_pid);
    }
}

fn wait_pid_dead(pid: u32, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !process_alive(pid) {
            return true;
        }
        thread::sleep(PROC_POLL);
    }
    !process_alive(pid)
}
