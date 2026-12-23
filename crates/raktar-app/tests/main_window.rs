use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use gpui::{Bounds, TestAppContext, VisualTestContext, WindowBounds, point, px, size};
use raktar_app::main_window::{
    AppRuntime, install_quit_observer, open_error_window, open_main_window,
};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::window_placement::{Placement, PlacementTracker, default_placement};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-window-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn install_runtime(
    cx: &mut TestAppContext,
    placement: Placement,
    store: Option<FileStateStore>,
    quit_observer: bool,
) {
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            store,
            Instant::now(),
        ));
        if quit_observer {
            install_quit_observer(app);
        }
    });
}

#[gpui::test]
fn b2_b6_b14_main_window_opens_with_placement_and_title(cx: &mut TestAppContext) {
    let dir = TempDir::new("open");
    let placement = Placement {
        x: 50,
        y: 60,
        width: 900,
        height: 700,
        maximized: false,
    };
    install_runtime(cx, placement, Some(FileStateStore::new(dir.path())), false);
    cx.update(|app| open_main_window(app));
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 1);
    let mut visual = VisualTestContext::from_window(windows[0], cx);
    assert_eq!(visual.window_title().as_deref(), Some("Raktar Code"));
    let bounds = visual.update(|window, _| window.window_bounds());
    assert_eq!(
        bounds,
        WindowBounds::Windowed(Bounds::new(
            point(px(50.), px(60.)),
            size(px(900.), px(700.)),
        ))
    );
}

#[gpui::test]
fn b7_close_saves_the_current_placement_immediately(cx: &mut TestAppContext) {
    let dir = TempDir::new("close");
    install_runtime(
        cx,
        default_placement(None),
        Some(FileStateStore::new(dir.path())),
        false,
    );
    cx.update(|app| open_main_window(app));
    cx.run_until_parked();
    let windows = cx.windows();
    let mut visual = VisualTestContext::from_window(windows[0], cx);
    visual.simulate_resize(size(px(900.), px(700.)));
    assert!(visual.simulate_close());
    let saved = FileStateStore::new(dir.path())
        .load_window_placement()
        .expect("close placement record");
    assert_eq!((saved.width, saved.height), (900, 700));
}

#[gpui::test]
fn b7_e15_a20_quit_flushes_a_pending_placement_save(cx: &mut TestAppContext) {
    let dir = TempDir::new("quit");
    install_runtime(
        cx,
        default_placement(None),
        Some(FileStateStore::new(dir.path())),
        true,
    );
    cx.update(|app| open_main_window(app));
    cx.run_until_parked();
    let windows = cx.windows();
    let mut visual = VisualTestContext::from_window(windows[0], cx);
    visual.simulate_resize(size(px(880.), px(680.)));
    cx.update(|app| app.shutdown());
    let saved = FileStateStore::new(dir.path())
        .load_window_placement()
        .expect("flushed placement record");
    assert_eq!((saved.width, saved.height), (880, 680));
}

#[gpui::test]
fn b5_e3_fatal_error_opens_an_app_error_dialog(cx: &mut TestAppContext) {
    cx.update(|app| open_error_window(app, "another live server owns the state home".to_string()));
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 1);
    let mut visual = VisualTestContext::from_window(windows[0], cx);
    assert_eq!(visual.window_title().as_deref(), Some("Raktar Code"));
}
