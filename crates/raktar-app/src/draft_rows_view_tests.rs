use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, AppContext, TestAppContext, VisualTestContext, Window, point, px};
use jiff::Timestamp;
use raktar_client::{CatalogPhase, ConnectionState};

use super::*;
use crate::app_lifecycle::set_drafts;
use crate::catalog_data::{CatalogData, ProjectRow, ThreadRow};
use crate::local_connection::LocalConnectionView;
use crate::local_state::Draft;
use crate::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use crate::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use crate::storage::{FileStateStore, LocalStateStore};
use crate::theme::{SIDEBAR_PART_HEIGHT, SIDEBAR_ROW_HEIGHT, SIDEBAR_WIDTH, TOP_BAR_HEIGHT};
use crate::window_placement::{Placement, PlacementTracker};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const ENV_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const PROJECT_TITLE: &str = "Harbor Notes";
const BASE_TIME_MS: i64 = 1_800_000_000_000;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-draft-view-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn draw(visual: &mut VisualTestContext) {
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    visual.run_until_parked();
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

fn a11y_tree(visual: &mut VisualTestContext) -> String {
    visual.simulate_accessibility_activation();
    draw(visual);
    visual
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default()
}

fn draft(id: &str, created_at_ms: i64, text: &str) -> Draft {
    Draft {
        draft_id: id.to_string(),
        environment_id: ENV_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms,
        text: text.to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn thread_row(id: &str, title: &str, created_at_ms: i64) -> ThreadRow {
    ThreadRow {
        thread_id: id.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: title.to_string(),
        created_at: Some(
            Timestamp::from_millisecond(BASE_TIME_MS + created_at_ms).expect("timestamp"),
        ),
        ..Default::default()
    }
}

fn open_sidebar(
    cx: &mut TestAppContext,
    name: &str,
    drafts: Vec<Draft>,
    threads: Vec<ThreadRow>,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path.clone());
    let map: BTreeMap<String, Draft> = drafts
        .into_iter()
        .map(|item| (item.draft_id.clone(), item))
        .collect();
    store.save_drafts(&map).expect("save drafts");
    let placement = Placement {
        x: 0,
        y: 0,
        width: 1100,
        height: 700,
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
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    draw(&mut visual);
    let snapshot = ShellSnapshot {
        view: LocalConnectionView {
            state: ConnectionState::Connected,
            identity: Some(ENV_ID.to_string()),
            ..LocalConnectionView::initial()
        },
        server_ready: true,
        readiness_seen: true,
    };
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(ShellEvent::Snapshot(snapshot), Duration::ZERO, cx);
    });
    draw(&mut visual);
    let data = CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: PROJECT_TITLE.to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: threads.into(),
    };
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(data, cx);
    });
    draw(&mut visual);
    (dir, window, visual)
}

fn scroll_list(visual: &mut VisualTestContext, delta_y: f32) {
    let position = point(
        px(SIDEBAR_WIDTH / 2.0),
        px(TOP_BAR_HEIGHT + SIDEBAR_PART_HEIGHT + 40.0),
    );
    visual.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(delta_y))),
        ..Default::default()
    });
    draw(visual);
}

fn scroll_y(visual: &mut VisualTestContext, window: AnyWindowHandle) -> f32 {
    with_main_view(visual, window, |view, _window, _cx| {
        view.thread_list
            .scroll_handle
            .0
            .borrow()
            .base_handle
            .offset()
            .y
            .as_f32()
    })
}

#[gpui::test]
fn d3_a35_many_drafts_and_threads_scroll_to_last_rows(cx: &mut TestAppContext) {
    let drafts: Vec<Draft> = (0..60)
        .map(|index| {
            draft(
                &format!("draft-{index:02}"),
                60_000 - index as i64,
                &format!("Draft {index:02}"),
            )
        })
        .collect();
    let threads: Vec<ThreadRow> = (0..60)
        .map(|index| {
            thread_row(
                &format!("t{index:02}"),
                &format!("Thread {index:02}"),
                60_000 - index as i64,
            )
        })
        .collect();
    let (_dir, window, mut visual) = open_sidebar(cx, "many", drafts, threads);
    let tree = a11y_tree(&mut visual);
    assert!(tree.contains("Draft, Draft 00, Harbor Notes"));
    assert!(!tree.contains("Draft, Draft 59, Harbor Notes"));
    scroll_list(&mut visual, -59.0 * SIDEBAR_ROW_HEIGHT);
    let tree = a11y_tree(&mut visual);
    assert!(tree.contains("Draft, Draft 59, Harbor Notes"));
    assert!(visual.debug_bounds(DRAFT_ROWS_SEPARATOR_ID).is_some());
    scroll_list(&mut visual, -2_000.0);
    let tree = a11y_tree(&mut visual);
    assert!(tree.contains("Thread 59"));
    assert!(scroll_y(&mut visual, window) <= 0.0);
}

#[gpui::test]
fn f2_a35_removed_top_draft_keeps_scroll_with_next_row(cx: &mut TestAppContext) {
    let drafts = vec![
        draft("draft-a", 4_000, "Draft A"),
        draft("draft-b", 3_000, "Draft B"),
        draft("draft-c", 2_000, "Draft C"),
        draft("draft-d", 1_000, "Draft D"),
    ];
    let next_map: BTreeMap<String, Draft> = drafts
        .iter()
        .filter(|item| item.draft_id != "draft-b")
        .map(|item| (item.draft_id.clone(), item.clone()))
        .collect();
    let threads: Vec<ThreadRow> = (0..60)
        .map(|index| {
            thread_row(
                &format!("t{index:02}"),
                &format!("Thread {index:02}"),
                60_000 - index as i64,
            )
        })
        .collect();
    let (_dir, window, mut visual) = open_sidebar(cx, "f2", drafts, threads);
    with_main_view(&mut visual, window, |view, _window, _cx| {
        let base = view
            .thread_list
            .scroll_handle
            .0
            .borrow()
            .base_handle
            .clone();
        base.set_offset(point(px(0.0), px(-48.0)));
    });
    draw(&mut visual);
    let before = scroll_y(&mut visual, window);
    assert!((before + 48.0).abs() < 0.5);
    with_main_view(&mut visual, window, move |_view, _window, cx| {
        set_drafts(cx, next_map);
        cx.notify();
    });
    draw(&mut visual);
    let after = scroll_y(&mut visual, window);
    assert!(after > before);
    assert!((after + 16.0).abs() < 0.5);
    assert!(!a11y_tree(&mut visual).contains("Draft, Draft B, Harbor Notes"));
}

#[gpui::test]
fn b90_a35_draft_row_focused_by_key_keeps_focus_on_activation(cx: &mut TestAppContext) {
    let drafts = vec![draft("draft-a", 1_000, "Draft body")];
    let (_dir, window, mut visual) = open_sidebar(cx, "b90-draft", drafts, Vec::new());
    visual.update(|window, _| window.activate_window());
    draw(&mut visual);
    let row_handle = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.draft_row_focus_handle("draft-a")
            .expect("draft row focus")
    });
    with_main_view(&mut visual, window, |view, window, cx| {
        let root = view.root_focus().clone();
        window.focus(&root, cx);
    });
    draw(&mut visual);
    let mut reached = false;
    for _ in 0..120 {
        visual.update(|window, cx| window.focus_next(cx));
        draw(&mut visual);
        let focused = with_main_view(&mut visual, window, |_view, window, cx| window.focused(cx));
        if focused.as_ref() == Some(&row_handle) {
            reached = true;
            break;
        }
    }
    assert!(reached, "tab moves focus to the draft row");
    visual.deactivate_window();
    visual.update(|window, _| window.activate_window());
    draw(&mut visual);
    let focused_row = with_main_view(&mut visual, window, |_view, window, cx| {
        window
            .focused(cx)
            .is_some_and(|handle| handle == row_handle.clone())
    });
    assert!(focused_row);
}
