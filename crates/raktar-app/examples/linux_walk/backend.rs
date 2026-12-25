//! X11 (openbox) and Wayland (sway) display backend commands for linux_walk.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::texts::{APP_DISPLAY_NAME, APP_ID};
use serde_json::Value;

use crate::image::WindowRect;
use crate::load_png;
use crate::picture_checks::find_non_black_window_rect;

const POLL_MS: u64 = 200;
const WTYPE_SETTLE_MS: &str = "180";
const WTYPE_POST_MS: &str = "80";
const WLRCTL_RESET_DELTA: &str = "-5000";
const SETSID_ABS_PATH: &str = "/usr/bin/setsid";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendKind {
    X11,
    Wayland,
}

impl BackendKind {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "x11" => Ok(Self::X11),
            "wayland" => Ok(Self::Wayland),
            other => Err(format!("invalid backend '{other}'")),
        }
    }

    pub const fn tag(self) -> &'static str {
        match self {
            Self::X11 => "x11",
            Self::Wayland => "wayland",
        }
    }
}

#[derive(Clone, Debug)]
pub struct BackendConfig {
    pub kind: BackendKind,
    pub display: Option<String>,
    pub wayland_display: Option<String>,
    pub sway_sock: Option<String>,
    pub runtime_dir: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: String,
    pub rect: WindowRect,
    pub focused: bool,
    pub urgent: bool,
    pub minimized: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Return,
    Tab,
    ShiftTab,
    Escape,
    Home,
    BackSpace,
    CtrlA,
    CtrlC,
    CtrlV,
    AltF4,
}

pub struct DisplayBackend {
    cfg: BackendConfig,
}

impl DisplayBackend {
    pub fn new(cfg: BackendConfig) -> Self {
        Self { cfg }
    }

    pub fn kind(&self) -> BackendKind {
        self.cfg.kind
    }

    /// True when find_window returns physical screenshot coordinates (X11 or labwc grim scan).
    pub fn uses_physical_rect(&self) -> bool {
        self.cfg.kind == BackendKind::X11 || self.cfg.sway_sock.is_none()
    }

    pub fn spawn_app(
        &self,
        app_bin: &Path,
        data_home: &Path,
        stdout_log: &Path,
        stderr_log: &Path,
        path_override: Option<&str>,
    ) -> Result<Child, String> {
        let out = fs::File::create(stdout_log).map_err(|e| format!("create stdout log: {e}"))?;
        let err = fs::File::create(stderr_log).map_err(|e| format!("create stderr log: {e}"))?;
        let setsid_bin = if Path::new(SETSID_ABS_PATH).is_file() {
            SETSID_ABS_PATH
        } else {
            "setsid"
        };
        let mut cmd = Command::new(setsid_bin);
        cmd.arg(app_bin)
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env("XDG_DATA_HOME", data_home)
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err));
        if let Some(path_val) = path_override {
            cmd.env("PATH", path_val);
        }
        self.apply_session_env(&mut cmd)?;
        cmd.spawn().map_err(|e| format!("spawn app: {e}"))
    }

    fn apply_session_env(&self, cmd: &mut Command) -> Result<(), String> {
        match self.cfg.kind {
            BackendKind::X11 => {
                let display = self
                    .cfg
                    .display
                    .as_deref()
                    .ok_or_else(|| "missing --display for x11".to_string())?;
                cmd.env_remove("WAYLAND_DISPLAY")
                    .env("DISPLAY", display)
                    .env("XDG_SESSION_TYPE", "x11");
            }
            BackendKind::Wayland => {
                let wl = self
                    .cfg
                    .wayland_display
                    .as_deref()
                    .ok_or_else(|| "missing --wayland-display for wayland".to_string())?;
                let rt = self
                    .cfg
                    .runtime_dir
                    .as_deref()
                    .ok_or_else(|| "missing --runtime-dir for wayland".to_string())?;
                cmd.env_remove("DISPLAY")
                    .env_remove("WLR_BACKENDS")
                    .env_remove("WLR_LIBINPUT_NO_DEVICES")
                    .env_remove("WLR_RENDERER")
                    .env("WAYLAND_DISPLAY", wl)
                    .env("XDG_RUNTIME_DIR", rt)
                    .env("XDG_SESSION_TYPE", "wayland");
            }
        }
        Ok(())
    }

    fn tool_cmd(&self, program: &str) -> Command {
        let mut cmd = Command::new(program);
        cmd.stdin(Stdio::null());
        match self.cfg.kind {
            BackendKind::X11 => {
                if let Some(d) = &self.cfg.display {
                    cmd.env("DISPLAY", d);
                }
            }
            BackendKind::Wayland => {
                cmd.env_remove("DISPLAY");
                if let Some(wl) = &self.cfg.wayland_display {
                    cmd.env("WAYLAND_DISPLAY", wl);
                }
                if let Some(rt) = &self.cfg.runtime_dir {
                    cmd.env("XDG_RUNTIME_DIR", rt);
                }
                if let Some(sock) = &self.cfg.sway_sock {
                    cmd.env("SWAYSOCK", sock);
                }
            }
        }
        cmd
    }

    pub fn wait_for_window(&self, pid: u32, timeout: Duration) -> Result<WindowInfo, String> {
        let deadline = Instant::now() + timeout;
        let mut last = "no matching window".to_string();
        while Instant::now() < deadline {
            if !process_alive(pid) {
                return Err(format!("app pid {pid} exited before window appeared"));
            }
            match self.find_window(pid) {
                Ok(Some(info)) => return Ok(info),
                Ok(None) => {}
                Err(msg) => last = msg,
            }
            thread::sleep(Duration::from_millis(POLL_MS));
        }
        Err(format!("window wait timed out after {:?}: {last}", timeout))
    }

    pub fn find_window(&self, pid: u32) -> Result<Option<WindowInfo>, String> {
        match self.cfg.kind {
            BackendKind::X11 => self.find_x11_window(pid),
            BackendKind::Wayland => self.find_wayland_window(pid),
        }
    }

    fn find_x11_window(&self, pid: u32) -> Result<Option<WindowInfo>, String> {
        let out = self
            .tool_cmd("xdotool")
            .args(["search", "--pid", &pid.to_string()])
            .output()
            .map_err(|e| format!("xdotool search: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let Ok(dec) = line.trim().parse::<u64>() else {
                continue;
            };
            let hex = format!("0x{dec:x}");
            if !self.x11_window_matches(&hex, pid) {
                continue;
            }
            if let Ok(rect) = self.x11_geometry(&hex) {
                let (focused, minimized) = self.x11_focus_state(&hex);
                return Ok(Some(WindowInfo {
                    id: hex,
                    rect,
                    focused,
                    urgent: false,
                    minimized,
                }));
            }
        }
        Ok(None)
    }

    fn x11_window_matches(&self, wid: &str, pid: u32) -> bool {
        let pid_prop = self.x11_prop(wid, "_NET_WM_PID");
        let pid_ok = pid_prop.contains(&format!("= {pid}"));
        let class_prop = self.x11_prop(wid, "WM_CLASS");
        let class_ok = class_prop.contains(&format!("\"{APP_ID}\""));
        let name_prop = self.x11_prop(wid, "_NET_WM_NAME");
        let title_ok = name_prop.contains(APP_DISPLAY_NAME)
            || self.x11_prop(wid, "WM_NAME").contains(APP_DISPLAY_NAME)
            || !name_prop.is_empty();
        pid_ok && class_ok && title_ok
    }

    fn x11_prop(&self, wid: &str, prop: &str) -> String {
        self.tool_cmd("xprop")
            .args(["-id", wid, prop])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    }

    fn x11_geometry(&self, wid: &str) -> Result<WindowRect, String> {
        let out = self
            .tool_cmd("xwininfo")
            .args(["-id", wid])
            .output()
            .map_err(|e| format!("xwininfo: {e}"))?;
        parse_xwininfo(&String::from_utf8_lossy(&out.stdout))
    }

    fn x11_focus_state(&self, wid: &str) -> (bool, bool) {
        let root_active = self
            .tool_cmd("xprop")
            .args(["-root", "_NET_ACTIVE_WINDOW"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let focused = root_active
            .to_ascii_lowercase()
            .contains(&wid.to_ascii_lowercase());
        let state = self.x11_prop(wid, "_NET_WM_STATE");
        let minimized = state.contains("_NET_WM_STATE_HIDDEN");
        (focused, minimized)
    }

    fn find_wayland_window(&self, pid: u32) -> Result<Option<WindowInfo>, String> {
        if self.cfg.sway_sock.is_some() {
            let out = self
                .tool_cmd("swaymsg")
                .args(["-t", "get_tree"])
                .output()
                .map_err(|e| format!("swaymsg get_tree: {e}"))?;
            let val: Value =
                serde_json::from_slice(&out.stdout).map_err(|e| format!("parse sway tree: {e}"))?;
            return Ok(find_sway_node(&val, pid, APP_ID));
        }
        self.find_labwc_window()
    }

    fn find_labwc_window(&self) -> Result<Option<WindowInfo>, String> {
        let app_filter = format!("app_id:{APP_ID}");
        let exists = self
            .tool_cmd("wlrctl")
            .args(["toplevel", "find", &app_filter])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !exists {
            return Ok(None);
        }
        let focused = self
            .tool_cmd("wlrctl")
            .args(["toplevel", "find", &app_filter, "state:focused"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        let minimized = self
            .tool_cmd("wlrctl")
            .args(["toplevel", "find", &app_filter, "state:minimized"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        let probe_png = self
            .cfg
            .runtime_dir
            .as_deref()
            .unwrap_or_else(|| Path::new("/tmp"))
            .join("probe-window.png");
        let rect = if !minimized
            && self.screenshot(&probe_png).is_ok()
            && let Ok(img) = load_png(&probe_png)
            && let Ok(found) = find_non_black_window_rect(&img)
        {
            found
        } else {
            WindowRect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            }
        };
        if !minimized && rect.width == 0 {
            return Ok(None);
        }
        Ok(Some(WindowInfo {
            id: APP_ID.to_string(),
            rect,
            focused,
            urgent: false,
            minimized,
        }))
    }

    pub fn screenshot(&self, path: &Path) -> Result<(), String> {
        let status = match self.cfg.kind {
            BackendKind::X11 => self
                .tool_cmd("scrot")
                .arg("-o")
                .arg(path)
                .status()
                .map_err(|e| format!("scrot: {e}"))?,
            BackendKind::Wayland => self
                .tool_cmd("grim")
                .arg(path)
                .status()
                .map_err(|e| format!("grim: {e}"))?,
        };
        if !status.success() {
            return Err(format!("screenshot command exited with {status}"));
        }
        Ok(())
    }

    pub fn focus_window(&self, win: &WindowInfo, pid: u32) -> Result<(), String> {
        match self.cfg.kind {
            BackendKind::X11 => {
                let _ = self
                    .tool_cmd("xdotool")
                    .args(["windowactivate", "--sync", &win.id])
                    .status();
            }
            BackendKind::Wayland => {
                if self.cfg.sway_sock.is_some() {
                    let _ = self
                        .tool_cmd("swaymsg")
                        .arg(format!("[pid={pid}] focus"))
                        .status();
                } else {
                    let _ = self
                        .tool_cmd("wlrctl")
                        .args(["toplevel", "focus", &format!("app_id:{APP_ID}")])
                        .status();
                }
            }
        }
        Ok(())
    }

    pub fn minimize_window(&self, win: &WindowInfo, pid: u32) -> Result<(), String> {
        match self.cfg.kind {
            BackendKind::X11 => {
                let status = self
                    .tool_cmd("xdotool")
                    .args(["windowminimize", "--sync", &win.id])
                    .status()
                    .map_err(|e| format!("xdotool windowminimize: {e}"))?;
                if !status.success() {
                    return Err(format!("xdotool windowminimize failed: {status}"));
                }
            }
            BackendKind::Wayland => {
                if self.cfg.sway_sock.is_some() {
                    let status = self
                        .tool_cmd("swaymsg")
                        .arg(format!("[pid={pid}] move scratchpad"))
                        .status()
                        .map_err(|e| format!("swaymsg scratchpad: {e}"))?;
                    if !status.success() {
                        return Err(format!("swaymsg scratchpad failed: {status}"));
                    }
                } else {
                    let status = self
                        .tool_cmd("wlrctl")
                        .args(["toplevel", "minimize", &format!("app_id:{APP_ID}")])
                        .status()
                        .map_err(|e| format!("wlrctl minimize: {e}"))?;
                    if !status.success() {
                        return Err(format!("wlrctl minimize failed: {status}"));
                    }
                }
            }
        }
        Ok(())
    }

    pub fn click(&self, win: &WindowInfo, pid: u32, x: u32, y: u32) -> Result<(), String> {
        self.focus_window(win, pid)?;
        match self.cfg.kind {
            BackendKind::X11 => {
                let status = self
                    .tool_cmd("xdotool")
                    .args([
                        "mousemove",
                        "--sync",
                        &x.to_string(),
                        &y.to_string(),
                        "click",
                        "1",
                    ])
                    .status()
                    .map_err(|e| format!("xdotool click: {e}"))?;
                if !status.success() {
                    return Err(format!("xdotool click failed: {status}"));
                }
            }
            BackendKind::Wayland => {
                let _ = self
                    .tool_cmd("wlrctl")
                    .args(["pointer", "move", WLRCTL_RESET_DELTA, WLRCTL_RESET_DELTA])
                    .status();
                let mv = self
                    .tool_cmd("wlrctl")
                    .args(["pointer", "move", &x.to_string(), &y.to_string()])
                    .status()
                    .map_err(|e| format!("wlrctl move: {e}"))?;
                if !mv.success() {
                    return Err(format!("wlrctl move failed: {mv}"));
                }
                let cl = self
                    .tool_cmd("wlrctl")
                    .args(["pointer", "click"])
                    .status()
                    .map_err(|e| format!("wlrctl click: {e}"))?;
                if !cl.success() {
                    return Err(format!("wlrctl click failed: {cl}"));
                }
            }
        }
        Ok(())
    }

    pub fn send_key(&self, win: &WindowInfo, pid: u32, key: Key) -> Result<(), String> {
        self.focus_window(win, pid)?;
        match self.cfg.kind {
            BackendKind::X11 => self.send_x11_key(key),
            BackendKind::Wayland => self.send_wayland_key(key),
        }
    }

    fn send_x11_key(&self, key: Key) -> Result<(), String> {
        let spec = match key {
            Key::Return => "Return",
            Key::Tab => "Tab",
            Key::ShiftTab => "Shift+Tab",
            Key::Escape => "Escape",
            Key::Home => "Home",
            Key::BackSpace => "BackSpace",
            Key::CtrlA => "ctrl+a",
            Key::CtrlC => "ctrl+c",
            Key::CtrlV => "ctrl+v",
            Key::AltF4 => "Alt+F4",
        };
        let status = self
            .tool_cmd("xdotool")
            .args(["key", "--clearmodifiers", spec])
            .status()
            .map_err(|e| format!("xdotool key {spec}: {e}"))?;
        if !status.success() {
            return Err(format!("xdotool key {spec} failed: {status}"));
        }
        Ok(())
    }

    fn send_wayland_key(&self, key: Key) -> Result<(), String> {
        let mut cmd = self.tool_cmd("wtype");
        cmd.args(["-s", WTYPE_SETTLE_MS]);
        match key {
            Key::Return => {
                cmd.args(["-k", "Return"]);
            }
            Key::Tab => {
                cmd.args(["-k", "Tab"]);
            }
            Key::ShiftTab => {
                cmd.args(["-M", "shift", "-k", "Tab", "-m", "shift"]);
            }
            Key::Escape => {
                cmd.args(["-k", "Escape"]);
            }
            Key::Home => {
                cmd.args(["-k", "Home"]);
            }
            Key::BackSpace => {
                cmd.args(["-k", "BackSpace"]);
            }
            Key::CtrlA => {
                cmd.args(["-M", "ctrl", "-k", "a", "-m", "ctrl"]);
            }
            Key::CtrlC => {
                cmd.args(["-M", "ctrl", "-k", "c", "-m", "ctrl"]);
            }
            Key::CtrlV => {
                cmd.args(["-M", "ctrl", "-k", "v", "-m", "ctrl"]);
            }
            Key::AltF4 => {
                cmd.args(["-M", "alt", "-k", "F4", "-m", "alt"]);
            }
        }
        cmd.args(["-s", WTYPE_POST_MS]);
        let status = cmd.status().map_err(|e| format!("wtype key: {e}"))?;
        if !status.success() {
            return Err(format!("wtype key failed: {status}"));
        }
        Ok(())
    }

    pub fn type_text(&self, win: &WindowInfo, pid: u32, text: &str) -> Result<(), String> {
        self.focus_window(win, pid)?;
        match self.cfg.kind {
            BackendKind::X11 => {
                let status = self
                    .tool_cmd("xdotool")
                    .args(["type", "--clearmodifiers", "--delay", "12", "--", text])
                    .status()
                    .map_err(|e| format!("xdotool type: {e}"))?;
                if !status.success() {
                    return Err(format!("xdotool type failed: {status}"));
                }
            }
            BackendKind::Wayland => {
                let status = self
                    .tool_cmd("wtype")
                    .args(["-s", WTYPE_SETTLE_MS, "-d", "12", "--", text])
                    .status()
                    .map_err(|e| format!("wtype text: {e}"))?;
                if !status.success() {
                    return Err(format!("wtype text failed: {status}"));
                }
            }
        }
        Ok(())
    }

    pub fn read_clipboard(&self) -> Result<String, String> {
        let out = match self.cfg.kind {
            BackendKind::X11 => self
                .tool_cmd("xclip")
                .args(["-selection", "clipboard", "-out"])
                .output()
                .map_err(|e| format!("xclip out: {e}"))?,
            BackendKind::Wayland => self
                .tool_cmd("wl-paste")
                .arg("-n")
                .output()
                .map_err(|e| format!("wl-paste: {e}"))?,
        };
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!(
                "clipboard read failed ({}): {}",
                out.status,
                err.trim()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub fn write_clipboard(&self, text: &str) -> Result<(), String> {
        match self.cfg.kind {
            BackendKind::X11 => {
                let mut child = self
                    .tool_cmd("xclip")
                    .args(["-selection", "clipboard", "-in"])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|e| format!("xclip in: {e}"))?;
                if let Some(mut stdin) = child.stdin.take() {
                    stdin
                        .write_all(text.as_bytes())
                        .map_err(|e| format!("xclip stdin: {e}"))?;
                }
                let status = child.wait().map_err(|e| format!("xclip wait: {e}"))?;
                if !status.success() {
                    return Err(format!("xclip in exited with {status}"));
                }
            }
            BackendKind::Wayland => {
                let status = self
                    .tool_cmd("wl-copy")
                    .args(["--", text])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map_err(|e| format!("wl-copy: {e}"))?;
                if !status.success() {
                    return Err(format!("wl-copy exited with {status}"));
                }
            }
        }
        Ok(())
    }

    pub fn close_window(&self, win: &WindowInfo, pid: u32) -> Result<(), String> {
        match self.cfg.kind {
            BackendKind::X11 => {
                let status = self
                    .tool_cmd("xdotool")
                    .args(["windowclose", &win.id])
                    .status()
                    .map_err(|e| format!("xdotool windowclose: {e}"))?;
                if !status.success() {
                    return Err(format!("xdotool windowclose failed: {status}"));
                }
                Ok(())
            }
            BackendKind::Wayland => {
                if self.cfg.sway_sock.is_some() {
                    let _ = self
                        .tool_cmd("swaymsg")
                        .arg(format!("[pid={pid}] kill"))
                        .status();
                } else {
                    let _ = self
                        .tool_cmd("wlrctl")
                        .args(["toplevel", "close", &format!("app_id:{APP_ID}")])
                        .status();
                }
                Ok(())
            }
        }
    }
}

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

pub fn find_sway_node(val: &Value, pid: u32, app_id: &str) -> Option<WindowInfo> {
    if let Value::Object(map) = val {
        let node_pid = map.get("pid").and_then(Value::as_u64);
        let node_app = map
            .get("app_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let node_type = map.get("type").and_then(Value::as_str).unwrap_or_default();
        if node_pid == Some(u64::from(pid))
            && node_app == app_id
            && (node_type == "con" || node_type == "floating_con")
            && let Some(rect_obj) = map.get("rect").and_then(Value::as_object)
        {
            let rect = WindowRect {
                x: rect_obj.get("x").and_then(Value::as_i64).unwrap_or(0) as i32,
                y: rect_obj.get("y").and_then(Value::as_i64).unwrap_or(0) as i32,
                width: rect_obj.get("width").and_then(Value::as_u64).unwrap_or(0) as u32,
                height: rect_obj.get("height").and_then(Value::as_u64).unwrap_or(0) as u32,
            };
            let focused = map.get("focused").and_then(Value::as_bool).unwrap_or(false);
            let urgent = map.get("urgent").and_then(Value::as_bool).unwrap_or(false);
            let visible = map.get("visible").and_then(Value::as_bool).unwrap_or(true);
            return Some(WindowInfo {
                id: map
                    .get("id")
                    .and_then(Value::as_i64)
                    .map(|n| n.to_string())
                    .unwrap_or_default(),
                rect,
                focused,
                urgent,
                minimized: !visible,
            });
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
    }
    None
}

pub fn process_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

pub fn find_leftover_pids(app_sid: u32, targets: &[PathBuf]) -> Vec<(u32, String)> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return found;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Ok(pid) = name.to_string_lossy().parse::<u32>() else {
            continue;
        };
        let exe_path = entry.path().join("exe");
        let resolved = fs::read_link(&exe_path).ok();
        if let Some(ref exe) = resolved
            && targets.iter().any(|t| t == exe)
        {
            found.push((pid, exe.display().to_string()));
            continue;
        }
        if pid != app_sid
            && let Ok(stat) = fs::read_to_string(entry.path().join("stat"))
            && parse_proc_sid(&stat) == Some(app_sid)
        {
            found.push((pid, format!("session-child-{app_sid}")));
        }
    }
    found
}

pub fn parse_proc_sid(stat: &str) -> Option<u32> {
    let (_, rest) = stat.rsplit_once(") ")?;
    let mut parts = rest.split_whitespace();
    let _state = parts.next()?;
    let _ppid = parts.next()?;
    let _pgrp = parts.next()?;
    parts.next()?.parse::<u32>().ok()
}
