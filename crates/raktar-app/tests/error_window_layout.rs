//! Window layout tests for the fatal startup error dialog. Spec 08 B5, E3, A2, B60.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use gpui::{
    AppContext, Bounds, Modifiers, Pixels, Size, TestAppContext, VisualTestContext, WindowBounds,
    WindowOptions, px, size,
};
use raktar_app::error_notice::{ERROR_DISPLAY_TRUNCATED_LINE, ErrorOrigin, prepare_display_text};
use raktar_app::error_window::{
    ERROR_DIALOG_HEADING_ID, ERROR_DIALOG_LOG_FOLDER_ID, ERROR_DIALOG_MESSAGE_ID,
    ERROR_DIALOG_QUIT_ID, ERROR_MESSAGE_MIN_HEIGHT, ErrorDialog, QuitAction,
};
use raktar_app::main_window::{MainWindow, start_app};
use raktar_app::server_binary::{SERVER_BINARY_ENV, ServerBinaryError};
use raktar_app::texts;
use raktar_app::theme::{ERROR_DIALOG_HEIGHT, ERROR_DIALOG_WIDTH, Theme};

const LONG_CAUSE_TEXT: &str = "The local server could not start because the binary path was missing \
on disk after startup validation checked the override setting and verified the expected folder \
location for the service executable.";
const WRAPPING_LOG_PATH: &str = "Log files: /state-home/app-window-run-fatal-startup/\
deep-nested-state-folder/sub-folder-one/raktar-code/logs";
const OVERFLOW_CAUSE_PREFIX: &str = "fatal startup detail: ";
const OVERFLOW_LOG_PATH_SEGMENTS: usize = 12;
const OVERFLOW_CAUSE_REPEATS: usize = 600;
const COMPACT_WINDOW_WIDTH: f32 = 420.0;
const COMPACT_WINDOW_HEIGHT: f32 = 180.0;
const ZERO_PX: f32 = 0.0;

const CHILD_ENV_VAR: &str = "RAKTAR_TEST_ERROR_LAYOUT_CHILD";
const CHILD_MISSING_SERVER: &str = "missing-server-long-path";
const LOCAL_APP_DATA_ENV: &str = "LOCALAPPDATA";
const XDG_DATA_HOME_ENV: &str = "XDG_DATA_HOME";
const HOME_ENV: &str = "HOME";
const RUST_BACKTRACE_ENV: &str = "RUST_BACKTRACE";
const RUST_BACKTRACE_OFF: &str = "0";
const MISSING_SERVER_BINARY_NAME: &str = "missing-raktar-server.exe";
const NESTED_DATA_DIR_A: &str = "fatal-startup-layout-proof";
const NESTED_DATA_DIR_B: &str = "very-long-localappdata-folder-name";
const NESTED_DATA_DIR_C: &str = "nested-state-home-segment";
const REAL_START_TEST_NAME: &str =
    "b5_e3_a2_fatal_start_missing_server_shows_cause_bounds_and_quit";

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-error-layout-{name}-{}-{id}",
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

fn assert_inside_viewport(label: &str, bounds: Bounds<Pixels>, viewport: Size<Pixels>) {
    assert!(
        bounds.size.width > px(ZERO_PX) && bounds.size.height > px(ZERO_PX),
        "{label} has empty bounds {bounds:?}"
    );
    assert!(
        bounds.origin.x >= px(ZERO_PX)
            && bounds.origin.y >= px(ZERO_PX)
            && bounds.right() <= viewport.width
            && bounds.bottom() <= viewport.height,
        "{label} bounds {bounds:?} outside viewport {viewport:?}"
    );
}

fn open_dialog_window(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    message: String,
    log_folder: String,
    on_quit: QuitAction,
) -> VisualTestContext {
    cx.update(|app| app.set_global(Theme::light()));
    let window_size = size(px(width), px(height));
    cx.update(|app| {
        let bounds = Bounds::centered(None, window_size, app);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        let opened = app.open_window(options, move |_window, cx| {
            cx.new(move |cx| {
                ErrorDialog::with_quit(message, ErrorOrigin::Startup, on_quit, cx)
                    .with_log_folder(log_folder)
            })
        });
        app.spawn(async move |_cx| {
            let _handle = opened.await.expect("open error dialog window");
        })
        .detach();
    });
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 1);
    let mut visual = VisualTestContext::from_window(windows[0], cx);
    support::activate(&mut visual);
    support::draw(&mut visual);
    visual
}

fn tracked_quit() -> (Arc<AtomicUsize>, QuitAction) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let action: QuitAction = Arc::new(move |_app| {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    (calls, action)
}

fn overflow_log_path() -> String {
    let repeated = (0..OVERFLOW_LOG_PATH_SEGMENTS)
        .map(|index| format!("nested-log-folder-segment-{index:02}"))
        .collect::<Vec<_>>()
        .join("/");
    format!("Log files: /state-home/{repeated}/raktar-code/logs")
}

#[gpui::test]
fn b5_e3_a2_error_window_shows_long_cause_and_wrapping_log_path(cx: &mut TestAppContext) {
    let (_calls, on_quit) = tracked_quit();
    let mut visual = open_dialog_window(
        cx,
        ERROR_DIALOG_WIDTH,
        ERROR_DIALOG_HEIGHT,
        LONG_CAUSE_TEXT.to_string(),
        WRAPPING_LOG_PATH.to_string(),
        on_quit,
    );
    let viewport = visual.update(|window, _| window.viewport_size());
    let heading = visual
        .debug_bounds(ERROR_DIALOG_HEADING_ID)
        .expect("heading bounds");
    let message = visual
        .debug_bounds(ERROR_DIALOG_MESSAGE_ID)
        .expect("cause text bounds");
    let log_folder = visual
        .debug_bounds(ERROR_DIALOG_LOG_FOLDER_ID)
        .expect("log folder bounds");
    let quit = visual
        .debug_bounds(ERROR_DIALOG_QUIT_ID)
        .expect("quit button bounds");
    assert_inside_viewport("heading", heading, viewport);
    assert_inside_viewport("cause text", message, viewport);
    assert_inside_viewport("log folder", log_folder, viewport);
    assert_inside_viewport("quit button", quit, viewport);
    assert!(
        message.size.height >= px(ERROR_MESSAGE_MIN_HEIGHT),
        "cause text height {:?} below minimum {ERROR_MESSAGE_MIN_HEIGHT}",
        message.size.height
    );
    assert!(heading.bottom() <= message.origin.y);
    assert!(message.bottom() <= log_folder.origin.y);
    assert!(log_folder.bottom() <= quit.origin.y);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(LONG_CAUSE_TEXT));
    assert!(tree.contains(texts::QUIT_ARIA_LABEL));
}

#[gpui::test]
fn b5_e3_a2_error_window_overflow_keeps_cause_visible_and_quit_in_view(cx: &mut TestAppContext) {
    let raw = format!(
        "{OVERFLOW_CAUSE_PREFIX}{}",
        "word ".repeat(OVERFLOW_CAUSE_REPEATS)
    );
    let expected = prepare_display_text(&raw);
    assert!(expected.ends_with(ERROR_DISPLAY_TRUNCATED_LINE));
    let (calls, on_quit) = tracked_quit();
    let mut visual = open_dialog_window(
        cx,
        ERROR_DIALOG_WIDTH,
        ERROR_DIALOG_HEIGHT,
        raw,
        overflow_log_path(),
        on_quit,
    );
    let viewport = visual.update(|window, _| window.viewport_size());
    let message = visual
        .debug_bounds(ERROR_DIALOG_MESSAGE_ID)
        .expect("cause text bounds");
    let quit = visual
        .debug_bounds(ERROR_DIALOG_QUIT_ID)
        .expect("quit button bounds");
    assert_inside_viewport("cause text", message, viewport);
    assert_inside_viewport("quit button", quit, viewport);
    assert!(message.size.height >= px(ERROR_MESSAGE_MIN_HEIGHT));
    assert!(message.bottom() <= quit.origin.y);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(OVERFLOW_CAUSE_PREFIX));
    assert!(tree.contains(ERROR_DISPLAY_TRUNCATED_LINE));
    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    visual.simulate_click(quit.center(), Modifiers::none());
    visual.run_until_parked();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn b5_e3_a2_error_window_compact_height_shrinks_log_path_before_cause(cx: &mut TestAppContext) {
    let (_calls, on_quit) = tracked_quit();
    let mut visual = open_dialog_window(
        cx,
        COMPACT_WINDOW_WIDTH,
        COMPACT_WINDOW_HEIGHT,
        LONG_CAUSE_TEXT.to_string(),
        overflow_log_path(),
        on_quit,
    );
    let viewport = visual.update(|window, _| window.viewport_size());
    let message = visual
        .debug_bounds(ERROR_DIALOG_MESSAGE_ID)
        .expect("cause text bounds");
    let quit = visual
        .debug_bounds(ERROR_DIALOG_QUIT_ID)
        .expect("quit button bounds");
    assert_inside_viewport("cause text", message, viewport);
    assert_inside_viewport("quit button", quit, viewport);
    assert!(
        message.size.height >= px(ERROR_MESSAGE_MIN_HEIGHT),
        "cause text collapsed in compact window: {message:?}"
    );
    assert!(message.bottom() <= quit.origin.y);
}

fn assert_real_fatal_start_error_window(cx: &mut TestAppContext) {
    cx.update(start_app);
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 1);
    let window = windows[0];
    assert!(window.downcast::<ErrorDialog>().is_some());
    assert!(window.downcast::<MainWindow>().is_none());
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    support::draw(&mut visual);
    let viewport = visual.update(|window, _| window.viewport_size());
    let message = visual
        .debug_bounds(ERROR_DIALOG_MESSAGE_ID)
        .expect("cause text bounds");
    let log_folder = visual
        .debug_bounds(ERROR_DIALOG_LOG_FOLDER_ID)
        .expect("log folder bounds");
    let quit = visual
        .debug_bounds(ERROR_DIALOG_QUIT_ID)
        .expect("quit button bounds");
    assert_inside_viewport("cause text", message, viewport);
    assert_inside_viewport("log folder", log_folder, viewport);
    assert_inside_viewport("quit button", quit, viewport);
    assert!(message.size.height >= px(ERROR_MESSAGE_MIN_HEIGHT));
    let expected_cause = ServerBinaryError::OverrideNotFound(PathBuf::new()).message();
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(expected_cause));
    assert!(tree.contains(texts::QUIT_ARIA_LABEL));
}

#[gpui::test]
fn b5_e3_a2_fatal_start_missing_server_shows_cause_bounds_and_quit(cx: &mut TestAppContext) {
    if std::env::var(CHILD_ENV_VAR).as_deref() == Ok(CHILD_MISSING_SERVER) {
        assert_real_fatal_start_error_window(cx);
        return;
    }
    let dir = TempDir::new("fatal-start-real");
    let nested = dir
        .path()
        .join(NESTED_DATA_DIR_A)
        .join(NESTED_DATA_DIR_B)
        .join(NESTED_DATA_DIR_C);
    fs::create_dir_all(&nested).expect("create nested data dir");
    let executable = std::env::current_exe().expect("current test executable");
    let output = Command::new(executable)
        .args(["--exact", REAL_START_TEST_NAME])
        .env(CHILD_ENV_VAR, CHILD_MISSING_SERVER)
        .env(RUST_BACKTRACE_ENV, RUST_BACKTRACE_OFF)
        .env(LOCAL_APP_DATA_ENV, &nested)
        .env(XDG_DATA_HOME_ENV, &nested)
        .env(HOME_ENV, &nested)
        .env(SERVER_BINARY_ENV, nested.join(MISSING_SERVER_BINARY_NAME))
        .output()
        .expect("run fatal start child test");
    assert!(
        output.status.success(),
        "child failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
