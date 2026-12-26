//! Real-server desktop test for file preview text selection of spec 16 B21, A4 and row 16-A4-06.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Modifiers, MouseButton, Pixels, TestAppContext,
    VisualTestContext, point, px,
};
use raktar_app::file_preview_model::FilePreviewText;
use raktar_app::file_preview_selection::{FilePreviewSelection, PreviewPoint};
use raktar_app::file_preview_view::FILE_PREVIEW_LINES_ID;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::Route;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{
    CatalogPhase, ConnectionState, CreateProjectInput, CreateThreadInput, PermissionMode,
    ThreadPhase, WorkStyle,
};

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const PROJECT_ID: &str = "project-preview-sel-real";
const PROJECT_TITLE: &str = "Preview selection project";
const THREAD_ID: &str = "thread-preview-sel-real";
const THREAD_TITLE: &str = "Preview selection thread";
const PROVIDER_ID: &str = "local-acp";
const DEFAULT_MODEL: &str = "default";
const CMD_PROJECT: &str = "cmd-preview-sel-project";
const CMD_THREAD: &str = "cmd-preview-sel-thread";
const FILE_REL_PATH: &str = "src/real_400.rs";
const REAL_FILE_LINES: usize = 400;
const WINDOW_WIDTH: i32 = 1200;
const WINDOW_HEIGHT: i32 = 720;
const EDGE_DRAG_OVERSHOOT: f32 = 120.0;
const DRAG_SCROLL_FRAMES: usize = 35;
const LINE_INSET_X: f32 = 4.0;
const LINE_INSET_Y: f32 = 4.0;

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-preview-sel-real-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn copy_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    }
}

fn build_real_400_line_file() -> String {
    (1..=REAL_FILE_LINES)
        .map(|number| {
            format!("pub fn line_{number:03}() -> &'static str {{ \"entry_{number}\t中文🚀\" }}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn wait_shell_event(
    shell: &ShellHandle,
    buffer: &mut Vec<ShellEvent>,
    label: &str,
    mut done: impl FnMut(&ShellEvent) -> bool,
) -> ShellEvent {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        buffer.extend(shell.drain_events());
        if let Some(event) = buffer.iter().find(|event| done(event)) {
            return event.clone();
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        thread::sleep(POLL_STEP);
    }
}

fn start_and_seed_real_server(
    state_home: &Path,
    workspace: &Path,
) -> (ShellHandle, Instant, String, Vec<ShellEvent>) {
    let binary = find_server_binary().expect("find server binary");
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(state_home.to_path_buf()), binary)
            .expect("create launcher");
    let mut local_shell = LocalConnectionShell::new(launcher);
    let started = Instant::now();
    local_shell.start(Duration::ZERO).expect("start shell");
    let shell = ShellHandle::spawn(local_shell, started).expect("spawn shell worker");
    let mut events = Vec::new();
    let connected = wait_shell_event(&shell, &mut events, "connected snapshot", |event| {
        matches!(
            event,
            ShellEvent::Snapshot(snapshot)
                if snapshot.view.state == ConnectionState::Connected
                    && snapshot.view.identity.is_some()
        )
    });
    let environment_id = match connected {
        ShellEvent::Snapshot(snapshot) => snapshot.view.identity.expect("environment id"),
        _ => unreachable!(),
    };
    seed_project_and_thread(&shell, &mut events, workspace);
    (shell, started, environment_id, events)
}

fn seed_project_and_thread(shell: &ShellHandle, events: &mut Vec<ShellEvent>, workspace: &Path) {
    shell
        .for_identity(shell.live_connection().1)
        .start_project_create(
            CMD_PROJECT.to_string(),
            CreateProjectInput {
                project_id: PROJECT_ID.to_string(),
                title: PROJECT_TITLE.to_string(),
                workspace_root: workspace.to_string_lossy().into_owned(),
                create_folder: true,
            },
        )
        .expect("start project create");
    wait_shell_event(shell, events, "project create", |event| {
        matches!(
            event,
            ShellEvent::ProjectCreate { command_id, result }
                if command_id == CMD_PROJECT && result.is_ok()
        )
    });
    shell
        .for_identity(shell.live_connection().1)
        .start_create_thread(
            CMD_THREAD.to_string(),
            CreateThreadInput {
                thread_id: Some(THREAD_ID.to_string()),
                project_id: PROJECT_ID.to_string(),
                title: THREAD_TITLE.to_string(),
                provider_id: PROVIDER_ID.to_string(),
                model: DEFAULT_MODEL.to_string(),
                permission_mode: PermissionMode::Unrestricted,
                work_style: WorkStyle::NormalWork,
                first_message: None,
            },
        )
        .expect("start create thread");
    wait_shell_event(shell, events, "thread create", |event| {
        matches!(
            event,
            ShellEvent::CreateThread { command_id, result }
                if command_id == CMD_THREAD && result.is_ok()
        )
    });
    shell
        .for_identity(shell.live_connection().1)
        .set_thread(Some(THREAD_ID.to_string()))
        .expect("subscribe thread");
    wait_shell_event(shell, events, "live catalog", |event| {
        matches!(
            event,
            ShellEvent::Catalog { data, .. }
                if data.phase == CatalogPhase::Live && data.thread(THREAD_ID).is_some()
        )
    });
    wait_shell_event(shell, events, "live thread", |event| {
        matches!(
            event,
            ShellEvent::Thread(Some(data))
                if data.thread_id == THREAD_ID && data.phase == ThreadPhase::Live
        )
    });
}

fn with_main_view<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut gpui::Window, &mut gpui::Context<MainWindow>) -> R,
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

fn expected_slice(contents: &str, range: (PreviewPoint, PreviewPoint)) -> String {
    let text = FilePreviewText::new(contents.to_string(), contents.len() as u64, false);
    let mut selection = FilePreviewSelection::new();
    selection.set_range(range.0, range.1, &text);
    selection.selected_text(&text).expect("expected text slice")
}

fn wait_for_preview_loaded(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        let now = started.elapsed();
        let loaded = with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(now, cx);
            view.current_work_panel_state()
                .active_tab()
                .and_then(|tab| tab.file_preview())
                .is_some_and(|preview| preview.text.is_some())
        });
        support::draw(visual);
        if loaded {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for real server file content read"
        );
        thread::sleep(POLL_STEP);
    }
}

fn step_drag_frames(visual: &mut VisualTestContext, frames: usize) {
    for _ in 0..frames {
        let requested = visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
        if requested == 0 {
            break;
        }
    }
    support::draw(visual);
}

fn visible_line_bounds(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    line_index: usize,
) -> Option<Bounds<Pixels>> {
    with_main_view(visual, window, |view, _window, _cx| {
        view.preview_visible_line_bounds(line_index)
    })
}

#[gpui::test]
fn b21_a4_16_a4_06_real_server_400_line_file_preview_select_and_copy(cx: &mut TestAppContext) {
    let home = TempHome::new("preview-400");
    let state_home = home.path().join("state");
    let workspace = home.path().join("workspace");
    let file_path = workspace.join("src").join("real_400.rs");
    fs::create_dir_all(file_path.parent().expect("file parent")).expect("create src dir");
    let disk_contents = build_real_400_line_file();
    fs::write(&file_path, &disk_contents).expect("write 400-line file");

    let (shell, started, environment_id, initial_events) =
        start_and_seed_real_server(&state_home, &workspace);
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
        app.set_global(AppRuntime::new(
            Some(shell),
            PlacementTracker::new(placement),
            Some(FileStateStore::new(&state_home)),
            started,
        ));
        install_quit_observer(app);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    let route = Route::Thread {
        environment_id,
        thread_id: THREAD_ID.to_string(),
    };
    let now = started.elapsed();
    with_main_view(&mut visual, window, |view, window, cx| {
        view.welcome_start_without_agent(cx);
        for event in initial_events {
            let _ = view.apply_shell_event(event, now, cx);
        }
        view.open_route(route, window, cx);
        view.poll_at(now, cx);
    });
    support::draw(&mut visual);

    // Open the real 400-line file over the real server route.
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_work_panel_preview(FILE_REL_PATH, None, window, cx);
    });
    wait_for_preview_loaded(&mut visual, window, started);

    let loaded_line_count = with_main_view(&mut visual, window, |view, _window, _cx| {
        let preview = view
            .current_work_panel_state()
            .active_tab()
            .and_then(|tab| tab.file_preview())
            .expect("loaded preview")
            .clone();
        let text = preview.text.expect("loaded text");
        assert_eq!(text.contents.as_ref(), disk_contents);
        text.line_count()
    });
    assert_eq!(loaded_line_count, REAL_FILE_LINES);

    // Select from line 1 and drag past the bottom edge across lines, then copy.
    let viewport = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines viewport");
    let line1 = visible_line_bounds(&mut visual, window, 1).expect("line 1 visible");
    let start = point(
        line1.origin.x + px(LINE_INSET_X),
        line1.origin.y + px(LINE_INSET_Y),
    );
    let below_bottom = point(
        line1.origin.x + px(40.0),
        viewport.bottom() + px(EDGE_DRAG_OVERSHOOT),
    );
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    visual.simulate_mouse_move(below_bottom, Some(MouseButton::Left), Modifiers::none());
    step_drag_frames(&mut visual, DRAG_SCROLL_FRAMES);
    visual.simulate_mouse_up(below_bottom, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);

    let (selection, selected_text) = with_main_view(&mut visual, window, |view, _window, _cx| {
        let preview = view
            .current_work_panel_state()
            .active_tab()
            .and_then(|tab| tab.file_preview())
            .expect("active preview")
            .clone();
        (preview.selection, preview.selected_text())
    });
    let range = selection.ordered_range().expect("real server selection");
    assert_eq!(range.0.line, 1);
    assert!(
        range.1.line >= 15,
        "selection must cross many lines, got {range:?}"
    );
    let expected = expected_slice(&disk_contents, range);
    assert_eq!(selected_text.as_deref(), Some(expected.as_str()));
    assert!(expected.contains("entry_2\t中文🚀"));
    assert!(expected.contains("entry_10\t中文🚀"));
    support::press(&mut visual, copy_key());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(expected)
    );

    // Shut down the local server cleanly before TempHome drops.
    cx.update(|app| app.shutdown());
    cx.run_until_parked();
}
