//! Integration tests for startup, error window, placement saves and forced restart.
//! Covers spec 08 rows 08-A1-03, 08-A2-02, 08-A2-03, 08-A4-02 and 08-A31-05.

mod support;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Context, Modifiers, TestAppContext, VisualTestContext, Window, px,
    size,
};
use raktar_app::app_log::log_folder;
use raktar_app::draft_view::DRAFT_VIEW_ID;
use raktar_app::error_notice::{
    ERROR_DISPLAY_MAX_CHARS, ERROR_DISPLAY_TRUNCATED_LINE, ErrorOrigin, prepare_display_text,
};
use raktar_app::error_window::{ErrorDialog, open_error_window, open_error_window_with_quit};
use raktar_app::home_view::HOME_ADD_CONTROL_ID;
use raktar_app::launcher::MigrationReport;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{
    AppRuntime, MainWindow, install_quit_observer, open_main_window, start_app,
};
use raktar_app::second_start::{self, StartOutcome};
use raktar_app::server_binary::SERVER_BINARY_ENV;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::storage::{FileStateStore, LocalStateStore, WINDOW_PLACEMENT_FILE, app_data_dir};
use raktar_app::texts;
use raktar_app::theme::{WINDOW_DEFAULT_HEIGHT, WINDOW_DEFAULT_WIDTH};
use raktar_app::welcome_gate_view::{WELCOME_GATE_ID, WELCOME_PENDING_ID};
use raktar_app::window_placement::{PLACEMENT_SAVE_DELAY, PlacementTracker, initial_placement};
use raktar_client::{ClientError, ConnectionState, ConnectionUpdate, FailureReason};
use serde_json::Value;

const BOOT_ENV_ID: &str = "env-boot";
const RETRY_CONTROL_ID: &str = "retry-local-connection";
const ERROR_DIALOG_QUIT_ID: &str = "error-dialog-quit";
const STARTUP_FAILED_MESSAGE: &str = "startup failed";
const STARTUP_FAILURE_MESSAGE: &str = "another live server owns the state home";
const LABEL_ROLE: &str = "Label";
const ALERT_ROLE: &str = "Alert";
const MEDIUM_ERROR_FIRST_LINE_CHARS: usize = 300;
const MEDIUM_ERROR_SECOND_LINE_CHARS: usize = 299;
const MEDIUM_ERROR_TOTAL_CHARS: usize = 600;
const LONG_ERROR_WORD_REPEATS: usize = 600;
const MIGRATION_STEP_NUMBER: u32 = 2;
const MIGRATION_STEP_COUNT: u32 = 5;
const MIGRATION_ELAPSED_SECS: u64 = 4;
const UNAVAILABLE_LOG_FOLDER_TEXT: &str = "Log files folder is unavailable.";

const CHILD_ENV_VAR: &str = "RAKTAR_TEST_START_CHILD";
const CHILD_HOME_ENV_VAR: &str = "RAKTAR_TEST_HOME";
const CHILD_MISSING_DATA: &str = "missing-data";
const CHILD_MISSING_SERVER: &str = "missing-server";
const CHILD_HOLD_LOCK: &str = "hold-lock";
const CHILD_LOCKED_LINE: &str = "locked";

const LOCAL_APP_DATA_ENV: &str = "LOCALAPPDATA";
const XDG_DATA_HOME_ENV: &str = "XDG_DATA_HOME";
const HOME_ENV: &str = "HOME";
const RUST_BACKTRACE_ENV: &str = "RUST_BACKTRACE";
const RUST_BACKTRACE_OFF: &str = "0";
const MISSING_SERVER_BINARY_NAME: &str = "missing-raktar-server.exe";

const TEST_MISSING_DATA_NAME: &str =
    "b5_e3_a2_missing_data_folder_opens_error_window_before_main_window";
const TEST_MISSING_SERVER_NAME: &str =
    "b5_e3_a2_missing_server_binary_opens_error_window_before_main_window";
const TEST_FORCED_END_NAME: &str = "b57_a31_forced_end_and_immediate_start_opens_main_window";

const CHILD_WAIT_LIMIT: Duration = Duration::from_secs(10);
const DUE_POLL_MARGIN: Duration = Duration::from_secs(1);

const FIRST_RESIZE_WIDTH: f32 = 920.0;
const FIRST_RESIZE_HEIGHT: f32 = 640.0;
const SECOND_RESIZE_WIDTH: f32 = 840.0;
const SECOND_RESIZE_HEIGHT: f32 = 610.0;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-start-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct LockedChild {
    child: Child,
    lines: Receiver<String>,
}

impl LockedChild {
    fn spawn(home: &Path) -> Self {
        let executable = std::env::current_exe().expect("current test executable");
        let mut child = Command::new(executable)
            .args(["--exact", TEST_FORCED_END_NAME, "--nocapture"])
            .env(CHILD_ENV_VAR, CHILD_HOLD_LOCK)
            .env(CHILD_HOME_ENV_VAR, home)
            .env(RUST_BACKTRACE_ENV, RUST_BACKTRACE_OFF)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn lock holder child");
        let stdout = child.stdout.take().expect("child stdout pipe");
        let (sender, lines) = mpsc::channel();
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
        Self { child, lines }
    }

    fn wait_until_locked(&self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(!remaining.is_zero(), "lock holder did not report ready");
            match self.lines.recv_timeout(remaining) {
                Ok(line) if line.trim() == CHILD_LOCKED_LINE => return,
                Ok(_) => {}
                Err(_) => panic!("lock holder exited before locking"),
            }
        }
    }

    fn kill_now(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for LockedChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn with_main_view<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) -> R,
) -> R {
    visual
        .update_window(window, |root, window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main window view");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn poll_main(visual: &mut VisualTestContext, window: AnyWindowHandle, now: Duration) {
    with_main_view(visual, window, |view, _window, cx| {
        view.poll_at(now, cx);
    });
}

fn reconnecting_snapshot(identity: &str) -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Reconnecting,
        failure: None,
        retry_delay: None,
        identity: Some(identity.to_string()),
        address_generation: 0,
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: false,
        readiness_seen: true,
    })
}

fn assert_error_window(cx: &mut TestAppContext) {
    cx.update(start_app);
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 1);
    let window = windows[0];
    assert!(window.downcast::<ErrorDialog>().is_some());
    assert!(window.downcast::<MainWindow>().is_none());
    let mut visual = VisualTestContext::from_window(window, cx);
    support::draw(&mut visual);
    assert!(visual.debug_bounds(ERROR_DIALOG_QUIT_ID).is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::QUIT_ARIA_LABEL));
}

fn run_child_start_case(test_name: &str, child_case: &str, data_root: Option<&Path>) {
    let executable = std::env::current_exe().expect("current test executable");
    let mut command = Command::new(executable);
    command
        .args(["--exact", test_name])
        .env(CHILD_ENV_VAR, child_case)
        .env(RUST_BACKTRACE_ENV, RUST_BACKTRACE_OFF);
    match data_root {
        Some(root) => {
            command
                .env(LOCAL_APP_DATA_ENV, root)
                .env(XDG_DATA_HOME_ENV, root)
                .env(HOME_ENV, root)
                .env(SERVER_BINARY_ENV, root.join(MISSING_SERVER_BINARY_NAME));
        }
        None => {
            command
                .env(LOCAL_APP_DATA_ENV, "")
                .env(XDG_DATA_HOME_ENV, "")
                .env(HOME_ENV, "");
        }
    }
    let output = command.output().expect("run child test process");
    assert!(
        output.status.success(),
        "child failed ({test_name})\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn hold_lock_child() {
    let home = PathBuf::from(std::env::var_os(CHILD_HOME_ENV_VAR).expect("test home env"));
    let _guard = match second_start::check_start(&home) {
        StartOutcome::First(guard) => guard,
        StartOutcome::Second => panic!("expected first start, got second"),
        StartOutcome::TimedOut(message) => panic!("expected first start, timed out: {message}"),
        StartOutcome::Failed(message) => panic!("expected first start, failed: {message}"),
    };
    let mut stdout = std::io::stdout();
    writeln!(stdout, "{CHILD_LOCKED_LINE}").expect("write locked line");
    stdout.flush().expect("flush locked line");
    let mut line = String::new();
    loop {
        line.clear();
        match std::io::stdin().read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

fn assert_saved_placement(store: &FileStateStore, width: i32, height: i32) {
    let saved = store
        .load_window_placement()
        .expect("saved window placement");
    assert_eq!((saved.width, saved.height), (width, height));
    assert!(!saved.maximized);
}

#[gpui::test]
fn b3_a1_main_window_opens_before_server_reports_ready(cx: &mut TestAppContext) {
    let dir = TempDir::new("boot-window");
    let shell = support::spawn_unstarted_worker(dir.path());
    support::install_shell_runtime(
        cx,
        dir.path(),
        WINDOW_DEFAULT_WIDTH,
        WINDOW_DEFAULT_HEIGHT,
        shell,
    );
    // Register the quit observer so shutdown joins the background shell worker.
    cx.update(install_quit_observer);
    cx.update(open_main_window);
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 1);
    let window = windows[0];
    assert!(window.downcast::<MainWindow>().is_some());
    assert!(window.downcast::<ErrorDialog>().is_none());
    let mut visual = VisualTestContext::from_window(window, cx);
    poll_main(&mut visual, window, Duration::ZERO);
    let boot_tree = support::a11y_tree(&mut visual);
    assert!(boot_tree.contains(texts::APP_ICON_LABEL));
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_none());
    assert!(visual.debug_bounds(WELCOME_PENDING_ID).is_none());
    assert!(visual.debug_bounds(HOME_ADD_CONTROL_ID).is_none());
    assert!(visual.debug_bounds(DRAFT_VIEW_ID).is_none());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(reconnecting_snapshot(BOOT_ENV_ID), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    let reconnecting_tree = support::a11y_tree(&mut visual);
    assert!(!reconnecting_tree.contains(texts::APP_ICON_LABEL));
    assert!(visual.debug_bounds(RETRY_CONTROL_ID).is_some());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(support::connected_snapshot(BOOT_ENV_ID), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WELCOME_PENDING_ID).is_some());
    drop(visual);
    cx.update(|app| app.shutdown());
}

#[gpui::test]
fn b5_e3_a2_missing_data_folder_opens_error_window_before_main_window(cx: &mut TestAppContext) {
    if std::env::var(CHILD_ENV_VAR).as_deref() == Ok(CHILD_MISSING_DATA) {
        assert_error_window(cx);
        return;
    }
    run_child_start_case(TEST_MISSING_DATA_NAME, CHILD_MISSING_DATA, None);
}

#[gpui::test]
fn b5_e3_a2_missing_server_binary_opens_error_window_before_main_window(cx: &mut TestAppContext) {
    if std::env::var(CHILD_ENV_VAR).as_deref() == Ok(CHILD_MISSING_SERVER) {
        assert_error_window(cx);
        return;
    }
    let dir = TempDir::new("missing-server");
    run_child_start_case(
        TEST_MISSING_SERVER_NAME,
        CHILD_MISSING_SERVER,
        Some(dir.path()),
    );
}

fn open_tracked_error_window(cx: &mut TestAppContext) -> (Arc<AtomicUsize>, VisualTestContext) {
    let quit_calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&quit_calls);
    cx.update(|app| {
        open_error_window_with_quit(
            app,
            ErrorOrigin::Startup,
            STARTUP_FAILED_MESSAGE.to_string(),
            Arc::new(move |_app| {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
        );
    });
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 1);
    let window = windows[0];
    assert!(window.downcast::<ErrorDialog>().is_some());
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    support::draw(&mut visual);
    (quit_calls, visual)
}

#[gpui::test]
fn b5_e3_a2_error_window_quit_control_quits_app(cx: &mut TestAppContext) {
    let (quit_calls, mut visual) = open_tracked_error_window(cx);
    let quit = visual
        .debug_bounds(ERROR_DIALOG_QUIT_ID)
        .expect("quit button bounds");
    assert_eq!(quit_calls.load(Ordering::SeqCst), 0);
    visual.simulate_click(quit.center(), Modifiers::none());
    visual.run_until_parked();
    assert_eq!(quit_calls.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn b5_e3_a2_error_window_close_quits_app(cx: &mut TestAppContext) {
    let (quit_calls, mut visual) = open_tracked_error_window(cx);
    assert_eq!(quit_calls.load(Ordering::SeqCst), 0);
    assert!(visual.simulate_close());
    visual.run_until_parked();
    assert_eq!(quit_calls.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn b7_a4_main_window_poll_writes_due_placement_to_disk(cx: &mut TestAppContext) {
    let dir = TempDir::new("placement-poll");
    let store = FileStateStore::new(dir.path());
    let started = Instant::now();
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(initial_placement(None, None, None, &[])),
            Some(store.clone()),
            started,
        ));
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    assert!(store.load_window_placement().is_none());
    visual.simulate_resize(size(px(FIRST_RESIZE_WIDTH), px(FIRST_RESIZE_HEIGHT)));
    poll_main(&mut visual, window, Duration::ZERO);
    assert!(store.load_window_placement().is_none());
    let first_due = started.elapsed() + PLACEMENT_SAVE_DELAY + DUE_POLL_MARGIN;
    poll_main(&mut visual, window, first_due);
    assert!(dir.path().join(WINDOW_PLACEMENT_FILE).is_file());
    assert_saved_placement(
        &store,
        FIRST_RESIZE_WIDTH as i32,
        FIRST_RESIZE_HEIGHT as i32,
    );
    visual.simulate_resize(size(px(SECOND_RESIZE_WIDTH), px(SECOND_RESIZE_HEIGHT)));
    poll_main(&mut visual, window, Duration::ZERO);
    assert_saved_placement(
        &store,
        FIRST_RESIZE_WIDTH as i32,
        FIRST_RESIZE_HEIGHT as i32,
    );
    let second_due = started.elapsed() + PLACEMENT_SAVE_DELAY + DUE_POLL_MARGIN;
    poll_main(&mut visual, window, second_due);
    assert_saved_placement(
        &store,
        SECOND_RESIZE_WIDTH as i32,
        SECOND_RESIZE_HEIGHT as i32,
    );
}

#[gpui::test]
fn b57_a31_forced_end_and_immediate_start_opens_main_window(cx: &mut TestAppContext) {
    if std::env::var(CHILD_ENV_VAR).as_deref() == Ok(CHILD_HOLD_LOCK) {
        hold_lock_child();
        return;
    }
    let dir = TempDir::new("forced-end");
    let mut holder = LockedChild::spawn(dir.path());
    holder.wait_until_locked(CHILD_WAIT_LIMIT);
    holder.kill_now();
    let guard = match second_start::check_start(dir.path()) {
        StartOutcome::First(guard) => guard,
        StartOutcome::Second => panic!("expected first start after forced end, got second"),
        StartOutcome::TimedOut(message) => {
            panic!("expected first start after forced end, timed out: {message}")
        }
        StartOutcome::Failed(message) => {
            panic!("expected first start after forced end, failed: {message}")
        }
    };
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(initial_placement(None, None, None, &[])),
            Some(FileStateStore::new(dir.path())),
            Instant::now(),
        ));
    });
    cx.update(open_main_window);
    cx.update(|app| second_start::start_poll(app, guard));
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 1);
    let window = windows[0];
    assert!(window.downcast::<MainWindow>().is_some());
    assert!(window.downcast::<ErrorDialog>().is_none());
    let mut visual = VisualTestContext::from_window(window, cx);
    support::draw(&mut visual);
    assert_eq!(
        visual.window_title().as_deref(),
        Some(texts::APP_DISPLAY_NAME)
    );
}

fn label_values(tree_json: &str) -> Vec<String> {
    let parsed: Value = serde_json::from_str(tree_json).expect("valid a11y tree json");
    let nodes = parsed
        .get("nodes")
        .and_then(Value::as_object)
        .expect("a11y nodes map");
    let mut values = Vec::new();
    for node in nodes.values() {
        if node.pointer("/aria/role").and_then(Value::as_str) != Some(LABEL_ROLE) {
            continue;
        }
        let label = node.pointer("/aria/label").and_then(Value::as_str);
        let value = node.pointer("/aria/value").and_then(Value::as_str);
        assert_eq!(
            label, value,
            "Label node aria label and value differ: {node}"
        );
        let text = value.expect("Label node missing aria value");
        assert!(!text.is_empty(), "Label node has empty aria value: {node}");
        values.push(text.to_string());
    }
    values
}

fn has_role(tree_json: &str, target_role: &str) -> bool {
    let parsed: Value = serde_json::from_str(tree_json).expect("valid a11y tree json");
    parsed
        .get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(serde_json::Map::values)
        .any(|node| node.pointer("/aria/role").and_then(Value::as_str) == Some(target_role))
}

fn expected_log_folder_line() -> String {
    match app_data_dir() {
        Ok(state_home) => format!("Log files: {}", log_folder(&state_home).display()),
        Err(_) => UNAVAILABLE_LOG_FOLDER_TEXT.to_string(),
    }
}

#[gpui::test]
fn b5_e3_b70_a2_error_window_exposes_heading_and_message_to_screen_reader(cx: &mut TestAppContext) {
    cx.update(|app| {
        open_error_window(
            app,
            ErrorOrigin::Startup,
            STARTUP_FAILURE_MESSAGE.to_string(),
        );
    });
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 1);
    let mut visual = VisualTestContext::from_window(windows[0], cx);
    support::activate(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    let labels = label_values(&tree);
    let heading = texts::error_heading(ErrorOrigin::Startup);
    let log_line = expected_log_folder_line();
    assert!(
        labels.iter().any(|item| item == heading),
        "error heading missing from accessibility labels: {labels:?}"
    );
    assert!(
        labels.iter().any(|item| item == STARTUP_FAILURE_MESSAGE),
        "error message missing from accessibility labels: {labels:?}"
    );
    assert!(
        labels.iter().any(|item| item == &log_line),
        "log folder line missing from accessibility labels: {labels:?}"
    );
    assert!(
        tree.contains(texts::QUIT_ARIA_LABEL),
        "quit control missing from accessibility tree: {tree}"
    );
    assert!(
        !has_role(&tree, ALERT_ROLE),
        "error dialog should not add Alert role: {tree}"
    );
}

#[gpui::test]
fn b5_e3_b70_error_window_keeps_600_char_two_line_reason_in_full(cx: &mut TestAppContext) {
    let first = "a".repeat(MEDIUM_ERROR_FIRST_LINE_CHARS);
    let second = "b".repeat(MEDIUM_ERROR_SECOND_LINE_CHARS);
    let raw = format!("{first}\r\n{second}");
    let expected = format!("{first}\n{second}");
    assert_eq!(expected.chars().count(), MEDIUM_ERROR_TOTAL_CHARS);
    assert_eq!(prepare_display_text(&raw), expected);
    cx.update(|app| {
        open_error_window(app, ErrorOrigin::Running, raw);
    });
    cx.run_until_parked();
    let mut visual = VisualTestContext::from_window(cx.windows()[0], cx);
    support::activate(&mut visual);
    let labels = label_values(&support::a11y_tree(&mut visual));
    assert_labels_contain(
        &labels,
        &[texts::error_heading(ErrorOrigin::Running), &expected],
        "600-char two-line error window",
    );
}

#[gpui::test]
fn b5_e3_b70_error_window_caps_3000_char_reason_and_keeps_quit_in_view(cx: &mut TestAppContext) {
    let raw = format!(
        "server\u{0000}error\u{001B}[31m\r\n{}",
        "word ".repeat(LONG_ERROR_WORD_REPEATS)
    );
    let expected = prepare_display_text(&raw);
    assert!(expected.chars().count() <= ERROR_DISPLAY_MAX_CHARS);
    assert_eq!(expected.lines().last(), Some(ERROR_DISPLAY_TRUNCATED_LINE));
    assert!(!expected.chars().any(|ch| ch.is_control() && ch != '\n'));
    let quit_calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&quit_calls);
    cx.update(|app| {
        open_error_window_with_quit(
            app,
            ErrorOrigin::Running,
            raw,
            Arc::new(move |_app| {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
        );
    });
    cx.run_until_parked();
    let mut visual = VisualTestContext::from_window(cx.windows()[0], cx);
    support::activate(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    let labels = label_values(&tree);
    assert_labels_contain(
        &labels,
        &[texts::error_heading(ErrorOrigin::Running), &expected],
        "3000-char error window",
    );
    assert!(!tree.contains('\u{0000}') && !tree.contains('\u{001B}'));
    let viewport = visual.update(|window, _| window.viewport_size());
    let quit = visual
        .debug_bounds(ERROR_DIALOG_QUIT_ID)
        .expect("quit button bounds");
    assert!(
        quit.origin.x >= px(0.0)
            && quit.origin.y >= px(0.0)
            && quit.right() <= viewport.width
            && quit.bottom() <= viewport.height,
        "quit bounds {quit:?} outside viewport {viewport:?}"
    );
    visual.simulate_click(quit.center(), Modifiers::none());
    visual.run_until_parked();
    assert_eq!(quit_calls.load(Ordering::SeqCst), 1);
}

fn failed_connection_snapshot(identity: &str) -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Failed,
        failure: Some(ClientError::protocol_with(
            FailureReason::EnvironmentMismatch,
            "environment mismatch",
        )),
        retry_delay: None,
        address_generation: 0,
        identity: Some(identity.to_string()),
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: false,
        readiness_seen: true,
    })
}

fn assert_labels_contain(labels: &[String], expected: &[&str], context: &str) {
    for text in expected {
        assert!(
            labels.iter().any(|item| item == text),
            "{context}: missing label {text:?} in {labels:?}"
        );
    }
}

fn open_boot_window(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let shell = support::spawn_unstarted_worker(dir.path());
    support::install_shell_runtime(
        cx,
        dir.path(),
        WINDOW_DEFAULT_WIDTH,
        WINDOW_DEFAULT_HEIGHT,
        shell,
    );
    cx.update(install_quit_observer);
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let visual = VisualTestContext::from_window(window, cx);
    (dir, window, visual)
}

#[gpui::test]
fn b3_b4_b70_boot_and_connection_views_expose_text_labels_to_screen_reader(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_boot_window(cx, "boot-connection-labels");
    let step = MigrationReport::Step {
        step_number: MIGRATION_STEP_NUMBER,
        step_count: MIGRATION_STEP_COUNT,
        long_step: false,
    };
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(ShellEvent::Migration(step), Duration::ZERO, cx);
        view.poll_at(Duration::from_secs(MIGRATION_ELAPSED_SECS), cx);
    });
    let boot_labels = label_values(&support::a11y_tree(&mut visual));
    let expected_step = texts::migration_step_text(MIGRATION_STEP_NUMBER, MIGRATION_STEP_COUNT);
    assert_labels_contain(
        &boot_labels,
        &[texts::BOOT_STARTING_TEXT, &expected_step],
        "boot view",
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(failed_connection_snapshot(BOOT_ENV_ID), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    let connection_labels = label_values(&support::a11y_tree(&mut visual));
    assert_labels_contain(
        &connection_labels,
        &[
            texts::CONNECTION_HEADING,
            texts::connection_state_text(ConnectionState::Failed),
            texts::failure_reason_text(FailureReason::EnvironmentMismatch),
        ],
        "connection view",
    );
    drop(visual);
    cx.update(|app| app.shutdown());
}
