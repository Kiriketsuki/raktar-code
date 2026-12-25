mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, AppContext, TestAppContext, VisualTestContext, Window};
use raktar_app::control_look::{install_focus_origin, window_focus_origin};
use raktar_app::control_look_rule::FocusOrigin;
use raktar_app::file_diff_model::FileDiffTab;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_model::WorkPanelTab;
use raktar_client::{
    CatalogPhase, ClientError, FileChange, FileChangeKind, FileDiffResult, ThreadPhase,
};
use serde_json::{Value, json};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 760;
const ENVIRONMENT_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const THREAD_ID: &str = "t1";
const RUN_ID: &str = "r1";
const WORK_FOLDER: &str = "/work";
const TIMESTAMP: &str = "2026-12-24T12:00:00Z";
const DRAW_PASSES: usize = 3;
const TAB_LIMIT: usize = 60;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-tool-diff-kbd-{name}-{}-{id}",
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

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
}

fn catalog_for(root: &str) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Work".to_string(),
            workspace_root: root.to_string(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow::plain(THREAD_ID, PROJECT_ID, "Alpha")].into(),
    }
}

fn projection_with_two_changed_files() -> Value {
    json!({
        "thread": {"thread_id": THREAD_ID, "title": "Alpha", "status": "running"},
        "runs": [{
            "run_id": RUN_ID,
            "thread_id": THREAD_ID,
            "ordinal": 1,
            "user_message_id": "u1",
            "status": "running",
            "provider": "fake",
            "model": "model",
            "requested_at": TIMESTAMP,
            "started_at": TIMESTAMP,
            "completed_at": null,
            "on_hold": false
        }],
        "pending_requests": [],
        "items": [
            {
                "item_id": "u1",
                "thread_id": THREAD_ID,
                "run_id": RUN_ID,
                "ordinal": 1,
                "type": "message",
                "status": "completed",
                "body": {"role": "user", "maker": "user", "text": "Edit files", "created_at": TIMESTAMP},
                "updated_at": TIMESTAMP
            },
            {
                "item_id": "fc1",
                "thread_id": THREAD_ID,
                "run_id": RUN_ID,
                "ordinal": 2,
                "type": "file_change",
                "status": "completed",
                "body": {
                    "title": "Edit two files",
                    "changed_files": ["src/first.rs", "src/second.rs"],
                    "created_at": TIMESTAMP
                },
                "updated_at": TIMESTAMP
            }
        ]
    })
}

fn open_window_with_two_files(
    cx: &mut TestAppContext,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new("tab-diff");
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
        install_focus_origin(app);
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(FileStateStore::new(dir.path())),
            Instant::now(),
        ));
        install_quit_observer(app);
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    show_two_files_thread(&mut visual, window);
    let worker = support::spawn_unstarted_worker(dir.path());
    support::install_shell_runtime(cx, dir.path(), WINDOW_WIDTH, WINDOW_HEIGHT, worker);
    (dir, window, visual)
}

fn show_two_files_thread(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        view.welcome_start_without_agent(cx);
        view.apply_shell_event(
            support::connected_snapshot(ENVIRONMENT_ID),
            Duration::ZERO,
            cx,
        );
        view.open_route(
            Route::Thread {
                environment_id: ENVIRONMENT_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_catalog_data(catalog_for(WORK_FOLDER), cx);
        view.apply_thread_data(
            Some(ThreadData {
                environment_id: Some(ENVIRONMENT_ID.to_string()),
                thread_id: THREAD_ID.to_string(),
                revision: 1,
                phase: ThreadPhase::Live,
                has_projection: true,
                failure: None,
                absent: false,
                title: Some("Alpha".to_string()),
                note: None,
                projection: Some(Arc::new(projection_with_two_changed_files())),
                item_overrides: None,
            }),
            cx,
        );
    });
    draw_settled(visual);
}

fn focused_element_id(tree_json: &str) -> Option<String> {
    let root: Value = serde_json::from_str(tree_json).ok()?;
    let focus_key = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(focus_key)?
        .get("element_id")?
        .as_str()
        .map(|raw| support::normalize_element_id(raw).to_string())
}

fn tab_until_element_id(visual: &mut VisualTestContext, element_id: &str) {
    for _ in 0..TAB_LIMIT {
        let tree = support::a11y_tree(visual);
        if focused_element_id(&tree).as_deref() == Some(element_id) {
            return;
        }
        support::press(visual, "tab");
        support::draw(visual);
    }
    panic!("Tab did not reach element {element_id} within {TAB_LIMIT} presses");
}

fn current_diff_tab(visual: &mut VisualTestContext, window: AnyWindowHandle) -> FileDiffTab {
    let state = with_main_view(visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    assert!(state.is_open(), "work panel must be open");
    state
        .tabs()
        .iter()
        .find_map(WorkPanelTab::file_diff)
        .cloned()
        .expect("diff tab")
}

fn apply_diff_reply(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    read_number: u64,
    result: Result<FileDiffResult, ClientError>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_work_panel_diff_result(read_number, result, cx);
    });
    draw_settled(visual);
}

fn changed_diff(path: &str, added_line: &str) -> FileDiffResult {
    FileDiffResult {
        file_change: Some(FileChange {
            path: path.to_string(),
            previous_path: None,
            change_kind: FileChangeKind::Changed,
            added_lines: 1,
            removed_lines: 0,
        }),
        patch: format!("@@ -0,0 +1 @@\n+{added_line}\n"),
        is_truncated: false,
    }
}

#[gpui::test]
fn b65_b60_tab_reaches_file_diff_controls_and_enter_or_space_opens_diff(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window_with_two_files(cx);

    tab_until_element_id(&mut visual, "timeline-tool-header-fc1");
    support::press(&mut visual, "enter");
    draw_settled(&mut visual);

    tab_until_element_id(&mut visual, "timeline-tool-diff-fc1-0");
    assert_eq!(
        visual.update(|window, cx| window_focus_origin(window, cx)),
        FocusOrigin::Keyboard
    );
    support::press(&mut visual, "enter");
    draw_settled(&mut visual);
    let first = current_diff_tab(&mut visual, window);
    assert_eq!(first.request_path, "/work/src/first.rs");
    apply_diff_reply(
        &mut visual,
        window,
        first.read_number,
        Ok(changed_diff("src/first.rs", "first-from-enter")),
    );
    assert!(support::a11y_tree(&mut visual).contains("first-from-enter"));

    tab_until_element_id(&mut visual, "timeline-tool-diff-fc1-1");
    assert_eq!(
        visual.update(|window, cx| window_focus_origin(window, cx)),
        FocusOrigin::Keyboard
    );
    support::press(&mut visual, "space");
    draw_settled(&mut visual);
    let second = current_diff_tab(&mut visual, window);
    assert_eq!(second.request_path, "/work/src/second.rs");
    assert!(second.read_number > first.read_number);
    apply_diff_reply(
        &mut visual,
        window,
        second.read_number,
        Ok(changed_diff("src/second.rs", "second-from-space")),
    );
    assert!(support::a11y_tree(&mut visual).contains("second-from-space"));
}
