//! Integration tests for startup, defaults, boot icon, restart port scan and reopen.
//! Covers Group B rows 6, 7, 10, 18 and 20 of task 477.

mod support;

use std::{
    ffi::OsStr,
    fs,
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

use gpui::{AnyWindowHandle, Background, Hsla, TestAppContext, VisualTestContext, px, rgb};
use raktar_app::{
    error_notice::ErrorOrigin,
    error_window::{ErrorDialog, open_error_window_with_quit},
    launcher::{LauncherConfig, LocalServerLauncher},
    local_connection::StartupNotice,
    main_window::{
        MainWindow, install_quit_observer, open_main_window, reopen_main_window, start_app,
    },
    port_scan::DEFAULT_PORT,
    preferences::DevicePreferences,
    server_binary::{SERVER_BINARY_ENV, find_server_binary},
    shell_connection::LocalConnectionShell,
    shell_runner::ShellHandle,
    storage::{APP_FOLDER_NAME, PREFERENCES_FILE, app_data_dir},
    supervision::{StartupFailureKind, SupervisionEffect, SupervisionState},
    texts,
    theme::{
        APP_ICON_FONT_SIZE, APP_ICON_SIZE, TOP_BAR_HEIGHT, Theme, WINDOW_DEFAULT_HEIGHT,
        WINDOW_DEFAULT_WIDTH,
    },
    welcome_gate_texts,
    welcome_gate_view::{WELCOME_GATE_ID, WELCOME_RECOVERY_ID},
};
use raktar_client::ConnectionState;
use serde_json::Value;
use support::{
    composer::with_main_view, real_server::TempHome, recording_text_system::RecordingTextSystem,
};

const CHILD_ROLE_ENV: &str = "RAKTAR_TASK477_START_ROLE";
const CHILD_HOME_ENV: &str = "RAKTAR_TASK477_START_HOME";
const LOCALAPPDATA_ENV: &str = "LOCALAPPDATA";
const XDG_DATA_HOME_ENV: &str = "XDG_DATA_HOME";
const RUST_BACKTRACE_ENV: &str = "RUST_BACKTRACE";
const ROLE_UNWRITABLE: &str = "unwritable-failure";
const ROLE_DEFAULTS: &str = "defaults-welcome";
const UNWRITABLE_TEST: &str =
    "spec03_a20_01_e8_unwritable_state_shows_startup_failure_and_recovers";
const DEFAULTS_TEST: &str = "spec07_a24_no_saved_settings_starts_with_defaults_and_welcome_gate";
const PROBE_EXE_STEM: &str = "launcher_probe_server";
const PROBE_EXIT_DIR: &str = "probe-exit-before-ready-port";
const RECORDED_PORTS_FILE: &str = "probe-recorded-ports.txt";
const STATE_DB_FILE: &str = "state.db";
const STATE_DB_WAL_FILE: &str = "state.db-wal";
const STATE_DB_SHM_FILE: &str = "state.db-shm";
const LOOPBACK: &str = "127.0.0.1";
const APP_ICON_ID: &str = "app-icon";
const MAIN_VIEW_NAME: &str = "raktar_app::main_window::MainWindow";
const IMAGE_ROLE: &str = "Image";
const FATAL_TEXT: &str = "fatal startup refusal";
const CARD_PATH: &str = "/v1/environment/card";
const HTTP_OK: &str = "HTTP/1.1 200 OK";
const PIXEL_TOL: f32 = 1.0;
const CENTER_TOL: f32 = 2.0;
const HALF: f32 = 2.0;
const ONE: usize = 1;
const ZERO_F: f32 = 0.0;
const WAIT_TIMEOUT: Duration = Duration::from_secs(30);
const CHILD_TIMEOUT: Duration = Duration::from_secs(60);
const HTTP_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_STEP: Duration = Duration::from_millis(20);
const ZERO: Duration = Duration::ZERO;

static LAUNCHER_LOCK: Mutex<()> = Mutex::new(());

fn lock_launcher() -> MutexGuard<'static, ()> {
    LAUNCHER_LOCK.lock().unwrap_or_else(|p| p.into_inner())
}

struct ReadOnlyAccess(PathBuf, fs::Permissions);
impl ReadOnlyAccess {
    fn take(path: &Path) -> Self {
        let orig = fs::metadata(path).expect("metadata").permissions();
        set_readonly(path, &orig);
        Self(path.to_path_buf(), orig)
    }
    fn restore(&self) {
        fs::set_permissions(&self.0, self.1.clone()).expect("restore permissions");
    }
}
impl Drop for ReadOnlyAccess {
    fn drop(&mut self) {
        if let Err(e) = fs::set_permissions(&self.0, self.1.clone())
            && e.kind() != io::ErrorKind::NotFound
        {
            eprintln!("could not restore permissions: {e}");
        }
    }
}
#[cfg(unix)]
fn set_readonly(path: &Path, orig: &fs::Permissions) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(orig.mode() & !0o222)).expect("ro");
}
#[cfg(not(unix))]
fn set_readonly(path: &Path, orig: &fs::Permissions) {
    let mut ro = orig.clone();
    ro.set_readonly(true);
    fs::set_permissions(path, ro).expect("set read-only");
}
fn remove_if_exists(path: &Path) {
    if let Err(e) = fs::remove_file(path)
        && e.kind() != io::ErrorKind::NotFound
    {
        panic!("failed to remove {}: {e}", path.display());
    }
}

fn spawn_child(test: &str, role: &str, envs: &[(&str, &OsStr)]) {
    let mut cmd = Command::new(std::env::current_exe().expect("current test exe"));
    cmd.args(["--exact", test])
        .env(CHILD_ROLE_ENV, role)
        .env(RUST_BACKTRACE_ENV, "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("spawn test child");
    let out_t = child.stdout.take().map(read_pipe);
    let err_t = child.stderr.take().map(read_pipe);
    let status = wait_child(&mut child, role);
    let out = out_t.and_then(|t| t.join().ok()).unwrap_or_default();
    let err = err_t.and_then(|t| t.join().ok()).unwrap_or_default();
    assert!(status.success(), "{role}: {status}\n{out}\n{err}");
}

fn read_pipe(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut s = String::new();
        if let Err(e) = pipe.read_to_string(&mut s) {
            s.push_str(&format!("\n<pipe read error: {e}>"));
        }
        s
    })
}
fn wait_child(child: &mut Child, label: &str) -> std::process::ExitStatus {
    let deadline = Instant::now() + CHILD_TIMEOUT;
    loop {
        if let Some(status) = child.try_wait().expect("try wait child") {
            return status;
        }
        if Instant::now() >= deadline {
            if let Err(e) = child.kill() {
                eprintln!("could not kill timed out {label}: {e}");
            }
            if let Err(e) = child.wait() {
                eprintln!("could not wait for timed out {label}: {e}");
            }
            panic!("timed out waiting for {label}");
        }
        thread::sleep(POLL_STEP);
    }
}
fn launcher_with(home: &Path, bin: PathBuf) -> LocalServerLauncher {
    LocalServerLauncher::with_binary(LauncherConfig::new(home.to_path_buf()), bin).expect("launch")
}
fn real_launcher(home: &Path) -> LocalServerLauncher {
    launcher_with(home, find_server_binary().expect("find server binary"))
}
fn probe_bin() -> PathBuf {
    let server = find_server_binary().expect("find server binary");
    let exe = format!("{PROBE_EXE_STEM}{}", std::env::consts::EXE_SUFFIX);
    let probe = server.parent().expect("profile").join("examples").join(exe);
    assert!(probe.is_file(), "missing probe {}", probe.display());
    probe
}

fn open_window_with(
    cx: &mut TestAppContext,
    home: &Path,
    shell: ShellHandle,
) -> (AnyWindowHandle, VisualTestContext) {
    let (w, h) = (WINDOW_DEFAULT_WIDTH, WINDOW_DEFAULT_HEIGHT);
    support::install_shell_runtime(cx, home, w, h, shell);
    cx.update(install_quit_observer);
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = assert_single_main(cx);
    let mut visual = VisualTestContext::from_window(window, cx);
    support::draw(&mut visual);
    (window, visual)
}

fn open_real_window(
    cx: &mut TestAppContext,
    home: &Path,
) -> (AnyWindowHandle, VisualTestContext, Instant) {
    let mut shell = LocalConnectionShell::new(real_launcher(home));
    shell.start(ZERO).expect("start local shell");
    let started = Instant::now();
    let handle = ShellHandle::spawn(shell, started).expect("spawn shell worker");
    let (window, visual) = open_window_with(cx, home, handle);
    (window, visual, started)
}

fn assert_single_main(cx: &mut TestAppContext) -> AnyWindowHandle {
    assert_eq!(cx.windows().len(), ONE);
    let w = cx.windows()[0];
    assert!(w.downcast::<MainWindow>().is_some() && w.downcast::<ErrorDialog>().is_none());
    w
}

fn wait_until(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
    label: &str,
    mut done: impl FnMut(&mut VisualTestContext, bool) -> bool,
) {
    loop {
        let ok = with_main_view(visual, window, |view, _, cx| {
            view.poll_at(started.elapsed(), cx);
            let conn = view.connection_view();
            conn.state == ConnectionState::Connected && conn.startup_notice.is_none()
        });
        support::draw(visual);
        visual.update(|_, app| {
            assert_eq!(app.windows().len(), ONE);
            let w = app.windows()[0];
            assert!(w.downcast::<MainWindow>().is_some() && w.downcast::<ErrorDialog>().is_none());
        });
        if done(visual, ok) {
            return;
        }
        assert!(started.elapsed() < WAIT_TIMEOUT, "timed out: {label}");
        thread::sleep(POLL_STEP);
    }
}

fn wait_running(launcher: &mut LocalServerLauncher, now: Duration) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    while !matches!(launcher.state(), SupervisionState::Running) {
        assert!(Instant::now() < deadline, "wait: {:?}", launcher.state());
        launcher.step(now).expect("step");
        thread::sleep(POLL_STEP);
    }
}
fn wait_restart(launcher: &mut LocalServerLauncher, now: Duration) -> Duration {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        launcher.step(now).expect("step");
        if let SupervisionState::RestartWaiting { retry_at, .. } = launcher.state()
            && launcher.selected_port().is_none()
        {
            return *retry_at;
        }
        assert!(Instant::now() < deadline, "exit: {:?}", launcher.state());
        thread::sleep(POLL_STEP);
    }
}
fn app_icon_matches(tree_json: &str) -> bool {
    let parsed: Value = serde_json::from_str(tree_json).expect("valid a11y json");
    let nodes = parsed.get("nodes").and_then(Value::as_object);
    nodes
        .into_iter()
        .flat_map(serde_json::Map::values)
        .any(|n| {
            let id = n.get("element_id").and_then(Value::as_str);
            id.map(support::normalize_element_id) == Some(APP_ICON_ID)
                && n.pointer("/aria/role").and_then(Value::as_str) == Some(IMAGE_ROLE)
                && n.pointer("/aria/label").and_then(Value::as_str) == Some(texts::APP_ICON_LABEL)
                && n.get("view").and_then(Value::as_str) == Some(MAIN_VIEW_NAME)
        })
}
fn icon_quads(visual: &mut VisualTestContext, bg: Background) -> Vec<(f32, f32, f32, f32)> {
    // GPUI splits a rounded quad into inner and corner strip primitives with identical bounds.
    let (quads, scale) = visual.update(|w, _| (w.painted_quads(), w.scale_factor()));
    let mut unique: Vec<(f32, f32, f32, f32)> = Vec::new();
    for q in &quads {
        let (o, s) = (q.bounds.origin, q.bounds.size);
        let (x, y) = (o.x.as_f32() / scale, o.y.as_f32() / scale);
        let (w, h) = (s.width.as_f32() / scale, s.height.as_f32() / scale);
        let sized =
            (w - APP_ICON_SIZE).abs() <= PIXEL_TOL && (h - APP_ICON_SIZE).abs() <= PIXEL_TOL;
        let seen = unique
            .iter()
            .any(|u| (u.0 - x).abs() <= PIXEL_TOL && (u.1 - y).abs() <= PIXEL_TOL);
        if sized && q.corner_radii.top_left.as_f32() > ZERO_F && q.background == bg && !seen {
            unique.push((x, y, w, h));
        }
    }
    unique
}
fn close_all_windows(cx: &mut TestAppContext) {
    for window in cx.windows() {
        let mut visual = VisualTestContext::from_window(window, cx);
        assert!(visual.simulate_close(), "window should allow close");
        visual.update(|w, _| w.remove_window());
        visual.run_until_parked();
        drop(visual);
    }
}
fn bind_port(port: u16) -> Option<TcpListener> {
    match TcpListener::bind((LOOPBACK, port)) {
        Ok(l) => Some(l),
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => None,
        Err(e) => panic!("bind port {port}: {e}"),
    }
}
fn check_earlier_occupied(port: u16) {
    for earlier in DEFAULT_PORT..port {
        match TcpListener::bind((LOOPBACK, earlier)) {
            Ok(_) => panic!("port {earlier} in {DEFAULT_PORT}..{port} was free"),
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => {}
            Err(e) => panic!("bind error on port {earlier}: {e}"),
        }
    }
}
fn read_recorded_ports(path: &Path) -> Vec<u16> {
    let raw = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => panic!("read recorded ports: {e}"),
    };
    if !raw.ends_with('\n') {
        return Vec::new();
    }
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| l.parse().expect("port"))
        .collect()
}
fn wait_recorded_ports(
    p: &mut LocalServerLauncher,
    path: &Path,
    now: Duration,
    n: usize,
) -> Vec<u16> {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        p.step(now).expect("step");
        let ports = read_recorded_ports(path);
        if ports.len() >= n {
            return ports;
        }
        assert!(Instant::now() < deadline, "ports: {ports:?}");
        thread::sleep(POLL_STEP);
    }
}
fn check_card_ok(port: u16) {
    let mut s = TcpStream::connect((LOOPBACK, port)).expect("connect real");
    s.set_read_timeout(Some(HTTP_TIMEOUT)).expect("read");
    s.set_write_timeout(Some(HTTP_TIMEOUT)).expect("write");
    let req =
        format!("GET {CARD_PATH} HTTP/1.1\r\nHost: {LOOPBACK}:{port}\r\nConnection: close\r\n\r\n");
    s.write_all(req.as_bytes()).expect("write request");
    let mut reply = String::new();
    s.read_to_string(&mut reply).expect("read reply");
    let first = reply.lines().next().unwrap_or("");
    assert!(first.starts_with(HTTP_OK), "got {first:?}");
}

// Row 6 (03 A20, 01 E8): unwritable database reports repeated early exit and recovers.
#[gpui::test]
fn spec03_a20_01_e8_unwritable_state_shows_startup_failure_and_recovers(cx: &mut TestAppContext) {
    let failure = StartupNotice::Failure(StartupFailureKind::RepeatedEarlyExit).message();
    if std::env::var(CHILD_ROLE_ENV).ok().as_deref() == Some(ROLE_UNWRITABLE) {
        let home = PathBuf::from(std::env::var_os(CHILD_HOME_ENV).expect("child home"));
        let (window, mut visual, started) = open_real_window(cx, &home);
        wait_until(&mut visual, window, started, failure, |v, _| {
            support::a11y_tree(v).contains(failure)
        });
        drop(visual);
        return cx.update(|app| app.shutdown());
    }
    let _guard = lock_launcher();
    let home = TempHome::new("unwritable-state");
    let mut launcher = real_launcher(home.path());
    launcher.start(ZERO).expect("initial start");
    wait_running(&mut launcher, ZERO);
    launcher.quit(ZERO).expect("initial quit");
    let db = home.path().join(STATE_DB_FILE);
    assert!(db.is_file(), "initial start must create state.db");
    remove_if_exists(&home.path().join(STATE_DB_WAL_FILE));
    remove_if_exists(&home.path().join(STATE_DB_SHM_FILE));
    let ro = ReadOnlyAccess::take(&db);
    let env = [(CHILD_HOME_ENV, home.path().as_os_str())];
    spawn_child(UNWRITABLE_TEST, ROLE_UNWRITABLE, &env);
    ro.restore();
    let (window, mut visual, started) = open_real_window(cx, home.path());
    wait_until(&mut visual, window, started, "recovery", |v, ok| {
        ok && !support::a11y_tree(v).contains(failure)
    });
    drop(visual);
    cx.update(|app| app.shutdown());
}

// Row 7 (07 A24): missing device-preferences.json uses defaults and opens the welcome gate.
#[gpui::test]
fn spec07_a24_no_saved_settings_starts_with_defaults_and_welcome_gate(cx: &mut TestAppContext) {
    if std::env::var(CHILD_ROLE_ENV).ok().as_deref() == Some(ROLE_DEFAULTS) {
        return run_defaults_child(cx);
    }
    let _guard = lock_launcher();
    let home = TempHome::new("defaults-welcome");
    let prefs = home.path().join(APP_FOLDER_NAME).join(PREFERENCES_FILE);
    assert!(!prefs.exists());
    let bin = find_server_binary().expect("find server binary");
    let p = home.path().as_os_str();
    let envs = [
        (LOCALAPPDATA_ENV, p),
        (XDG_DATA_HOME_ENV, p),
        (SERVER_BINARY_ENV, bin.as_os_str()),
    ];
    spawn_child(DEFAULTS_TEST, ROLE_DEFAULTS, &envs);
    assert!(!prefs.exists());
}

fn run_defaults_child(cx: &mut TestAppContext) {
    let prefs = app_data_dir().expect("data dir").join(PREFERENCES_FILE);
    assert!(!prefs.exists());
    let started = Instant::now();
    cx.update(start_app);
    cx.run_until_parked();
    let window = assert_single_main(cx);
    let mut visual = VisualTestContext::from_window(window, cx);
    wait_until(&mut visual, window, started, "welcome gate", |v, _| {
        v.debug_bounds(WELCOME_GATE_ID).is_some()
    });
    let active = cx.update(|app| *app.global::<DevicePreferences>());
    assert_eq!(active, DevicePreferences::defaults());
    let gate = visual.debug_bounds(WELCOME_GATE_ID).expect("gate bounds");
    assert!(gate.size.width.as_f32() > ZERO_F && gate.size.height.as_f32() > ZERO_F);
    assert!(visual.debug_bounds(WELCOME_RECOVERY_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(welcome_gate_texts::HEADLINE));
    assert!(tree.contains(welcome_gate_texts::START_PRIMARY_ARIA_LABEL));
    assert!(!tree.contains(welcome_gate_texts::SETTINGS_RECOVERY_HEADING));
    assert!(!tree.contains(texts::ERROR_HEADING));
    assert!(!prefs.exists());
    drop(visual);
    cx.update(|app| app.shutdown());
}

fn assert_app_icon_mark(recorder: &RecordingTextSystem, panel_rgb: u32, check_layout: bool) {
    let (mark, size) = (texts::APP_ICON_MARK, px(APP_ICON_FONT_SIZE));
    if check_layout {
        assert!(recorder.has_line(mark));
        let lines = recorder.lines();
        assert!(lines.iter().any(|l| l.text == mark && l.font_size == size));
    }
    let ch = mark.chars().next().expect("mark");
    assert!(recorder.has_painted_glyph_color(ch, Hsla::from(rgb(panel_rgb))));
}

// Row 10 (08 A1, B4): boot screen exposes the app icon image role, quad and mark glyph.
#[test]
fn spec08_a1_b4_boot_screen_draws_app_icon_quad_and_image_role() {
    let (recorder, mut cx) = support::recording_text_system::test_context("spec08_a1_b4");
    let home = TempHome::new("boot-icon");
    let shell = support::spawn_unstarted_worker(home.path());
    let (window, mut visual) = open_window_with(&mut cx, home.path(), shell);
    with_main_view(&mut visual, window, |view, _, cx| view.poll_at(ZERO, cx));
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(app_icon_matches(&tree), "missing app-icon: {tree}");
    assert_app_icon_mark(&recorder, Theme::light().palette.panel, true);
    let light = Background::from(rgb(Theme::light().palette.accent));
    let dark = Background::from(rgb(Theme::dark().palette.accent));
    let light_q = icon_quads(&mut visual, light);
    assert_eq!(light_q.len(), ONE);
    let (left, top, width, height) = light_q[0];
    let vp = visual.update(|w, _| w.viewport_size());
    assert!((left + width / HALF - vp.width.as_f32() / HALF).abs() <= CENTER_TOL);
    assert!(top > TOP_BAR_HEIGHT && top + height < vp.height.as_f32());
    recorder.clear();
    cx.update(|app| {
        app.set_global(Theme::dark());
        app.refresh_windows();
    });
    support::draw(&mut visual);
    assert_app_icon_mark(&recorder, Theme::dark().palette.panel, false);
    let dark_q = icon_quads(&mut visual, dark);
    assert_eq!(dark_q.len(), ONE);
    assert!(icon_quads(&mut visual, light).is_empty());
    assert!((dark_q[0].0 - left).abs() <= PIXEL_TOL && (dark_q[0].1 - top).abs() <= PIXEL_TOL);
    drop(visual);
    cx.update(|app| app.shutdown());
}

// Row 18 (01 A15, B17, B28): scan from DEFAULT_PORT, skip occupied, reuse freed earlier port.
#[test]
fn spec01_a15_b17_b28_restart_scans_from_default_port_and_reuses_freed_port() {
    let _guard = lock_launcher();
    let probe_home = TempHome::new(PROBE_EXIT_DIR);
    let ports_path = probe_home.path().join(RECORDED_PORTS_FILE);
    let default_guard = bind_port(DEFAULT_PORT);
    let mut probe = launcher_with(probe_home.path(), probe_bin());
    let mut now = ZERO;
    probe.start(now).expect("start probe");
    now = wait_restart(&mut probe, now);
    assert!(!probe.readiness_seen());
    let ports1 = read_recorded_ports(&ports_path);
    assert_eq!(ports1.len(), ONE);
    let p1 = ports1[0];
    assert!(p1 >= DEFAULT_PORT && (default_guard.is_none() || p1 == DEFAULT_PORT + 1));
    check_earlier_occupied(p1);
    let first_guard = bind_port(p1);
    let fx = probe.step(now).expect("retry");
    assert!(fx.contains(&SupervisionEffect::LaunchServer));
    now = wait_restart(&mut probe, now);
    assert!(!probe.readiness_seen());
    let ports2 = read_recorded_ports(&ports_path);
    let [a, p2] = *ports2.as_slice() else {
        panic!("expected 2 ports: {ports2:?}");
    };
    assert!(a == p1 && p2 > p1);
    check_earlier_occupied(p2);
    let guards = (default_guard, first_guard);
    reuse_and_verify_real(&mut probe, &ports_path, now, (p1, p2), guards);
}

fn reuse_and_verify_real(
    probe: &mut LocalServerLauncher,
    ports_path: &Path,
    now: Duration,
    (p1, p2): (u16, u16),
    (def, first): (Option<TcpListener>, Option<TcpListener>),
) {
    let (freed, keep) = match (def, first) {
        (Some(_), g) => (DEFAULT_PORT, g),
        (None, Some(_)) => (p1, None),
        (None, None) => panic!("expected a held port to release"),
    };
    let fx = probe.step(now).expect("reuse");
    assert!(fx.contains(&SupervisionEffect::LaunchServer));
    let ports3 = wait_recorded_ports(probe, ports_path, now, 3);
    let [a, b, p3] = *ports3.as_slice() else {
        panic!("expected 3 ports: {ports3:?}");
    };
    assert!(a == p1 && b == p2 && p3 == freed && p3 < p2 && !probe.readiness_seen());
    check_earlier_occupied(p3);
    probe.quit(now + POLL_STEP).expect("quit probe");
    drop(keep);
    let real_home = TempHome::new("real-port-card");
    let _real_default = bind_port(DEFAULT_PORT);
    let mut real = real_launcher(real_home.path());
    real.start(ZERO).expect("start real server");
    wait_running(&mut real, ZERO);
    let rp = real.selected_port().expect("real port");
    check_earlier_occupied(rp);
    let addr = format!("http://{LOOPBACK}:{rp}");
    assert_eq!(real.local_address(), Some(addr.as_str()));
    check_card_ok(rp);
    real.quit(POLL_STEP).expect("quit real");
}

// Row 20 (08 A6, B12): reopen restores a closed main window and skips after fatal error.
#[gpui::test]
fn spec08_a6_b12_reopen_main_window_reopens_after_close_and_skips_after_fatal(
    cx: &mut TestAppContext,
) {
    let home = TempHome::new("reopen-main");
    let shell = support::spawn_unstarted_worker(home.path());
    let (_w, visual) = open_window_with(cx, home.path(), shell);
    cx.update(reopen_main_window);
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), ONE);
    drop(visual);
    close_all_windows(cx);
    assert!(cx.windows().is_empty());
    cx.update(reopen_main_window);
    cx.run_until_parked();
    assert_single_main(cx);
    cx.update(|app| {
        open_error_window_with_quit(
            app,
            ErrorOrigin::Startup,
            FATAL_TEXT.into(),
            Arc::new(|_| {}),
        )
    });
    cx.run_until_parked();
    close_all_windows(cx);
    cx.update(reopen_main_window);
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
    cx.update(|app| app.shutdown());
}
