use super::*;
use crate::main_window::AppRuntime;
use crate::route_view::{CatalogData, ProjectRow, ThreadData, ThreadRow};
use crate::shell_runner::ShellHandle;
use crate::storage::FileStateStore;
use crate::window_placement::{Placement, PlacementTracker};
use gpui::{KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};
use raktar_client::{CatalogPhase, ThreadPhase};
use std::time::Instant;

fn toggle_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-alt-b"
    } else {
        "ctrl-alt-b"
    }
}

fn close_tab_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-w"
    } else {
        "ctrl-w"
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn press(cx: &mut VisualTestContext, key: &'static str) {
    cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse(key).expect("keystroke"),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse(key).expect("keystroke"),
    });
    cx.run_until_parked();
}

fn open_ready_panel(view: &mut MainWindow, window: &mut Window, cx: &mut Context<MainWindow>) {
    view.install_window(window, cx);
    view.open_route(
        Route::Thread {
            environment_id: "env-1".to_string(),
            thread_id: "t1".to_string(),
        },
        window,
        cx,
    );
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Work".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow {
            thread_id: "t1".to_string(),
            project_id: "p1".to_string(),
            title: "Alpha".to_string(),
            retired: false,
            created_at: None,
            last_person_message_at: None,
        }]
        .into(),
    };
    view.apply_catalog_data(catalog, cx);
    view.apply_thread_data(
        Some(ThreadData {
            thread_id: "t1".to_string(),
            revision: 0,
            phase: ThreadPhase::Live,
            has_projection: true,
            failure: None,
            absent: false,
            title: Some("Alpha".to_string()),
            note: None,
            projection: None,
            item_overrides: None,
        }),
        cx,
    );
    view.open_work_panel_preview("a.rs", None, window, cx);
    view.open_work_panel_preview("b.rs", None, window, cx);
    view.app_shown = false;
    let root = view.root_focus().clone();
    window.focus(&root, cx);
}

#[gpui::test]
fn b222_boot_shortcuts_do_nothing_with_a_ready_thread(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(Placement {
                x: 0,
                y: 0,
                width: 1400,
                height: 800,
                maximized: false,
            }),
            None::<FileStateStore>,
            Instant::now(),
        ));
    });
    let (view, visual) = cx.add_window_view(|_, cx| MainWindow::new(cx));
    view.update_in(visual, |view, window, cx| {
        open_ready_panel(view, window, cx);
    });
    visual.update(|_window, app| {
        bind_work_panel_shortcuts(app).expect("bind shortcuts");
    });
    draw(visual);
    press(visual, toggle_key());
    draw(visual);
    let state = view.read_with(visual, |view, _| view.current_work_panel_state());
    assert!(state.is_open());
    assert_eq!(state.tabs().len(), 2);
    assert_eq!(state.active_index(), Some(1));
    press(visual, close_tab_key());
    draw(visual);
    let state = view.read_with(visual, |view, _| view.current_work_panel_state());
    assert!(state.is_open());
    assert_eq!(state.tabs().len(), 2);
    assert_eq!(state.active_index(), Some(1));
}
