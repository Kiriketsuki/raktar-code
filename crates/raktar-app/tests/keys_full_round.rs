mod support;

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, AppContext, TestAppContext, VisualTestContext, Window};
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadData, ThreadRow};
use raktar_app::control_look::current_focus_origin;
use raktar_app::control_look_rule::FocusOrigin;
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::error_notice::ErrorOrigin;
use raktar_app::error_window::ErrorDialog;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::settings_model::SettingsPageId;
use raktar_app::shared_texts::DISABLED_DESCRIPTION;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{
    CatalogPhase, ConnectionState, ConnectionUpdate, FileContentResult, ThreadPhase,
};
use serde_json::{Value, json};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const WIDE_WIDTH: i32 = 1400;
const WINDOW_HEIGHT: i32 = 820;
const MAX_ROUND_STEPS: usize = 64;
const ZERO: Duration = Duration::ZERO;
const ENV_ID: &str = "env-local";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-keys-round-{name}-{}-{id}",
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
        width: WIDE_WIDTH,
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
            "server_version": "0.1.0",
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

fn sample_catalog(with_thread: bool) -> CatalogData {
    let threads = if with_thread {
        vec![ThreadRow {
            thread_id: "t1".to_string(),
            project_id: "p1".to_string(),
            title: "Main thread".to_string(),
            retired: false,
            created_at: "2027-01-01T00:00:00Z".parse().ok(),
            last_person_message_at: None,
            ..Default::default()
        }]
    } else {
        Vec::new()
    };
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

fn waiting_thread_data() -> ThreadData {
    let pending = vec![json!({
        "request_id": "req-1",
        "kind": "command",
        "state": "pending",
        "answer_state": "live",
        "created_at": "2027-01-01T00:00:02Z"
    })];
    let items = vec![
        json!({
            "item_id": "m1",
            "thread_id": "t1",
            "run_id": "r1",
            "ordinal": 1,
            "type": "message",
            "status": "completed",
            "body": {
                "role": "assistant",
                "maker": "agent",
                "text": "Run the check.",
                "created_at": "2027-01-01T00:00:01Z"
            },
            "updated_at": "2027-01-01T00:00:01Z"
        }),
        json!({
            "item_id": "request:req-1",
            "thread_id": "t1",
            "run_id": "r1",
            "ordinal": 2,
            "type": "approval_request",
            "status": "waiting",
            "body": {
                "request_id": "req-1",
                "kind": "command",
                "detail": "cargo test",
                "reason": "Run workspace tests",
                "paths_unknown": false,
                "started_at": "2027-01-01T00:00:02Z"
            },
            "updated_at": "2027-01-01T00:00:02Z"
        }),
    ];
    let projection = json!({
        "thread": {"thread_id": "t1", "title": "Main thread"},
        "runs": [],
        "pending_requests": pending,
        "items": items
    });
    ThreadData {
        thread_id: "t1".to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Main thread".to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct NodeTag {
    id: String,
    label: String,
}

impl NodeTag {
    fn display(&self) -> String {
        format!("{} ({})", self.label, self.id)
    }
}

fn subtree_keys(root: &Value, scope_element_id: Option<&str>) -> BTreeSet<String> {
    let Some(nodes) = root.get("nodes").and_then(Value::as_object) else {
        return BTreeSet::new();
    };
    let start_key = match scope_element_id {
        Some(target) => nodes.iter().find_map(|(key, node)| {
            (node.get("element_id").and_then(Value::as_str) == Some(target)).then(|| key.clone())
        }),
        None => root.get("root").and_then(Value::as_str).map(str::to_string),
    };
    let mut visited = BTreeSet::new();
    let Some(start) = start_key else {
        return visited;
    };
    let mut stack = vec![start];
    while let Some(key) = stack.pop() {
        if !visited.insert(key.clone()) {
            continue;
        }
        if let Some(children) = nodes
            .get(&key)
            .and_then(|node| node.get("children"))
            .and_then(Value::as_array)
        {
            for child in children {
                if let Some(child_key) = child.as_str() {
                    stack.push(child_key.to_string());
                }
            }
        }
    }
    visited
}

fn node_tag(key: &str, node: &Value) -> NodeTag {
    let id = node
        .get("element_id")
        .and_then(Value::as_str)
        .unwrap_or(key)
        .to_string();
    let label = node
        .get("aria")
        .and_then(|aria| aria.get("label"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    NodeTag { id, label }
}

fn is_disabled_button(node: &Value) -> bool {
    let Some(aria) = node.get("aria") else {
        return false;
    };
    let has_disabled_text = aria
        .get("description")
        .and_then(Value::as_str)
        .is_some_and(|text| text.contains(DISABLED_DESCRIPTION));
    let focusable = aria
        .get("on_action")
        .and_then(Value::as_array)
        .is_some_and(|actions| actions.iter().any(|item| item.as_str() == Some("Focus")));
    has_disabled_text || !focusable
}

fn enabled_buttons_in(tree_json: &str, scope_element_id: Option<&str>) -> Vec<NodeTag> {
    let root: Value = serde_json::from_str(tree_json).expect("valid a11y tree json");
    let keys = subtree_keys(&root, scope_element_id);
    let Some(nodes) = root.get("nodes").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut buttons = Vec::new();
    for key in keys {
        let Some(node) = nodes.get(&key) else {
            continue;
        };
        let role = node
            .get("aria")
            .and_then(|aria| aria.get("role"))
            .and_then(Value::as_str);
        if role == Some("Button") && !is_disabled_button(node) {
            buttons.push(node_tag(&key, node));
        }
    }
    buttons
}

fn focused_node_tag(tree_json: &str) -> Option<NodeTag> {
    let root: Value = serde_json::from_str(tree_json).ok()?;
    let focus_key = root.get("gpui_focus")?.as_str()?;
    let node = root.get("nodes")?.get(focus_key)?;
    Some(node_tag(focus_key, node))
}

fn collect_tab_round(visual: &mut VisualTestContext, key: &'static str) -> Vec<NodeTag> {
    support::press(visual, key);
    support::draw(visual);
    let first = focused_node_tag(&support::a11y_tree(visual)).expect("first stop focused");
    let mut stops = vec![first.clone()];
    for _ in 0..MAX_ROUND_STEPS {
        support::press(visual, key);
        support::draw(visual);
        let current = focused_node_tag(&support::a11y_tree(visual)).expect("stop focused");
        if current == first {
            return stops;
        }
        stops.push(current);
    }
    panic!(
        "Tab round did not wrap back to {} within {MAX_ROUND_STEPS} steps: visited {stops:?}",
        first.display()
    );
}

fn assert_full_tab_round(
    visual: &mut VisualTestContext,
    view_name: &str,
    scope_element_id: Option<&str>,
) {
    let tree = support::a11y_tree(visual);
    let expected_buttons = enabled_buttons_in(&tree, scope_element_id);
    assert!(
        !expected_buttons.is_empty(),
        "{view_name}: expected at least one enabled button"
    );
    let forward = collect_tab_round(visual, "tab");
    assert_eq!(
        visual.update(|_, cx| current_focus_origin(cx)),
        FocusOrigin::Keyboard
    );
    for button in &expected_buttons {
        assert!(
            forward.contains(button),
            "{view_name}: forward Tab round missed button {}; visited={forward:?}",
            button.display()
        );
    }
    let backward = collect_tab_round(visual, "shift-tab");
    for button in &expected_buttons {
        assert!(
            backward.contains(button),
            "{view_name}: backward Shift+Tab round missed button {}; visited={backward:?}",
            button.display()
        );
    }
    assert_eq!(
        forward.len(),
        backward.len(),
        "{view_name}: forward count ({}) != backward count ({})",
        forward.len(),
        backward.len()
    );
}

#[gpui::test]
fn b60_a33_full_round_home_view(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "home");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
    });
    support::draw(&mut visual);
    assert_full_tab_round(&mut visual, "home view", None);
}

#[gpui::test]
fn b60_a33_full_round_draft_view(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "draft");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(sample_catalog(false), cx);
    });
    support::draw(&mut visual);
    visual.simulate_input("hello");
    support::draw(&mut visual);
    assert_full_tab_round(&mut visual, "draft view", None);
}

#[gpui::test]
fn b60_a33_full_round_thread_with_waiting_approval_card(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "thread-card");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(sample_catalog(true), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(waiting_thread_data()), cx);
    });
    support::draw(&mut visual);
    assert_full_tab_round(&mut visual, "thread with approval card", None);
}

#[gpui::test]
fn b60_a33_full_round_thread_with_work_panel_open(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "work-panel");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(sample_catalog(true), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(waiting_thread_data()), cx);
        view.toggle_work_panel(window, cx);
        view.open_work_panel_preview("src/lib.rs", None, window, cx);
    });
    support::draw(&mut visual);
    let read_id = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
            .tabs()
            .iter()
            .find_map(|tab| tab.file_preview().map(|preview| preview.read_number))
            .expect("preview read id")
    });
    with_main_view(&mut visual, window, |view, _window, cx| {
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
    assert_full_tab_round(&mut visual, "thread with work panel open", None);
}

#[gpui::test]
fn b60_a33_full_round_settings_screen(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "settings");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.open_settings(Some(SettingsPageId::BasicPreferences), window, cx);
    });
    support::draw(&mut visual);
    assert_full_tab_round(&mut visual, "settings screen", Some("settings-screen"));
}

#[gpui::test]
fn b60_a33_full_round_error_window(cx: &mut TestAppContext) {
    cx.update(|app| app.set_global(Theme::light()));
    let (_view, visual) = cx.add_window_view(|_window, cx| {
        ErrorDialog::new("Startup failed".to_string(), ErrorOrigin::Startup, cx)
    });
    support::activate(visual);
    support::draw(visual);
    assert_full_tab_round(visual, "error window", None);
}
