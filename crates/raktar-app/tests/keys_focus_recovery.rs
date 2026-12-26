mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, FocusHandle, Modifiers, MouseButton, TestAppContext,
    VisualTestContext, Window, point, px,
};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadData, ThreadRow};
use raktar_app::control_look::{focus_mark_visible, window_focus_origin};
use raktar_app::control_look_rule::{ControlKind, FocusOrigin};
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{
    ApprovalDecision, CatalogPhase, ConnectionState, ConnectionUpdate, ThreadPhase,
};
use serde_json::{Value, json};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const WINDOW_WIDTH: i32 = 1200;
const WINDOW_HEIGHT: i32 = 760;
const TAB_LIMIT: usize = 40;
const ZERO: Duration = Duration::ZERO;
const ENV_ID: &str = "env-local";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-keys-recovery-{name}-{}-{id}",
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

struct RecordingAnswerPort {
    calls: Arc<Mutex<Vec<ApprovalAnswerCall>>>,
}

impl ApprovalAnswerPort for RecordingAnswerPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.calls.lock().expect("lock calls").push(call);
        Ok(())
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
                .expect("main window view");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn open_main(cx: &mut TestAppContext, name: &str) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(Theme::light());
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(FileStateStore::new(&dir.path)),
            Instant::now(),
        ));
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), ZERO, cx);
        view.apply_shell_event(ShellEvent::Environment(ready_environment()), ZERO, cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(ZERO, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn connected_snapshot() -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: Some(ENV_ID.to_string()),
        address_generation: 0,
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
}

fn ready_environment() -> EnvironmentViewData {
    let record: Value = json!({
        "provider_id": "local-acp",
        "status": "ready",
        "found": true,
        "version": "1.0",
        "sign_in_status": "signed_in",
        "message": null,
        "checked_at": "2027-01-01T00:00:00Z",
        "models": [{"id": "model-a", "name": "Model A", "default_flag": true}]
    });
    let parts = EnvironmentParts {
        environment_profile: Arc::new(json!({
            "environment_identity": ENV_ID,
            "display_name": "Workstation",
            "platform": {"os": "windows", "architecture": "x86_64"},
            "server_version": env!("CARGO_PKG_VERSION"),
            "protocol_version": 1
        })),
        server_settings: Arc::new(json!({"display_name": "Workstation"})),
        keyboard_bindings: Arc::new(KeyboardBindings {
            effective: Vec::new(),
            problems: Vec::new(),
        }),
        provider_records: Arc::new(json!([record])),
        local_agent_settings: Arc::new(vec![LocalAgentSettings {
            provider_id: "local-acp".to_string(),
            enabled: true,
            display_name: Some("Local ACP".to_string()),
            executable: "/bin/agent".to_string(),
            arguments: Vec::new(),
            environment_variables: Vec::new(),
        }]),
        startup_report: Arc::new(Some(
            json!({"start_folder": "/work", "start_folder_name": "work"}),
        )),
    };
    EnvironmentViewData::Live(Arc::new(parts))
}

fn catalog_with_threads(ids: &[(&str, &str, &str)]) -> CatalogData {
    let threads: Vec<ThreadRow> = ids
        .iter()
        .map(|(id, title, created_at)| ThreadRow {
            thread_id: (*id).to_string(),
            project_id: "p1".to_string(),
            title: (*title).to_string(),
            retired: false,
            created_at: created_at.parse().ok(),
            last_person_message_at: None,
            ..Default::default()
        })
        .collect();
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Work".to_string(),
            workspace_root: "/work".to_string(),
            updated_at: "2027-01-01T00:00:00Z".parse().ok(),
        }]
        .into(),
        threads: threads.into(),
    }
}

fn thread_data(pending: Vec<Value>, items: Vec<Value>) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": "t1", "title": "Thread"},
        "runs": [],
        "pending_requests": pending,
        "items": items
    });
    ThreadData {
        environment_id: Some(ENV_ID.to_string()),
        thread_id: "t1".to_string(),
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

fn thread_with_approval_card() -> ThreadData {
    let pending = vec![json!({
        "request_id": "req-1",
        "kind": "command",
        "state": "pending",
        "answer_state": "live",
        "created_at": "2027-01-01T00:00:01Z"
    })];
    let items = vec![json!({
        "item_id": "request:req-1",
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": 1,
        "type": "approval_request",
        "status": "waiting",
        "body": {
            "request_id": "req-1",
            "kind": "command",
            "detail": "cargo test",
            "reason": "Verify tests",
            "paths_unknown": false,
            "started_at": "2027-01-01T00:00:01Z"
        },
        "updated_at": "2027-01-01T00:00:01Z"
    })];
    thread_data(pending, items)
}

fn long_timeline_thread_data() -> ThreadData {
    let items: Vec<Value> = (1..=24)
        .map(|index| {
            json!({
                "item_id": format!("m-{index}"),
                "thread_id": "t1",
                "run_id": "r1",
                "ordinal": index,
                "type": "message",
                "status": "completed",
                "body": {
                    "role": "assistant",
                    "maker": "agent",
                    "text": format!("Selectable message line {index} with clear words."),
                    "created_at": format!("2027-01-01T00:00:{index:02}Z")
                },
                "updated_at": format!("2027-01-01T00:00:{index:02}Z")
            })
        })
        .collect();
    thread_data(Vec::new(), items)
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

fn tab_until_focused(visual: &mut VisualTestContext, target: &FocusHandle, name: &str) {
    for _ in 0..TAB_LIMIT {
        if visual.update(|window, _| target.is_focused(window)) {
            return;
        }
        support::press(visual, "tab");
        support::draw(visual);
    }
    panic!("Tab did not reach {name} within {TAB_LIMIT} presses");
}

#[gpui::test]
fn b73_a33_k1_answer_approval_card_moves_focus_to_composer(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "approval-composer");
    let calls = Arc::new(Mutex::new(Vec::new()));
    let calls_port = calls.clone();
    with_main_view(&mut visual, window, |view, window, cx| {
        view.set_timeline_answer_port(Box::new(RecordingAnswerPort { calls: calls_port }), cx);
        view.apply_catalog_data(
            catalog_with_threads(&[("t1", "Approval thread", "2027-01-01T00:00:00Z")]),
            cx,
        );
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(thread_with_approval_card()), cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);

    tab_until_element_id(&mut visual, "timeline-approval-approve-req-1");

    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    support::draw(&mut visual);

    let recorded = calls.lock().expect("lock calls");
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].input.decision, ApprovalDecision::Approve);
    drop(recorded);

    assert!(
        support::composer::composer_focused(&mut visual, window),
        "expected composer to take focus after answering the approval card"
    );
    assert_eq!(
        visual.update(|window, cx| window_focus_origin(window, cx)),
        FocusOrigin::Keyboard
    );
}

#[gpui::test]
fn b73_a33_deleted_sidebar_thread_row_moves_focus_to_nearest_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "sidebar-delete");
    let three = catalog_with_threads(&[
        ("row-a", "First thread", "2027-01-01T00:03:00Z"),
        ("row-b", "Second thread", "2027-01-01T00:02:00Z"),
        ("row-c", "Third thread", "2027-01-01T00:01:00Z"),
    ]);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(three, cx);
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: "row-a".to_string(),
            },
            window,
            cx,
        );
    });
    support::draw(&mut visual);

    let row_b_focus = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.thread_row_focus_handle("row-b").expect("row-b handle")
    });
    tab_until_focused(&mut visual, &row_b_focus, "thread row row-b");

    let without_row_b = catalog_with_threads(&[
        ("row-a", "First thread", "2027-01-01T00:03:00Z"),
        ("row-c", "Third thread", "2027-01-01T00:01:00Z"),
    ]);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(without_row_b, cx);
    });
    support::draw(&mut visual);

    let row_c_focus = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.thread_row_focus_handle("row-c").expect("row-c handle")
    });
    assert!(
        visual.update(|window, _| row_c_focus.is_focused(window)),
        "expected nearest row row-c to take focus when row-b disappeared"
    );
    assert!(visual.update(|window, cx| focus_mark_visible(
        &row_c_focus,
        ControlKind::Row,
        window,
        cx
    )));

    let only_row_a = catalog_with_threads(&[("row-a", "First thread", "2027-01-01T00:03:00Z")]);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(only_row_a, cx);
    });
    support::draw(&mut visual);

    let row_a_focus = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.thread_row_focus_handle("row-a").expect("row-a handle")
    });
    assert!(
        visual.update(|window, _| row_a_focus.is_focused(window)),
        "expected nearest row row-a to take focus when last row row-c disappeared"
    );
}

#[gpui::test]
fn k4_timeline_press_keeps_root_focus_selection_scroll_and_composer_typing(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_main(cx, "timeline-k4");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(
            catalog_with_threads(&[("t1", "Long thread", "2027-01-01T00:00:00Z")]),
            cx,
        );
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(long_timeline_thread_data()), cx);
        let root = view.root_focus().clone();
        window.focus(&root, cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);

    let timeline_bounds = visual
        .debug_bounds("timeline-list")
        .expect("timeline bounds");
    let empty_point = point(
        timeline_bounds.origin.x + px(8.0),
        timeline_bounds.origin.y + px(8.0),
    );
    visual.simulate_click(empty_point, Modifiers::none());
    support::draw(&mut visual);

    let root_still_focused = with_main_view(&mut visual, window, |view, window, _cx| {
        view.root_focus().is_focused(window)
    });
    assert!(
        root_still_focused,
        "clicking empty space in the timeline must keep focus on root_focus"
    );

    visual.simulate_input("q");
    support::draw(&mut visual);
    assert_eq!(
        support::composer::composer_text(&mut visual, window).as_deref(),
        Some("q")
    );

    // Home scrolls the timeline when the empty composer has focus (spec 11 B75).
    support::composer::set_composer_text(&mut visual, window, "");
    assert!(visual.debug_bounds("timeline-row-m-1").is_none());
    support::press(&mut visual, "home");
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(
        visual.debug_bounds("timeline-row-m-1").is_some(),
        "Home key must scroll timeline back to the first message"
    );

    // Dragging across selectable message text selects and copies it.
    let text_bounds = visual
        .debug_bounds("message-text-selectable-0")
        .expect("selectable message text");
    let start = point(text_bounds.origin.x + px(4.0), text_bounds.center().y);
    let end = point(text_bounds.origin.x + px(120.0), text_bounds.center().y);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    let copy_chord = if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    };
    visual.simulate_keystrokes(copy_chord);
    support::draw(&mut visual);
    let copied = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default();
    assert!(
        !copied.is_empty(),
        "dragging and copying message text must still copy selected text"
    );
}
