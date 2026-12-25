//! Window tests for R2 (overlay/modal Tab traps), R3 (safety fault and check return),
//! R4 (sidebar wheel recovery without scroll jump) and R10 (notices and disabled New thread).

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AnyWindowHandle, AppContext, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, Window, point,
};
use raktar_app::add_step;
use raktar_app::add_step_view::{ADD_STEP_BACK_ID, ADD_STEP_FOLDER_ID};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ProjectRow, ThreadData, ThreadRow};
use raktar_app::chooser_texts::{AGENT_NOTICE_CHECK_ID, AGENT_NOTICE_CLOSE_ID};
use raktar_app::main_window::{MainWindow, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::run_failure_texts;
use raktar_app::settings_model::SettingsPageId;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::sidebar_view::{SIDEBAR_LIST_ID, SIDEBAR_SETTINGS_ID, SIDEBAR_TOGGLE_ID};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::thread_list_view::{SIDEBAR_NEW_THREAD_ID, thread_row_id};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_view::{WORK_PANEL_OVERLAY_ID, work_panel_tab_id};
use raktar_client::{ApprovalDecision, CatalogPhase, ClientError, FileContentResult, ThreadPhase};
use serde_json::{Value, json};
use support::agent::{agent_environment, apply_environment};
use support::composer::*;

const NARROW_WIDTH: i32 = 600;
const SHORT_HEIGHT: i32 = 420;
const MANY_THREADS: usize = 30;
const TAB_LIMIT: usize = 48;
const ZERO: Duration = Duration::ZERO;

struct RecordingAnswerPort {
    calls: Arc<Mutex<Vec<ApprovalAnswerCall>>>,
}

impl ApprovalAnswerPort for RecordingAnswerPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.calls.lock().expect("lock calls").push(call);
        Ok(())
    }
}

fn focused_element_id(visual: &mut VisualTestContext) -> Option<String> {
    let tree = support::a11y_tree(visual);
    let root: Value = serde_json::from_str(&tree).ok()?;
    let focus_key = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(focus_key)?
        .get("element_id")?
        .as_str()
        .map(support::normalize_element_id)
        .map(str::to_string)
}

fn tab_until_id(visual: &mut VisualTestContext, element_id: &str) {
    for _ in 0..TAB_LIMIT {
        if focused_element_id(visual).as_deref() == Some(element_id) {
            return;
        }
        support::press(visual, "tab");
        support::draw(visual);
    }
    panic!(
        "Tab did not reach {element_id}; last focused={:?}",
        focused_element_id(visual)
    );
}

fn open_sized(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
    height: i32,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let placement = Placement {
        x: 0,
        y: 0,
        width,
        height,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(Theme::light());
        app.set_global(raktar_app::main_window::AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(FileStateStore::new(dir.path())),
            std::time::Instant::now(),
        ));
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    with_main(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), ZERO, cx);
        view.apply_shell_event(
            ShellEvent::Environment(agent_environment("ready", 1)),
            ZERO,
            cx,
        );
        view.welcome_start_without_agent(cx);
        view.poll_at(ZERO, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn many_threads_catalog(count: usize, with_project: bool) -> CatalogData {
    let projects = if with_project {
        vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Work".to_string(),
            workspace_root: "/work".to_string(),
            updated_at: "2027-01-01T00:00:00Z".parse().ok(),
        }]
    } else {
        Vec::new()
    };
    let threads: Vec<ThreadRow> = (0..count)
        .map(|index| {
            let minute = (59usize).saturating_sub(index % 60);
            let hour = index / 60;
            let time = format!("2027-01-01T{hour:02}:{minute:02}:00Z").parse().ok();
            ThreadRow {
                thread_id: format!("row-{index:02}"),
                project_id: PROJECT_ID.to_string(),
                title: format!("Thread {index:02}"),
                retired: false,
                created_at: time,
                last_person_message_at: time,
                ..Default::default()
            }
        })
        .collect();
    CatalogData {
        phase: CatalogPhase::Live,
        projects: projects.into(),
        threads: threads.into(),
    }
}

fn approval_thread_data() -> ThreadData {
    let pending = vec![json!({
        "request_id": "req-1",
        "kind": "command",
        "state": "pending",
        "answer_state": "live",
        "created_at": "2027-01-01T00:00:01Z"
    })];
    let items = vec![json!({
        "item_id": "request:req-1",
        "thread_id": THREAD_ID,
        "run_id": "r1",
        "ordinal": 1,
        "type": "approval_request",
        "status": "waiting",
        "body": {
            "request_id": "req-1",
            "kind": "command",
            "detail": "cargo test",
            "reason": "Run tests",
            "paths_unknown": false,
            "started_at": "2027-01-01T00:00:01Z"
        },
        "updated_at": "2027-01-01T00:00:01Z"
    })];
    let projection = json!({
        "thread": {"thread_id": THREAD_ID, "title": "Thread"},
        "runs": [],
        "pending_requests": pending,
        "items": items
    });
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Thread".to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn failed_run_catalog() -> CatalogData {
    let mut data = live_catalog(&[THREAD_ID]);
    let mut thread = ThreadRow::plain(THREAD_ID, PROJECT_ID, "Release plan");
    thread.presented_run = Some(PresentedRunRow {
        run_id: "r1".to_string(),
        status: "failed".to_string(),
        ..PresentedRunRow::default()
    });
    data.threads = Arc::new(vec![thread]);
    data
}

fn failed_run_thread_data() -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": THREAD_ID, "title": "Release plan"},
        "runs": [{
            "run_id": "r1",
            "ordinal": 1,
            "status": "failed",
            "error": {"message": "server error"}
        }],
        "pending_requests": [],
        "items": []
    });
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: 2,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Release plan".to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn focus_top_bar_control(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main(visual, window, |view, window, cx| {
        let handle = view.sidebar_toggle_focus().clone();
        window.focus(&handle, cx);
    });
    support::draw(visual);
}

#[gpui::test]
fn r2_tab_from_top_bar_enters_topmost_modal_settings_dialog_and_add_step(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_sized(cx, "r2-modals", 1100, 760);
    with_main(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        add_step::open_add_project(view, window, cx);
    });
    support::draw(&mut visual);
    focus_top_bar_control(&mut visual, window);
    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    let focused = focused_element_id(&mut visual).unwrap_or_default();
    assert!(
        focused == "text-field"
            || focused.starts_with("text-field-")
            || focused == ADD_STEP_FOLDER_ID
            || focused == ADD_STEP_BACK_ID,
        "Tab from top bar must enter AddStepView, got {focused}"
    );
    support::press(&mut visual, "escape");
    support::draw(&mut visual);

    with_main(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::BasicPreferences), window, cx);
    });
    support::draw(&mut visual);
    focus_top_bar_control(&mut visual, window);
    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    let focused = focused_element_id(&mut visual).unwrap_or_default();
    assert!(
        focused.starts_with("settings-"),
        "Tab from top bar must enter SettingsScreen, got {focused}"
    );

    // Open Restore Defaults dialog inside SettingsScreen and click top bar -> Tab stays in dialog.
    visual.update(|_, app| {
        app.set_global(
            raktar_app::preferences::DevicePreferences::defaults()
                .with_appearance_mode(raktar_app::preferences::AppearanceMode::Dark),
        );
    });
    support::draw(&mut visual);
    let restore = visual
        .debug_bounds("settings-restore-defaults")
        .expect("restore defaults button");
    visual.simulate_click(restore.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds("dialog-confirm").is_some());
    focus_top_bar_control(&mut visual, window);
    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    let focused = focused_element_id(&mut visual).unwrap_or_default();
    assert!(
        focused == "dialog-cancel" || focused == "dialog-confirm",
        "Tab from top bar must enter settings dialog, got {focused}"
    );
}

#[gpui::test]
fn r2_narrow_window_sidebar_and_work_panel_overlays_trap_tab(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_sized(cx, "r2-overlays", NARROW_WIDTH, 700);
    with_main(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(many_threads_catalog(3, true), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENVIRONMENT_ID.to_string(),
                thread_id: "row-00".to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(approval_thread_data()), cx);
        view.toggle_sidebar(window, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_LIST_ID).is_some());

    // Even if focus starts on top bar or overlay root, Tab cycles ONLY inside sidebar overlay.
    for step in 0..14 {
        let key = if step < 7 { "tab" } else { "shift-tab" };
        support::press(&mut visual, key);
        support::draw(&mut visual);
        let id = focused_element_id(&mut visual).unwrap_or_default();
        assert!(
            id == SIDEBAR_NEW_THREAD_ID
                || id == SIDEBAR_SETTINGS_ID
                || id.starts_with("thread-row:"),
            "sidebar overlay Tab escaped to {id} on step {step}"
        );
    }

    // Close sidebar overlay and open work panel overlay in the narrow window.
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    with_main(&mut visual, window, |view, window, cx| {
        view.toggle_work_panel(window, cx);
        view.open_work_panel_preview("src/lib.rs", None, window, cx);
    });
    support::draw(&mut visual);
    let read_id = with_main(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
            .tabs()
            .iter()
            .find_map(|tab| tab.file_preview().map(|preview| preview.read_number))
            .expect("preview read id")
    });
    with_main(&mut visual, window, |view, _window, cx| {
        view.apply_work_panel_preview_result(
            read_id,
            Ok(FileContentResult {
                file_path: "src/lib.rs".to_string(),
                contents: "pub fn ok() {}\n".to_string(),
                size_in_bytes: 15,
                is_truncated: false,
                is_read_only: None,
            }),
            cx,
        );
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_OVERLAY_ID).is_some());

    focus_top_bar_control(&mut visual, window);
    for step in 0..10 {
        let key = if step < 5 { "tab" } else { "shift-tab" };
        support::press(&mut visual, key);
        support::draw(&mut visual);
        let id = focused_element_id(&mut visual).unwrap_or_default();
        assert!(
            id == work_panel_tab_id(0)
                || id.starts_with("work-panel-tab-close-")
                || id.starts_with("file-preview-"),
            "work panel overlay Tab escaped to {id} on step {step}"
        );
    }
}

#[gpui::test]
fn r3_safety_failed_approval_never_steals_focus_back_from_composer(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_sized(cx, "r3-approval-safety", 1200, 760);
    let calls = Arc::new(Mutex::new(Vec::new()));
    let calls_port = calls.clone();
    with_main(&mut visual, window, |view, window, cx| {
        view.set_timeline_answer_port(Box::new(RecordingAnswerPort { calls: calls_port }), cx);
        view.apply_catalog_data(live_catalog(&[THREAD_ID]), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENVIRONMENT_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(approval_thread_data()), cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);

    tab_until_id(&mut visual, "timeline-approval-approve-req-1");
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    support::draw(&mut visual);

    let command_id = {
        let recorded = calls.lock().expect("lock calls");
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].input.decision, ApprovalDecision::Approve);
        recorded[0].command_id.clone()
    };
    assert!(composer_focused(&mut visual, window));

    // Person types in the composer, then the approval answer fails and Approve comes back enabled.
    visual.simulate_input("wait");
    support::draw(&mut visual);
    with_main(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::ApprovalAnswer {
                command_id,
                result: Err(ClientError::runtime("temporary network failure")),
            },
            ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    support::draw(&mut visual);

    assert!(
        composer_focused(&mut visual, window),
        "SAFETY FAULT: focus jumped out of composer back to Approve after answer failure"
    );
    let focused = focused_element_id(&mut visual).unwrap_or_default();
    assert!(
        focused == "text-field" || focused.starts_with("text-field-"),
        "expected composer text-field focus, got {focused}"
    );
    // Next Enter in the composer never re-approves. Sending a message only declines waiting cards.
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let recorded = calls.lock().expect("lock calls");
    let approves = recorded
        .iter()
        .filter(|call| call.input.decision == ApprovalDecision::Approve)
        .count();
    assert_eq!(
        approves, 1,
        "SAFETY FAULT: Enter in composer re-approved the failed approval card"
    );
    assert!(
        recorded
            .iter()
            .skip(1)
            .all(|call| call.input.decision == ApprovalDecision::Decline),
        "only decline-before-send may follow Enter in the composer"
    );
}

#[gpui::test]
fn r3_agent_notice_check_returns_focus_only_when_no_user_input_intervenes(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_sized(cx, "r3-agent-check", 1200, 760);
    with_main(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(live_catalog(&[THREAD_ID]), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENVIRONMENT_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(approval_thread_data()), cx);
    });
    apply_environment(&mut visual, window, agent_environment("error", 2));
    support::draw(&mut visual);
    assert!(visual.debug_bounds(AGENT_NOTICE_CHECK_ID).is_some());

    // Case 1: Check becomes disabled in place via pending check, no user input -> regains focus.
    tab_until_id(&mut visual, AGENT_NOTICE_CHECK_ID);
    with_main(&mut visual, window, |view, window, cx| {
        view.start_test_agent_notice_check("cmd-check-1", window, cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert_ne!(
        focused_element_id(&mut visual).as_deref(),
        Some(AGENT_NOTICE_CHECK_ID)
    );
    with_main(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::CheckRequest {
                command_id: "cmd-check-1".to_string(),
                result: Err(ClientError::runtime("still missing")),
            },
            ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert_eq!(
        focused_element_id(&mut visual).as_deref(),
        Some(AGENT_NOTICE_CHECK_ID),
        "Check button must regain focus when it returns with no intervening user action"
    );

    // Case 2: Cancelled by a key press, text edit, pointer press, or focus move.
    for cancel_kind in ["key", "text", "pointer", "focus_move"] {
        tab_until_id(&mut visual, AGENT_NOTICE_CHECK_ID);
        let cmd_id = format!("cmd-check-{cancel_kind}");
        with_main(&mut visual, window, |view, window, cx| {
            view.start_test_agent_notice_check(&cmd_id, window, cx);
        });
        support::draw(&mut visual);
        support::draw(&mut visual);
        match cancel_kind {
            "key" => {
                support::press(&mut visual, "a");
            }
            "text" => {
                visual.simulate_input("x");
            }
            "pointer" => {
                let top = visual
                    .debug_bounds(SIDEBAR_TOGGLE_ID)
                    .expect("sidebar toggle");
                visual.simulate_mouse_down(top.center(), MouseButton::Left, Modifiers::none());
                visual.simulate_mouse_up(top.center(), MouseButton::Left, Modifiers::none());
            }
            "focus_move" => {
                with_main(&mut visual, window, |view, window, cx| {
                    let handle = view.sidebar_toggle_focus().clone();
                    window.focus(&handle, cx);
                });
            }
            _ => unreachable!(),
        }
        support::draw(&mut visual);
        with_main(&mut visual, window, |view, _window, cx| {
            view.apply_shell_event(
                ShellEvent::CheckRequest {
                    command_id: cmd_id,
                    result: Err(ClientError::runtime("still missing")),
                },
                ZERO,
                cx,
            );
        });
        support::draw(&mut visual);
        support::draw(&mut visual);
        assert_ne!(
            focused_element_id(&mut visual).as_deref(),
            Some(AGENT_NOTICE_CHECK_ID),
            "pending check return must be cancelled by {cancel_kind}"
        );
    }
}

#[gpui::test]
fn r4_sidebar_wheel_scroll_moves_focus_to_nearest_visible_row_without_jumping_back(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_sized(cx, "r4-sidebar-wheel", 1100, SHORT_HEIGHT);
    with_main(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(many_threads_catalog(MANY_THREADS, true), cx);
        let first = view.thread_row_focus_handle("row-00");
        if let Some(handle) = first {
            window.focus(&handle, cx);
        }
    });
    support::draw(&mut visual);
    tab_until_id(&mut visual, "thread-row:row-00");

    let list_bounds = visual.debug_bounds(SIDEBAR_LIST_ID).expect("sidebar list");
    visual.simulate_mouse_move(list_bounds.center(), None::<MouseButton>, Modifiers::none());
    support::draw(&mut visual);
    visual.simulate_event(ScrollEvent {
        position: list_bounds.center(),
        delta: ScrollDelta::Lines(point(0.0, -18.0)),
        ..Default::default()
    });
    support::draw(&mut visual);
    support::draw(&mut visual);

    let first_visible = with_main(&mut visual, window, |view, _window, _cx| {
        view.thread_list_first_visible_thread()
    });
    assert_ne!(
        first_visible.as_deref(),
        Some("row-00"),
        "sidebar must NOT scroll back to row-00 after wheel scroll"
    );
    let focused = focused_element_id(&mut visual).expect("visible row focused");
    assert!(
        focused.starts_with("thread-row:"),
        "nearest visible row must take focus after wheel scroll, got {focused}"
    );
    let focused_key: &'static str = Box::leak(focused.clone().into_boxed_str());
    assert!(
        visual.debug_bounds(focused_key).is_some(),
        "focused row {focused} must be currently in view"
    );
}

#[gpui::test]
fn r10_agent_and_run_failure_notices_recover_focus_to_composer(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_sized(cx, "r10-notices", 1200, 760);
    with_main(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(failed_run_catalog(), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENVIRONMENT_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(failed_run_thread_data()), cx);
    });
    apply_environment(&mut visual, window, agent_environment("error", 2));
    support::draw(&mut visual);

    // Dismissing agent notice via keyboard moves focus to composer.
    tab_until_id(&mut visual, AGENT_NOTICE_CLOSE_ID);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(
        composer_focused(&mut visual, window),
        "dismissing agent notice must move focus to composer"
    );

    // Dismissing run failure notice via keyboard moves focus to composer.
    tab_until_id(&mut visual, run_failure_texts::CLOSE_ID);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(
        composer_focused(&mut visual, window),
        "dismissing run failure notice must move focus to composer"
    );
}

#[gpui::test]
fn r10_disabled_new_thread_enters_long_sidebar_at_first_and_last_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_sized(cx, "r10-disabled-new-thread", 1100, SHORT_HEIGHT);
    with_main(&mut visual, window, |view, _window, cx| {
        // Threads exist, but no project -> New thread button is disabled.
        view.apply_catalog_data(many_threads_catalog(MANY_THREADS, false), cx);
    });
    support::draw(&mut visual);

    // Scroll sidebar to the middle first so GPUI's rendered range is not at row-00 or row-29.
    let list_bounds = visual.debug_bounds(SIDEBAR_LIST_ID).expect("sidebar list");
    visual.simulate_mouse_move(list_bounds.center(), None::<MouseButton>, Modifiers::none());
    support::draw(&mut visual);
    visual.simulate_event(ScrollEvent {
        position: list_bounds.center(),
        delta: ScrollDelta::Lines(point(0.0, -10.0)),
        ..Default::default()
    });
    support::draw(&mut visual);

    // Forward Tab from before the sidebar enters at the FIRST row (row-00).
    with_main(&mut visual, window, |view, window, cx| {
        let handle = view.sidebar_toggle_focus().clone();
        window.focus(&handle, cx);
    });
    support::draw(&mut visual);
    for _ in 0..8 {
        support::press(&mut visual, "tab");
        support::draw(&mut visual);
        let id = focused_element_id(&mut visual).unwrap_or_default();
        if id.starts_with("thread-row:") {
            assert_eq!(
                id,
                thread_row_id("row-00"),
                "Tab into scrolled sidebar with disabled New thread must start at first row"
            );
            break;
        }
    }

    // Scroll back to middle, then Shift+Tab from Settings (below sidebar) enters at LAST row.
    visual.simulate_event(ScrollEvent {
        position: list_bounds.center(),
        delta: ScrollDelta::Lines(point(0.0, -10.0)),
        ..Default::default()
    });
    support::draw(&mut visual);
    tab_until_id(&mut visual, SIDEBAR_SETTINGS_ID);
    support::press(&mut visual, "shift-tab");
    support::draw(&mut visual);
    assert_eq!(
        focused_element_id(&mut visual).as_deref(),
        Some(thread_row_id("row-29").as_str()),
        "Shift+Tab from below into scrolled sidebar must start at last row"
    );
}

fn with_main<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut gpui::Context<MainWindow>) -> R,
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
