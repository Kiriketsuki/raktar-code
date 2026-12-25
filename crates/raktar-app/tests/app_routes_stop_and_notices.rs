//! Integration tests for spec 08 rows 08-A9-02, 08-A10-02, 08-A18-04, 08-A21-02 and 08-A36-05.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadRow};
use raktar_app::composer_host::CreateThreadCall;
use raktar_app::error_notice::{
    ERROR_DISPLAY_MAX_CHARS, ERROR_DISPLAY_TRUNCATED_LINE, prepare_display_text,
};
use raktar_app::home_view::HOME_RETRY_CONTROL_ID;
use raktar_app::main_window::{install_quit_observer, open_main_window};
use raktar_app::notices::{Notice, NoticeKind};
use raktar_app::route_view::{Route, ThreadData, ThreadFailure};
use raktar_app::stop_model::StopLinePhase;
use raktar_app::stop_texts;
use raktar_app::storage::FileStateStore;
use raktar_app::texts;
use raktar_client::{CatalogPhase, CreateThreadInput, ThreadPhase};
use serde_json::{Map, Value};
use support::composer::{
    ENVIRONMENT_ID, OTHER_THREAD_ID, PROJECT_ID, RecordingSendCall, THREAD_ID, TempDir,
    connected_snapshot, focus_root, install_runtime, open_window, thread_route, with_main_view,
};
use support::stop::{RecordingStopCall, focus_composer, open_running_thread};

const UNKNOWN_THREAD_ID: &str = "t-unknown";
const SAMPLE_THREAD_TITLE: &str = "Alpha";
const FAILURE_CAUSE: &str = "storage read timed out";
const STOP_LINE_ID: &str = "stop-line";
const STOP_PENDING_TEXT: &str = "Stopping the run";
const ESCAPE_KEY: &str = "escape";
const ENTER_KEY: &str = "enter";
const SPACE_KEY: &str = "space";
const ALERT_ROLE: &str = "Alert";
const STATUS_ROLE: &str = "Status";
const LABEL_ROLE: &str = "Label";
const LONG_CAUSE_REPEAT: usize = 3_000;
const PROJECT_TITLE: &str = "Harbor Notes";
const ERROR_NOTICE_ID: &str = "err-alert";
const WARNING_NOTICE_ID: &str = "warn-alert";
const INFO_NOTICE_ID: &str = "info-status";
const ERROR_NOTICE_ROW_ID: &str = "notice-row-err-alert";
const WARNING_NOTICE_ROW_ID: &str = "notice-row-warn-alert";
const INFO_NOTICE_ROW_ID: &str = "notice-row-info-status";
const ERROR_NOTICE_TEXT: &str = "Rename failed: denied";
const WARNING_NOTICE_TEXT: &str = "Check connection";
const INFO_NOTICE_TEXT: &str = "Saved copy";

const FORBIDDEN_FAILURE_SELECTORS: [&str; 6] = [
    "route-home-control",
    "retry-local-connection",
    "composer-send",
    "composer-stop",
    "home-draft-retry",
    "home-add-project",
];

const FORBIDDEN_STORAGE_FILE_PARTS: [&str; 2] = ["route", "history"];
const FORBIDDEN_STORAGE_TEXTS: [&str; 3] = [THREAD_ID, OTHER_THREAD_ID, "route_history"];

const HISTORY_LEN_ONE: usize = 1;
const HISTORY_LEN_TWO: usize = 2;
const HISTORY_LEN_THREE: usize = 3;
const STOP_CALL_COUNT_ONE: usize = 1;
const STOP_NODE_COUNT_ONE: usize = 1;
const INITIAL_REVISION: u64 = 1;
const UPDATED_REVISION: u64 = 2;

#[derive(Default)]
struct RecordingCreateThreadCall {
    requests: Mutex<Vec<(String, CreateThreadInput)>>,
}

impl RecordingCreateThreadCall {
    fn requests(&self) -> Vec<(String, CreateThreadInput)> {
        self.requests.lock().expect("create requests lock").clone()
    }
}

impl CreateThreadCall for RecordingCreateThreadCall {
    fn start_create_thread(&self, command_id: String, input: CreateThreadInput) {
        self.requests
            .lock()
            .expect("create requests lock")
            .push((command_id, input));
    }
}

fn empty_live_catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: Vec::new().into(),
    }
}

fn live_catalog_without_projects(thread_id: &str) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: vec![ThreadRow::plain(thread_id, PROJECT_ID, SAMPLE_THREAD_TITLE)].into(),
    }
}

fn thread_detail(
    thread_id: &str,
    revision: u64,
    phase: ThreadPhase,
    has_projection: bool,
    absent: bool,
    failure: Option<ThreadFailure>,
) -> ThreadData {
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: thread_id.to_string(),
        revision,
        phase,
        has_projection,
        failure,
        absent,
        title: None,
        note: None,
        projection: None,
        item_overrides: None,
    }
}

fn connect(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
}

fn parse_a11y_nodes(tree: &str) -> Map<String, Value> {
    let parsed: Value = serde_json::from_str(tree).expect("parse a11y tree json");
    parsed
        .get("nodes")
        .and_then(Value::as_object)
        .cloned()
        .expect("a11y nodes map")
}

fn node_element_id(node: &Value) -> Option<&str> {
    node.get("element_id")
        .and_then(Value::as_str)
        .map(support::normalize_element_id)
}

fn count_nodes_with_id(tree: &str, target_id: &str) -> usize {
    parse_a11y_nodes(tree)
        .values()
        .filter(|node| node_element_id(node) == Some(target_id))
        .count()
}

fn find_node_by_id<'a>(nodes: &'a Map<String, Value>, target_id: &str) -> &'a Value {
    nodes
        .values()
        .find(|node| node_element_id(node) == Some(target_id))
        .unwrap_or_else(|| panic!("missing a11y node with element_id {target_id}"))
}

fn subtree_contains_text(nodes: &Map<String, Value>, node: &Value, needle: &str) -> bool {
    let here = node
        .get("aria")
        .and_then(Value::as_object)
        .is_some_and(|aria| {
            aria.values()
                .filter_map(Value::as_str)
                .any(|text| text.contains(needle))
        });
    if here {
        return true;
    }
    node.get("children")
        .and_then(Value::as_array)
        .is_some_and(|children| {
            children
                .iter()
                .filter_map(Value::as_str)
                .filter_map(|key| nodes.get(key))
                .any(|child| subtree_contains_text(nodes, child, needle))
        })
}

fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).expect("read directory");
    for entry in entries {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            walk_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn assert_returned_home_replacing(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    expected_len: usize,
    removed_thread: &str,
) {
    let removed = thread_route(removed_thread);
    with_main_view(visual, window, |view, _window, _cx| {
        assert_eq!(view.route(), &Route::Home);
        let entries = view.route_history().entries();
        assert_eq!(entries.len(), expected_len);
        assert!(!entries.contains(&&removed));
    });
}

fn assert_storage_omits_route_history(root: &Path) {
    let mut files = Vec::new();
    walk_files(root, &mut files);
    for path in files {
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        for part in FORBIDDEN_STORAGE_FILE_PARTS {
            assert!(
                !name.contains(part),
                "saved file name {name} contains {part}"
            );
        }
        let bytes = fs::read(&path).expect("read saved file");
        let text = String::from_utf8_lossy(&bytes);
        for forbidden in FORBIDDEN_STORAGE_TEXTS {
            assert!(
                !text.contains(forbidden),
                "saved file {name} contains {forbidden}"
            );
        }
    }
}

#[gpui::test]
fn b17_e5_a9_unknown_thread_returns_home_and_replaces_history(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "unknown-thread-return-home", |_| {});
    connect(&mut visual, window);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(empty_live_catalog(), cx);
    });
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        assert_eq!(view.route(), &Route::Home);
        view.open_route(thread_route(THREAD_ID), window, cx);
        view.open_route(thread_route(UNKNOWN_THREAD_ID), window, cx);
        assert_eq!(view.route_history().entries().len(), HISTORY_LEN_THREE);
    });
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::ROUTE_LOADING_TEXT));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(
            Some(thread_detail(
                UNKNOWN_THREAD_ID,
                INITIAL_REVISION,
                ThreadPhase::Synchronizing,
                false,
                true,
                None,
            )),
            cx,
        );
    });
    support::draw(&mut visual);
    assert_returned_home_replacing(&mut visual, window, HISTORY_LEN_THREE, UNKNOWN_THREAD_ID);
}

#[gpui::test]
fn b17_e5_a9_deleted_thread_returns_home_and_replaces_history(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "deleted-thread-return-home", |_| {});
    connect(&mut visual, window);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route(THREAD_ID), window, cx);
        view.apply_catalog_data(live_catalog_without_projects(THREAD_ID), cx);
        assert_eq!(view.route(), &thread_route(THREAD_ID));
        assert_eq!(view.route_history().entries().len(), HISTORY_LEN_TWO);
    });
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(
            Some(thread_detail(
                THREAD_ID,
                UPDATED_REVISION,
                ThreadPhase::Deleted,
                false,
                false,
                None,
            )),
            cx,
        );
        view.apply_catalog_data(empty_live_catalog(), cx);
    });
    support::draw(&mut visual);
    assert_returned_home_replacing(&mut visual, window, HISTORY_LEN_TWO, THREAD_ID);
}

#[gpui::test]
fn b17_e5_a9_archived_thread_returns_home_and_replaces_history(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "archived-thread-return-home", |_| {});
    connect(&mut visual, window);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route(THREAD_ID), window, cx);
        view.apply_catalog_data(live_catalog_without_projects(THREAD_ID), cx);
        view.apply_thread_data(
            Some(thread_detail(
                THREAD_ID,
                INITIAL_REVISION,
                ThreadPhase::Live,
                true,
                false,
                None,
            )),
            cx,
        );
        assert_eq!(view.route(), &thread_route(THREAD_ID));
        assert_eq!(view.route_history().entries().len(), HISTORY_LEN_TWO);
    });
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(empty_live_catalog(), cx);
        view.apply_thread_data(
            Some(thread_detail(
                THREAD_ID,
                UPDATED_REVISION,
                ThreadPhase::Synchronizing,
                false,
                true,
                None,
            )),
            cx,
        );
    });
    support::draw(&mut visual);
    assert_returned_home_replacing(&mut visual, window, HISTORY_LEN_TWO, THREAD_ID);
}

#[gpui::test]
fn b18_e6_a10_thread_failure_view_shows_cause_and_sends_no_action(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "thread-failure-no-action", |_| {});
    connect(&mut visual, window);
    let send = Arc::new(RecordingSendCall::new(dir.path()));
    let stop = Arc::new(RecordingStopCall::default());
    let create = Arc::new(RecordingCreateThreadCall::default());
    with_main_view(&mut visual, window, |view, window, cx| {
        view.set_send_call(send.clone());
        view.set_stop_call(stop.clone());
        view.set_create_thread_call(create.clone());
        view.open_route(thread_route(THREAD_ID), window, cx);
        view.apply_catalog_data(live_catalog_without_projects(THREAD_ID), cx);
        let failure = ThreadFailure {
            cause: FAILURE_CAUSE.to_string(),
        };
        view.apply_thread_data(
            Some(thread_detail(
                THREAD_ID,
                INITIAL_REVISION,
                ThreadPhase::Synchronizing,
                false,
                false,
                Some(failure),
            )),
            cx,
        );
    });
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::THREAD_LOAD_FAILED_HEADING));
    assert!(tree.contains(FAILURE_CAUSE));
    for selector in FORBIDDEN_FAILURE_SELECTORS {
        assert!(
            visual.debug_bounds(selector).is_none(),
            "unexpected action control {selector}"
        );
    }
    focus_root(&mut visual, window);
    support::press(&mut visual, ENTER_KEY);
    support::press(&mut visual, SPACE_KEY);
    support::draw(&mut visual);
    assert!(send.requests().is_empty());
    assert!(stop.stops().is_empty());
    assert!(stop.emergencies().is_empty());
    assert!(create.requests().is_empty());
    with_main_view(&mut visual, window, |view, _window, _cx| {
        assert_eq!(view.route(), &thread_route(THREAD_ID));
    });
}

fn assert_stop_pending_once(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    calls: &RecordingStopCall,
) {
    let stops = calls.stops();
    assert_eq!(stops.len(), STOP_CALL_COUNT_ONE);
    assert_eq!(stops[0].1.thread_id, THREAD_ID);
    with_main_view(visual, window, |view, _window, _cx| {
        let line = view.stop_line().expect("pending stop line");
        assert_eq!(line.phase, StopLinePhase::Pending);
        assert!(view.stop_timer_running());
    });
    assert!(visual.debug_bounds(STOP_LINE_ID).is_some());
    let tree = support::a11y_tree(visual);
    assert_eq!(
        count_nodes_with_id(&tree, STOP_LINE_ID),
        STOP_NODE_COUNT_ONE
    );
    assert!(tree.contains(STOP_PENDING_TEXT));
    assert!(tree.contains(stop_texts::STOP_DISABLED_PENDING));
}

#[gpui::test]
fn b33_e12_a18_stop_shortcut_shows_pending_once_across_repeat_and_repress(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "stop-shortcut-once");
    focus_composer(&mut visual, window);
    support::press(&mut visual, ESCAPE_KEY);
    support::draw(&mut visual);
    assert_stop_pending_once(&mut visual, window, &calls);
    support::key_down(&mut visual, ESCAPE_KEY, true);
    support::key_up(&mut visual, ESCAPE_KEY);
    support::draw(&mut visual);
    assert_stop_pending_once(&mut visual, window, &calls);
    support::press(&mut visual, ESCAPE_KEY);
    support::draw(&mut visual);
    assert_stop_pending_once(&mut visual, window, &calls);
}

#[gpui::test]
fn b35_a21_route_history_is_not_saved_and_each_window_starts_with_one_entry(
    cx: &mut TestAppContext,
) {
    let dir = TempDir::new("route-history-not-saved");
    install_runtime(cx, FileStateStore::new(dir.path()));
    cx.update(install_quit_observer);
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    with_main_view(&mut visual, window, |view, window, cx| {
        assert_eq!(view.route_history().entries(), vec![&Route::Home]);
        view.open_route(thread_route(THREAD_ID), window, cx);
        view.open_route(thread_route(OTHER_THREAD_ID), window, cx);
        assert_eq!(view.route_history().entries().len(), HISTORY_LEN_THREE);
        view.poll_state_writes_due(cx);
    });
    assert!(visual.simulate_close());
    visual.update(|window, _| window.remove_window());
    drop(visual);
    cx.run_until_parked();
    assert_storage_omits_route_history(dir.path());
    // The first window closed so only one window exists at a time.
    // Opening a new window with the same store confirms MainWindow starts fresh.
    assert!(cx.windows().is_empty());
    install_runtime(cx, FileStateStore::new(dir.path()));
    cx.update(open_main_window);
    cx.run_until_parked();
    let reopened = cx.windows()[0];
    let mut reopened_visual = VisualTestContext::from_window(reopened, cx);
    with_main_view(&mut reopened_visual, reopened, |view, _window, _cx| {
        let entries = view.route_history().entries();
        assert_eq!(entries.len(), HISTORY_LEN_ONE);
        assert_eq!(entries, vec![&Route::Home]);
    });
    drop(reopened_visual);
    cx.update(|app| app.shutdown());
    assert_storage_omits_route_history(dir.path());
}

#[gpui::test]
fn b70_a36_error_notice_in_notice_host_carries_alert_role(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "notice-host-alert-role", |_| {});
    support::activate(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.push_notice(
            Notice::timed(ERROR_NOTICE_ID, NoticeKind::Error, ERROR_NOTICE_TEXT),
            cx,
        );
        view.push_notice(
            Notice::timed(WARNING_NOTICE_ID, NoticeKind::Warning, WARNING_NOTICE_TEXT),
            cx,
        );
        view.push_notice(
            Notice::timed(INFO_NOTICE_ID, NoticeKind::Info, INFO_NOTICE_TEXT),
            cx,
        );
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    let nodes = parse_a11y_nodes(&tree);
    let error_node = find_node_by_id(&nodes, ERROR_NOTICE_ROW_ID);
    let warning_node = find_node_by_id(&nodes, WARNING_NOTICE_ROW_ID);
    let info_node = find_node_by_id(&nodes, INFO_NOTICE_ROW_ID);
    assert_eq!(
        error_node.pointer("/aria/role").and_then(Value::as_str),
        Some(ALERT_ROLE)
    );
    assert_eq!(
        warning_node.pointer("/aria/role").and_then(Value::as_str),
        Some(ALERT_ROLE)
    );
    assert_eq!(
        info_node.pointer("/aria/role").and_then(Value::as_str),
        Some(STATUS_ROLE)
    );
    assert!(subtree_contains_text(&nodes, error_node, ERROR_NOTICE_TEXT));
}

fn collect_label_values(tree: &str) -> Vec<String> {
    let nodes = parse_a11y_nodes(tree);
    let mut values = Vec::new();
    for node in nodes.values() {
        if node.pointer("/aria/role").and_then(Value::as_str) != Some(LABEL_ROLE) {
            continue;
        }
        let label = node.pointer("/aria/label").and_then(Value::as_str);
        let value = node.pointer("/aria/value").and_then(Value::as_str);
        assert_eq!(
            label, value,
            "Label node aria label and value differ: {node}"
        );
        let text = value.expect("Label node missing aria value");
        assert!(!text.is_empty(), "Label node has empty aria value: {node}");
        values.push(text.to_string());
    }
    values
}

#[gpui::test]
fn b19_e7_b70_a10_page_not_found_exposes_heading_and_text_to_screen_reader(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_window(cx, "not-found-text", |_| {});
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
        view.open_route(Route::Unknown, window, cx);
    });
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    let labels = collect_label_values(&tree);
    assert!(
        labels
            .iter()
            .any(|item| item == texts::PAGE_NOT_FOUND_HEADING),
        "page not found heading missing from accessibility labels: {labels:?}"
    );
    assert!(
        labels.iter().any(|item| item == texts::PAGE_NOT_FOUND_TEXT),
        "page not found body text missing from accessibility labels: {labels:?}"
    );
    assert!(
        tree.contains(texts::HOME_ARIA_LABEL),
        "home control missing from accessibility tree: {tree}"
    );
}

#[gpui::test]
fn b18_e6_b70_thread_failure_cleans_control_chars_and_caps_long_server_cause(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_window(cx, "thread-failure-long-cause", |_| {});
    connect(&mut visual, window);
    let raw = format!(
        "cause\u{0000}bad\u{001B}[31m\r\n{}",
        "y".repeat(LONG_CAUSE_REPEAT)
    );
    let expected = prepare_display_text(&raw);
    assert!(expected.chars().count() <= ERROR_DISPLAY_MAX_CHARS);
    assert_eq!(expected.lines().last(), Some(ERROR_DISPLAY_TRUNCATED_LINE));
    assert!(!expected.chars().any(|ch| ch.is_control() && ch != '\n'));
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route(THREAD_ID), window, cx);
        view.apply_catalog_data(live_catalog_without_projects(THREAD_ID), cx);
        let failure = ThreadFailure { cause: raw };
        view.apply_thread_data(
            Some(thread_detail(
                THREAD_ID,
                INITIAL_REVISION,
                ThreadPhase::Synchronizing,
                false,
                false,
                Some(failure),
            )),
            cx,
        );
    });
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    let labels = collect_label_values(&tree);
    assert!(
        labels
            .iter()
            .any(|item| item == texts::THREAD_LOAD_FAILED_HEADING),
        "thread failure heading missing from labels: {labels:?}"
    );
    assert!(
        labels.iter().any(|item| item == &expected),
        "cleaned thread failure cause missing from labels: {labels:?}"
    );
    assert!(!tree.contains('\u{0000}') && !tree.contains('\u{001B}'));
}

fn single_project_catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: PROJECT_TITLE.to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: Vec::new().into(),
    }
}

#[gpui::test]
fn b41_b44_e16_b70_home_loading_empty_and_error_views_expose_text_labels(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "home-view-labels", |_| {});
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            support::connected_snapshot_optional(None),
            Duration::ZERO,
            cx,
        );
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    let loading_labels = collect_label_values(&support::a11y_tree(&mut visual));
    assert!(
        loading_labels
            .iter()
            .any(|item| item == texts::ROUTE_LOADING_TEXT)
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(empty_live_catalog(), cx);
    });
    support::draw(&mut visual);
    let empty_labels = collect_label_values(&support::a11y_tree(&mut visual));
    assert!(
        empty_labels
            .iter()
            .any(|item| item == texts::HOME_EMPTY_TEXT)
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(single_project_catalog(), cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(HOME_RETRY_CONTROL_ID).is_some());
    let error_labels = collect_label_values(&support::a11y_tree(&mut visual));
    assert!(
        error_labels
            .iter()
            .any(|item| item == texts::HOME_DRAFT_ERROR_TEXT)
    );
    assert!(
        error_labels
            .iter()
            .any(|item| item != texts::HOME_DRAFT_ERROR_TEXT)
    );
}
