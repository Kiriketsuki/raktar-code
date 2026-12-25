#![allow(dead_code)]
//! Shared helpers for file preview window tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Modifiers, Pixels, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, Window, point, px,
};
use raktar_app::file_preview_view::{FILE_PREVIEW_LAST_LINE_ID, FILE_PREVIEW_LINES_ID};
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_model::WorkPanelTab;
use raktar_client::{CatalogPhase, ClientError, FileContentResult, ThreadPhase};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::json;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
pub const REQUESTED_FRAME_LIMIT: usize = 8;
pub const SHORT_TARGET_FRAME_LIMIT: usize = 4;
pub const SHORT_LINE_COUNT: usize = 400;
pub const SHORT_LINE_LENGTH: usize = 16;
pub const PREVIEW_LINE_HEIGHT: f32 = 18.0;
pub const PANEL_WINDOW_WIDTH: i32 = 1100;
pub const PANEL_WINDOW_HEIGHT: i32 = 700;
pub const CENTER_TEST_WINDOW_HEIGHT: i32 = 1400;

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "raktar-file-preview-{name}-{}-{nanos}-{id}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("create fresh temp dir");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub fn toggle_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-alt-b"
    } else {
        "ctrl-alt-b"
    }
}

pub fn with_main_view<R>(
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

pub fn catalog(root: &str) -> CatalogData {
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

pub fn thread_data(thread_id: &str) -> ThreadData {
    ThreadData {
        environment_id: None,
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

pub fn switch_thread(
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
    super::draw(visual);
}

pub fn open_panel(
    cx: &mut TestAppContext,
    name: &str,
    root: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    open_panel_sized(cx, name, root, PANEL_WINDOW_WIDTH, PANEL_WINDOW_HEIGHT)
}

pub fn open_panel_sized(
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
    super::draw(&mut visual);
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
    super::draw(&mut visual);
    super::press(&mut visual, toggle_key());
    super::draw(&mut visual);
    (dir, window, visual)
}

pub fn preview_read_number(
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

pub fn open_preview(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    path: &str,
    line: Option<u32>,
) -> u64 {
    with_main_view(visual, window, |view, window, cx| {
        view.open_work_panel_preview(path, line, window, cx);
    });
    super::draw(visual);
    preview_read_number(visual, window, path)
}

pub fn apply_result(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    read_number: u64,
    result: Result<FileContentResult, ClientError>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_work_panel_preview_result(read_number, result, cx);
    });
    super::draw(visual);
}

pub fn apply_result_undrawn(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    read_number: u64,
    result: Result<FileContentResult, ClientError>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_work_panel_preview_result(read_number, result, cx);
    });
}

pub fn text_result(path: &str, contents: &str, truncated: bool) -> FileContentResult {
    FileContentResult {
        file_path: path.to_string(),
        contents: contents.to_string(),
        size_in_bytes: contents.len() as u64,
        is_truncated: truncated,
        is_read_only: None,
    }
}

pub fn server_error(reason: &str, resolved_path: Option<&str>) -> ClientError {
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

pub fn click_selector(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    let x = bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0;
    let y = bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0;
    visual.simulate_click(point(px(x), px(y)), Modifiers::none());
    super::draw(visual);
}

pub fn numbered_file(lines: usize, line_len: usize) -> String {
    (1..=lines)
        .map(|index| {
            let prefix = format!("line {index} ");
            let pad = line_len.saturating_sub(prefix.len());
            format!("{prefix}{}", "a".repeat(pad))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn wheel_preview(visual: &mut VisualTestContext, x: f32, y: f32) {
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
    super::draw(visual);
}

pub fn wheel_preview_to_end(visual: &mut VisualTestContext) {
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

pub fn assert_inside(inner: Bounds<Pixels>, outer: Bounds<Pixels>) {
    assert!(inner.origin.y.as_f32() >= outer.origin.y.as_f32() - 0.5);
    assert!(
        inner.origin.y.as_f32() + inner.size.height.as_f32()
            <= outer.origin.y.as_f32() + outer.size.height.as_f32() + 0.5
    );
}

pub fn assert_no_frame_request(visual: &mut VisualTestContext) {
    let requested = visual.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.simulate_next_frame(cx)
    });
    assert_eq!(requested, 0);
}

pub fn open_short_line_target(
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
    super::draw_requested_frames(&mut visual, SHORT_TARGET_FRAME_LIMIT);
    (dir, visual)
}
