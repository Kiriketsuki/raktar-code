use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Context, KeyDownEvent, KeyUpEvent, Keystroke,
    TestAppContext, VisualTestContext, Window, WindowBounds, point, px, size,
};
use raktar_app::error_notice::ErrorOrigin;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{
    AppRuntime, MainWindow, install_quit_observer, open_error_window, open_main_window,
};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadRow};
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::window_placement::{Placement, PlacementTracker, initial_placement};
use raktar_client::{ClientError, ConnectionState, ConnectionUpdate, FailureReason};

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

fn draw_window(visual: &mut VisualTestContext) {
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
}

fn send_shell_event(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    event: ShellEvent,
    now: Duration,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(event, now, cx);
        view.poll_at(now, cx);
    });
}

fn poll_main(visual: &mut VisualTestContext, window: AnyWindowHandle, now: Duration) {
    with_main_view(visual, window, |view, _window, cx| {
        view.poll_at(now, cx);
    });
}

fn open_main_window_visual(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    install_runtime(
        cx,
        initial_placement(None, None, None, &[]),
        Some(FileStateStore::new(dir.path())),
        false,
    );
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    (dir, window, visual)
}

fn catalog_with_thread_title(title: &str) -> CatalogData {
    catalog_with_project_title("Work", title)
}

fn catalog_with_project_title(project_title: &str, title: &str) -> CatalogData {
    CatalogData {
        phase: raktar_client::CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: project_title.to_string(),
            workspace_root: String::new(),
            updated_at: "2027-01-01T00:00:00Z".parse().ok(),
        }]
        .into(),
        threads: vec![ThreadRow {
            thread_id: "t1".to_string(),
            project_id: "p1".to_string(),
            title: title.to_string(),
            retired: false,
            created_at: "2027-01-01T00:00:00Z".parse().ok(),
            last_person_message_at: None,
            ..Default::default()
        }]
        .into(),
    }
}

fn thread_route() -> Route {
    Route::Thread {
        environment_id: "env-1".to_string(),
        thread_id: "t1".to_string(),
    }
}

fn shell_snapshot(state: ConnectionState, failure: Option<ClientError>) -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state,
        failure,
        retry_delay: None,
        identity: Some("env-a".to_string()),
        address_generation: 0,
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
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
    cx.update(open_main_window);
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
        initial_placement(None, None, None, &[]),
        Some(FileStateStore::new(dir.path())),
        false,
    );
    cx.update(open_main_window);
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
        initial_placement(None, None, None, &[]),
        Some(FileStateStore::new(dir.path())),
        true,
    );
    cx.update(open_main_window);
    cx.run_until_parked();
    let windows = cx.windows();
    let visual = VisualTestContext::from_window(windows[0], cx);
    visual.simulate_resize(size(px(880.), px(680.)));
    cx.update(|app| app.shutdown());
    let saved = FileStateStore::new(dir.path())
        .load_window_placement()
        .expect("flushed placement record");
    assert_eq!((saved.width, saved.height), (880, 680));
}

#[gpui::test]
fn b5_e3_fatal_error_opens_an_app_error_dialog(cx: &mut TestAppContext) {
    cx.update(|app| {
        open_error_window(
            app,
            ErrorOrigin::Startup,
            "another live server owns the state home".to_string(),
        );
    });
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 1);
    let mut visual = VisualTestContext::from_window(windows[0], cx);
    assert_eq!(visual.window_title().as_deref(), Some("Raktar Code"));
}

#[gpui::test]
fn b14_b20_r1_5_window_title_follows_catalog_titles_and_renames(cx: &mut TestAppContext) {
    let dir = TempDir::new("title");
    install_runtime(
        cx,
        initial_placement(None, None, None, &[]),
        Some(FileStateStore::new(dir.path())),
        false,
    );
    cx.update(open_main_window);
    cx.run_until_parked();
    let windows = cx.windows();
    let mut visual = VisualTestContext::from_window(windows[0], cx);
    with_main_view(&mut visual, windows[0], |view, window, cx| {
        view.open_route(thread_route(), window, cx);
        view.apply_catalog_data(catalog_with_thread_title("Alpha"), cx);
    });
    draw_window(&mut visual);
    assert_eq!(visual.window_title().as_deref(), Some("Work / Alpha"));
    let top = with_main_view(&mut visual, windows[0], |view, _window, _cx| {
        view.route_view().top_bar()
    });
    assert_eq!(top.project_title.as_deref(), Some("Work"));
    assert_eq!(top.thread_title.as_deref(), Some("Alpha"));
    with_main_view(&mut visual, windows[0], |view, _window, cx| {
        view.apply_catalog_data(catalog_with_thread_title("Gamma"), cx);
    });
    draw_window(&mut visual);
    assert_eq!(visual.window_title().as_deref(), Some("Work / Gamma"));
    with_main_view(&mut visual, windows[0], |view, _window, cx| {
        view.apply_catalog_data(catalog_with_thread_title("   "), cx);
    });
    draw_window(&mut visual);
    assert_eq!(visual.window_title().as_deref(), Some("Raktar Code"));
}

#[gpui::test]
fn b19_e7_a10_r1_4_not_found_home_control_works_by_keyboard(cx: &mut TestAppContext) {
    let dir = TempDir::new("not-found");
    install_runtime(
        cx,
        initial_placement(None, None, None, &[]),
        Some(FileStateStore::new(dir.path())),
        false,
    );
    cx.update(open_main_window);
    cx.run_until_parked();
    let windows = cx.windows();
    let mut visual = VisualTestContext::from_window(windows[0], cx);
    with_main_view(&mut visual, windows[0], |view, window, cx| {
        view.open_route(Route::Unknown, window, cx);
    });
    draw_window(&mut visual);
    assert_eq!(
        with_main_view(&mut visual, windows[0], |view, _window, _cx| {
            view.route().clone()
        }),
        Route::Unknown
    );
    with_main_view(&mut visual, windows[0], |view, window, cx| {
        let focus = view.home_focus().clone();
        window.focus(&focus, cx);
    });
    draw_window(&mut visual);
    let enter = Keystroke::parse("enter").expect("enter keystroke");
    visual.simulate_event(KeyDownEvent {
        keystroke: enter.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    visual.simulate_event(KeyUpEvent { keystroke: enter });
    draw_window(&mut visual);
    let route = with_main_view(&mut visual, windows[0], |view, _window, _cx| {
        view.route().clone()
    });
    assert_eq!(route, Route::Home);
    let history_len = with_main_view(&mut visual, windows[0], |view, _window, _cx| {
        view.route_history().entries().len()
    });
    assert_eq!(history_len, 2);
}

#[gpui::test]
fn b34_b40_a17_r1_6_letter_tile_adds_no_screen_reader_text(cx: &mut TestAppContext) {
    let dir = TempDir::new("tile-a11y");
    install_runtime(
        cx,
        initial_placement(None, None, None, &[]),
        Some(FileStateStore::new(dir.path())),
        false,
    );
    cx.update(open_main_window);
    cx.run_until_parked();
    let windows = cx.windows();
    let mut visual = VisualTestContext::from_window(windows[0], cx);
    with_main_view(&mut visual, windows[0], |view, window, cx| {
        view.open_route(thread_route(), window, cx);
        view.apply_catalog_data(catalog_with_project_title("Harbor", "Alpha"), cx);
    });
    draw_window(&mut visual);
    visual.simulate_accessibility_activation();
    draw_window(&mut visual);
    let tree = visual
        .update(|window, _cx| window.debug_a11y_tree_json())
        .unwrap_or_default();
    let signs = raktar_app::letter_tile::letter_tile("Harbor").signs;
    assert_eq!(signs, "HR");
    assert!(!tree.contains(&signs));
}

#[gpui::test]
fn o1_r1_3_standing_notice_follows_connection_state_after_first_connect(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main_window_visual(cx, "connection-notice");
    send_shell_event(
        &mut visual,
        window,
        shell_snapshot(ConnectionState::Connected, None),
        Duration::from_secs(0),
    );
    draw_window(&mut visual);
    assert!(visual.debug_bounds("standing-notice").is_none());
    let break_error = ClientError::transport(FailureReason::ConnectionBreak, "connection break");
    send_shell_event(
        &mut visual,
        window,
        shell_snapshot(ConnectionState::Reconnecting, Some(break_error)),
        Duration::from_secs(1),
    );
    poll_main(&mut visual, window, Duration::from_secs(2));
    draw_window(&mut visual);
    assert!(visual.debug_bounds("standing-notice").is_none());
    poll_main(&mut visual, window, Duration::from_secs(3));
    draw_window(&mut visual);
    assert!(visual.debug_bounds("standing-notice").is_some());
    assert!(visual.debug_bounds("standing-notice-retry").is_some());
    visual.simulate_accessibility_activation();
    draw_window(&mut visual);
    let tree = visual
        .update(|window, _cx| window.debug_a11y_tree_json())
        .unwrap_or_default();
    assert!(tree.contains("Reconnecting"));
    assert!(tree.contains("connection break"));
    assert!(tree.contains("Retry local connection"));
    send_shell_event(
        &mut visual,
        window,
        shell_snapshot(ConnectionState::Connected, None),
        Duration::from_secs(4),
    );
    draw_window(&mut visual);
    assert!(visual.debug_bounds("standing-notice").is_none());
}

#[gpui::test]
fn o1_b7_b162_failed_mismatch_shows_note_and_retry_at_once(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main_window_visual(cx, "connection-failed");
    send_shell_event(
        &mut visual,
        window,
        shell_snapshot(ConnectionState::Connected, None),
        Duration::from_secs(0),
    );
    let mismatch =
        ClientError::protocol_with(FailureReason::EnvironmentMismatch, "environment mismatch");
    send_shell_event(
        &mut visual,
        window,
        shell_snapshot(ConnectionState::Failed, Some(mismatch)),
        Duration::from_secs(1),
    );
    draw_window(&mut visual);
    assert!(visual.debug_bounds("standing-notice").is_some());
    assert!(visual.debug_bounds("standing-notice-retry").is_some());
    visual.simulate_accessibility_activation();
    draw_window(&mut visual);
    let tree = visual
        .update(|window, _cx| window.debug_a11y_tree_json())
        .unwrap_or_default();
    assert!(tree.contains("Failed"));
    assert!(tree.contains("environment mismatch"));
    assert!(tree.contains("Another environment answers at the local address"));
    assert!(tree.contains("Retry local connection"));
}

#[gpui::test]
fn o1_r2_n1_retry_focus_keeps_after_state_change(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main_window_visual(cx, "notice-focus");
    send_shell_event(
        &mut visual,
        window,
        shell_snapshot(ConnectionState::Connected, None),
        Duration::from_secs(0),
    );
    let break_error = ClientError::transport(FailureReason::ConnectionBreak, "connection break");
    send_shell_event(
        &mut visual,
        window,
        shell_snapshot(ConnectionState::Reconnecting, Some(break_error)),
        Duration::from_secs(1),
    );
    poll_main(&mut visual, window, Duration::from_secs(3));
    draw_window(&mut visual);
    let focus = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.notice_focus().clone()
    });
    with_main_view(&mut visual, window, |_view, window, cx| {
        window.focus(&focus, cx);
    });
    draw_window(&mut visual);
    assert!(with_main_view(&mut visual, window, |view, window, _cx| {
        view.notice_focus().is_focused(window)
    }));
    let mismatch =
        ClientError::protocol_with(FailureReason::EnvironmentMismatch, "environment mismatch");
    send_shell_event(
        &mut visual,
        window,
        shell_snapshot(ConnectionState::Failed, Some(mismatch)),
        Duration::from_secs(4),
    );
    draw_window(&mut visual);
    assert!(visual.debug_bounds("standing-notice-retry").is_some());
    assert!(with_main_view(&mut visual, window, |view, window, _cx| {
        view.notice_focus().is_focused(window)
    }));
}

#[gpui::test]
fn o1_r2_n1_retry_focus_moves_to_visible_root_when_notice_goes(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main_window_visual(cx, "notice-focus-lost");
    send_shell_event(
        &mut visual,
        window,
        shell_snapshot(ConnectionState::Connected, None),
        Duration::from_secs(0),
    );
    let break_error = ClientError::transport(FailureReason::ConnectionBreak, "connection break");
    send_shell_event(
        &mut visual,
        window,
        shell_snapshot(ConnectionState::Reconnecting, Some(break_error)),
        Duration::from_secs(1),
    );
    poll_main(&mut visual, window, Duration::from_secs(3));
    draw_window(&mut visual);
    let focus = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.notice_focus().clone()
    });
    with_main_view(&mut visual, window, |_view, window, cx| {
        window.focus(&focus, cx);
    });
    draw_window(&mut visual);
    send_shell_event(
        &mut visual,
        window,
        shell_snapshot(ConnectionState::Connected, None),
        Duration::from_secs(4),
    );
    draw_window(&mut visual);
    assert!(visual.debug_bounds("standing-notice").is_none());
    with_main_view(&mut visual, window, |view, window, _cx| {
        assert!(!view.notice_focus().is_focused(window));
        assert!(view.root_focus().is_focused(window));
        assert!(view.root_focus().is_rendered(window));
    });
}
