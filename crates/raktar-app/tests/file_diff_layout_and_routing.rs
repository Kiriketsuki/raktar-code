mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Modifiers, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, Window, point, px,
};
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::EnvironmentParts;
use raktar_app::file_diff_model::{DiffLayout, FileDiffTab};
use raktar_app::file_diff_texts;
use raktar_app::file_diff_view::{
    FILE_DIFF_COPY_PATH_ID, FILE_DIFF_FIRST_LINE_ID, FILE_DIFF_LAST_LINE_ID, FILE_DIFF_LAYOUT_ID,
    FILE_DIFF_LINES_ID, FILE_DIFF_LOADING_ID, FILE_DIFF_NO_CHANGE_ID, FILE_DIFF_TRUNCATED_ID,
    FILE_DIFF_WRAP_ID,
};
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_model::WorkPanelTab;
use raktar_client::{
    CatalogPhase, ClientError, FileChange, FileChangeKind, FileDiffResult, ThreadPhase,
};
use serde_json::json;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

const PANEL_WINDOW_WIDTH: i32 = 1100;
const PANEL_WINDOW_HEIGHT: i32 = 700;
const HORIZONTAL_WHEEL_END: f32 = -100_000.0;
const BOUNDS_TOLERANCE: f32 = 0.5;
const COPY_EXPIRY_WAIT: Duration = Duration::from_secs(3);
const WORK_FOLDER: &str = "/work";
const MEDIUM_PAIR_COLUMNS: usize = 45;
const WIDE_SINGLE_SIDE_COLUMNS: usize = 80;
const UNIFIED_HEADER_CONTEXT_COLUMNS: usize = 56;
const UNIFIED_CODE_COLUMNS: usize = 70;
const SPLIT_HEADER_CONTEXT_COLUMNS: usize = 66;
const LONG_PAIR_COUNT: usize = 200;
const DIFFERENT_PAIR_COUNT: usize = 160;
const LONG_LINE_LENGTH: usize = 240;
const VERTICAL_WHEEL_STEPS: usize = 500;
const VERTICAL_WHEEL_STEP: f32 = -8_000.0;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-file-diff-r2-{name}-{}-{id}",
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

fn two_thread_catalog(root: &str) -> CatalogData {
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

fn switch_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, thread_id: &str) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: thread_id.to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(thread_data(thread_id)), cx);
    });
    support::draw(visual);
}

fn open_two_thread_panel(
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
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        view.apply_catalog_data(two_thread_catalog(root), cx);
        view.apply_thread_data(Some(thread_data("t1")), cx);
    });
    support::draw(&mut visual);
    support::press(&mut visual, toggle_key());
    support::draw(&mut visual);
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

fn assert_last_line_scrolls_unclipped(visual: &mut VisualTestContext) {
    let view = visual
        .debug_bounds(FILE_DIFF_LINES_ID)
        .expect("diff lines viewport");
    let before = visual
        .debug_bounds(FILE_DIFF_LAST_LINE_ID)
        .expect("widest row before horizontal scroll");
    assert!(
        before.origin.x.as_f32() + before.size.width.as_f32()
            > view.origin.x.as_f32() + view.size.width.as_f32(),
        "widest row must overflow viewport before scroll: before={before:?} view={view:?}"
    );
    wheel_diff(visual, HORIZONTAL_WHEEL_END, 0.0);
    let after = visual
        .debug_bounds(FILE_DIFF_LAST_LINE_ID)
        .expect("widest row after horizontal scroll");
    assert!(
        after.origin.x.as_f32() + after.size.width.as_f32()
            <= view.origin.x.as_f32() + view.size.width.as_f32() + BOUNDS_TOLERANCE,
        "widest row must not be clipped after scroll: after={after:?} view={view:?}"
    );
}

#[gpui::test]
fn f4_split_wrap_off_one_sided_wide_row_beats_medium_pair(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_two_thread_panel(cx, "f4-split-pair", WORK_FOLDER);
    let read = open_diff_file(&mut visual, window, "src/split_pair.rs");
    let patch = format!(
        "@@ -1,1 +1,2 @@\n-{}\n+{}\n+{}\n",
        "a".repeat(MEDIUM_PAIR_COLUMNS),
        "b".repeat(MEDIUM_PAIR_COLUMNS),
        "c".repeat(WIDE_SINGLE_SIDE_COLUMNS),
    );
    apply_diff_result(
        &mut visual,
        window,
        read,
        Ok(changed_result("src/split_pair.rs", 2, 1, &patch)),
    );
    click_selector(&mut visual, FILE_DIFF_WRAP_ID);
    click_selector(&mut visual, FILE_DIFF_LAYOUT_ID);
    assert_eq!(
        current_diff_tab(&mut visual, window).layout,
        DiffLayout::Split
    );
    assert_last_line_scrolls_unclipped(&mut visual);
}

#[gpui::test]
fn f4_one_column_wrap_off_code_line_beats_longer_hunk_header(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_two_thread_panel(cx, "f4-unified-header", WORK_FOLDER);
    let read = open_diff_file(&mut visual, window, "src/unified_header.rs");
    let patch = format!(
        "@@ -0,0 +1,1 @@ {}\n+{}\n",
        "h".repeat(UNIFIED_HEADER_CONTEXT_COLUMNS),
        "c".repeat(UNIFIED_CODE_COLUMNS),
    );
    apply_diff_result(
        &mut visual,
        window,
        read,
        Ok(changed_result("src/unified_header.rs", 1, 0, &patch)),
    );
    click_selector(&mut visual, FILE_DIFF_WRAP_ID);
    assert_eq!(
        current_diff_tab(&mut visual, window).layout,
        DiffLayout::OneColumn
    );
    assert_last_line_scrolls_unclipped(&mut visual);
}

#[gpui::test]
fn f4_split_wrap_off_one_sided_row_beats_longer_hunk_header(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_two_thread_panel(cx, "f4-split-header", WORK_FOLDER);
    let read = open_diff_file(&mut visual, window, "src/split_header.rs");
    let patch = format!(
        "@@ -0,0 +1,1 @@ {}\n+{}\n",
        "h".repeat(SPLIT_HEADER_CONTEXT_COLUMNS),
        "d".repeat(WIDE_SINGLE_SIDE_COLUMNS),
    );
    apply_diff_result(
        &mut visual,
        window,
        read,
        Ok(changed_result("src/split_header.rs", 1, 0, &patch)),
    );
    click_selector(&mut visual, FILE_DIFF_WRAP_ID);
    click_selector(&mut visual, FILE_DIFF_LAYOUT_ID);
    assert_eq!(
        current_diff_tab(&mut visual, window).layout,
        DiffLayout::Split
    );
    assert_last_line_scrolls_unclipped(&mut visual);
}

#[gpui::test]
fn f5_reply_while_on_another_thread_applies_to_origin_thread_and_drops_stale(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_two_thread_panel(cx, "f5-thread-reply", WORK_FOLDER);
    let stale_read = open_diff_file(&mut visual, window, "src/first.rs");
    let fresh_read = open_diff_file(&mut visual, window, "src/second.rs");
    assert!(fresh_read > stale_read);
    switch_thread(&mut visual, window, "t2");
    apply_diff_result(
        &mut visual,
        window,
        stale_read,
        Ok(changed_result(
            "src/first.rs",
            1,
            0,
            "@@ -0,0 +1 @@\n+stale-from-t1\n",
        )),
    );
    apply_diff_result(
        &mut visual,
        window,
        fresh_read,
        Ok(changed_result(
            "src/second.rs",
            1,
            0,
            "@@ -0,0 +1 @@\n+fresh-from-t1\n",
        )),
    );
    switch_thread(&mut visual, window, "t1");
    assert!(visual.debug_bounds(FILE_DIFF_LOADING_ID).is_none());
    assert!(visual.debug_bounds(FILE_DIFF_LINES_ID).is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("src/second.rs"));
    assert!(tree.contains("fresh-from-t1"));
    assert!(!tree.contains("stale-from-t1"));
}

#[gpui::test]
fn f9_copy_feedback_expires_on_origin_thread_after_switch(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_two_thread_panel(cx, "f9-copy-expiry", WORK_FOLDER);
    let read = open_diff_file(&mut visual, window, "src/copy.rs");
    apply_diff_result(
        &mut visual,
        window,
        read,
        Ok(changed_result(
            "src/copy.rs",
            1,
            0,
            "@@ -0,0 +1 @@\n+copy-line\n",
        )),
    );
    click_selector(&mut visual, FILE_DIFF_COPY_PATH_ID);
    assert!(current_diff_tab(&mut visual, window).copied_path);
    switch_thread(&mut visual, window, "t2");
    cx.executor().advance_clock(COPY_EXPIRY_WAIT);
    cx.run_until_parked();
    switch_thread(&mut visual, window, "t1");
    assert!(!current_diff_tab(&mut visual, window).copied_path);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_diff_texts::COPY_PATH_LABEL));
    assert!(!tree.contains(file_diff_texts::COPIED_PATH_LABEL));
}

#[gpui::test]
fn f6_truncated_no_change_shows_truncation_notice(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        open_two_thread_panel(cx, "f6-truncated-no-change", WORK_FOLDER);
    let read = open_diff_file(&mut visual, window, "src/huge_untracked.bin");
    apply_diff_result(
        &mut visual,
        window,
        read,
        Ok(FileDiffResult {
            file_change: None,
            patch: String::new(),
            is_truncated: true,
        }),
    );
    assert!(visual.debug_bounds(FILE_DIFF_TRUNCATED_ID).is_some());
    assert!(visual.debug_bounds(FILE_DIFF_NO_CHANGE_ID).is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_diff_texts::TRUNCATED_NOTICE_TEXT));
    assert!(tree.contains(file_diff_texts::NO_CHANGE_IGNORE_WHITESPACE_TEXT));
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

fn long_changed_patch(pair_count: usize, tag: &str) -> String {
    let mut out = format!("@@ -1,{pair_count} +1,{pair_count} @@\n");
    for index in 1..=pair_count {
        let prefix = format!("-{tag}-old {index} ");
        let pad = LONG_LINE_LENGTH.saturating_sub(prefix.len());
        out.push_str(&format!("{prefix}{}\n", "x".repeat(pad)));
    }
    for index in 1..=pair_count {
        let prefix = format!("+{tag}-new {index} ");
        let pad = LONG_LINE_LENGTH.saturating_sub(prefix.len());
        out.push_str(&format!("{prefix}{}\n", "y".repeat(pad)));
    }
    out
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

fn open_loaded_long_file(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    path: &str,
    pair_count: usize,
    tag: &str,
) {
    let read = open_diff_file(visual, window, path);
    let patch = long_changed_patch(pair_count, tag);
    let total = pair_count as u64;
    apply_diff_result(
        visual,
        window,
        read,
        Ok(changed_result(path, total, total, &patch)),
    );
}

fn assert_at_first_line_and_left_edge(visual: &mut VisualTestContext) {
    assert!(first_line_in_view(visual));
    assert!(!last_line_in_view(visual));
    let view = visual
        .debug_bounds(FILE_DIFF_LINES_ID)
        .expect("diff lines viewport");
    let first = visual
        .debug_bounds(FILE_DIFF_FIRST_LINE_ID)
        .expect("first diff line");
    assert!(
        first.origin.x.as_f32() >= view.origin.x.as_f32() - BOUNDS_TOLERANCE,
        "first line must start at left edge: first={first:?} view={view:?}"
    );
}

#[gpui::test]
fn f10_new_file_opens_at_first_line_with_wrap_on_off_and_same_row_count(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_two_thread_panel(cx, "f10-reset-top", WORK_FOLDER);
    open_loaded_long_file(&mut visual, window, "src/one.rs", LONG_PAIR_COUNT, "one");
    wheel_diff_to_end(&mut visual);
    assert!(last_line_in_view(&mut visual));
    assert!(!first_line_in_view(&mut visual));

    open_loaded_long_file(&mut visual, window, "src/two.rs", LONG_PAIR_COUNT, "two");
    assert!(first_line_in_view(&mut visual));
    assert!(!last_line_in_view(&mut visual));

    click_selector(&mut visual, FILE_DIFF_WRAP_ID);
    assert!(!current_diff_tab(&mut visual, window).wrap_on);
    wheel_diff_to_end(&mut visual);
    let before_hscroll = visual
        .debug_bounds(FILE_DIFF_LAST_LINE_ID)
        .expect("last line before horizontal scroll");
    wheel_diff(&mut visual, HORIZONTAL_WHEEL_END, 0.0);
    let after_hscroll = visual
        .debug_bounds(FILE_DIFF_LAST_LINE_ID)
        .expect("last line after horizontal scroll");
    assert!(after_hscroll.origin.x.as_f32() < before_hscroll.origin.x.as_f32());
    assert!(last_line_in_view(&mut visual));
    assert!(!first_line_in_view(&mut visual));

    open_loaded_long_file(
        &mut visual,
        window,
        "src/three.rs",
        LONG_PAIR_COUNT,
        "three",
    );
    assert_at_first_line_and_left_edge(&mut visual);

    wheel_diff_to_end(&mut visual);
    assert!(last_line_in_view(&mut visual));
    assert!(!first_line_in_view(&mut visual));

    open_loaded_long_file(
        &mut visual,
        window,
        "src/four.rs",
        DIFFERENT_PAIR_COUNT,
        "four",
    );
    assert_at_first_line_and_left_edge(&mut visual);
}

#[gpui::test]
fn f11_copy_path_keeps_backslash_on_linux_and_uses_backslash_on_windows(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_two_thread_panel(cx, "f11-copy-os", WORK_FOLDER);
    let linux_read = open_diff_file(&mut visual, window, "src/dir/a\\b.rs");
    apply_diff_result(
        &mut visual,
        window,
        linux_read,
        Ok(changed_result(
            "src/dir/a\\b.rs",
            1,
            1,
            "@@ -1 +1 @@\n-old\n+new\n",
        )),
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_environment_data(environment_data_with_os("linux"), cx);
    });
    support::draw(&mut visual);
    click_selector(&mut visual, FILE_DIFF_COPY_PATH_ID);
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("src/dir/a\\b.rs".to_string())
    );

    let win_read = open_diff_file(&mut visual, window, "src/sub/file.rs");
    apply_diff_result(
        &mut visual,
        window,
        win_read,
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
}
