mod support;

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, AppContext, TestAppContext, VisualTestContext};
use raktar_app::app_log;
use raktar_app::app_log_writer;
use raktar_app::error_window::ErrorDialog;
use raktar_app::home_view::HOME_ADD_CONTROL_ID;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{MainWindow, start_app};
use raktar_app::second_start::{self, StartOutcome};
use raktar_app::server_binary::{SERVER_BINARY_ENV, find_server_binary};
use raktar_app::storage::APP_FOLDER_NAME;
use raktar_app::supervision::{RefusalKind, SupervisionState};
use raktar_app::texts;
use raktar_app::welcome_gate_view::{WELCOME_GATE_ID, WELCOME_PENDING_ID};

const CHILD_ROLE_ENV: &str = "RAKTAR_REAL_START_CHILD";
const CHILD_HOME_ENV: &str = "RAKTAR_REAL_START_HOME";
const LOCALAPPDATA_ENV: &str = "LOCALAPPDATA";
const XDG_DATA_HOME_ENV: &str = "XDG_DATA_HOME";
const RUST_BACKTRACE_ENV: &str = "RUST_BACKTRACE";

const ROLE_PROBE_SLOW: &str = "probe-slow";
const ROLE_FAILURE_LOGS: &str = "failure-logs";
const ROLE_CRASH_HOLDER: &str = "crash-holder";
const ROLE_RESTART_APP: &str = "restart-app";

const PROBE_TEST_NAME: &str = "b3_a1_start_app_opens_main_window_before_server_reports_ready";
const FAILURE_LOGS_TEST_NAME: &str = "b56_a30_newest_log_file_holds_server_and_app_failure_lines";
const RESTART_TEST_NAME: &str = "b57_a31_forced_end_and_real_server_start_opens_with_no_error";

const PROBE_EXE_STEM: &str = "launcher_probe_server";
const NO_READINESS_DIR_NAME: &str = "probe-no-readiness";
const SERVER_LOCK_FILE: &str = "state-home.lock";
const LOCKED_LINE: &str = "locked";
const STDIN_BUFFER_BYTES: usize = 16;

const SEEDED_LOG_MILLIS: u64 = 100;
const SEEDED_LOG_PID: u32 = 1;
const SEEDED_LOG_PART: u32 = 0;
const OLDER_LOG_CONTENT: &str = "older-session-line\n";
const APP_PANIC_PREFIX: &str = "app failure prefix";
const APP_PANIC_SECRET: &str = "ZQ7REALSTARTSECRET";
const FLUSH_EVENT: &str = "a30_07_done";
const SERVER_FAILURE_EVENT: &str = "startup_failed";
const OWNED_STATE_HOME_TAG: &str = "owned-state-home";
const PANIC_LOCATION_MARKER: &str = "panic location=";

const SERVER_WAIT_TIMEOUT: Duration = Duration::from_secs(30);
const LOG_WAIT_TIMEOUT: Duration = Duration::from_secs(10);
const CHILD_WAIT_TIMEOUT: Duration = Duration::from_secs(60);
const HOLDER_READY_TIMEOUT: Duration = Duration::from_secs(30);
const SERVER_POLL_INTERVAL: Duration = Duration::from_millis(20);
const LOG_POLL_INTERVAL: Duration = Duration::from_millis(10);

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(label: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-real-start-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct ChildGuard {
    child: Child,
}

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self { child }
    }

    fn kill_and_wait(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        self.kill_and_wait();
    }
}

fn child_role() -> Option<String> {
    std::env::var(CHILD_ROLE_ENV).ok()
}

fn required_env_path(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).expect("missing required env path"))
}

fn probe_server_binary() -> PathBuf {
    let server = find_server_binary().expect("find real server binary");
    let profile = server.parent().expect("server profile folder");
    let probe = profile
        .join("examples")
        .join(format!("{PROBE_EXE_STEM}{}", std::env::consts::EXE_SUFFIX));
    assert!(
        probe.is_file(),
        "missing probe server binary at {}",
        probe.display()
    );
    probe
}

fn spawn_output_reader(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut text = String::new();
        let _ = pipe.read_to_string(&mut text);
        text
    })
}

fn run_child_and_assert_ok(mut command: Command, label: &str) {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn test child");
    let stdout_task = child.stdout.take().map(spawn_output_reader);
    let stderr_task = child.stderr.take().map(spawn_output_reader);
    let status = wait_child_status(&mut child, CHILD_WAIT_TIMEOUT, label);
    let stdout = stdout_task
        .and_then(|task| task.join().ok())
        .unwrap_or_default();
    let stderr = stderr_task
        .and_then(|task| task.join().ok())
        .unwrap_or_default();
    assert!(
        status.success(),
        "{label} failed with {status}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

fn wait_child_status(child: &mut Child, timeout: Duration, label: &str) -> ExitStatus {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().expect("try wait child") {
            return status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("timed out waiting for {label}");
        }
        thread::sleep(SERVER_POLL_INTERVAL);
    }
}

fn lock_server_file(state_home: &Path) -> File {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(state_home.join(SERVER_LOCK_FILE))
        .expect("open server lock file");
    file.try_lock().expect("lock state home");
    file
}

fn assert_single_main_window(cx: &mut TestAppContext) -> AnyWindowHandle {
    assert_eq!(cx.windows().len(), 1);
    let window = cx.windows().first().copied().expect("main window");
    assert!(window.downcast::<MainWindow>().is_some());
    assert!(window.downcast::<ErrorDialog>().is_none());
    window
}

fn poll_main_window(visual: &mut VisualTestContext, window: AnyWindowHandle, now: Duration) {
    visual
        .update_window(window, |root, _window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main view");
            view.update(cx, |view, cx| view.poll_at(now, cx));
        })
        .expect("update main window");
}

#[gpui::test]
fn b3_a1_start_app_opens_main_window_before_server_reports_ready(cx: &mut TestAppContext) {
    if child_role().as_deref() == Some(ROLE_PROBE_SLOW) {
        run_probe_slow_child(cx);
        return;
    }
    run_probe_slow_parent();
}

fn run_probe_slow_parent() {
    let probe_bin = probe_server_binary();
    let temp_root = TempHome::new("probe-slow");
    let probe_root = temp_root.path.join(NO_READINESS_DIR_NAME);
    fs::create_dir_all(&probe_root).expect("create probe root");
    let executable = std::env::current_exe().expect("current test executable");
    let mut command = Command::new(executable);
    command
        .args(["--exact", PROBE_TEST_NAME])
        .env(CHILD_ROLE_ENV, ROLE_PROBE_SLOW)
        .env(LOCALAPPDATA_ENV, &probe_root)
        .env(XDG_DATA_HOME_ENV, &probe_root)
        .env(SERVER_BINARY_ENV, &probe_bin)
        .env(RUST_BACKTRACE_ENV, "0");
    run_child_and_assert_ok(command, "probe slow child");
}

fn run_probe_slow_child(cx: &mut TestAppContext) {
    cx.update(start_app);
    cx.run_until_parked();
    let window = assert_single_main_window(cx);
    let mut visual = VisualTestContext::from_window(window, cx);
    poll_main_window(&mut visual, window, Duration::ZERO);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::APP_ICON_LABEL));
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_none());
    assert!(visual.debug_bounds(HOME_ADD_CONTROL_ID).is_none());
    drop(visual);
    cx.update(|app| app.shutdown());
}

#[test]
fn b56_a30_newest_log_file_holds_server_and_app_failure_lines() {
    if child_role().as_deref() == Some(ROLE_FAILURE_LOGS) {
        run_failure_logs_child();
        return;
    }
    run_failure_logs_parent();
}

fn run_failure_logs_parent() {
    let state_home = TempHome::new("failure-logs");
    let executable = std::env::current_exe().expect("current test executable");
    let mut command = Command::new(executable);
    command
        .args(["--exact", FAILURE_LOGS_TEST_NAME])
        .env(CHILD_ROLE_ENV, ROLE_FAILURE_LOGS)
        .env(CHILD_HOME_ENV, &state_home.path)
        .env(RUST_BACKTRACE_ENV, "0");
    run_child_and_assert_ok(command, "failure logs child");
}

fn run_failure_logs_child() {
    let state_home = required_env_path(CHILD_HOME_ENV);
    let logs = app_log::log_folder(&state_home);
    let older_name = seed_older_log(&logs);
    app_log_writer::start_app_log(&state_home);
    let _server_lock = lock_server_file(&state_home);
    trigger_owned_home_refusal(&state_home);
    trigger_app_panic_log();
    raktar_app::log_event(FLUSH_EVENT, &[]);
    let (newest_name, newest_text) = wait_for_newest_log_markers(&logs);
    let older_text = fs::read_to_string(logs.join(&older_name)).expect("read older log");
    assert_failure_logs(&older_name, &older_text, &newest_name, &newest_text);
}

fn seed_older_log(logs: &Path) -> String {
    fs::create_dir_all(logs).expect("create logs folder");
    let older_name = app_log::log_file_name(SEEDED_LOG_MILLIS, SEEDED_LOG_PID, SEEDED_LOG_PART);
    fs::write(logs.join(&older_name), OLDER_LOG_CONTENT).expect("seed older log");
    older_name
}

fn trigger_owned_home_refusal(state_home: &Path) {
    let binary = find_server_binary().expect("find real server binary");
    let mut launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(state_home.to_path_buf()), binary)
            .expect("create launcher");
    let started = Instant::now();
    launcher.start(Duration::ZERO).expect("start server");
    loop {
        launcher.step(started.elapsed()).expect("launcher step");
        if matches!(
            launcher.state(),
            SupervisionState::Refused {
                kind: RefusalKind::OwnedStateHome
            }
        ) {
            break;
        }
        assert!(
            started.elapsed() < SERVER_WAIT_TIMEOUT,
            "timed out waiting for owned state home refusal; state {:?}",
            launcher.state()
        );
        thread::sleep(SERVER_POLL_INTERVAL);
    }
    launcher.quit(started.elapsed()).expect("quit launcher");
}

fn trigger_app_panic_log() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    app_log_writer::install_panic_hook();
    let caught = std::panic::catch_unwind(|| {
        panic!("{APP_PANIC_PREFIX} \"{APP_PANIC_SECRET}\"");
    });
    std::panic::set_hook(previous);
    assert!(caught.is_err());
}

fn newest_log_entry(logs: &Path) -> Option<(String, String)> {
    let entries = fs::read_dir(logs).ok()?;
    let mut best: Option<(String, PathBuf)> = None;
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !app_log::is_log_file_name(&name) {
            continue;
        }
        if best.as_ref().is_none_or(|(best_name, _)| name > *best_name) {
            best = Some((name, entry.path()));
        }
    }
    let (name, path) = best?;
    let text = fs::read_to_string(path).ok()?;
    Some((name, text))
}

fn wait_for_newest_log_markers(logs: &Path) -> (String, String) {
    let deadline = Instant::now() + LOG_WAIT_TIMEOUT;
    loop {
        if let Some((name, text)) = newest_log_entry(logs)
            && text.contains(SERVER_FAILURE_EVENT)
            && text.contains(OWNED_STATE_HOME_TAG)
            && text.contains(PANIC_LOCATION_MARKER)
            && text.contains(FLUSH_EVENT)
        {
            return (name, text);
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for server and app failure lines in newest log"
        );
        thread::sleep(LOG_POLL_INTERVAL);
    }
}

fn assert_failure_logs(older_name: &str, older_text: &str, newest_name: &str, newest_text: &str) {
    let header = app_log::header_line(env!("CARGO_PKG_VERSION"), std::env::consts::OS);
    assert_ne!(newest_name, older_name);
    assert_eq!(newest_text.lines().next(), Some(header.as_str()));
    assert!(newest_text.contains(SERVER_FAILURE_EVENT));
    assert!(newest_text.contains(OWNED_STATE_HOME_TAG));
    assert!(newest_text.contains(PANIC_LOCATION_MARKER));
    assert!(newest_text.contains(APP_PANIC_PREFIX));
    assert!(!newest_text.contains(APP_PANIC_SECRET));
    assert_eq!(older_text, OLDER_LOG_CONTENT);
    assert!(!older_text.contains(SERVER_FAILURE_EVENT));
    assert!(!older_text.contains(PANIC_LOCATION_MARKER));
}

#[gpui::test]
fn b57_a31_forced_end_and_real_server_start_opens_with_no_error(cx: &mut TestAppContext) {
    match child_role().as_deref() {
        Some(ROLE_CRASH_HOLDER) => run_crash_holder_child(),
        Some(ROLE_RESTART_APP) => run_restart_app_child(cx),
        _ => run_restart_parent(),
    }
}

fn run_restart_parent() {
    let root = TempHome::new("restart");
    let mut holder = spawn_crash_holder(&root.path);
    holder.kill_and_wait();
    drop(holder);
    let executable = std::env::current_exe().expect("current test executable");
    let mut command = Command::new(executable);
    command
        .args(["--exact", RESTART_TEST_NAME])
        .env(CHILD_ROLE_ENV, ROLE_RESTART_APP)
        .env(LOCALAPPDATA_ENV, &root.path)
        .env(XDG_DATA_HOME_ENV, &root.path)
        .env(CHILD_HOME_ENV, &root.path)
        .env(RUST_BACKTRACE_ENV, "0");
    run_child_and_assert_ok(command, "restart app child");
}

fn spawn_crash_holder(root: &Path) -> ChildGuard {
    let executable = std::env::current_exe().expect("current test executable");
    let mut child = Command::new(executable)
        .args(["--exact", RESTART_TEST_NAME, "--nocapture"])
        .env(CHILD_ROLE_ENV, ROLE_CRASH_HOLDER)
        .env(CHILD_HOME_ENV, root)
        .env(RUST_BACKTRACE_ENV, "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn crash holder");
    let stdout = child.stdout.take().expect("crash holder stdout");
    let guard = ChildGuard::new(child);
    wait_for_holder_ready(stdout);
    guard
}

fn wait_for_holder_ready(stdout: impl Read + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            let Ok(line) = line else {
                break;
            };
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + HOLDER_READY_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for crash holder");
        match receiver.recv_timeout(remaining) {
            Ok(line) if line.trim() == LOCKED_LINE => return,
            Ok(_) => {}
            Err(_) => panic!("crash holder exited before locking"),
        }
    }
}

fn run_crash_holder_child() {
    let root = required_env_path(CHILD_HOME_ENV);
    let state_home = root.join(APP_FOLDER_NAME);
    fs::create_dir_all(&state_home).expect("create state home");
    let StartOutcome::First(_guard) = second_start::check_start(&state_home) else {
        panic!("crash holder must be the first start");
    };
    let _server_lock = lock_server_file(&state_home);
    let mut stdout = io::stdout();
    writeln!(stdout, "{LOCKED_LINE}").expect("write locked line");
    stdout.flush().expect("flush locked line");
    let mut buffer = [0_u8; STDIN_BUFFER_BYTES];
    let _ = io::stdin().read(&mut buffer);
}

fn run_restart_app_child(cx: &mut TestAppContext) {
    let root = required_env_path(CHILD_HOME_ENV);
    let state_home = root.join(APP_FOLDER_NAME);
    let StartOutcome::First(guard) = second_start::check_start(&state_home) else {
        panic!("restart app must be the first start after forced end");
    };
    let started = Instant::now();
    cx.update(start_app);
    cx.update(|app| second_start::start_poll(app, guard));
    cx.run_until_parked();
    let window = assert_single_main_window(cx);
    let mut visual = VisualTestContext::from_window(window, cx);
    wait_for_ready_view(&mut visual, window, started);
    drop(visual);
    let _ = assert_single_main_window(cx);
    cx.update(|app| app.shutdown());
}

fn wait_for_ready_view(visual: &mut VisualTestContext, window: AnyWindowHandle, started: Instant) {
    loop {
        poll_main_window(visual, window, started.elapsed());
        support::draw(visual);
        assert_no_error_dialog(visual);
        if visual.debug_bounds(WELCOME_PENDING_ID).is_some()
            || visual.debug_bounds(WELCOME_GATE_ID).is_some()
            || visual.debug_bounds(HOME_ADD_CONTROL_ID).is_some()
        {
            return;
        }
        assert!(
            started.elapsed() < SERVER_WAIT_TIMEOUT,
            "timed out waiting for main window ready view"
        );
        thread::sleep(SERVER_POLL_INTERVAL);
    }
}

fn assert_no_error_dialog(visual: &mut VisualTestContext) {
    visual.update(|_window, app| {
        assert_eq!(app.windows().len(), 1);
        let window = app.windows().first().copied().expect("main window");
        assert!(window.downcast::<ErrorDialog>().is_none());
    });
}
