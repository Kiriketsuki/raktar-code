mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Modifiers, Pixels, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, Window, point, px,
};
use raktar_app::file_diff_model::FileDiffTab;
use raktar_app::file_diff_view::FILE_DIFF_LINES_ID;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::TIMELINE_TOOL_DETAIL_MAX_HEIGHT;
use raktar_app::tool_row_texts;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_model::WorkPanelTab;
use raktar_client::{
    CatalogPhase, ClientError, ConnectionState, CreateProjectInput, CreateThreadInput, FileChange,
    FileChangeKind, FileDiffResult, PermissionMode, ThreadPhase, WorkStyle,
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
const BOUNDS_TOLERANCE: f32 = 1.0;
const SCROLL_PASSES: usize = 40;
const SCROLL_STEP_Y: f32 = -120.0;
const MANY_FILES_COUNT: usize = 30;
const REAL_TEST_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_STEP: Duration = Duration::from_millis(20);
const START_FOLDER_NAME: &str = "start";
const UNIX_HOME_VAR: &str = "HOME";
const WINDOWS_HOME_VAR: &str = "USERPROFILE";
const GIT_USER_NAME: &str = "Test User";
const GIT_USER_EMAIL: &str = "test@example.com";
const REAL_FILE_RELATIVE: &str = "src/real.rs";
const COMMIT_MESSAGE: &str = "initial commit";
const REAL_INITIAL_TEXT: &str =
    "fn value() -> i32 {\n    let initial_value = 1;\n    initial_value\n}\n";
const REAL_UPDATED_TEXT: &str =
    "fn value() -> i32 {\n    let updated_value = 42;\n    updated_value\n}\n";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-tool-diff-{name}-{}-{id}",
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

fn thread_data_with_projection(revision: u64, projection: Value) -> ThreadData {
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Alpha".to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn run_projection(status: &str, items: Vec<Value>) -> Value {
    json!({
        "thread": {"thread_id": THREAD_ID, "title": "Alpha", "status": status},
        "runs": [{
            "run_id": RUN_ID,
            "thread_id": THREAD_ID,
            "ordinal": 1,
            "user_message_id": "u1",
            "status": status,
            "provider": "fake",
            "model": "model",
            "requested_at": TIMESTAMP,
            "started_at": TIMESTAMP,
            "completed_at": (status == "completed").then_some(TIMESTAMP),
            "on_hold": false
        }],
        "pending_requests": [],
        "items": items
    })
}

fn user_item(id: &str, ordinal: u64, text: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "user",
            "maker": "user",
            "text": text,
            "created_at": TIMESTAMP
        },
        "updated_at": TIMESTAMP
    })
}

fn assistant_item(id: &str, ordinal: u64, text: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "assistant",
            "maker": "agent",
            "text": text,
            "created_at": TIMESTAMP
        },
        "updated_at": TIMESTAMP
    })
}

fn file_change_item(id: &str, ordinal: u64, body: Value) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": "file_change",
        "status": "completed",
        "body": body,
        "updated_at": TIMESTAMP
    })
}

fn tool_item(id: &str, ordinal: u64, kind: &str, title: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": kind,
        "status": "completed",
        "body": {
            "title": title,
            "created_at": TIMESTAMP
        },
        "updated_at": TIMESTAMP
    })
}

fn open_thread_window(
    cx: &mut TestAppContext,
    name: &str,
    root: &str,
    projection: Value,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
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
    show_thread(&mut visual, window, root, projection);
    let worker = support::spawn_unstarted_worker(dir.path());
    support::install_shell_runtime(cx, dir.path(), WINDOW_WIDTH, WINDOW_HEIGHT, worker);
    (dir, window, visual)
}

fn show_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, root: &str, proj: Value) {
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
        view.apply_catalog_data(catalog_for(root), cx);
        view.apply_thread_data(Some(thread_data_with_projection(1, proj)), cx);
    });
    draw_settled(visual);
}

fn click_id(visual: &mut VisualTestContext, selector: &str) {
    let bounds = support::bounds_of(visual, selector)
        .unwrap_or_else(|| panic!("missing bounds for {selector}"));
    visual.simulate_click(bounds.center(), Modifiers::none());
    draw_settled(visual);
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

fn a11y_labels(tree: &str) -> Vec<String> {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    root.get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|nodes| nodes.values())
        .filter_map(|node| {
            node.get("aria")
                .and_then(|aria| aria.get("label"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect()
}

fn assert_labels_name_last_commit_not_step(labels: &[String]) {
    assert!(
        labels.iter().any(|label| label.contains("last commit")),
        "expected last commit wording in a11y labels: {labels:?}"
    );
    assert!(
        !labels
            .iter()
            .any(|label| label.to_lowercase().contains("this step")),
        "labels must never say this step: {labels:?}"
    );
}

fn bounds_inside_vertical(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    let inner_top = inner.origin.y.as_f32();
    let inner_bottom = inner_top + inner.size.height.as_f32();
    let outer_top = outer.origin.y.as_f32();
    let outer_bottom = outer_top + outer.size.height.as_f32();
    inner_top >= outer_top - BOUNDS_TOLERANCE && inner_bottom <= outer_bottom + BOUNDS_TOLERANCE
}

fn scroll_detail_down(visual: &mut VisualTestContext, detail_selector: &str, target: &str) {
    for _ in 0..SCROLL_PASSES {
        let detail = support::bounds_of(visual, detail_selector).expect("detail bounds");
        if let Some(last) = support::bounds_of(visual, target)
            && bounds_inside_vertical(last, detail)
        {
            return;
        }
        let position = detail.center();
        visual.simulate_mouse_move(position, None::<gpui::MouseButton>, Modifiers::none());
        visual.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.0), px(SCROLL_STEP_Y))),
            ..Default::default()
        });
        draw_settled(visual);
    }
    let detail = support::bounds_of(visual, detail_selector).expect("detail bounds");
    let last = support::bounds_of(visual, target).expect("last control bounds");
    assert!(
        bounds_inside_vertical(last, detail),
        "last control must scroll inside detail box: last={last:?} detail={detail:?}"
    );
}

#[gpui::test]
fn b65_a18_b66_open_file_change_row_shows_controls_and_opens_second_file(cx: &mut TestAppContext) {
    let items = vec![
        user_item("u1", 1, "Edit two files"),
        file_change_item(
            "fc1",
            2,
            json!({"title": "Edit", "changed_files": ["src/first.rs", "src/second.rs"], "created_at": TIMESTAMP}),
        ),
    ];
    let (_dir, window, mut visual) = open_thread_window(
        cx,
        "two-files",
        WORK_FOLDER,
        run_projection("running", items),
    );
    click_id(&mut visual, "timeline-tool-header-fc1");
    assert!(support::bounds_of(&mut visual, "timeline-tool-diff-fc1-0").is_some());
    assert!(support::bounds_of(&mut visual, "timeline-tool-diff-fc1-1").is_some());
    let labels = a11y_labels(&support::a11y_tree(&mut visual));
    assert!(labels.iter().any(|label| label.contains("src/first.rs")));
    assert!(labels.iter().any(|label| label.contains("src/second.rs")));
    assert_labels_name_last_commit_not_step(&labels);

    click_id(&mut visual, "timeline-tool-diff-fc1-1");
    assert_eq!(diff_tab_count(&mut visual, window), 1);
    let first_open = current_diff_tab(&mut visual, window);
    assert_eq!(first_open.request_path, "/work/src/second.rs");
    assert!(first_open.body_open);
    apply_diff_reply(
        &mut visual,
        window,
        first_open.read_number,
        Ok(changed_diff("src/second.rs", "second-change")),
    );
    assert!(support::a11y_tree(&mut visual).contains("src/second.rs"));

    click_id(&mut visual, "timeline-tool-diff-fc1-1");
    let reread = current_diff_tab(&mut visual, window);
    assert_eq!(diff_tab_count(&mut visual, window), 1);
    assert!(reread.read_number > first_open.read_number);

    click_id(&mut visual, "timeline-tool-diff-fc1-0");
    let switched = current_diff_tab(&mut visual, window);
    assert_eq!(diff_tab_count(&mut visual, window), 1);
    assert_eq!(switched.request_path, "/work/src/first.rs");
    assert!(switched.read_number > reread.read_number);
}

#[gpui::test]
fn b65_b213_item_without_changed_files_has_no_diff_control(cx: &mut TestAppContext) {
    let items = vec![
        user_item("u1", 1, "Edit files"),
        file_change_item(
            "fc-none",
            2,
            json!({
                "title": "Edit without list",
                "input": "- old\n+ new",
                "created_at": TIMESTAMP
            }),
        ),
        file_change_item(
            "fc-empty",
            3,
            json!({
                "title": "Edit empty list",
                "changed_files": [],
                "created_at": TIMESTAMP
            }),
        ),
    ];
    let (_dir, _window, mut visual) = open_thread_window(
        cx,
        "no-changed-files",
        WORK_FOLDER,
        run_projection("running", items),
    );
    click_id(&mut visual, "timeline-fold-header-fold:group:r1:fc-none");
    click_id(&mut visual, "timeline-tool-header-fc-none");
    assert!(support::bounds_of(&mut visual, "timeline-tool-detail-fc-none").is_some());
    assert!(support::bounds_of(&mut visual, "timeline-tool-diff-fc-none-0").is_none());
    assert!(support::bounds_of(&mut visual, "timeline-tool-diff-fc-empty-0").is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains(tool_row_texts::OPEN_DIFF_CONTROL_LABEL));
}

#[gpui::test]
fn b65_a18_b31_invisible_character_in_changed_file_path_shows_by_name(cx: &mut TestAppContext) {
    let bidi_path = "src/safe\u{202E}txt.rs";
    let esc_path = "src/a\u{001B}b.rs";
    let items = vec![
        user_item("u1", 1, "Check path names"),
        file_change_item(
            "fc-invis",
            2,
            json!({
                "title": "Edit unusual paths",
                "changed_files": [bidi_path, esc_path],
                "created_at": TIMESTAMP
            }),
        ),
    ];
    let (_dir, window, mut visual) = open_thread_window(
        cx,
        "invisible-chars",
        WORK_FOLDER,
        run_projection("running", items),
    );
    click_id(&mut visual, "timeline-tool-header-fc-invis");
    let labels = a11y_labels(&support::a11y_tree(&mut visual));
    assert!(
        labels.iter().any(|label| label.contains("U+202E")),
        "missing U+202E in labels: {labels:?}"
    );
    assert!(
        labels.iter().any(|label| label.contains("\\e")),
        "missing escape name in labels: {labels:?}"
    );
    click_id(&mut visual, "timeline-tool-diff-fc-invis-0");
    let tab = current_diff_tab(&mut visual, window);
    assert_eq!(tab.request_path, format!("{WORK_FOLDER}/{bidi_path}"));
}

#[gpui::test]
fn b18_b19_b65_open_diff_control_inside_ended_run_fold_and_tool_group_fold(
    cx: &mut TestAppContext,
) {
    let items = vec![
        user_item("u1", 1, "Run three steps"),
        tool_item("cmd1", 2, "command", "Check repo"),
        file_change_item(
            "fc-fold",
            3,
            json!({
                "title": "Edit folded file",
                "changed_files": ["src/folded.rs"],
                "created_at": TIMESTAMP
            }),
        ),
        tool_item("rd1", 4, "file_read", "Read folded file"),
        assistant_item("a1", 5, "All done."),
    ];
    let (_dir, window, mut visual) = open_thread_window(
        cx,
        "nested-folds",
        WORK_FOLDER,
        run_projection("completed", items),
    );
    assert!(support::bounds_of(&mut visual, "timeline-fold-row-fold:run:r1").is_some());
    click_id(&mut visual, "timeline-fold-header-fold:run:r1");
    assert!(support::bounds_of(&mut visual, "timeline-fold-row-fold:group:r1:cmd1").is_some());
    click_id(&mut visual, "timeline-fold-header-fold:group:r1:cmd1");
    assert!(support::bounds_of(&mut visual, "timeline-tool-row-fc-fold").is_some());
    click_id(&mut visual, "timeline-tool-header-fc-fold");
    assert!(support::bounds_of(&mut visual, "timeline-tool-diff-fc-fold-0").is_some());
    click_id(&mut visual, "timeline-tool-diff-fc-fold-0");
    let tab = current_diff_tab(&mut visual, window);
    assert_eq!(tab.request_path, "/work/src/folded.rs");
    apply_diff_reply(
        &mut visual,
        window,
        tab.read_number,
        Ok(changed_diff("src/folded.rs", "folded-line")),
    );
    assert!(support::a11y_tree(&mut visual).contains("src/folded.rs"));
}

#[gpui::test]
fn b65_overflow_many_changed_files_scrolls_and_opens_last_file(cx: &mut TestAppContext) {
    let paths: Vec<String> = (1..=MANY_FILES_COUNT)
        .map(|index| format!("src/file_{index:02}.rs"))
        .collect();
    let items = vec![
        user_item("u1", 1, "Edit many files"),
        file_change_item(
            "fc-many",
            2,
            json!({
                "title": "Edit thirty files",
                "changed_files": paths,
                "created_at": TIMESTAMP
            }),
        ),
    ];
    let (_dir, window, mut visual) = open_thread_window(
        cx,
        "many-files",
        WORK_FOLDER,
        run_projection("running", items),
    );
    click_id(&mut visual, "timeline-tool-header-fc-many");
    let detail = support::bounds_of(&mut visual, "timeline-tool-detail-fc-many").expect("detail");
    assert!(
        detail.size.height.as_f32() <= TIMELINE_TOOL_DETAIL_MAX_HEIGHT + BOUNDS_TOLERANCE,
        "detail height {} exceeded max {TIMELINE_TOOL_DETAIL_MAX_HEIGHT}",
        detail.size.height.as_f32()
    );
    let first = support::bounds_of(&mut visual, "timeline-tool-diff-fc-many-0").expect("first");
    assert!(bounds_inside_vertical(first, detail));
    let last_selector = format!("timeline-tool-diff-fc-many-{}", MANY_FILES_COUNT - 1);
    let last_before = support::bounds_of(&mut visual, &last_selector).expect("last");
    assert!(
        last_before.origin.y.as_f32()
            >= detail.origin.y.as_f32() + detail.size.height.as_f32() - BOUNDS_TOLERANCE
    );

    scroll_detail_down(&mut visual, "timeline-tool-detail-fc-many", &last_selector);
    click_id(&mut visual, &last_selector);
    let tab = current_diff_tab(&mut visual, window);
    assert_eq!(tab.request_path, "/work/src/file_30.rs");
}

fn start_real_worker(home: &TempDir) -> ShellHandle {
    let start_folder = home.path().join(START_FOLDER_NAME);
    fs::create_dir_all(&start_folder).expect("create start folder");
    let working_folder = start_folder.into_os_string();
    let launcher = LocalServerLauncher::with_binary_and_env(
        LauncherConfig::new(home.path().to_path_buf()),
        find_server_binary().expect("find server binary"),
        move |name| {
            if name == UNIX_HOME_VAR || name == WINDOWS_HOME_VAR {
                Some(working_folder.clone())
            } else {
                None
            }
        },
    )
    .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    ShellHandle::spawn(shell, Instant::now()).expect("spawn worker")
}

fn wait_real_connected(handle: &ShellHandle) {
    let deadline = Instant::now() + REAL_TEST_TIMEOUT;
    while Instant::now() < deadline {
        for event in handle.drain_events() {
            if let ShellEvent::Snapshot(snapshot) = event
                && snapshot.server_ready
                && snapshot.view.state == ConnectionState::Connected
            {
                return;
            }
        }
        thread::sleep(POLL_STEP);
    }
    panic!("real server did not reach connected state");
}

fn register_real_project(handle: &ShellHandle, repo: &Path) {
    let project = CreateProjectInput {
        project_id: PROJECT_ID.to_string(),
        title: "Work".to_string(),
        workspace_root: repo.to_string_lossy().into_owned(),
        create_folder: false,
    };
    handle
        .start_project_create("cmd-project".to_string(), project)
        .expect("start project create");
    wait_shell_event(handle, |event| {
        matches!(event, ShellEvent::ProjectCreate { command_id, result }
            if command_id == "cmd-project" && result.is_ok())
    });
    let thread = CreateThreadInput {
        thread_id: Some(THREAD_ID.to_string()),
        project_id: PROJECT_ID.to_string(),
        title: "Alpha".to_string(),
        provider_id: "local-acp".to_string(),
        model: "default".to_string(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::NormalWork,
        first_message: None,
    };
    handle
        .start_create_thread("cmd-thread".to_string(), thread)
        .expect("start create thread");
    wait_shell_event(handle, |event| {
        matches!(event, ShellEvent::CreateThread { command_id, result }
            if command_id == "cmd-thread" && result.is_ok())
    });
}

fn wait_shell_event(handle: &ShellHandle, mut ready: impl FnMut(&ShellEvent) -> bool) {
    let deadline = Instant::now() + REAL_TEST_TIMEOUT;
    while Instant::now() < deadline {
        if handle.drain_events().iter().any(&mut ready) {
            return;
        }
        thread::sleep(POLL_STEP);
    }
    panic!("real server command event timed out");
}

fn run_git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init_real_repo(repo: &Path) -> PathBuf {
    let target = repo.join(REAL_FILE_RELATIVE);
    let parent = target.parent().expect("file parent");
    fs::create_dir_all(parent).expect("create parent dir");
    fs::write(&target, REAL_INITIAL_TEXT).expect("write initial file");
    run_git(repo, &["init"]);
    run_git(repo, &["config", "user.name", GIT_USER_NAME]);
    run_git(repo, &["config", "user.email", GIT_USER_EMAIL]);
    run_git(repo, &["add", REAL_FILE_RELATIVE]);
    run_git(repo, &["commit", "-m", COMMIT_MESSAGE]);
    fs::write(&target, REAL_UPDATED_TEXT).expect("modify file");
    target
}

fn poll_until_diff_lines(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let deadline = Instant::now() + REAL_TEST_TIMEOUT;
    while Instant::now() < deadline {
        with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(Duration::from_secs(1), cx);
        });
        support::draw(visual);
        if visual.debug_bounds(FILE_DIFF_LINES_ID).is_some() {
            return;
        }
        thread::sleep(POLL_STEP);
    }
    panic!("real server diff reply did not render");
}

fn open_window_with_handle(
    cx: &mut TestAppContext,
    store_dir: &Path,
    handle: ShellHandle,
) -> (AnyWindowHandle, VisualTestContext) {
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            Some(handle),
            PlacementTracker::new(placement),
            Some(FileStateStore::new(store_dir)),
            Instant::now(),
        ));
        install_quit_observer(app);
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let visual = VisualTestContext::from_window(window, cx);
    (window, visual)
}

#[gpui::test]
fn b65_b66_real_server_window_opens_real_git_diff_from_timeline_row(cx: &mut TestAppContext) {
    let home = TempDir::new("real-window");
    let repo = home.path().join("repo");
    let _target = init_real_repo(&repo);
    let repo_text = repo.to_string_lossy().into_owned();
    let handle = start_real_worker(&home);
    wait_real_connected(&handle);
    register_real_project(&handle, &repo);
    let (window, mut visual) = open_window_with_handle(cx, home.path(), handle);
    let items = vec![
        user_item("u1", 1, "Update real file"),
        file_change_item(
            "fc-real",
            2,
            json!({"title": "Edit real.rs", "changed_files": [REAL_FILE_RELATIVE], "created_at": TIMESTAMP}),
        ),
    ];
    show_thread(
        &mut visual,
        window,
        &repo_text,
        run_projection("running", items),
    );
    click_id(&mut visual, "timeline-tool-header-fc-real");
    click_id(&mut visual, "timeline-tool-diff-fc-real-0");
    poll_until_diff_lines(&mut visual, window);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(REAL_FILE_RELATIVE));
    assert!(tree.contains("updated_value"));
    assert!(tree.contains("initial_value"));
    drop(visual);
    cx.update(|app| app.shutdown());
}
