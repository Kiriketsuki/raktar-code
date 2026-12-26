mod support;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext, px, size};
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadData, ThreadRow};
use raktar_app::chooser_texts;
use raktar_app::control_look::window_focus_origin;
use raktar_app::control_look_rule::FocusOrigin;
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings, LocalAgentVariable};
use raktar_app::error_notice::ErrorOrigin;
use raktar_app::error_window::ErrorDialog;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::preferences::{AppearanceMode, DevicePreferences};
use raktar_app::route_view::Route;
use raktar_app::settings_model::SettingsPageId;
use raktar_app::shared_texts::DISABLED_DESCRIPTION;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{
    CatalogPhase, ConnectionState, ConnectionUpdate, FileChange, FileChangeKind, FileContentResult,
    FileDiffResult, ThreadPhase,
};
use serde_json::{Value, json};
use support::composer::{TempDir, with_main_view};

const WIDE_WIDTH: i32 = 1400;
const WINDOW_HEIGHT: i32 = 820;
const NARROW_WIDTH: f32 = 500.0;
const NARROW_HEIGHT: f32 = 600.0;
const MAX_ROUND_STEPS: usize = 64;
const MANY_THREAD_COUNT: usize = 200;
const MANY_THREAD_MAX_STEPS: usize = 260;
const ZERO: Duration = Duration::ZERO;
const ENV_ID: &str = "env-local";

const INTERACTIVE_ROLES: &[&str] = &[
    "Button",
    "RadioButton",
    "Switch",
    "CheckBox",
    "TextInput",
    "MultilineTextInput",
    "Link",
    "ListBox",
];

const SCROLL_BOX_PREFIXES: &[&str] = &[
    "timeline-approval-text-",
    "timeline-approval-reason-",
    "timeline-approval-done-text-",
    "timeline-tool-detail-",
];

const NON_SCROLL_BOX_PREFIXES: &[&str] = &[
    "timeline-approval-reason-label-",
    "timeline-approval-reason-hint-",
    "timeline-tool-detail-text-",
    "timeline-tool-detail-scroll-",
];

fn open_main(cx: &mut TestAppContext, name: &str) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    open_main_with_env(cx, name, ready_environment())
}

fn open_main_with_env(
    cx: &mut TestAppContext,
    name: &str,
    env: EnvironmentViewData,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let placement = Placement {
        x: 0,
        y: 0,
        width: WIDE_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(FileStateStore::new(dir.path())),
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
        view.apply_shell_event(ShellEvent::Environment(env), ZERO, cx);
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
    build_environment(false, Vec::new())
}

fn providers_environment() -> EnvironmentViewData {
    build_environment(
        false,
        vec![LocalAgentVariable {
            name: "API".to_string(),
            value: Some("v1".to_string()),
            sensitive: false,
            redacted: false,
        }],
    )
}

fn chooser_environment() -> EnvironmentViewData {
    build_environment(true, Vec::new())
}

fn build_environment(with_modes: bool, vars: Vec<LocalAgentVariable>) -> EnvironmentViewData {
    let models = if with_modes {
        json!([{"id": "model-a", "name": "Model A", "default_flag": true}, {"id": "model-b", "name": "Model B", "default_flag": false}])
    } else {
        json!([{"id": "model-a", "name": "Model A", "default_flag": true}])
    };
    let mut record = json!({"provider_id": "local-acp", "status": "ready", "found": true, "version": "1.0", "sign_in_status": "signed_in", "message": null, "checked_at": "2027-01-01T00:00:00Z", "models": models});
    if with_modes {
        record["permission_modes"] = json!(["ask_first", "accept_edits", "unrestricted"]);
    }
    let profile = json!({"environment_identity": ENV_ID, "display_name": "Workstation", "platform": {"os": "windows", "architecture": "x86_64"}, "server_version": env!("CARGO_PKG_VERSION"), "protocol_version": 1});
    let settings = LocalAgentSettings {
        provider_id: "local-acp".to_string(),
        enabled: true,
        display_name: Some("Local ACP".to_string()),
        executable: "/bin/agent".to_string(),
        arguments: Vec::new(),
        environment_variables: vars,
    };
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(profile),
        server_settings: Arc::new(json!({"display_name": "Workstation"})),
        keyboard_bindings: Arc::new(KeyboardBindings {
            effective: Vec::new(),
            problems: Vec::new(),
        }),
        provider_records: Arc::new(json!([record])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(Some(
            json!({"start_folder": "/work", "start_folder_name": "work"}),
        )),
    }))
}

fn thread_data(thread_id: &str, title: &str, projection: Value) -> ThreadData {
    ThreadData {
        environment_id: Some(ENV_ID.to_string()),
        thread_id: thread_id.to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some(title.to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn open_thread(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    catalog: CatalogData,
    thread_id: &str,
    data: ThreadData,
) {
    with_main_view(visual, window, |view, window, cx| {
        view.apply_catalog_data(catalog, cx);
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: thread_id.to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(data), cx);
    });
}

fn catalog_with_threads(project_id: &str, threads: Vec<ThreadRow>) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: project_id.to_string(),
            title: "Work".to_string(),
            workspace_root: "/work".to_string(),
            updated_at: "2027-01-01T00:00:00Z".parse().ok(),
        }]
        .into(),
        threads: threads.into(),
    }
}

fn thread_row(thread_id: String, project_id: &str, title: String) -> ThreadRow {
    ThreadRow {
        thread_id,
        project_id: project_id.to_string(),
        title,
        retired: false,
        created_at: "2027-01-01T00:00:00Z".parse().ok(),
        last_person_message_at: None,
        ..Default::default()
    }
}

fn sample_catalog(with_thread: bool) -> CatalogData {
    let threads = with_thread
        .then(|| thread_row("t1".to_string(), "p1", "Main thread".to_string()))
        .into_iter()
        .collect();
    catalog_with_threads("p1", threads)
}

fn waiting_thread_data() -> ThreadData {
    let pending = json!([{"request_id": "req-1", "kind": "command", "state": "pending", "answer_state": "live", "created_at": "2027-01-01T00:00:02Z"}]);
    let items = json!([
        {"item_id": "m1", "thread_id": "t1", "run_id": "r1", "ordinal": 1, "type": "message", "status": "completed", "body": {"role": "assistant", "maker": "agent", "text": "Run the check.", "created_at": "2027-01-01T00:00:01Z"}, "updated_at": "2027-01-01T00:00:01Z"},
        {"item_id": "request:req-1", "thread_id": "t1", "run_id": "r1", "ordinal": 2, "type": "approval_request", "status": "waiting", "body": {"request_id": "req-1", "kind": "command", "detail": "cargo test", "reason": "Run workspace tests", "paths_unknown": false, "started_at": "2027-01-01T00:00:02Z"}, "updated_at": "2027-01-01T00:00:02Z"}
    ]);
    thread_data(
        "t1",
        "Main thread",
        json!({"thread": {"thread_id": "t1", "title": "Main thread"}, "runs": [], "pending_requests": pending, "items": items}),
    )
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct NodeTag {
    id: String,
    label: String,
    role: String,
}

impl NodeTag {
    fn display(&self) -> String {
        format!("{} [{}] ({})", self.label, self.role, self.id)
    }
}

fn node_role(node: &Value) -> Option<&str> {
    node.get("aria")
        .and_then(|aria| aria.get("role"))
        .and_then(Value::as_str)
}

fn subtree_entries(root: &Value, scope_element_id: Option<&str>) -> Vec<(String, bool)> {
    let Some(nodes) = root.get("nodes").and_then(Value::as_object) else {
        return Vec::new();
    };
    let start_key = match scope_element_id {
        Some(target) => nodes.iter().find_map(|(key, node)| {
            (node
                .get("element_id")
                .and_then(Value::as_str)
                .map(support::normalize_element_id)
                == Some(target))
            .then(|| key.clone())
        }),
        None => root.get("root").and_then(Value::as_str).map(str::to_string),
    };
    let Some(start) = start_key else {
        return Vec::new();
    };
    let mut visited = BTreeSet::new();
    let mut entries = Vec::new();
    let mut stack = vec![(start, false)];
    while let Some((key, in_listbox)) = stack.pop() {
        if !visited.insert(key.clone()) {
            continue;
        }
        entries.push((key.clone(), in_listbox));
        let Some(node) = nodes.get(&key) else {
            continue;
        };
        let next_in_listbox = in_listbox || node_role(node) == Some("ListBox");
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            for child in children {
                if let Some(child_key) = child.as_str() {
                    stack.push((child_key.to_string(), next_in_listbox));
                }
            }
        }
    }
    entries
}

fn node_tag(key: &str, node: &Value) -> NodeTag {
    let id = node
        .get("element_id")
        .and_then(Value::as_str)
        .map(support::normalize_element_id)
        .unwrap_or(key);
    let label = node
        .pointer("/aria/label")
        .and_then(Value::as_str)
        .unwrap_or("");
    NodeTag {
        id: id.to_string(),
        label: label.to_string(),
        role: node_role(node).unwrap_or("").to_string(),
    }
}

// Disabled state comes only from the aria description so lost Tab stops fail.
fn is_disabled_control(node: &Value) -> bool {
    node.pointer("/aria/description")
        .and_then(Value::as_str)
        .is_some_and(|text| text.contains(DISABLED_DESCRIPTION))
}

// U10: an overflowing scroll box counts by its drawn size, not by a focus attribute.
fn is_overflowing_scroll_box(visual: &mut VisualTestContext, node: &Value) -> bool {
    let id = node
        .get("element_id")
        .and_then(Value::as_str)
        .map(support::normalize_element_id)
        .unwrap_or("");
    let excluded =
        id.ends_with("-scroll") || NON_SCROLL_BOX_PREFIXES.iter().any(|p| id.starts_with(p));
    if excluded || node_role(node) != Some("Label") {
        return false;
    }
    let inner_id = match id.strip_prefix("timeline-tool-detail-") {
        Some(item) => format!("timeline-tool-detail-text-{item}"),
        None if SCROLL_BOX_PREFIXES.iter().any(|p| id.starts_with(p)) => format!("{id}-text"),
        None => return false,
    };
    let outer = visual.debug_bounds(Box::leak(id.to_string().into_boxed_str()));
    let inner = visual.debug_bounds(Box::leak(inner_id.into_boxed_str()));
    matches!((outer, inner), (Some(o), Some(i)) if i.size.height.as_f32() > o.size.height.as_f32() + 1.0)
}

fn is_valid_tab_stop(visual: &mut VisualTestContext, node: &Value, in_listbox: bool) -> bool {
    match node_role(node) {
        Some(role) if INTERACTIVE_ROLES.contains(&role) => true,
        Some("ListBoxOption") => !in_listbox,
        _ => is_overflowing_scroll_box(visual, node),
    }
}

fn enabled_controls_in(
    visual: &mut VisualTestContext,
    tree_json: &str,
    scope_element_id: Option<&str>,
) -> Vec<NodeTag> {
    let root: Value = serde_json::from_str(tree_json).expect("valid a11y tree json");
    let Some(nodes) = root.get("nodes").and_then(Value::as_object) else {
        return Vec::new();
    };
    subtree_entries(&root, scope_element_id)
        .into_iter()
        .filter_map(|(key, in_listbox)| {
            let node = nodes.get(&key)?;
            (is_valid_tab_stop(visual, node, in_listbox) && !is_disabled_control(node))
                .then(|| node_tag(&key, node))
        })
        .collect()
}

fn inspect_focused_node(
    visual: &mut VisualTestContext,
    tree_json: &str,
    scope_element_id: Option<&str>,
) -> Option<(NodeTag, bool, bool)> {
    let root: Value = serde_json::from_str(tree_json).ok()?;
    let focus_key = root.get("gpui_focus")?.as_str()?;
    let node = root.get("nodes")?.get(focus_key)?;
    let in_listbox = node_role(node) == Some("ListBoxOption")
        && subtree_entries(&root, None)
            .iter()
            .any(|(key, inside)| key == focus_key && *inside);
    let in_scope = scope_element_id.is_none()
        || subtree_entries(&root, scope_element_id)
            .iter()
            .any(|(key, _)| key == focus_key);
    Some((
        node_tag(focus_key, node),
        is_valid_tab_stop(visual, node, in_listbox),
        in_scope,
    ))
}

fn collect_tab_round(
    visual: &mut VisualTestContext,
    view_name: &str,
    scope_element_id: Option<&str>,
    key: &'static str,
    max_steps: usize,
) -> Vec<NodeTag> {
    let mut stops = Vec::new();
    let mut first: Option<NodeTag> = None;
    for _ in 0..=max_steps {
        support::press(visual, key);
        support::draw(visual);
        let tree = support::a11y_tree(visual);
        let (current, valid, in_scope) =
            inspect_focused_node(visual, &tree, scope_element_id).expect("stop focused");
        assert!(
            valid,
            "{view_name}: {key} hit non-control {}",
            current.display()
        );
        assert!(
            in_scope,
            "{view_name}: {key} escaped {scope_element_id:?} to {}",
            current.display()
        );
        if first.as_ref() == Some(&current) {
            return stops;
        }
        first.get_or_insert_with(|| current.clone());
        stops.push(current);
    }
    panic!(
        "{view_name}: {key} did not wrap to {:?} within {max_steps}: {stops:?}",
        first.map(|tag| tag.display())
    );
}

fn assert_contains_unique(
    stops: &[NodeTag],
    expected: &[NodeTag],
    view_name: &str,
    direction: &str,
) {
    let mut seen = BTreeSet::new();
    for stop in stops {
        assert!(
            seen.insert(stop.clone()),
            "{view_name}: {direction} visited {} twice; {stops:?}",
            stop.display()
        );
    }
    for control in expected {
        assert!(
            seen.contains(control),
            "{view_name}: {direction} missed {}; {stops:?}",
            control.display()
        );
    }
}

fn assert_full_tab_round(visual: &mut VisualTestContext, name: &str, scope: Option<&str>) {
    let _ = assert_full_tab_round_with_limit(visual, name, scope, MAX_ROUND_STEPS);
}

fn assert_full_tab_round_with_limit(
    visual: &mut VisualTestContext,
    view_name: &str,
    scope_element_id: Option<&str>,
    max_steps: usize,
) -> (Vec<NodeTag>, Vec<NodeTag>) {
    let tree = support::a11y_tree(visual);
    let expected = enabled_controls_in(visual, &tree, scope_element_id);
    assert!(!expected.is_empty(), "{view_name}: no enabled controls");
    let forward = collect_tab_round(visual, view_name, scope_element_id, "tab", max_steps);
    let origin = visual.update(|window, cx| window_focus_origin(window, cx));
    assert_eq!(origin, FocusOrigin::Keyboard);
    assert_contains_unique(&forward, &expected, view_name, "forward");
    let backward = collect_tab_round(visual, view_name, scope_element_id, "shift-tab", max_steps);
    assert_contains_unique(&backward, &expected, view_name, "backward");
    assert_eq!(
        forward.len(),
        backward.len(),
        "{view_name}: round length mismatch"
    );
    (forward, backward)
}

fn assert_roles_present(stops: &[NodeTag], view_name: &str, roles: &[&str]) {
    for role in roles {
        assert!(
            stops.iter().any(|s| s.role == *role),
            "{view_name}: missing {role}"
        );
    }
}

fn click_control(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

#[gpui::test]
fn b60_a33_full_round_home_view(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "home");
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
    });
    support::draw(&mut visual);
    assert_full_tab_round(&mut visual, "home view", None);
}

#[gpui::test]
fn b60_a33_full_round_draft_view(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "draft");
    with_main_view(&mut visual, window, |view, _, cx| {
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
    open_thread(
        &mut visual,
        window,
        sample_catalog(true),
        "t1",
        waiting_thread_data(),
    );
    support::draw(&mut visual);
    assert_full_tab_round(&mut visual, "thread with approval card", None);
}

#[gpui::test]
fn b60_a33_full_round_thread_with_work_panel_open(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "work-panel");
    open_thread(
        &mut visual,
        window,
        sample_catalog(true),
        "t1",
        waiting_thread_data(),
    );
    with_main_view(&mut visual, window, |view, window, cx| {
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
    let (_dir, window, mut visual) = open_main_with_env(cx, "settings", providers_environment());
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.open_settings(Some(SettingsPageId::BasicPreferences), window, cx);
    });
    support::draw(&mut visual);
    let (basic, _) = assert_full_tab_round_with_limit(
        &mut visual,
        "settings basic page",
        Some("settings-screen"),
        MAX_ROUND_STEPS,
    );
    assert_roles_present(&basic, "settings basic page", &["Button", "RadioButton"]);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::Providers), window, cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    let (providers, _) = assert_full_tab_round_with_limit(
        &mut visual,
        "settings providers page",
        Some("settings-screen"),
        MAX_ROUND_STEPS,
    );
    assert_roles_present(
        &providers,
        "settings providers page",
        &["Button", "Switch", "TextInput", "CheckBox"],
    );
}

#[gpui::test]
fn b60_r11c_full_round_open_dialog(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "open-dialog");
    visual.update(|_, app| {
        app.set_global(DevicePreferences::defaults().with_appearance_mode(AppearanceMode::Dark));
    });
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.open_settings(Some(SettingsPageId::BasicPreferences), window, cx);
    });
    support::draw(&mut visual);
    click_control(&mut visual, "settings-restore-defaults");
    let (fwd, back) = assert_full_tab_round_with_limit(
        &mut visual,
        "restore defaults dialog",
        Some("shared-dialog"),
        MAX_ROUND_STEPS,
    );
    for id in ["dialog-cancel", "dialog-confirm"] {
        assert!(fwd.iter().any(|s| s.id == id) && back.iter().any(|s| s.id == id));
    }
}

fn mode_thread_data() -> ThreadData {
    thread_data(
        "row-001",
        "Mode thread",
        json!({"thread": {"thread_id": "row-001", "title": "Mode thread", "provider": "local-acp", "model": "model-a", "permission_mode": "ask_first"}, "runs": [], "items": [], "position": 1}),
    )
}

fn many_threads_catalog(count: usize) -> CatalogData {
    let threads = (0..count)
        .map(|i| thread_row(format!("row-{i:03}"), "project-1", format!("Thread {i:03}")))
        .collect();
    catalog_with_threads("project-1", threads)
}

#[gpui::test]
fn b60_r11c_full_round_open_chooser_and_mode_list(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main_with_env(cx, "open-lists", chooser_environment());
    visual.simulate_resize(size(px(NARROW_WIDTH), px(NARROW_HEIGHT)));
    let cat = many_threads_catalog(2);
    open_thread(&mut visual, window, cat, "row-001", mode_thread_data());
    support::draw(&mut visual);
    click_control(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    let (chooser_fwd, _) = assert_full_tab_round_with_limit(
        &mut visual,
        "open chooser list",
        Some(chooser_texts::CHOOSER_LIST_ID),
        MAX_ROUND_STEPS,
    );
    assert_eq!(chooser_fwd.len(), 2);
    assert_roles_present(&chooser_fwd, "open chooser list", &["ListBox", "Button"]);

    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    let (focused, _, _) =
        inspect_focused_node(&mut visual, &tree, None).expect("mode button focused");
    assert_eq!(focused.id, chooser_texts::CHOOSER_MODE_CONTROL_ID);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_some());
    let (mode_fwd, mode_back) = assert_full_tab_round_with_limit(
        &mut visual,
        "open permission mode list",
        Some(chooser_texts::MODE_LIST_ID),
        MAX_ROUND_STEPS,
    );
    assert_eq!((mode_fwd.len(), mode_back.len()), (1, 1));
    assert_roles_present(&mode_fwd, "open permission mode list", &["ListBox"]);
}

#[gpui::test]
fn b60_r11c_full_round_sidebar_200_threads(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "sidebar-200");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(many_threads_catalog(MANY_THREAD_COUNT), cx);
    });
    support::draw(&mut visual);
    let (forward, backward) = assert_full_tab_round_with_limit(
        &mut visual,
        "sidebar with 200 threads",
        None,
        MANY_THREAD_MAX_STEPS,
    );
    let f_ids: BTreeSet<&str> = forward.iter().map(|s| s.id.as_str()).collect();
    let b_ids: BTreeSet<&str> = backward.iter().map(|s| s.id.as_str()).collect();
    for index in 0..MANY_THREAD_COUNT {
        let id = format!("thread-row:row-{index:03}");
        assert!(
            f_ids.contains(id.as_str()) && b_ids.contains(id.as_str()),
            "missed {id}"
        );
    }
}

#[gpui::test]
fn b60_a33_full_round_error_window(cx: &mut TestAppContext) {
    cx.update(|app| app.set_global(Theme::light()));
    let (_view, visual) = cx.add_window_view(|_, cx| {
        ErrorDialog::new("Startup failed".to_string(), ErrorOrigin::Startup, cx)
    });
    support::activate(visual);
    support::draw(visual);
    assert_full_tab_round(visual, "error window", None);
}

#[gpui::test]
fn b60_u10_full_round_diff_tab_copy_ended_run_and_overflow_box(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "u10-full");
    let data = thread_data(
        "t1",
        "Diff thread",
        json!({
            "thread": {"thread_id": "t1", "title": "Diff thread"},
            "runs": [{"run_id": "r1", "ordinal": 1, "status": "completed"}],
            "pending_requests": [],
            "items": [
                {"item_id": "c1", "thread_id": "t1", "run_id": "r1", "ordinal": 1, "type": "command", "status": "completed", "body": {"title": "Run tests", "output": "line\n".repeat(40)}, "updated_at": "2027-01-01T00:00:01Z"},
                {"item_id": "a1", "thread_id": "t1", "run_id": "r1", "ordinal": 2, "type": "message", "status": "completed", "body": {"role": "assistant", "maker": "agent", "text": "Done.", "created_at": "2027-01-01T00:00:02Z"}, "updated_at": "2027-01-01T00:00:02Z"}
            ]
        }),
    );
    open_thread(&mut visual, window, sample_catalog(true), "t1", data);
    support::draw(&mut visual);
    click_control(&mut visual, "timeline-fold-row-fold:run:r1");
    click_control(&mut visual, "timeline-tool-row-c1");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_work_panel_diff_file("src/lib.rs", window, cx);
    });
    support::draw(&mut visual);
    let read_id = with_main_view(&mut visual, window, |view, _, _| {
        view.current_work_panel_state()
            .tabs()
            .iter()
            .find_map(|t| t.file_diff().map(|d| d.read_number))
            .expect("diff read id")
    });
    let diff = FileDiffResult {
        file_change: Some(FileChange {
            path: "src/lib.rs".to_string(),
            previous_path: None,
            change_kind: FileChangeKind::Changed,
            added_lines: 1,
            removed_lines: 1,
        }),
        patch: "@@ -1 +1 @@\n-old\n+new\n".to_string(),
        is_truncated: false,
    };
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_work_panel_diff_result(read_id, Ok(diff), cx);
    });
    support::draw(&mut visual);
    let (forward, _) =
        assert_full_tab_round_with_limit(&mut visual, "u10 diff and overflow", None, 96);
    for id in [
        "timeline-copy-a1",
        "timeline-tool-detail-c1",
        "file-diff-wrap",
    ] {
        assert!(forward.iter().any(|s| s.id == id), "missed {id}");
    }
}
