mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Modifiers, Pixels, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, Window, point, px,
};
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::EnvironmentParts;
use raktar_app::file_diff_model::{
    DiffLayout, DiffViewState, FileDiffTab, REASON_FOLDER_NOT_ALLOWED,
    REASON_PATH_OUTSIDE_REPOSITORY,
};
use raktar_app::file_diff_texts;
use raktar_app::file_diff_view::{
    FILE_DIFF_BINARY_ID, FILE_DIFF_BODY_ID, FILE_DIFF_BODY_TOGGLE_ID, FILE_DIFF_COPY_PATH_ID,
    FILE_DIFF_COUNTS_ID, FILE_DIFF_ERROR_ID, FILE_DIFF_FIRST_LINE_ID, FILE_DIFF_HEADER_ID,
    FILE_DIFF_ID, FILE_DIFF_KIND_ID, FILE_DIFF_LAST_LINE_ID, FILE_DIFF_LAYOUT_ID,
    FILE_DIFF_LINES_ID, FILE_DIFF_LOADING_ID, FILE_DIFF_NO_CHANGE_ID, FILE_DIFF_PATH_ID,
    FILE_DIFF_PREVIOUS_PATH_ID, FILE_DIFF_RAW_NOTICE_ID, FILE_DIFF_REASON_ID,
    FILE_DIFF_SINCE_COMMIT_ID, FILE_DIFF_TRUNCATED_ID, FILE_DIFF_WHITESPACE_ID, FILE_DIFF_WRAP_ID,
    diff_line_font,
};
use raktar_app::file_preview_lines::column_width;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::theme;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_model::WorkPanelTab;
use raktar_client::{
    CatalogPhase, ClientError, FileChange, FileChangeKind, FileDiffResult, ThreadPhase,
};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::json;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

const PANEL_WINDOW_WIDTH: i32 = 1100;
const PANEL_WINDOW_HEIGHT: i32 = 700;
const CHANGED_PAIR_COUNT: usize = 200;
const MEDIUM_LINE_LENGTH: usize = 120;
const SHORT_CONTEXT_COUNT: usize = 18;
const MULTIBYTE_WIDTH: usize = 100;
const PLAIN_WIDER_LENGTH: usize = 210;
const LONG_TAIL_LENGTH: usize = 2_000;
const VERTICAL_WHEEL_STEPS: usize = 500;
const VERTICAL_WHEEL_STEP: f32 = -8_000.0;
const VERTICAL_WHEEL_UP_STEP: f32 = 8_000.0;
const HORIZONTAL_WHEEL_END: f32 = -100_000.0;
const HORIZONTAL_WHEEL_START: f32 = 100_000.0;
const COPY_EXPIRY_WAIT: Duration = Duration::from_secs(3);
const BOUNDS_TOLERANCE: f32 = 0.5;
const WORK_FOLDER: &str = "/work";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-file-diff-{name}-{}-{id}",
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
        threads: vec![ThreadRow::plain("t1", "p1", "Alpha")].into(),
    }
}

fn thread_data(thread_id: &str) -> ThreadData {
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

fn environment_data_with_os(os: &str) -> EnvironmentViewData {
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({ "platform": { "os": os } })),
        server_settings: Arc::new(json!({})),
        keyboard_bindings: Arc::new(KeyboardBindings::default()),
        provider_records: Arc::new(json!([])),
        local_agent_settings: Arc::new(Vec::new()),
        startup_report: Arc::new(None),
    }))
}

fn show_ready_thread_panel(visual: &mut VisualTestContext, window: AnyWindowHandle, root: &str) {
    with_main_view(visual, window, |view, window, cx| {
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
    support::draw(visual);
    support::press(visual, toggle_key());
    support::draw(visual);
}

fn open_panel_with_worker(
    cx: &mut TestAppContext,
    name: &str,
    root: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    let placement = Placement {
        x: 0,
        y: 0,
        width: PANEL_WINDOW_WIDTH,
        height: PANEL_WINDOW_HEIGHT,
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
    show_ready_thread_panel(&mut visual, window, root);
    let worker = support::spawn_unstarted_worker(dir.path());
    support::install_shell_runtime(
        cx,
        dir.path(),
        PANEL_WINDOW_WIDTH,
        PANEL_WINDOW_HEIGHT,
        worker,
    );
    (dir, window, visual)
}

fn current_diff_tab(visual: &mut VisualTestContext, window: AnyWindowHandle) -> FileDiffTab {
    let state = with_main_view(visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    state
        .tabs()
        .iter()
        .find_map(WorkPanelTab::file_diff)
        .cloned()
        .expect("diff tab")
}

fn diff_tab_count(visual: &mut VisualTestContext, window: AnyWindowHandle) -> usize {
    let state = with_main_view(visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    state
        .tabs()
        .iter()
        .filter(|tab| tab.file_diff().is_some())
        .count()
}

fn open_diff_file(visual: &mut VisualTestContext, window: AnyWindowHandle, path: &str) -> u64 {
    with_main_view(visual, window, |view, window, cx| {
        view.open_work_panel_diff_file(path, window, cx);
    });
    support::draw(visual);
    current_diff_tab(visual, window).read_number
}

fn apply_diff_result(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    read_number: u64,
    result: Result<FileDiffResult, ClientError>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_work_panel_diff_result(read_number, result, cx);
    });
    support::draw(visual);
}

fn click_selector(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn wheel_diff(visual: &mut VisualTestContext, x: f32, y: f32) {
    let bounds = visual
        .debug_bounds(FILE_DIFF_LINES_ID)
        .expect("diff lines viewport");
    let position = bounds.center();
    visual.simulate_mouse_move(position, None::<gpui::MouseButton>, Modifiers::none());
    visual.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(x), px(y))),
        ..Default::default()
    });
    support::draw(visual);
}

fn first_line_in_view(visual: &mut VisualTestContext) -> bool {
    let Some(view) = visual.debug_bounds(FILE_DIFF_LINES_ID) else {
        return false;
    };
    let Some(first) = visual.debug_bounds(FILE_DIFF_FIRST_LINE_ID) else {
        return false;
    };
    first.origin.y.as_f32() >= view.origin.y.as_f32() - BOUNDS_TOLERANCE
}

fn wheel_diff_to_top(visual: &mut VisualTestContext) {
    for _ in 0..VERTICAL_WHEEL_STEPS {
        if first_line_in_view(visual) {
            return;
        }
        wheel_diff(visual, 0.0, VERTICAL_WHEEL_UP_STEP);
    }
    assert!(
        first_line_in_view(visual),
        "the first diff line must return to view"
    );
}

fn last_line_in_view(visual: &mut VisualTestContext) -> bool {
    let Some(view) = visual.debug_bounds(FILE_DIFF_LINES_ID) else {
        return false;
    };
    let Some(last) = visual.debug_bounds(FILE_DIFF_LAST_LINE_ID) else {
        return false;
    };
    last.origin.y.as_f32() + last.size.height.as_f32()
        <= view.origin.y.as_f32() + view.size.height.as_f32() + BOUNDS_TOLERANCE
}

fn wheel_diff_to_end(visual: &mut VisualTestContext) {
    for _ in 0..VERTICAL_WHEEL_STEPS {
        if last_line_in_view(visual) {
            return;
        }
        wheel_diff(visual, 0.0, VERTICAL_WHEEL_STEP);
    }
    assert!(
        last_line_in_view(visual),
        "the last diff line must come into view"
    );
}

fn assert_vertically_inside(inner: Bounds<Pixels>, outer: Bounds<Pixels>) {
    assert!(
        inner.origin.y.as_f32() >= outer.origin.y.as_f32() - BOUNDS_TOLERANCE,
        "inner={inner:?} outer={outer:?}"
    );
    assert!(
        inner.origin.y.as_f32() + inner.size.height.as_f32()
            <= outer.origin.y.as_f32() + outer.size.height.as_f32() + BOUNDS_TOLERANCE,
        "inner={inner:?} outer={outer:?}"
    );
}

fn assert_last_line_scrolls_to_right_edge(visual: &mut VisualTestContext) {
    let view = visual
        .debug_bounds(FILE_DIFF_LINES_ID)
        .expect("diff lines viewport");
    let before = visual
        .debug_bounds(FILE_DIFF_LAST_LINE_ID)
        .expect("last diff line before horizontal scroll");
    assert!(
        before.origin.x.as_f32() + before.size.width.as_f32()
            > view.origin.x.as_f32() + view.size.width.as_f32()
    );
    wheel_diff(visual, HORIZONTAL_WHEEL_END, 0.0);
    let after = visual
        .debug_bounds(FILE_DIFF_LAST_LINE_ID)
        .expect("last diff line after horizontal scroll");
    assert!(
        after.origin.x.as_f32() + after.size.width.as_f32()
            <= view.origin.x.as_f32() + view.size.width.as_f32() + BOUNDS_TOLERANCE
    );
    assert!(after.origin.x.as_f32() + after.size.width.as_f32() > view.origin.x.as_f32());
}

fn server_error(reason: &str) -> ClientError {
    let mut details = serde_json::Map::new();
    details.insert("reason".to_string(), json!(reason));
    ClientError::server(
        ErrorPayload::new(ErrorTag::InvalidRequest, "the file diff could not be read")
            .with_details(details),
    )
}

fn changed_result(path: &str, added: u64, removed: u64, patch: &str) -> FileDiffResult {
    FileDiffResult {
        file_change: Some(FileChange {
            path: path.to_string(),
            previous_path: None,
            change_kind: FileChangeKind::Changed,
            added_lines: added,
            removed_lines: removed,
        }),
        patch: patch.to_string(),
        is_truncated: false,
    }
}

fn no_change_result() -> FileDiffResult {
    FileDiffResult {
        file_change: None,
        patch: String::new(),
        is_truncated: false,
    }
}

fn four_hundred_changed_lines_patch(line_len: usize) -> String {
    let mut out = format!("@@ -1,{CHANGED_PAIR_COUNT} +1,{CHANGED_PAIR_COUNT} @@\n");
    for index in 1..=CHANGED_PAIR_COUNT {
        let prefix = format!("-old {index} ");
        let pad = line_len.saturating_sub(prefix.len());
        out.push_str(&format!("{prefix}{}\n", "x".repeat(pad)));
    }
    for index in 1..=CHANGED_PAIR_COUNT {
        let prefix = format!("+new {index} ");
        let pad = line_len.saturating_sub(prefix.len());
        out.push_str(&format!("{prefix}{}\n", "y".repeat(pad)));
    }
    out
}

fn short_then_wide_patch() -> String {
    let total = SHORT_CONTEXT_COUNT + 3;
    let mut out = format!("@@ -1,{total} +1,{total} @@\n");
    for index in 1..=SHORT_CONTEXT_COUNT {
        out.push_str(&format!(" line {index}\n"));
    }
    out.push_str(&format!(" {}\n", "中".repeat(MULTIBYTE_WIDTH)));
    out.push_str(&format!(" {}\n", "a".repeat(PLAIN_WIDER_LENGTH)));
    out.push_str("-old short\n");
    out.push_str(&format!("+last {}\n", "c".repeat(LONG_TAIL_LENGTH)));
    out
}

fn assert_layout_wrap_reaches_last_line(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    layout: DiffLayout,
    wrap_on: bool,
) {
    let diff = current_diff_tab(visual, window);
    assert_eq!(diff.layout, layout);
    assert_eq!(diff.wrap_on, wrap_on);
    assert!(
        !last_line_in_view(visual),
        "the last diff line must start below the viewport before scrolling"
    );
    wheel_diff_to_end(visual);
    let view = visual
        .debug_bounds(FILE_DIFF_LINES_ID)
        .expect("diff lines viewport");
    let last = visual
        .debug_bounds(FILE_DIFF_LAST_LINE_ID)
        .expect("last diff line");
    assert_vertically_inside(last, view);
}

#[gpui::test]
fn b30_b31_b32_b37_b54_a7_a17_diff_header_loading_rename_counts_and_fold(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "header-fold", WORK_FOLDER);
    let read = open_diff_file(&mut visual, window, "src/new.rs");
    assert!(visual.debug_bounds(FILE_DIFF_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_LOADING_ID).is_some());
    assert!(support::a11y_tree(&mut visual).contains(file_diff_texts::LOADING_TEXT));
    let diff = FileDiffResult {
        file_change: Some(FileChange {
            path: "src/new.rs".to_string(),
            previous_path: Some("src/old.rs".to_string()),
            change_kind: FileChangeKind::Renamed,
            added_lines: 3,
            removed_lines: 1,
        }),
        patch: "@@ -1,2 +1,4 @@\n context\n-old\n+new one\n+new two\n+new three\n".to_string(),
        is_truncated: false,
    };
    apply_diff_result(&mut visual, window, read, Ok(diff));
    assert!(visual.debug_bounds(FILE_DIFF_LOADING_ID).is_none());
    assert!(visual.debug_bounds(FILE_DIFF_HEADER_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_PATH_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_PREVIOUS_PATH_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_KIND_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_COUNTS_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_SINCE_COMMIT_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_BODY_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_LINES_ID).is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("src/new.rs"));
    assert!(tree.contains("From src/old.rs"));
    assert!(tree.contains(file_diff_texts::CHANGE_KIND_RENAMED));
    assert!(tree.contains("+3 -1"));
    assert!(tree.contains(file_diff_texts::HEADER_SINCE_COMMIT_TEXT));
    click_selector(&mut visual, FILE_DIFF_BODY_TOGGLE_ID);
    assert!(visual.debug_bounds(FILE_DIFF_HEADER_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_BODY_ID).is_none());
    click_selector(&mut visual, FILE_DIFF_BODY_TOGGLE_ID);
    assert!(visual.debug_bounds(FILE_DIFF_BODY_ID).is_some());
}

#[gpui::test]
fn b32_a27_copy_path_uses_environment_os_separators(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "copy-path", WORK_FOLDER);
    let read = open_diff_file(&mut visual, window, "src/sub/file.rs");
    apply_diff_result(
        &mut visual,
        window,
        read,
        Ok(changed_result(
            "src/sub/file.rs",
            1,
            1,
            "@@ -1 +1 @@\n-old\n+new\n",
        )),
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_environment_data(environment_data_with_os("windows"), cx);
    });
    support::draw(&mut visual);
    click_selector(&mut visual, FILE_DIFF_COPY_PATH_ID);
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("src\\sub\\file.rs".to_string())
    );
    assert!(support::a11y_tree(&mut visual).contains(file_diff_texts::COPIED_PATH_LABEL));
    cx.executor().advance_clock(COPY_EXPIRY_WAIT);
    cx.run_until_parked();
    support::draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains(file_diff_texts::COPY_PATH_LABEL));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_environment_data(environment_data_with_os("linux"), cx);
    });
    support::draw(&mut visual);
    click_selector(&mut visual, FILE_DIFF_COPY_PATH_ID);
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("src/sub/file.rs".to_string())
    );
}

#[gpui::test]
fn b36_b38_b54_e11_a8_a17_whitespace_toggle_reads_again_and_no_change_notes(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "whitespace", WORK_FOLDER);
    let first = open_diff_file(&mut visual, window, "src/space.rs");
    assert!(current_diff_tab(&mut visual, window).ignore_white_space);
    apply_diff_result(&mut visual, window, first, Ok(no_change_result()));
    assert!(visual.debug_bounds(FILE_DIFF_NO_CHANGE_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_LINES_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_diff_texts::NO_CHANGE_IGNORE_WHITESPACE_TEXT));
    click_selector(&mut visual, FILE_DIFF_WHITESPACE_ID);
    let after_toggle = current_diff_tab(&mut visual, window);
    assert!(!after_toggle.ignore_white_space);
    assert!(after_toggle.read_number > first);
    assert!(visual.debug_bounds(FILE_DIFF_LOADING_ID).is_some());
    apply_diff_result(
        &mut visual,
        window,
        after_toggle.read_number,
        Ok(no_change_result()),
    );
    assert!(visual.debug_bounds(FILE_DIFF_NO_CHANGE_ID).is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_diff_texts::NO_CHANGE_TEXT));
    assert!(!tree.contains("White space changes are left out"));
    click_selector(&mut visual, FILE_DIFF_WHITESPACE_ID);
    let third = current_diff_tab(&mut visual, window);
    assert!(third.ignore_white_space);
    assert!(third.read_number > after_toggle.read_number);
    apply_diff_result(
        &mut visual,
        window,
        third.read_number,
        Ok(changed_result(
            "src/space.rs",
            1,
            1,
            "@@ -1 +1 @@\n-old\n+new\n",
        )),
    );
    assert!(visual.debug_bounds(FILE_DIFF_LINES_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_NO_CHANGE_ID).is_none());
}

fn assert_no_edit_controls(tree: &str) {
    assert!(!tree.contains("Add comment"));
    assert!(!tree.contains("Edit line"));
    assert!(!tree.contains("Annotate"));
}

#[gpui::test]
fn b39_b40_b41_b42_e12_e13_e14_a9_truncated_binary_unparsed_and_readonly(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "edge-cases", WORK_FOLDER);
    let truncated_read = open_diff_file(&mut visual, window, "src/big.rs");
    let mut truncated = changed_result("src/big.rs", 10, 4, "@@ -1 +1 @@\n-before\n+after\n");
    truncated.is_truncated = true;
    apply_diff_result(&mut visual, window, truncated_read, Ok(truncated));
    assert!(visual.debug_bounds(FILE_DIFF_TRUNCATED_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_LINES_ID).is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_diff_texts::TRUNCATED_NOTICE_TEXT));
    assert!(tree.contains("+10 -4"));
    assert_no_edit_controls(&tree);
    let binary_read = open_diff_file(&mut visual, window, "assets/img.png");
    let binary = changed_result(
        "assets/img.png",
        0,
        0,
        "Binary files a/img.png and b/img.png differ\n",
    );
    apply_diff_result(&mut visual, window, binary_read, Ok(binary));
    assert!(visual.debug_bounds(FILE_DIFF_BINARY_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_LINES_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_diff_texts::BINARY_NOTICE_TEXT));
    assert!(tree.contains("+0 -0"));
    let raw_read = open_diff_file(&mut visual, window, "src/raw.patch");
    let raw = changed_result("src/raw.patch", 1, 0, "not a unified patch\nsecond line");
    apply_diff_result(&mut visual, window, raw_read, Ok(raw));
    assert!(visual.debug_bounds(FILE_DIFF_RAW_NOTICE_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_LINES_ID).is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_diff_texts::UNPARSED_NOTICE_TEXT));
    assert!(tree.contains("not a unified patch"));
}

#[gpui::test]
fn e10_e24_a7_a24_error_views_show_reason_and_no_diff(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "errors", WORK_FOLDER);
    let first = open_diff_file(&mut visual, window, "src/blocked.rs");
    apply_diff_result(
        &mut visual,
        window,
        first,
        Err(server_error(REASON_FOLDER_NOT_ALLOWED)),
    );
    assert!(visual.debug_bounds(FILE_DIFF_ERROR_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_REASON_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_LINES_ID).is_none());
    assert!(
        support::a11y_tree(&mut visual).contains(file_diff_texts::REASON_FOLDER_NOT_ALLOWED_TEXT)
    );
    let second = open_diff_file(&mut visual, window, "../outside.rs");
    apply_diff_result(
        &mut visual,
        window,
        second,
        Err(server_error(REASON_PATH_OUTSIDE_REPOSITORY)),
    );
    assert!(visual.debug_bounds(FILE_DIFF_ERROR_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_REASON_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_LINES_ID).is_none());
    assert!(
        support::a11y_tree(&mut visual)
            .contains(file_diff_texts::REASON_PATH_OUTSIDE_REPOSITORY_TEXT)
    );
}

#[gpui::test]
fn b33_b34_b35_a7_four_hundred_lines_scroll_in_both_layouts_wrap_on_and_off(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "four-hundred", WORK_FOLDER);
    let read = open_diff_file(&mut visual, window, "src/large.rs");
    let patch = four_hundred_changed_lines_patch(MEDIUM_LINE_LENGTH);
    let total = CHANGED_PAIR_COUNT as u64;
    apply_diff_result(
        &mut visual,
        window,
        read,
        Ok(changed_result("src/large.rs", total, total, &patch)),
    );
    assert!(visual.debug_bounds(FILE_DIFF_FIRST_LINE_ID).is_some());
    assert_layout_wrap_reaches_last_line(&mut visual, window, DiffLayout::OneColumn, true);
    click_selector(&mut visual, FILE_DIFF_WRAP_ID);
    assert_layout_wrap_reaches_last_line(&mut visual, window, DiffLayout::OneColumn, false);
    click_selector(&mut visual, FILE_DIFF_LAYOUT_ID);
    wheel_diff_to_top(&mut visual);
    assert_layout_wrap_reaches_last_line(&mut visual, window, DiffLayout::Split, false);
    click_selector(&mut visual, FILE_DIFF_WRAP_ID);
    assert_layout_wrap_reaches_last_line(&mut visual, window, DiffLayout::Split, true);
}

#[gpui::test]
fn b34_b35_wrap_off_long_line_after_short_first_line_uses_widest_columns(cx: &mut TestAppContext) {
    cx.update(|cx| assert_eq!(diff_line_font(cx), theme::code_font(cx)));
    assert!(
        column_width(&"a".repeat(PLAIN_WIDER_LENGTH)) > column_width(&"中".repeat(MULTIBYTE_WIDTH))
    );
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "wide-columns", WORK_FOLDER);
    let read = open_diff_file(&mut visual, window, "src/wide.rs");
    let patch = short_then_wide_patch();
    apply_diff_result(
        &mut visual,
        window,
        read,
        Ok(changed_result("src/wide.rs", 1, 1, &patch)),
    );
    click_selector(&mut visual, FILE_DIFF_WRAP_ID);
    wheel_diff_to_end(&mut visual);
    assert_last_line_scrolls_to_right_edge(&mut visual);
    click_selector(&mut visual, FILE_DIFF_LAYOUT_ID);
    assert_eq!(
        current_diff_tab(&mut visual, window).layout,
        DiffLayout::Split
    );
    wheel_diff(&mut visual, HORIZONTAL_WHEEL_START, 0.0);
    wheel_diff_to_end(&mut visual);
    assert_last_line_scrolls_to_right_edge(&mut visual);
}

#[gpui::test]
fn b65_b66_a24_one_diff_tab_reuses_and_resolves_relative_path(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "reuse-tab", WORK_FOLDER);
    let first = open_diff_file(&mut visual, window, "src/first.rs");
    assert_eq!(diff_tab_count(&mut visual, window), 1);
    assert_eq!(
        current_diff_tab(&mut visual, window).request_path,
        "/work/src/first.rs"
    );
    let second = open_diff_file(&mut visual, window, "src/second.rs");
    assert_eq!(diff_tab_count(&mut visual, window), 1);
    assert!(second > first);
    assert_eq!(
        current_diff_tab(&mut visual, window).request_path,
        "/work/src/second.rs"
    );
    apply_diff_result(
        &mut visual,
        window,
        first,
        Ok(changed_result(
            "src/first.rs",
            1,
            0,
            "@@ -0,0 +1 @@\n+stale-first-content\n",
        )),
    );
    assert_eq!(
        current_diff_tab(&mut visual, window).state,
        DiffViewState::Loading
    );
    assert!(visual.debug_bounds(FILE_DIFF_LOADING_ID).is_some());
    assert!(!support::a11y_tree(&mut visual).contains("stale-first-content"));
    apply_diff_result(
        &mut visual,
        window,
        second,
        Ok(changed_result(
            "src/second.rs",
            1,
            0,
            "@@ -0,0 +1 @@\n+fresh-second-content\n",
        )),
    );
    assert!(visual.debug_bounds(FILE_DIFF_LINES_ID).is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("fresh-second-content"));
    assert!(tree.contains("src/second.rs"));
}
