mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Modifiers, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, Window, point, px,
};
use raktar_app::file_preview_lines::column_width;
use raktar_app::file_preview_texts;
use raktar_app::file_preview_view::{
    FILE_PREVIEW_COPY_ID, FILE_PREVIEW_EMPTY_ID, FILE_PREVIEW_ERROR_ID, FILE_PREVIEW_LAST_LINE_ID,
    FILE_PREVIEW_LIMIT_ID, FILE_PREVIEW_LINE_NUMBER_ID, FILE_PREVIEW_LINE_TEXT_ID,
    FILE_PREVIEW_LINES_ID, FILE_PREVIEW_MARKED_LINE_ID, FILE_PREVIEW_WRAP_ID, preview_line_font,
};
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::theme;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_model::WorkPanelTab;
use raktar_client::{CatalogPhase, ClientError, FileContentResult, ThreadPhase};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::json;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const REQUESTED_FRAME_LIMIT: usize = 8;
const SHORT_TARGET_FRAME_LIMIT: usize = 4;
const SHORT_LINE_COUNT: usize = 400;
const SHORT_LINE_LENGTH: usize = 16;
const PREVIEW_LINE_HEIGHT: f32 = 18.0;
const PANEL_WINDOW_WIDTH: i32 = 1100;
const PANEL_WINDOW_HEIGHT: i32 = 700;
const CENTER_TEST_WINDOW_HEIGHT: i32 = 1400;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-file-preview-{name}-{}-{id}",
            std::process::id()
        ));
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

fn toggle_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-alt-b"
    } else {
        "ctrl-alt-b"
    }
}

fn with_main_view<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut gpui::Context<MainWindow>) -> R,
) -> R {
    visual
        .update_window(window, |root, window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main view");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn catalog(root: &str) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Work".to_string(),
            workspace_root: root.to_string(),
            updated_at: None,
        }]
        .into(),
        threads: vec![
            ThreadRow::plain("t1", "p1", "Alpha"),
            ThreadRow::plain("t2", "p1", "Beta"),
        ]
        .into(),
    }
}

fn thread_data(thread_id: &str) -> ThreadData {
    ThreadData {
        thread_id: thread_id.to_string(),
        revision: 0,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: None,
        note: None,
        projection: None,
        item_overrides: None,
    }
}

fn switch_thread(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    thread_id: &str,
    root: &str,
) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: thread_id.to_string(),
            },
            window,
            cx,
        );
        view.apply_catalog_data(catalog(root), cx);
        view.apply_thread_data(Some(thread_data(thread_id)), cx);
    });
    support::draw(visual);
}

fn open_panel(
    cx: &mut TestAppContext,
    name: &str,
    root: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    open_panel_sized(cx, name, root, PANEL_WINDOW_WIDTH, PANEL_WINDOW_HEIGHT)
}

fn open_panel_sized(
    cx: &mut TestAppContext,
    name: &str,
    root: &str,
    width: i32,
    height: i32,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    let placement = Placement {
        x: 0,
        y: 0,
        width,
        height,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        install_quit_observer(app);
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        view.apply_catalog_data(catalog(root), cx);
        view.apply_thread_data(Some(thread_data("t1")), cx);
    });
    support::draw(&mut visual);
    support::press(&mut visual, toggle_key());
    support::draw(&mut visual);
    (dir, window, visual)
}

fn preview_read_number(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    file_path: &str,
) -> u64 {
    let state = with_main_view(visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    state
        .tabs()
        .iter()
        .find_map(|tab| match tab {
            WorkPanelTab::Preview {
                file_path: path,
                preview,
                ..
            } if path == file_path => Some(preview.read_number),
            _ => None,
        })
        .expect("preview tab")
}

fn open_preview(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    path: &str,
    line: Option<u32>,
) -> u64 {
    with_main_view(visual, window, |view, window, cx| {
        view.open_work_panel_preview(path, line, window, cx);
    });
    support::draw(visual);
    preview_read_number(visual, window, path)
}

fn apply_result(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    read_number: u64,
    result: Result<FileContentResult, ClientError>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_work_panel_preview_result(read_number, result, cx);
    });
    support::draw(visual);
}

fn apply_result_undrawn(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    read_number: u64,
    result: Result<FileContentResult, ClientError>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_work_panel_preview_result(read_number, result, cx);
    });
}

fn text_result(path: &str, contents: &str, truncated: bool) -> FileContentResult {
    FileContentResult {
        file_path: path.to_string(),
        contents: contents.to_string(),
        size_in_bytes: contents.len() as u64,
        is_truncated: truncated,
        is_read_only: None,
    }
}

fn server_error(reason: &str, resolved_path: Option<&str>) -> ClientError {
    let mut details = serde_json::Map::new();
    details.insert("reason".to_string(), json!(reason));
    if let Some(path) = resolved_path {
        details.insert("resolved_path".to_string(), json!(path));
    }
    ClientError::server(
        ErrorPayload::new(ErrorTag::InvalidRequest, "the file could not be read")
            .with_details(details),
    )
}

fn click_selector(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    let x = bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0;
    let y = bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0;
    visual.simulate_click(point(px(x), px(y)), Modifiers::none());
    support::draw(visual);
}

fn numbered_file(lines: usize, line_len: usize) -> String {
    (1..=lines)
        .map(|index| {
            let prefix = format!("line {index} ");
            let pad = line_len.saturating_sub(prefix.len());
            format!("{prefix}{}", "a".repeat(pad))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn wheel_preview(visual: &mut VisualTestContext, x: f32, y: f32) {
    let bounds = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let position = bounds.center();
    visual.simulate_mouse_move(position, None::<gpui::MouseButton>, Modifiers::none());
    visual.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(x), px(y))),
        ..Default::default()
    });
    support::draw(visual);
}

fn wheel_preview_to_end(visual: &mut VisualTestContext) {
    for _ in 0..500 {
        if visual.debug_bounds(FILE_PREVIEW_LAST_LINE_ID).is_some() {
            return;
        }
        wheel_preview(visual, 0.0, -8_000.0);
    }
    assert!(
        visual.debug_bounds(FILE_PREVIEW_LAST_LINE_ID).is_some(),
        "the last line must come into view"
    );
}

fn assert_inside(inner: gpui::Bounds<gpui::Pixels>, outer: gpui::Bounds<gpui::Pixels>) {
    assert!(inner.origin.y.as_f32() >= outer.origin.y.as_f32() - 0.5);
    assert!(
        inner.origin.y.as_f32() + inner.size.height.as_f32()
            <= outer.origin.y.as_f32() + outer.size.height.as_f32() + 0.5
    );
}

fn assert_no_frame_request(visual: &mut VisualTestContext) {
    let requested = visual.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.simulate_next_frame(cx)
    });
    assert_eq!(requested, 0);
}

fn open_short_line_target(
    cx: &mut TestAppContext,
    name: &str,
    target_line: u32,
) -> (TempDir, VisualTestContext) {
    let (dir, window, mut visual) = open_panel(cx, name, "/work");
    let read = open_preview(&mut visual, window, "docs/short.txt", Some(target_line));
    let contents = numbered_file(SHORT_LINE_COUNT, SHORT_LINE_LENGTH);
    apply_result_undrawn(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/short.txt", &contents, false)),
    );
    support::draw_requested_frames(&mut visual, SHORT_TARGET_FRAME_LIMIT);
    (dir, visual)
}

#[gpui::test]
fn b17_b18_b19_b20_b21_b22_a4_preview_shows_text_wrap_copy_and_limit(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "loaded", "/work");
    let read = open_preview(&mut visual, window, "src/main.rs", Some(2));
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result(
            "src/main.rs",
            "fn main() {\n    let x = 1;\n}\n",
            false,
        )),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_COPY_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_WRAP_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_LIMIT_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("fn main"));
    click_selector(&mut visual, FILE_PREVIEW_WRAP_ID);
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    let preview = state.tabs()[0].file_preview().expect("preview");
    assert!(!preview.wrap_on);
    click_selector(&mut visual, FILE_PREVIEW_COPY_ID);
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("fn main() {\n    let x = 1;\n}\n".to_string())
    );
    assert!(support::a11y_tree(&mut visual).contains(file_preview_texts::COPIED_LABEL));
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    support::draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains(file_preview_texts::COPY_CONTENTS_LABEL));
}

#[gpui::test]
fn b20_b21_e4_e5_e18_truncated_and_empty_hide_copy(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "limit", "/work");
    let read = open_preview(&mut visual, window, "big.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("big.txt", "large", true)),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_LIMIT_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_COPY_ID).is_none());
    assert!(support::a11y_tree(&mut visual).contains(file_preview_texts::LIMIT_NOTICE_TEXT));
    let next = preview_read_number(&mut visual, window, "big.txt");
    apply_result(
        &mut visual,
        window,
        next,
        Ok(text_result("big.txt", "", false)),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_EMPTY_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_COPY_ID).is_none());
    assert!(support::a11y_tree(&mut visual).contains(file_preview_texts::EMPTY_FILE_TEXT));
}

#[gpui::test]
fn b14_b15_b16_b19_b72_a29_repeat_reference_updates_target_and_drops_late_reply(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_panel(cx, "repeat", "/work");
    let first = open_preview(&mut visual, window, "src/a.txt", Some(1));
    apply_result(
        &mut visual,
        window,
        first,
        Ok(text_result("src/a.txt", "one\ntwo\nthree\n", false)),
    );
    let second = open_preview(&mut visual, window, "src/a.txt", None);
    assert!(second > first);
    assert_eq!(
        with_main_view(&mut visual, window, |view, _window, _cx| {
            view.current_work_panel_state().tabs().len()
        }),
        1
    );
    apply_result(
        &mut visual,
        window,
        first,
        Ok(text_result("src/a.txt", "stale", false)),
    );
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    let preview = state.tabs()[0].file_preview().expect("preview");
    assert!(preview.text.is_none());
    assert!(preview.error.is_some());
    apply_result(
        &mut visual,
        window,
        second,
        Ok(text_result("src/a.txt", "one\ntwo\nthree\nfour\n", false)),
    );
    let third = open_preview(&mut visual, window, "src/a.txt", Some(99));
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    assert_eq!(state.tabs()[0].preview_line_target(), Some(99));
    apply_result(
        &mut visual,
        window,
        third,
        Ok(text_result("src/a.txt", "new\n", false)),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_some());
}

#[gpui::test]
fn b23_e1_e2_e3_e6_e7_error_view_shows_reason_paths_and_no_old_text(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "error", "/work");
    let read = open_preview(&mut visual, window, "src/missing.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/missing.txt", "secret-old-text", false)),
    );
    assert!(support::a11y_tree(&mut visual).contains("secret-old-text"));
    let read = open_preview(&mut visual, window, "src/missing.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Err(server_error("not-a-file", None)),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_ERROR_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_preview_texts::REASON_NOT_A_FILE_TEXT));
    assert!(tree.contains("src/missing.txt"));
    assert!(tree.contains("/work"));
    assert!(!tree.contains("secret-old-text"));
    let read = open_preview(&mut visual, window, "src/link.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Err(server_error(
            "path-resolves-outside-folder",
            Some("/other/link.txt"),
        )),
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_preview_texts::REASON_PATH_RESOLVES_OUTSIDE_FOLDER_TEXT));
    assert!(tree.contains("/other/link.txt"));
    let read = open_preview(&mut visual, window, "outside.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Err(server_error("path-outside-folder", None)),
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_preview_texts::REASON_PATH_OUTSIDE_FOLDER_TEXT));
    assert!(!tree.contains(&file_preview_texts::attempted_path_text("outside.txt")));
}

#[gpui::test]
fn b72_a29_late_reply_is_dropped_after_close_thread_and_folder_change(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "stale", "/work");
    let read = open_preview(&mut visual, window, "src/close.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/close.txt", "closed-first", false)),
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        view.close_work_panel_tab(0, window, cx);
    });
    support::draw(&mut visual);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/close.txt", "closed-late", false)),
    );
    assert_eq!(
        with_main_view(&mut visual, window, |view, _window, _cx| {
            view.current_work_panel_state().tabs().len()
        }),
        0
    );
    let read = open_preview(&mut visual, window, "src/thread.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/thread.txt", "thread-old", false)),
    );
    let pending = open_preview(&mut visual, window, "src/thread.txt", None);
    switch_thread(&mut visual, window, "t2", "/work");
    apply_result(
        &mut visual,
        window,
        pending,
        Ok(text_result("src/thread.txt", "thread-inactive", false)),
    );
    switch_thread(&mut visual, window, "t1", "/work");
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    let refreshed = state.tabs()[0].file_preview().expect("preview").read_number;
    assert!(refreshed > pending);
    assert!(
        state.tabs()[0]
            .file_preview()
            .expect("preview")
            .text
            .is_none()
    );
    apply_result(
        &mut visual,
        window,
        pending,
        Ok(text_result("src/thread.txt", "thread-stale", false)),
    );
    apply_result(
        &mut visual,
        window,
        refreshed,
        Ok(text_result("src/thread.txt", "thread-new", false)),
    );
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    assert_eq!(
        state.tabs()[0]
            .file_preview()
            .and_then(|preview| preview.text.as_ref())
            .map(|text| text.contents.as_ref()),
        Some("thread-new")
    );
    let before_folder = state.tabs()[0].file_preview().expect("preview").read_number;
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog("/other"), cx);
    });
    support::draw(&mut visual);
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    let after_folder = state.tabs()[0].file_preview().expect("preview").read_number;
    assert!(after_folder > before_folder);
    apply_result(
        &mut visual,
        window,
        before_folder,
        Ok(text_result("src/thread.txt", "folder-stale", false)),
    );
    apply_result(
        &mut visual,
        window,
        after_folder,
        Ok(text_result("src/thread.txt", "folder-new", false)),
    );
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    assert_eq!(
        state.tabs()[0]
            .file_preview()
            .and_then(|preview| preview.text.as_ref())
            .map(|text| text.contents.as_ref()),
        Some("folder-new")
    );
}

#[gpui::test]
fn b17_b23_e1_no_shell_preview_shows_the_error_state(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "no-shell", "/work");
    let _read = open_preview(&mut visual, window, "src/a.txt", None);
    assert!(visual.debug_bounds(FILE_PREVIEW_ERROR_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_none());
    assert!(visual.debug_bounds(FILE_PREVIEW_COPY_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_preview_texts::REASON_FILE_ACCESS_FAILED_TEXT));
    assert!(tree.contains("src/a.txt"));
    assert!(tree.contains("/work"));
}

#[gpui::test]
fn p2_b19_b22_four_hundred_lines_scroll_and_line_target(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "long-file", "/work");
    let read = open_preview(&mut visual, window, "src/long.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/long.txt", &numbered_file(400, 16), false)),
    );
    wheel_preview_to_end(&mut visual);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let last = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("last line");
    assert_inside(last, view);
    let next = open_preview(&mut visual, window, "src/long.txt", Some(250));
    apply_result(
        &mut visual,
        window,
        next,
        Ok(text_result("src/long.txt", &numbered_file(400, 16), false)),
    );
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 250");
    assert_inside(marked, view);
    assert!(support::a11y_tree(&mut visual).contains("line 250"));
}

#[gpui::test]
fn p4_b22_wrapped_long_file_reaches_the_last_line(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "wrapped-long", "/work");
    let read = open_preview(&mut visual, window, "docs/long.txt", None);
    let contents = numbered_file(400, 2_000);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/long.txt", &contents, false)),
    );
    wheel_preview_to_end(&mut visual);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let last = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("last wrapped line");
    assert!(
        last.origin.y.as_f32() + last.size.height.as_f32()
            <= view.origin.y.as_f32() + view.size.height.as_f32() + 0.5
    );
    assert!(last.origin.y.as_f32() + last.size.height.as_f32() > view.origin.y.as_f32());
}

#[gpui::test]
fn p4_b22_wrap_off_long_line_scrolls_sideways(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "sideways", "/work");
    let read = open_preview(&mut visual, window, "docs/long.txt", None);
    let contents = format!("line one {}", "b".repeat(2_000));
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/long.txt", &contents, false)),
    );
    click_selector(&mut visual, FILE_PREVIEW_WRAP_ID);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let before = visual
        .debug_bounds(FILE_PREVIEW_LINE_TEXT_ID)
        .expect("line text");
    assert!(
        before.origin.x.as_f32() + before.size.width.as_f32()
            > view.origin.x.as_f32() + view.size.width.as_f32()
    );
    wheel_preview(&mut visual, -600.0, 0.0);
    let after = visual
        .debug_bounds(FILE_PREVIEW_LINE_TEXT_ID)
        .expect("line text after scroll");
    assert!(after.origin.x.as_f32() < before.origin.x.as_f32());
}

#[gpui::test]
fn q1_b22_wrap_off_long_line_after_short_first_line(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "q1-long-line", "/work");
    let mut lines: Vec<String> = (1..=49).map(|index| format!("line {index}")).collect();
    lines.push(format!("line 50 {}", "c".repeat(2_000)));
    let contents = lines.join("\n");
    let read = open_preview(&mut visual, window, "docs/lines.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/lines.txt", &contents, false)),
    );
    click_selector(&mut visual, FILE_PREVIEW_WRAP_ID);
    for _ in 0..10 {
        if visual.debug_bounds(FILE_PREVIEW_LAST_LINE_ID).is_some() {
            break;
        }
        wheel_preview(&mut visual, 0.0, -1_000.0);
    }
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let before = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("line 50");
    assert!(
        before.origin.x.as_f32() + before.size.width.as_f32()
            > view.origin.x.as_f32() + view.size.width.as_f32()
    );
    wheel_preview(&mut visual, -100_000.0, 0.0);
    let after = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("line 50 after scroll");
    assert!(
        after.origin.x.as_f32() + after.size.width.as_f32()
            <= view.origin.x.as_f32() + view.size.width.as_f32() + 0.5
    );
    assert!(after.origin.x.as_f32() + after.size.width.as_f32() > view.origin.x.as_f32());
}

#[gpui::test]
fn p3_b22_multibyte_line_does_not_block_the_wider_plain_line(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "p3-columns", "/work");
    let read = open_preview(&mut visual, window, "docs/columns.txt", None);
    let multibyte_line = "中".repeat(100);
    let wider_plain_line = "a".repeat(210);
    let contents = format!("{multibyte_line}\n{wider_plain_line}");
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/columns.txt", &contents, false)),
    );
    click_selector(&mut visual, FILE_PREVIEW_WRAP_ID);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let before = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("line 2");
    assert!(
        before.origin.x.as_f32() + before.size.width.as_f32()
            > view.origin.x.as_f32() + view.size.width.as_f32()
    );
    wheel_preview(&mut visual, -100_000.0, 0.0);
    let after = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("line 2 after scroll");
    assert!(
        after.origin.x.as_f32() + after.size.width.as_f32()
            <= view.origin.x.as_f32() + view.size.width.as_f32() + 0.5
    );
    assert!(after.origin.x.as_f32() + after.size.width.as_f32() > view.origin.x.as_f32());
}

#[gpui::test]
fn p3b_preview_uses_the_code_font_and_counts_columns(cx: &mut TestAppContext) {
    let font = preview_line_font();
    assert_eq!(font, theme::code_font());
    assert_eq!(font.family.as_ref(), theme::CODE_FONT_FAMILY);
    assert_eq!(column_width("中"), 2);
    assert_eq!(column_width("a\tb"), 5);
    let (_dir, window, mut visual) = open_panel(cx, "p3b-font", "/work");
    let read = open_preview(&mut visual, window, "docs/font.txt", Some(1));
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/font.txt", "iiiiiiii\nWWWWWWWW", false)),
    );
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("line 1");
    let last = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("line 2");
    assert!((marked.size.width.as_f32() - last.size.width.as_f32()).abs() <= 0.5);
    assert!(visual.debug_bounds(FILE_PREVIEW_LINE_NUMBER_ID).is_some());
}

#[gpui::test]
fn q2_b19_wrapped_line_target_stands_in_view(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_sized(
        cx,
        "q2-target",
        "/work",
        PANEL_WINDOW_WIDTH,
        CENTER_TEST_WINDOW_HEIGHT,
    );
    let read = open_preview(&mut visual, window, "docs/target.txt", Some(250));
    let contents = numbered_file(400, 2_000);
    apply_result_undrawn(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/target.txt", &contents, false)),
    );
    support::draw_requested_frames(&mut visual, REQUESTED_FRAME_LIMIT);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 250");
    let marked_middle = marked.origin.y.as_f32() + marked.size.height.as_f32() / 2.0;
    let view_middle = view.origin.y.as_f32() + view.size.height.as_f32() / 2.0;
    assert!(
        (marked_middle - view_middle).abs() <= PREVIEW_LINE_HEIGHT + 0.5,
        "marked={marked:?} view={view:?}"
    );
}

#[gpui::test]
fn p2_b19_line_higher_than_view_starts_at_its_top(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "p2-tall-line", "/work");
    let read = open_preview(&mut visual, window, "docs/tall.txt", Some(20));
    let mut lines: Vec<String> = (1..=19)
        .map(|index| format!("line {index} {}", "a".repeat(2_000)))
        .collect();
    lines.push(format!("line 20 {}", "b".repeat(20_000)));
    let contents = lines.join("\n");
    apply_result_undrawn(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/tall.txt", &contents, false)),
    );
    support::draw_requested_frames(&mut visual, REQUESTED_FRAME_LIMIT);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 20");
    assert!(marked.size.height.as_f32() > view.size.height.as_f32());
    assert!((marked.origin.y.as_f32() - view.origin.y.as_f32()).abs() <= 1.0);
}

#[gpui::test]
fn p1_b19_wrapped_line_target_shows_with_requested_frames(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "p1-frames", "/work");
    let read = open_preview(&mut visual, window, "docs/frames.txt", Some(250));
    let contents = numbered_file(400, 2_000);
    apply_result_undrawn(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/frames.txt", &contents, false)),
    );
    support::draw_requested_frames(&mut visual, REQUESTED_FRAME_LIMIT);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 250");
    assert!(marked.origin.y.as_f32() + marked.size.height.as_f32() > view.origin.y.as_f32());
    assert!(marked.origin.y.as_f32() < view.origin.y.as_f32() + view.size.height.as_f32());
}

#[gpui::test]
fn b1_b19_short_lines_target_centers_in_normal_window(cx: &mut TestAppContext) {
    let (_dir, mut visual) = open_short_line_target(cx, "b1-short-center", 250);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 250");
    let marked_middle = marked.origin.y.as_f32() + marked.size.height.as_f32() / 2.0;
    let view_middle = view.origin.y.as_f32() + view.size.height.as_f32() / 2.0;
    assert!(
        (marked_middle - view_middle).abs() <= PREVIEW_LINE_HEIGHT,
        "marked={marked:?} view={view:?}"
    );
    assert_no_frame_request(&mut visual);
}

#[gpui::test]
fn b1_b19_short_lines_near_start_settles_without_extra_frames(cx: &mut TestAppContext) {
    let (_dir, mut visual) = open_short_line_target(cx, "b1-short-start", 3);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 3");
    assert_inside(marked, view);
    assert_no_frame_request(&mut visual);
}

#[gpui::test]
fn b1_b19_short_lines_near_end_settles_without_extra_frames(cx: &mut TestAppContext) {
    let (_dir, mut visual) = open_short_line_target(cx, "b1-short-end", 399);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 399");
    assert_inside(marked, view);
    assert_no_frame_request(&mut visual);
}
