//! Screen-reader label value, source guard, and duplicate-read checks. Spec 08 B70 and A36.

mod support;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext, px, size};
use raktar_app::add_step;
use raktar_app::add_step_view::ADD_STEP_ADD_ID;
use raktar_app::approval_decline_texts;
use raktar_app::approval_texts;
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ProjectRow, ThreadRow};
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings, LocalAgentVariable};
use raktar_app::error_notice::ErrorOrigin;
use raktar_app::error_window::ErrorDialog;
use raktar_app::file_diff_texts;
use raktar_app::file_preview_texts;
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::notice_view::{NoticeHost, StandingNoticeView};
use raktar_app::notices::{Notice, NoticeKind};
use raktar_app::route_view::ThreadData;
use raktar_app::settings_model::SettingsPageId;
use raktar_app::settings_texts;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::texts;
use raktar_app::theme::Theme;
use raktar_app::thread_actions_texts;
use raktar_app::tool_row_texts;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{FileChange, FileChangeKind, FileContentResult, FileDiffResult, ThreadPhase};
use serde_json::{Value, json};
use support::composer::{
    ENVIRONMENT_ID, PROJECT_ID, THREAD_ID, TempDir, connected_snapshot, open_window, thread_route,
    with_main_view,
};

const TALL_WIDTH: f32 = 1280.0;
const TALL_HEIGHT: f32 = 2000.0;
const LONG_TEXT_BYTES: usize = 100_000;
const ALLOWED_ROLE_LABEL_FILE: &str = "a11y_label.rs";
const HAND_LABEL_TOKEN: &str = "Role::Label";

const ANCESTOR_ROLES: &[&str] = &[
    "Alert",
    "Status",
    "Button",
    "ListBoxOption",
    "ListItem",
    "Row",
    "Group",
    "Heading",
    "Label",
];

const CONTAINING_ROLES: &[&str] = &["Alert", "Status", "Button", "ListBoxOption"];

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).expect("read source directory");
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn node_id<'a>(key: &'a str, node: &'a Value) -> &'a str {
    node.get("element_id")
        .and_then(Value::as_str)
        .map(support::normalize_element_id)
        .unwrap_or(key)
}

fn node_role(node: &Value) -> Option<&str> {
    node.pointer("/aria/role").and_then(Value::as_str)
}

fn node_text(node: &Value) -> Option<&str> {
    node.pointer("/aria/value")
        .and_then(Value::as_str)
        .or_else(|| node.pointer("/aria/label").and_then(Value::as_str))
}

fn build_parent_map(nodes: &serde_json::Map<String, Value>) -> HashMap<String, String> {
    let mut parents = HashMap::new();
    for (key, node) in nodes {
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            for child in children {
                if let Some(child_key) = child.as_str() {
                    parents.insert(child_key.to_string(), key.clone());
                }
            }
        }
    }
    parents
}

fn assert_no_duplicate_ancestor(
    screen: &str,
    key: &str,
    id: &str,
    value: &str,
    nodes: &serde_json::Map<String, Value>,
    parents: &HashMap<String, String>,
) {
    let mut cursor = parents.get(key);
    while let Some(parent_key) = cursor {
        if let Some(parent) = nodes.get(parent_key)
            && let Some(role) = node_role(parent)
            && ANCESTOR_ROLES.contains(&role)
            && let Some(parent_text) = node_text(parent)
            && !parent_text.is_empty()
        {
            let duplicates = parent_text == value
                || (CONTAINING_ROLES.contains(&role) && parent_text.contains(value));
            assert!(
                !duplicates,
                "{screen}: Label node '{id}' value {value:?} duplicates ancestor '{}' ({role}) text {parent_text:?}",
                node_id(parent_key, parent)
            );
        }
        cursor = parents.get(parent_key);
    }
}

fn assert_label_nodes_valid(screen: &str, tree_json: &str) -> usize {
    let root: Value = serde_json::from_str(tree_json).expect("valid a11y tree json");
    let nodes = root
        .get("nodes")
        .and_then(Value::as_object)
        .expect("a11y nodes map");
    let parents = build_parent_map(nodes);
    let mut count = 0;
    for (key, node) in nodes {
        if node_role(node) != Some("Label") {
            continue;
        }
        count += 1;
        let id = node_id(key, node);
        let value = node.pointer("/aria/value").and_then(Value::as_str);
        assert!(
            value.is_some_and(|text| !text.is_empty()),
            "{screen}: Label node '{id}' (key {key}) has missing or empty value: {node}"
        );
        let value = value.expect("checked non-empty value");
        let label = node.pointer("/aria/label").and_then(Value::as_str);
        assert_eq!(
            label,
            Some(value),
            "{screen}: Label node '{id}' label {label:?} does not match value {value:?}"
        );
        assert_no_duplicate_ancestor(screen, key, id, value, nodes, &parents);
    }
    count
}

fn collect_label_values(tree_json: &str) -> Vec<String> {
    let root: Value = serde_json::from_str(tree_json).expect("valid a11y tree json");
    let mut values: Vec<String> = root
        .get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(serde_json::Map::values)
        .filter(|node| node_role(node) == Some("Label"))
        .filter_map(|node| node.pointer("/aria/value").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    values.sort();
    values.dedup();
    values
}

fn assert_all_expected_labels(screen: &str, tree_json: &str, expected: &[&str]) {
    let found = collect_label_values(tree_json);
    let missing: Vec<&str> = expected
        .iter()
        .copied()
        .filter(|item| !found.iter().any(|value| value == item))
        .collect();
    assert!(
        missing.is_empty(),
        "{screen}: missing Label values {missing:?}; found Label values: {found:?}"
    );
}

fn env_data(status: &str, found: bool, message: Option<&str>) -> EnvironmentViewData {
    let record = json!({
        "provider_id": "local-acp",
        "status": status,
        "found": found,
        "version": "1.0",
        "sign_in_status": "signed_in",
        "message": message,
        "checked_at": "2027-01-01T00:00:00Z",
        "models": [{"id": "m1", "name": "Model 1", "default_flag": true}]
    });
    let settings = LocalAgentSettings {
        provider_id: "local-acp".to_string(),
        enabled: true,
        display_name: Some("Local ACP".to_string()),
        executable: "/bin/agent".to_string(),
        arguments: Vec::new(),
        environment_variables: vec![LocalAgentVariable {
            name: "API".to_string(),
            value: Some("v1".to_string()),
            sensitive: false,
            redacted: false,
        }],
    };
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({
            "environment_identity": ENVIRONMENT_ID,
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
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(Some(
            json!({"start_folder": "/work", "start_folder_name": "work"}),
        )),
    }))
}

fn sample_catalog(failed_run: bool) -> CatalogData {
    let mut thread = ThreadRow::plain(THREAD_ID, PROJECT_ID, "Release plan");
    if failed_run {
        thread.presented_run = Some(PresentedRunRow {
            run_id: "r1".to_string(),
            status: "failed".to_string(),
            ..PresentedRunRow::default()
        });
    }
    CatalogData {
        phase: raktar_client::CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor".to_string(),
            workspace_root: "/work".to_string(),
            updated_at: None,
        }]
        .into(),
        threads: vec![thread].into(),
    }
}

fn thread_data_with_projection(projection: Value) -> ThreadData {
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: 1,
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

fn rich_thread_projection() -> Value {
    let long_cmd = "echo line\n".repeat(25);
    json!({
        "thread": {"thread_id": THREAD_ID, "title": "Release plan"},
        "runs": [
            {"run_id": "r1", "ordinal": 1, "status": "failed"},
            {"run_id": "r2", "ordinal": 2, "status": "interrupted", "stopped_by": "person"},
            {"run_id": "r3", "ordinal": 3, "status": "completed"},
            {"run_id": "r4", "ordinal": 4, "status": "running"}
        ],
        "pending_requests": [{
            "request_id": "req-wait",
            "kind": "file change",
            "state": "pending",
            "answer_state": "live",
            "created_at": "2027-01-01T00:00:06Z"
        }],
        "items": [
            {"item_id": "m-fail", "thread_id": THREAD_ID, "run_id": "r1", "ordinal": 1, "type": "message", "status": "failed", "body": {"role": "assistant", "maker": "agent", "text": "Build failed.", "created_at": "2027-01-01T00:00:01Z"}, "updated_at": "2027-01-01T00:00:01Z"},
            {"item_id": "m-stop", "thread_id": THREAD_ID, "run_id": "r2", "ordinal": 2, "type": "message", "status": "interrupted", "body": {"role": "assistant", "maker": "agent", "text": "Stopped part.", "created_at": "2027-01-01T00:00:03Z"}, "updated_at": "2027-01-01T00:00:03Z"},
            {"item_id": "m-empty", "thread_id": THREAD_ID, "run_id": "r3", "ordinal": 3, "type": "message", "status": "completed", "body": {"role": "assistant", "maker": "agent", "text": "", "created_at": "2027-01-01T00:00:05Z"}, "updated_at": "2027-01-01T00:00:05Z"},
            {"item_id": "request:req-cancel", "thread_id": THREAD_ID, "run_id": "r4", "ordinal": 4, "type": "approval_request", "status": "cancelled", "body": {"request_id": "req-cancel", "kind": "command", "detail": "rm -rf tmp", "started_at": "2027-01-01T00:00:05Z"}, "updated_at": "2027-01-01T00:00:05Z"},
            {"item_id": "u-mid", "thread_id": THREAD_ID, "run_id": "r4", "ordinal": 5, "type": "message", "status": "completed", "body": {"role": "user", "maker": "user", "text": "Continue", "created_at": "2027-01-01T00:00:05Z"}, "updated_at": "2027-01-01T00:00:05Z"},
            {"item_id": "request:req-decl", "thread_id": THREAD_ID, "run_id": "r4", "ordinal": 6, "type": "approval_request", "status": "cancelled", "body": {"request_id": "req-decl", "kind": "command", "detail": "git reset", "approval_decision": "decline", "started_at": "2027-01-01T00:00:05Z", "completed_at": "2027-01-01T00:00:06Z"}, "updated_at": "2027-01-01T00:00:06Z"},
            {"item_id": "request:req-wait", "thread_id": THREAD_ID, "run_id": "r4", "ordinal": 7, "type": "approval_request", "status": "waiting", "body": {"request_id": "req-wait", "kind": "file change", "detail": long_cmd, "reason": "Check build", "paths_unknown": true, "started_at": "2027-01-01T00:00:06Z"}, "updated_at": "2027-01-01T00:00:06Z"}
        ]
    })
}

fn empty_thread_projection() -> Value {
    json!({
        "thread": {"thread_id": THREAD_ID, "title": "Release plan"},
        "runs": [],
        "pending_requests": [],
        "items": []
    })
}

fn open_connected_main(
    cx: &mut TestAppContext,
    name: &str,
    env: EnvironmentViewData,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    visual.simulate_resize(size(px(TALL_WIDTH), px(TALL_HEIGHT)));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.apply_shell_event(ShellEvent::Environment(env), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn open_welcome_window(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let placement = Placement {
        x: 0,
        y: 0,
        width: 1100,
        height: 800,
        maximized: false,
    };
    cx.update(|app| {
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
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.apply_catalog_data(CatalogData::default(), cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn load_preview_in_panel(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        view.toggle_work_panel(window, cx);
        view.open_work_panel_preview("src/lib.rs", None, window, cx);
    });
    support::draw(visual);
    let preview_id = with_main_view(visual, window, |view, _, _| {
        view.current_work_panel_state()
            .tabs()
            .iter()
            .find_map(|tab| tab.file_preview().map(|p| p.read_number))
            .expect("preview read id")
    });
    with_main_view(visual, window, |view, _, cx| {
        view.apply_work_panel_preview_result(
            preview_id,
            Ok(FileContentResult {
                file_path: "src/lib.rs".to_string(),
                contents: "pub fn ok() {}\n\npub fn next() {}\n".to_string(),
                size_in_bytes: 33,
                is_truncated: true,
                is_read_only: None,
            }),
            cx,
        );
    });
    support::draw(visual);
}

fn load_diff_in_panel(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_work_panel_diff_file("src/lib.rs", window, cx);
    });
    support::draw(visual);
    let diff_id = with_main_view(visual, window, |view, _, _| {
        view.current_work_panel_state()
            .tabs()
            .iter()
            .find_map(|tab| tab.file_diff().map(|d| d.read_number))
            .expect("diff read id")
    });
    with_main_view(visual, window, |view, _, cx| {
        view.apply_work_panel_diff_result(
            diff_id,
            Ok(FileDiffResult {
                file_change: Some(FileChange {
                    path: "src/lib.rs".to_string(),
                    previous_path: None,
                    change_kind: FileChangeKind::Changed,
                    added_lines: 2,
                    removed_lines: 1,
                }),
                patch: "@@ -1,2 +1,3 @@\n-old\n+new\n+\n ctx\n".to_string(),
                is_truncated: false,
            }),
            cx,
        );
    });
    support::draw(visual);
}

#[test]
fn b70_no_source_file_sets_role_label_by_hand() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs_files(&src_dir, &mut files);
    let mut violations = Vec::new();
    for path in files {
        if path.file_name().and_then(|n| n.to_str()) == Some(ALLOWED_ROLE_LABEL_FILE) {
            continue;
        }
        let contents = fs::read_to_string(&path).expect("read rust source");
        for (index, line) in contents.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            if code.contains(HAND_LABEL_TOKEN) {
                violations.push(format!("{}:{}", path.display(), index + 1));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "found hand-written {HAND_LABEL_TOKEN} outside {ALLOWED_ROLE_LABEL_FILE}: {}",
        violations.join(", ")
    );
}

#[gpui::test]
fn b70_a36_main_window_thread_marks_and_notes_labels(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        open_connected_main(cx, "thread-marks", env_data("ready", true, None));
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(sample_catalog(true), cx);
        view.open_route(thread_route(THREAD_ID), window, cx);
        view.apply_thread_data(
            Some(thread_data_with_projection(rich_thread_projection())),
            cx,
        );
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(assert_label_nodes_valid("main window thread marks and notes", &tree) > 0);
    assert_all_expected_labels(
        "main window thread marks and notes",
        &tree,
        &[
            "Release plan",
            texts::TIMELINE_STATUS_FAILED,
            texts::TIMELINE_STATUS_INTERRUPTED,
            texts::TIMELINE_STATUS_CANCELLED,
            tool_row_texts::STATE_DECLINED,
            texts::TIMELINE_EMPTY_RESPONSE_NOTE,
            approval_texts::APPROVAL_SCROLL_HINT,
            approval_texts::APPROVAL_REASON_LABEL,
            approval_texts::APPROVAL_PATHS_UNKNOWN_NOTE,
            approval_decline_texts::COMPOSER_APPROVAL_NOTE_ONE,
        ],
    );
}

fn assert_dialog_description_once(tree_json: &str, expected: &str) {
    let root: Value = serde_json::from_str(tree_json).expect("valid a11y tree json");
    let nodes = root
        .get("nodes")
        .and_then(Value::as_object)
        .expect("a11y nodes map");
    let has_dialog_desc = nodes.iter().any(|(key, node)| {
        node_id(key, node) == "shared-dialog"
            && node_role(node) == Some("Dialog")
            && node.pointer("/aria/description").and_then(Value::as_str) == Some(expected)
    });
    assert!(
        has_dialog_desc,
        "delete dialog missing aria description {expected:?}"
    );
    let mut hits = 0;
    for node in nodes.values() {
        for ptr in ["/aria/label", "/aria/value", "/aria/description"] {
            if node.pointer(ptr).and_then(Value::as_str) == Some(expected) {
                hits += 1;
            }
        }
    }
    assert_eq!(
        hits, 1,
        "delete dialog text {expected:?} appeared {hits} times in a11y tree"
    );
}

#[gpui::test]
fn b70_a36_delete_dialog_and_top_bar_title_labels(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        open_connected_main(cx, "delete-dialog-labels", env_data("ready", true, None));
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(sample_catalog(false), cx);
        view.open_route(thread_route(THREAD_ID), window, cx);
        view.apply_thread_data(
            Some(thread_data_with_projection(empty_thread_projection())),
            cx,
        );
        view.request_thread_delete(THREAD_ID, window, cx);
    });
    support::draw(&mut visual);
    let dialog_open = with_main_view(&mut visual, window, |view, _, cx| {
        view.is_delete_dialog_open(cx)
    });
    assert!(dialog_open, "delete dialog should be open");
    let tree = support::a11y_tree(&mut visual);
    assert!(assert_label_nodes_valid("delete dialog", &tree) > 0);
    assert_all_expected_labels("delete dialog", &tree, &["Release plan"]);
    let expected_body = thread_actions_texts::delete_dialog_text("Release plan");
    assert_dialog_description_once(&tree, &expected_body);
}

#[gpui::test]
fn b70_a36_work_panel_preview_and_diff_labels(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        open_connected_main(cx, "work-panel-labels", env_data("ready", true, None));
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(sample_catalog(false), cx);
        view.open_route(thread_route(THREAD_ID), window, cx);
        view.apply_thread_data(
            Some(thread_data_with_projection(empty_thread_projection())),
            cx,
        );
    });
    support::draw(&mut visual);
    load_preview_in_panel(&mut visual, window);
    let preview_tree = support::a11y_tree(&mut visual);
    assert!(assert_label_nodes_valid("work panel file preview", &preview_tree) > 0);
    assert_all_expected_labels(
        "work panel file preview",
        &preview_tree,
        &[
            file_preview_texts::LIMIT_NOTICE_TEXT,
            "pub fn ok() {}",
            "pub fn next() {}",
        ],
    );
    load_diff_in_panel(&mut visual, window);
    let diff_tree = support::a11y_tree(&mut visual);
    assert!(assert_label_nodes_valid("work panel file diff", &diff_tree) > 0);
    assert_all_expected_labels(
        "work panel file diff",
        &diff_tree,
        &[
            "src/lib.rs",
            file_diff_texts::HEADER_SINCE_COMMIT_TEXT,
            "old",
            "new",
            "ctx",
        ],
    );
}

#[gpui::test]
fn b70_a36_notices_avoid_duplicate_reading(cx: &mut TestAppContext) {
    let (host, visual) = cx.add_window_view(NoticeHost::new);
    support::activate(visual);
    host.update_in(visual, |host, window, cx| {
        let notice =
            Notice::timed("n1", NoticeKind::Error, "Rename failed: locked").with_reason("locked");
        host.push(notice, window, cx);
    });
    support::draw(visual);
    let floating_tree = support::a11y_tree(visual);
    assert!(assert_label_nodes_valid("floating notice", &floating_tree) > 0);
    assert_all_expected_labels(
        "floating notice",
        &floating_tree,
        &["Rename failed: locked"],
    );

    let (_standing, standing_visual) = cx.add_window_view(|_, _| {
        StandingNoticeView::new(NoticeKind::Warning, "Reconnecting to local server")
    });
    support::activate(standing_visual);
    let standing_tree = support::a11y_tree(standing_visual);
    assert!(assert_label_nodes_valid("standing notice", &standing_tree) > 0);
    assert_all_expected_labels(
        "standing notice",
        &standing_tree,
        &["Reconnecting to local server"],
    );
}

#[gpui::test]
fn b70_a36_agent_notice_avoids_duplicate_reading(cx: &mut TestAppContext) {
    let (_dir, window, mut agent_visual) = open_connected_main(
        cx,
        "agent-notice",
        env_data("error", false, Some("wrong path")),
    );
    with_main_view(&mut agent_visual, window, |view, window, cx| {
        view.apply_catalog_data(sample_catalog(false), cx);
        view.open_route(thread_route(THREAD_ID), window, cx);
        view.apply_thread_data(
            Some(thread_data_with_projection(empty_thread_projection())),
            cx,
        );
    });
    support::draw(&mut agent_visual);
    let agent_tree = support::a11y_tree(&mut agent_visual);
    assert_label_nodes_valid("agent notice", &agent_tree);
}

#[gpui::test]
fn b70_a36_long_100kb_label_keeps_full_value(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        open_connected_main(cx, "long-label", env_data("ready", true, None));
    let long_text = "a".repeat(LONG_TEXT_BYTES);
    let projection = json!({
        "thread": {"thread_id": THREAD_ID, "title": "Release plan"},
        "runs": [{"run_id": "r1", "ordinal": 1, "status": "completed"}],
        "pending_requests": [],
        "items": [{
            "item_id": "m-long",
            "thread_id": THREAD_ID,
            "run_id": "r1",
            "ordinal": 1,
            "type": "message",
            "status": "completed",
            "body": {"role": "assistant", "maker": "agent", "text": long_text, "created_at": "2027-01-01T00:00:01Z"},
            "updated_at": "2027-01-01T00:00:01Z"
        }]
    });
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(sample_catalog(false), cx);
        view.open_route(thread_route(THREAD_ID), window, cx);
        view.apply_thread_data(Some(thread_data_with_projection(projection)), cx);
    });
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert_label_nodes_valid("long 100 KB message", &tree);
    assert_all_expected_labels("long 100 KB message", &tree, &[&long_text]);
}

#[gpui::test]
fn b70_a36_settings_pages_labels(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        open_connected_main(cx, "settings-all", env_data("ready", true, None));
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
    });
    let pages = [
        SettingsPageId::BasicPreferences,
        SettingsPageId::LookSettings,
        SettingsPageId::ComposerPreferences,
        SettingsPageId::KeyboardBindings,
        SettingsPageId::Providers,
    ];
    for page in pages {
        with_main_view(&mut visual, window, |view, window, cx| {
            view.open_settings(Some(page), window, cx);
        });
        support::draw(&mut visual);
        support::draw(&mut visual);
        let tree = support::a11y_tree(&mut visual);
        assert_label_nodes_valid(page.key(), &tree);
        if page == SettingsPageId::BasicPreferences {
            assert_all_expected_labels(
                page.key(),
                &tree,
                &[
                    settings_texts::SETTING_LANGUAGE,
                    settings_texts::SETTING_CLOCK,
                ],
            );
        } else if page == SettingsPageId::LookSettings {
            assert_all_expected_labels(page.key(), &tree, &[settings_texts::SETTING_APPEARANCE]);
        } else if page == SettingsPageId::ComposerPreferences {
            assert_all_expected_labels(page.key(), &tree, &[settings_texts::SETTING_SEND]);
        }
    }
}

#[gpui::test]
fn b70_a36_providers_rejected_settings_banner_has_single_label(cx: &mut TestAppContext) {
    let problem_text = "The server rejected the stored settings. Default settings apply.";
    let EnvironmentViewData::Live(base) = env_data("ready", true, None) else {
        panic!("expected live environment");
    };
    let rejected = EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        server_settings: Arc::new(json!({
            "display_name": "",
            "problem": {
                "kind": raktar_wire::SETTINGS_FILE_REJECTED,
                "message": problem_text
            }
        })),
        ..(*base).clone()
    }));
    let (_dir, window, mut visual) = open_connected_main(cx, "providers-rejected", rejected);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.open_settings(Some(SettingsPageId::Providers), window, cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert_label_nodes_valid("providers rejected settings banner", &tree);
    assert_all_expected_labels("providers rejected settings banner", &tree, &[problem_text]);
}

#[gpui::test]
fn b70_a36_welcome_gate_add_step_and_error_window_labels(cx: &mut TestAppContext) {
    let (_add_dir, add_window, mut add_visual) =
        open_connected_main(cx, "add-step-labels", env_data("ready", true, None));
    with_main_view(&mut add_visual, add_window, |view, window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        add_step::open_add_project(view, window, cx);
    });
    support::draw(&mut add_visual);
    if let Some(add_bounds) = add_visual.debug_bounds(ADD_STEP_ADD_ID) {
        add_visual.simulate_click(add_bounds.center(), Modifiers::none());
        support::draw(&mut add_visual);
    }
    assert_label_nodes_valid("add step", &support::a11y_tree(&mut add_visual));

    let (_w_dir, w_window, mut w_visual) = open_welcome_window(cx, "welcome-labels");
    for env in [
        env_data("warning", false, Some("Checking")),
        env_data("ready", true, Some("Ready to work")),
    ] {
        with_main_view(&mut w_visual, w_window, |view, _, cx| {
            view.apply_shell_event(ShellEvent::Environment(env), Duration::ZERO, cx);
            view.poll_at(Duration::ZERO, cx);
        });
        support::draw(&mut w_visual);
        assert!(assert_label_nodes_valid("welcome gate", &support::a11y_tree(&mut w_visual)) > 0);
    }

    cx.update(|app| app.set_global(Theme::light()));
    let (_err, err_visual) = cx.add_window_view(|_, cx| {
        ErrorDialog::new("Startup failed".to_string(), ErrorOrigin::Startup, cx)
    });
    support::activate(err_visual);
    assert_label_nodes_valid("error window", &support::a11y_tree(err_visual));
}
