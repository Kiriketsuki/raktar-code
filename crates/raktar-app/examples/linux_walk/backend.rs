//! X11 (openbox) and Wayland (labwc/sway) display backend commands for linux_walk.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::texts::APP_ID;
use serde_json::Value;

use crate::backend_proc::{
    find_sway_node, kill_and_reap_bounded, parse_x11_active_window_id, parse_x11_pid,
    parse_xwininfo, process_alive, wait_child_bounded, x11_active_window_matches,
    x11_has_real_name,
};
use crate::image::WindowRect;
use crate::load_png;
use crate::picture_checks::find_non_black_window_rect;

const POLL_MS: u64 = 200;
const CLIP_CMD_TIMEOUT: Duration = Duration::from_secs(5);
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

    pub fn wayland_display(&self) -> Option<&str> {
        self.cfg.wayland_display.as_deref()
    }

    pub fn runtime_dir(&self) -> Option<&Path> {
        self.cfg.runtime_dir.as_deref()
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
            .env_remove("XDG_ACTIVATION_TOKEN")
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

    fn run_status(&self, program: &str, args: &[&str], label: &str) -> Result<(), String> {
        let status = self
            .tool_cmd(program)
            .args(args)
            .status()
            .map_err(|e| format!("{label}: {e}"))?;
        if !status.success() {
            return Err(format!("{label} failed: {status}"));
        }
        Ok(())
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
        Err(format!("window wait timed out after {timeout:?}: {last}"))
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
        let pid_ok = parse_x11_pid(&pid_prop) == Some(pid);
        let class_prop = self.x11_prop(wid, "WM_CLASS");
        let class_ok = class_prop.contains(&format!("\"{APP_ID}\""));
        let name_prop = self.x11_prop(wid, "_NET_WM_NAME");
        let wm_name_prop = self.x11_prop(wid, "WM_NAME");
        let title_ok = x11_has_real_name(&name_prop, &wm_name_prop);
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
        let focused = x11_active_window_matches(&root_active, wid);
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
        let filter = format!("app_id:{APP_ID}");
        if !self.wlrctl_find(&[&filter]) {
            return Ok(None);
        }
        let focused = self.wlrctl_find(&[&filter, "state:focused"]);
        let minimized = self.wlrctl_find(&[&filter, "state:minimized"]);
        let rect = if minimized {
            WindowRect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            }
        } else {
            let Some(found) = self.probe_labwc_rect() else {
                return Ok(None);
            };
            found
        };
        Ok(Some(WindowInfo {
            id: APP_ID.to_string(),
            rect,
            focused,
            urgent: false,
            minimized,
        }))
    }

    fn wlrctl_find(&self, extra: &[&str]) -> bool {
        self.tool_cmd("wlrctl")
            .args(["toplevel", "find"])
            .args(extra)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    fn probe_labwc_rect(&self) -> Option<WindowRect> {
        let probe_png = self
            .cfg
            .runtime_dir
            .as_deref()
            .unwrap_or_else(|| Path::new("/tmp"))
            .join("probe-window.png");
        self.screenshot(&probe_png).ok()?;
        let img = load_png(&probe_png).ok()?;
        find_non_black_window_rect(&img).ok()
    }

    pub fn screenshot(&self, path: &Path) -> Result<(), String> {
        let path_str = path.to_string_lossy();
        match self.cfg.kind {
            BackendKind::X11 => self.run_status("scrot", &["-o", &path_str], "scrot"),
            BackendKind::Wayland => self.run_status("grim", &[&path_str], "grim"),
        }
    }

    pub fn focus_window(&self, win: &WindowInfo, pid: u32) -> Result<(), String> {
        match self.cfg.kind {
            BackendKind::X11 => self.run_status(
                "xdotool",
                &["windowactivate", "--sync", &win.id],
                "x11 focus",
            ),
            BackendKind::Wayland => {
                if self.cfg.sway_sock.is_some() {
                    let rule = format!("[pid={pid}] focus");
                    self.run_status("swaymsg", &[&rule], "sway focus")
                } else {
                    let filter = format!("app_id:{APP_ID}");
                    self.run_status("wlrctl", &["toplevel", "focus", &filter], "labwc focus")
                }
            }
        }
    }

    pub fn minimize_window(&self, win: &WindowInfo, pid: u32) -> Result<(), String> {
        match self.cfg.kind {
            BackendKind::X11 => self.run_status(
                "xdotool",
                &["windowminimize", "--sync", &win.id],
                "xdotool windowminimize",
            ),
            BackendKind::Wayland => {
                if self.cfg.sway_sock.is_some() {
                    let rule = format!("[pid={pid}] move scratchpad");
                    self.run_status("swaymsg", &[&rule], "swaymsg scratchpad")
                } else {
                    let filter = format!("app_id:{APP_ID}");
                    self.run_status(
                        "wlrctl",
                        &["toplevel", "minimize", &filter],
                        "wlrctl minimize",
                    )
                }
            }
        }
    }

    pub fn move_pointer(&self, win: &WindowInfo, pid: u32, x: u32, y: u32) -> Result<(), String> {
        self.focus_window(win, pid)?;
        let xs = x.to_string();
        let ys = y.to_string();
        match self.cfg.kind {
            BackendKind::X11 => self.run_status(
                "xdotool",
                &["mousemove", "--sync", &xs, &ys],
                "xdotool move",
            ),
            BackendKind::Wayland => {
                self.run_status(
                    "wlrctl",
                    &["pointer", "move", WLRCTL_RESET_DELTA, WLRCTL_RESET_DELTA],
                    "wlrctl pointer reset",
                )?;
                self.run_status("wlrctl", &["pointer", "move", &xs, &ys], "wlrctl move")
            }
        }
    }

    pub fn click_current(&self, win: &WindowInfo, pid: u32) -> Result<(), String> {
        self.focus_window(win, pid)?;
        match self.cfg.kind {
            BackendKind::X11 => self.run_status("xdotool", &["click", "1"], "xdotool click"),
            BackendKind::Wayland => {
                self.run_status("wlrctl", &["pointer", "click"], "wlrctl click")
            }
        }
    }

    pub fn click(&self, win: &WindowInfo, pid: u32, x: u32, y: u32) -> Result<(), String> {
        self.focus_window(win, pid)?;
        let xs = x.to_string();
        let ys = y.to_string();
        match self.cfg.kind {
            BackendKind::X11 => self.run_status(
                "xdotool",
                &["mousemove", "--sync", &xs, &ys, "click", "1"],
                "xdotool click",
            ),
            BackendKind::Wayland => {
                self.move_pointer(win, pid, x, y)?;
                self.click_current(win, pid)
            }
        }
    }

    pub fn send_key(&self, win: &WindowInfo, pid: u32, key: Key) -> Result<(), String> {
        self.focus_window(win, pid)?;
        match self.cfg.kind {
            BackendKind::X11 => self.send_x11_key(key),
            BackendKind::Wayland => self.send_wayland_key(key),
        }
    }

    /// Send a Wayland key sequence via wtype without calling compositor focus first.
    pub fn send_wayland_key_raw(&self, args: &[&str]) -> Result<(), String> {
        self.run_status("wtype", args, "wtype raw")
    }

    /// Run a command through swaymsg exec so sway attaches a real activation token.
    pub fn run_swaymsg_exec(&self, command: &str) -> Result<(), String> {
        self.run_status("swaymsg", &["--", "exec", command], "swaymsg exec")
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
        self.run_status("xdotool", &["key", "--clearmodifiers", spec], "xdotool key")
    }

    fn send_wayland_key(&self, key: Key) -> Result<(), String> {
        let mut args = vec!["-s", WTYPE_SETTLE_MS];
        match key {
            Key::Return => args.extend(["-k", "Return"]),
            Key::Tab => args.extend(["-k", "Tab"]),
            Key::ShiftTab => args.extend(["-M", "shift", "-k", "Tab", "-m", "shift"]),
            Key::Escape => args.extend(["-k", "Escape"]),
            Key::Home => args.extend(["-k", "Home"]),
            Key::BackSpace => args.extend(["-k", "BackSpace"]),
            Key::CtrlA => args.extend(["-M", "ctrl", "-k", "a", "-m", "ctrl"]),
            Key::CtrlC => args.extend(["-M", "ctrl", "-k", "c", "-m", "ctrl"]),
            Key::CtrlV => args.extend(["-M", "ctrl", "-k", "v", "-m", "ctrl"]),
            Key::AltF4 => args.extend(["-M", "alt", "-k", "F4", "-m", "alt"]),
        }
        args.extend(["-s", WTYPE_POST_MS]);
        self.run_status("wtype", &args, "wtype key")
    }

    pub fn type_text(&self, win: &WindowInfo, pid: u32, text: &str) -> Result<(), String> {
        self.focus_window(win, pid)?;
        match self.cfg.kind {
            BackendKind::X11 => self.run_status(
                "xdotool",
                &["type", "--clearmodifiers", "--delay", "12", "--", text],
                "xdotool type",
            ),
            BackendKind::Wayland => self.run_status(
                "wtype",
                &["-s", WTYPE_SETTLE_MS, "-d", "12", "--", text],
                "wtype text",
            ),
        }
    }

    pub fn read_clipboard(&self) -> Result<String, String> {
        let out = match self.cfg.kind {
            BackendKind::X11 => self.run_output_bounded(
                "xclip",
                &["-selection", "clipboard", "-out"],
                "xclip out",
                CLIP_CMD_TIMEOUT,
            )?,
            BackendKind::Wayland => {
                self.run_output_bounded("wl-paste", &["-n"], "wl-paste", CLIP_CMD_TIMEOUT)?
            }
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

    fn run_output_bounded(
        &self,
        program: &str,
        args: &[&str],
        label: &str,
        timeout: Duration,
    ) -> Result<Output, String> {
        let mut child = self
            .tool_cmd(program)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{label}: {e}"))?;
        let out_handle = spawn_pipe_reader(child.stdout.take());
        let err_handle = spawn_pipe_reader(child.stderr.take());
        let Some(status) = wait_child_bounded(&mut child, timeout) else {
            kill_and_reap_bounded(&mut child);
            return Err(format!("{label} timed out after {timeout:?}"));
        };
        let stdout = out_handle.and_then(|h| h.join().ok()).unwrap_or_default();
        let stderr = err_handle.and_then(|h| h.join().ok()).unwrap_or_default();
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    }

    pub fn write_clipboard(&self, text: &str) -> Result<(), String> {
        match self.cfg.kind {
            BackendKind::X11 => self.write_x11_clipboard(text),
            BackendKind::Wayland => self.write_wayland_clipboard(text),
        }
    }

    fn write_x11_clipboard(&self, text: &str) -> Result<(), String> {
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
        let Some(status) = wait_child_bounded(&mut child, CLIP_CMD_TIMEOUT) else {
            kill_and_reap_bounded(&mut child);
            return Err(format!("xclip in timed out after {CLIP_CMD_TIMEOUT:?}"));
        };
        if !status.success() {
            return Err(format!("xclip in exited with {status}"));
        }
        Ok(())
    }

    fn write_wayland_clipboard(&self, text: &str) -> Result<(), String> {
        let mut child = self
            .tool_cmd("wl-copy")
            .args(["--", text])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("wl-copy: {e}"))?;
        let Some(status) = wait_child_bounded(&mut child, CLIP_CMD_TIMEOUT) else {
            kill_and_reap_bounded(&mut child);
            return Err(format!("wl-copy timed out after {CLIP_CMD_TIMEOUT:?}"));
        };
        if !status.success() {
            return Err(format!("wl-copy exited with {status}"));
        }
        Ok(())
    }

    pub fn close_window(&self, win: &WindowInfo, pid: u32) -> Result<(), String> {
        match self.cfg.kind {
            BackendKind::X11 => self.send_key(win, pid, Key::AltF4),
            BackendKind::Wayland => self.close_wayland_window(pid),
        }
    }

    /// Close a window via WM_DELETE_WINDOW (`wmctrl -i -c` on X11) without sending Alt+F4.
    pub fn request_close_window(&self, win: &WindowInfo, pid: u32) -> Result<(), String> {
        match self.cfg.kind {
            BackendKind::X11 => {
                self.run_checked_output("wmctrl", &["-i", "-c", &win.id], "wmctrl close")
            }
            BackendKind::Wayland => self.close_wayland_window(pid),
        }
    }

    fn run_checked_output(&self, program: &str, args: &[&str], label: &str) -> Result<(), String> {
        let out = self
            .tool_cmd(program)
            .args(args)
            .output()
            .map_err(|e| format!("{label}: {e}"))?;
        if out.status.success() {
            return Ok(());
        }
        let err_text = String::from_utf8_lossy(&out.stderr);
        let out_text = String::from_utf8_lossy(&out.stdout);
        let detail = if !err_text.trim().is_empty() {
            err_text.trim()
        } else {
            out_text.trim()
        };
        if detail.is_empty() {
            Err(format!("{label} failed: {}", out.status))
        } else {
            Err(format!("{label} failed ({}): {detail}", out.status))
        }
    }

    fn close_wayland_window(&self, pid: u32) -> Result<(), String> {
        if self.cfg.sway_sock.is_some() {
            let rule = format!("[pid={pid}] kill");
            self.run_status("swaymsg", &[&rule], "swaymsg kill")
        } else {
            let filter = format!("app_id:{APP_ID}");
            self.run_status("wlrctl", &["toplevel", "close", &filter], "wlrctl close")
        }
    }

    pub fn active_window_id(&self) -> String {
        match self.cfg.kind {
            BackendKind::X11 => {
                let root_active = self
                    .tool_cmd("xprop")
                    .args(["-root", "_NET_ACTIVE_WINDOW"])
                    .output()
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                    .unwrap_or_default();
                parse_x11_active_window_id(&root_active)
            }
            BackendKind::Wayland => {
                let filter = format!("app_id:{APP_ID}");
                if self.wlrctl_find(&[&filter, "state:focused"]) {
                    format!("{APP_ID}(focused)")
                } else {
                    "unfocused".to_string()
                }
            }
        }
    }
}

fn spawn_pipe_reader<R: Read + Send + 'static>(
    stream: Option<R>,
) -> Option<thread::JoinHandle<Vec<u8>>> {
    let mut reader = stream?;
    Some(thread::spawn(move || {
        let mut buf = Vec::new();
        // Pipe close or timeout kills the child; return whatever bytes were read.
        let _ = reader.read_to_end(&mut buf);
        buf
    }))
}
