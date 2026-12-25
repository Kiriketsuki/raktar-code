//! GPUI window integration tests for thread list activity times and row menu keys.
//! Covers spec rules 09-A3-03, 09-A8-02, 09-A8-03 and 09-A37-02.

mod support;

use std::collections::HashSet;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Bounds, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext,
    size,
};
use jiff::Timestamp;
use raktar_app::catalog_data::{
    CatalogData, PresentedRunRow, ProjectRow, ServerVisitTime, ThreadRow,
};
use raktar_app::control_look::install_focus_origin;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_time::PresentTime;
use raktar_app::main_window::{AppRuntime, install_quit_observer, open_main_window};
use raktar_app::preferences::DevicePreferences;
#[cfg(not(target_os = "macos"))]
use raktar_app::row_menu_model::{
    ROW_MENU_EDGE_MARGIN, clamp_menu_position, estimated_menu_height,
};
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::sidebar_view::SIDEBAR_SETTINGS_ID;
use raktar_app::storage::FileStateStore;
use raktar_app::system_clock::AppClock;
use raktar_app::texts;
#[cfg(not(target_os = "macos"))]
use raktar_app::theme::PANEL_WIDTH;
use raktar_app::theme::Theme;
#[cfg(not(target_os = "macos"))]
use raktar_app::thread_actions_texts::{MENU_DELETE_LABEL, MENU_RENAME_LABEL};
use raktar_app::thread_list_view::{SIDEBAR_NEW_THREAD_ID, thread_row_id};
use raktar_app::thread_status::{STATUS_CANCELLED, STATUS_COMPLETED, STATUS_INTERRUPTED};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CatalogPhase, ConnectionState};
use serde_json::Value;
use support::composer::{TempDir, with_main_view};

const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;
const POSITION_TOLERANCE_PX: f32 = 1.0;
const DRAW_PASSES: usize = 3;

const ENV_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const PROJECT_TITLE: &str = "Harbor Notes";

const ROLE_BUTTON: &str = "Button";
const ROLE_COMPLEMENTARY: &str = "Complementary";

const BASE_UNIX_SEC: i64 = 1_798_126_320;
const MINUTE_SECS: i64 = 60;
const HOUR_SECS: i64 = 3_600;
const DAY_SECS: i64 = 86_400;
const RECENT_UPDATE_OFFSET_SECS: i64 = 10;
const OLDER_TIME_OFFSET_SECS: i64 = 8 * MINUTE_SECS;

const START_SECOND_OFFSET: i64 = 10;
const BEFORE_FIRST_MINUTE_OFFSET: i64 = 59;
const BEFORE_FIRST_MINUTE_STEP_SECS: u64 = 49;
const AT_FIRST_MINUTE_OFFSET: i64 = MINUTE_SECS;
const AT_FIRST_MINUTE_STEP_SECS: u64 = 1;
const AT_SECOND_MINUTE_OFFSET: i64 = 2 * MINUTE_SECS;
const AT_LAST_MINUTE_OFFSET: i64 = 59 * MINUTE_SECS;
const AT_FIRST_HOUR_OFFSET: i64 = HOUR_SECS;
const AT_LAST_HOUR_OFFSET: i64 = 23 * HOUR_SECS + 59 * MINUTE_SECS;
const AT_FIRST_DAY_OFFSET: i64 = DAY_SECS;
const MINUTE_STEP_SECS: u64 = 60;

const STAGGERED_ROW_OFFSET_SECS: i64 = 25;
const STAGGERED_FIRST_TICK_OFFSET: i64 = 35;
const STAGGERED_FIRST_STEP_SECS: u64 = 25;
const STAGGERED_BEFORE_ROW_ONE_STEP_SECS: u64 = 24;

const OVERFLOW_OLDER_ROWS: usize = 63;
const SMALL_VIEWPORT_WIDTH: f32 = 1100.0;
const SMALL_VIEWPORT_HEIGHT: f32 = 700.0;

#[cfg(not(target_os = "macos"))]
const ROW_MENU_LAYER_ID: &str = "thread-row-menu-layer";
#[cfg(not(target_os = "macos"))]
const MENU_ENTRY_RENAME_ID: &str = "menu-entry-0";
#[cfg(not(target_os = "macos"))]
const MENU_ENTRY_DELETE_ID: &str = "menu-entry-1";
#[cfg(not(target_os = "macos"))]
const MENU_ENTRY_EXTRA_ID: &str = "menu-entry-2";
#[cfg(not(target_os = "macos"))]
const MENU_ANCHOR_INSET_X: f32 = 16.0;

const TOP_ID: &str = "t-top";
const FALLBACK_ID: &str = "t-fallback";
const MESSAGE_ID: &str = "t-msg";
const LOW_ID: &str = "t-low";
const FALLBACK_TITLE_OLD: &str = "Fallback original";
const FALLBACK_TITLE_NEW: &str = "Fallback renamed";
const MESSAGE_TITLE_OLD: &str = "Message original";
const MESSAGE_TITLE_NEW: &str = "Message renamed";

fn ts_sec(unix_sec: i64) -> Timestamp {
    Timestamp::from_second(unix_sec).expect("timestamp from second")
}

fn set_clock(visual: &mut VisualTestContext, unix_sec: i64) {
    visual.update(|_window, cx| {
        cx.set_global(AppClock(PresentTime::from_unix_seconds(unix_sec)));
    });
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
}

fn tick_clock(visual: &mut VisualTestContext, next_unix_sec: i64, step_secs: u64) {
    set_clock(visual, next_unix_sec);
    visual
        .executor()
        .advance_clock(Duration::from_secs(step_secs));
    visual.run_until_parked();
    draw_settled(visual);
}

fn open_at_clock(
    cx: &mut TestAppContext,
    name: &str,
    now_unix_sec: i64,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(AppClock(PresentTime::from_unix_seconds(now_unix_sec)));
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
        install_focus_origin(app);
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        install_quit_observer(app);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    visual.simulate_resize(size(
        gpui::px(SMALL_VIEWPORT_WIDTH),
        gpui::px(SMALL_VIEWPORT_HEIGHT),
    ));
    set_connected(&mut visual, window);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    draw_settled(&mut visual);
    (dir, window, visual)
}

fn set_connected(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, _window, cx| {
        let snapshot = ShellSnapshot {
            view: LocalConnectionView {
                state: ConnectionState::Connected,
                identity: Some(ENV_ID.to_string()),
                ..LocalConnectionView::initial()
            },
            server_ready: true,
            readiness_seen: true,
        };
        view.apply_shell_event(ShellEvent::Snapshot(snapshot), Duration::ZERO, cx);
    });
    draw_settled(visual);
}

fn apply_catalog(visual: &mut VisualTestContext, window: AnyWindowHandle, rows: Vec<ThreadRow>) {
    let data = CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: PROJECT_TITLE.to_string(),
            workspace_root: String::new(),
            updated_at: Some(ts_sec(BASE_UNIX_SEC)),
        }]
        .into(),
        threads: rows.into(),
    };
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(data, cx);
    });
    draw_settled(visual);
}

fn thread_row(id: &str, title: &str, created_sec: i64, updated_sec: i64) -> ThreadRow {
    ThreadRow {
        thread_id: id.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: title.to_string(),
        created_at: Some(ts_sec(created_sec)),
        updated_at: Some(ts_sec(updated_sec)),
        ..ThreadRow::default()
    }
}

fn run_with_times(
    run_id: &str,
    status: &str,
    requested_at: Option<i64>,
    started_at: Option<i64>,
    completed_at: Option<i64>,
) -> PresentedRunRow {
    PresentedRunRow {
        run_id: run_id.to_string(),
        status: status.to_string(),
        requested_at: requested_at.map(ts_sec),
        started_at: started_at.map(ts_sec),
        completed_at: completed_at.map(ts_sec),
    }
}

fn row_bounds(visual: &mut VisualTestContext, id: &str) -> Bounds<Pixels> {
    let key = thread_row_id(id);
    support::bounds_of(visual, &key).unwrap_or_else(|| panic!("missing bounds for {key}"))
}

fn row_y(visual: &mut VisualTestContext, id: &str) -> f32 {
    row_bounds(visual, id).origin.y.as_f32()
}

fn assert_y_above(upper_id: &str, upper_y: f32, lower_id: &str, lower_y: f32) {
    assert!(
        upper_y < lower_y,
        "expected {upper_id} (y={upper_y:.2}) above {lower_id} (y={lower_y:.2})"
    );
}

fn assert_y_near(id: &str, before: f32, after: f32) {
    let diff = (after - before).abs();
    assert!(
        diff <= POSITION_TOLERANCE_PX,
        "row {id} moved: before={before:.2}, after={after:.2}, diff={diff:.2}"
    );
}

fn find_row_label(tree: &str, title: &str) -> String {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree json");
    let nodes = root
        .get("nodes")
        .and_then(Value::as_object)
        .expect("a11y nodes object");
    let prefix = format!("{title}, ");
    let mut matches = Vec::new();
    let mut buttons = Vec::new();
    for node in nodes.values() {
        let Some(aria) = node.get("aria") else {
            continue;
        };
        if aria.get("role").and_then(Value::as_str) != Some(ROLE_BUTTON) {
            continue;
        }
        if let Some(label) = aria.get("label").and_then(Value::as_str) {
            buttons.push(label.to_string());
            if label == title || label.starts_with(&prefix) {
                matches.push(label.to_string());
            }
        }
    }
    assert_eq!(
        matches.len(),
        1,
        "expected one button for {title}, got {matches:?} in {buttons:?}"
    );
    matches.remove(0)
}

fn assert_row_time(tree: &str, title: &str, expected_time: &str) {
    let label = find_row_label(tree, title);
    let actual: Vec<&str> = label.split(", ").collect();
    assert_eq!(
        actual,
        vec![title, expected_time],
        "row {title} accessible parts mismatch"
    );
}

fn assert_row_absent(tree: &str, title: &str) {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree json");
    let nodes = root
        .get("nodes")
        .and_then(Value::as_object)
        .expect("a11y nodes object");
    let prefix = format!("{title}, ");
    let found: Vec<&str> = nodes
        .values()
        .filter_map(|node| {
            let aria = node.get("aria")?;
            if aria.get("role").and_then(Value::as_str) != Some(ROLE_BUTTON) {
                return None;
            }
            let label = aria.get("label").and_then(Value::as_str)?;
            (label == title || label.starts_with(&prefix)).then_some(label)
        })
        .collect();
    assert!(
        found.is_empty(),
        "expected no row for {title}, found {found:?}"
    );
}

fn node_element_id<'a>(key: &'a str, node: &'a Value) -> &'a str {
    node.get("element_id")
        .and_then(Value::as_str)
        .map(support::normalize_element_id)
        .unwrap_or(key)
}

fn sidebar_button_ids(tree: &str) -> Vec<String> {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree json");
    let nodes = root
        .get("nodes")
        .and_then(Value::as_object)
        .expect("a11y nodes object");
    let sidebar_keys: Vec<&String> = nodes
        .iter()
        .filter(|(_, node)| {
            node.pointer("/aria/role").and_then(Value::as_str) == Some(ROLE_COMPLEMENTARY)
                && node.pointer("/aria/label").and_then(Value::as_str)
                    == Some(texts::SIDEBAR_ARIA_LABEL)
        })
        .map(|(key, _)| key)
        .collect();
    assert_eq!(
        sidebar_keys.len(),
        1,
        "expected one sidebar landmark, got {sidebar_keys:?}"
    );
    let mut stack = vec![sidebar_keys[0].as_str()];
    let mut visited = HashSet::new();
    let mut buttons = Vec::new();
    while let Some(key) = stack.pop() {
        if !visited.insert(key) {
            continue;
        }
        let Some(node) = nodes.get(key) else {
            continue;
        };
        if node.pointer("/aria/role").and_then(Value::as_str) == Some(ROLE_BUTTON) {
            buttons.push(node_element_id(key, node).to_string());
        }
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            for child in children.iter().filter_map(Value::as_str) {
                stack.push(child);
            }
        }
    }
    buttons.sort();
    buttons
}

fn assert_only_expected_sidebar_buttons(visual: &mut VisualTestContext, thread_ids: &[&str]) {
    let tree = support::a11y_tree(visual);
    let actual = sidebar_button_ids(&tree);
    let mut expected: Vec<String> = vec![
        SIDEBAR_NEW_THREAD_ID.to_string(),
        SIDEBAR_SETTINGS_ID.to_string(),
    ];
    expected.extend(thread_ids.iter().map(|id| thread_row_id(id)));
    expected.sort();
    assert_eq!(
        actual, expected,
        "unexpected buttons in sidebar: actual={actual:?}, expected={expected:?}"
    );
}

#[cfg(not(target_os = "macos"))]
fn assert_menu_near_row(visual: &mut VisualTestContext, row: Bounds<Pixels>) {
    let height = estimated_menu_height(true);
    let want = clamp_menu_position(
        row.origin.x.as_f32() + MENU_ANCHOR_INSET_X,
        row.origin.y.as_f32() + row.size.height.as_f32(),
        PANEL_WIDTH,
        height,
        SMALL_VIEWPORT_WIDTH,
        SMALL_VIEWPORT_HEIGHT,
        ROW_MENU_EDGE_MARGIN,
    );
    let bounds = support::bounds_of(visual, ROW_MENU_LAYER_ID).expect("row menu bounds");
    let (actual_x, actual_y) = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
    let dx = (actual_x - want.left).abs();
    let dy = (actual_y - want.top).abs();
    assert!(
        dx <= POSITION_TOLERANCE_PX && dy <= POSITION_TOLERANCE_PX,
        "menu position mismatch: actual=({actual_x:.2},{actual_y:.2}), expected=({:.2},{:.2}), diff=({dx:.2},{dy:.2})",
        want.left,
        want.top
    );
}

#[cfg(not(target_os = "macos"))]
fn assert_keyboard_menu_opens_and_closes(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    row: Bounds<Pixels>,
    key: &'static str,
) {
    assert!(!with_main_view(visual, window, |v, _, _| v.is_row_menu_open()));
    support::press(visual, key);
    draw_settled(visual);
    assert!(
        with_main_view(visual, window, |v, _, _| v.is_row_menu_open()),
        "expected {key} to open row menu"
    );
    assert!(support::bounds_of(visual, MENU_ENTRY_RENAME_ID).is_some());
    assert!(support::bounds_of(visual, MENU_ENTRY_DELETE_ID).is_some());
    assert!(support::bounds_of(visual, MENU_ENTRY_EXTRA_ID).is_none());
    let tree = support::a11y_tree(visual);
    assert!(tree.contains(MENU_RENAME_LABEL));
    assert!(tree.contains(MENU_DELETE_LABEL));
    assert_menu_near_row(visual, row);
    support::press(visual, "escape");
    draw_settled(visual);
    assert!(
        !with_main_view(visual, window, |v, _, _| v.is_row_menu_open()),
        "expected escape to close row menu opened by {key}"
    );
}

fn source_run_row(
    id: &str,
    title: &str,
    created_sec: i64,
    last_msg_sec: i64,
    run: PresentedRunRow,
    visited_sec: Option<i64>,
) -> ThreadRow {
    let mut item = thread_row(
        id,
        title,
        created_sec,
        BASE_UNIX_SEC - RECENT_UPDATE_OFFSET_SECS,
    );
    item.last_person_message_at = Some(ts_sec(last_msg_sec));
    if let Some(visited) = visited_sec {
        item.last_visited_at = ServerVisitTime::Value(Some(ts_sec(visited)));
    }
    item.presented_run = Some(run);
    item
}

fn source_msg_and_req_rows(older: i64) -> [ThreadRow; 2] {
    let msg_run = run_with_times(
        "r1",
        STATUS_INTERRUPTED,
        Some(older),
        Some(older),
        Some(older),
    );
    let req_sec = BASE_UNIX_SEC - 3 * MINUTE_SECS;
    let req_run = run_with_times(
        "r2",
        STATUS_CANCELLED,
        Some(req_sec),
        Some(older),
        Some(older),
    );
    [
        source_run_row(
            "s-msg",
            "Message newest",
            BASE_UNIX_SEC - 10,
            BASE_UNIX_SEC - 2 * MINUTE_SECS,
            msg_run,
            None,
        ),
        source_run_row(
            "s-req",
            "Request newest",
            BASE_UNIX_SEC - 20,
            older,
            req_run,
            None,
        ),
    ]
}

fn source_start_and_finish_rows(older: i64) -> [ThreadRow; 2] {
    let start_sec = BASE_UNIX_SEC - 4 * MINUTE_SECS;
    let start_run = run_with_times(
        "r3",
        STATUS_INTERRUPTED,
        Some(older),
        Some(start_sec),
        Some(older),
    );
    let finish_sec = BASE_UNIX_SEC - 5 * MINUTE_SECS;
    let finish_run = run_with_times(
        "r4",
        STATUS_COMPLETED,
        Some(older),
        Some(older),
        Some(finish_sec),
    );
    [
        source_run_row(
            "s-start",
            "Start newest",
            BASE_UNIX_SEC - 30,
            older,
            start_run,
            None,
        ),
        source_run_row(
            "s-finish",
            "Finish newest",
            BASE_UNIX_SEC - 40,
            older,
            finish_run,
            Some(finish_sec),
        ),
    ]
}

fn source_test_rows() -> Vec<ThreadRow> {
    let older = BASE_UNIX_SEC - OLDER_TIME_OFFSET_SECS;
    let [msg_row, req_row] = source_msg_and_req_rows(older);
    let [start_row, finish_row] = source_start_and_finish_rows(older);
    let fallback_none = thread_row(
        "s-fb-none",
        "Fallback no run",
        BASE_UNIX_SEC - 50,
        BASE_UNIX_SEC - 6 * MINUTE_SECS,
    );
    let mut fallback_empty = thread_row(
        "s-fb-empty",
        "Fallback empty run",
        BASE_UNIX_SEC - 60,
        BASE_UNIX_SEC - 7 * MINUTE_SECS,
    );
    fallback_empty.presented_run = Some(run_with_times("r6", STATUS_INTERRUPTED, None, None, None));
    vec![
        msg_row,
        req_row,
        start_row,
        finish_row,
        fallback_none,
        fallback_empty,
    ]
}

fn aligned_overflow_rows() -> Vec<ThreadRow> {
    let mut rows = Vec::with_capacity(OVERFLOW_OLDER_ROWS + 1);
    let mut main = thread_row("t-main", "Aligned main", BASE_UNIX_SEC, BASE_UNIX_SEC);
    main.last_person_message_at = Some(ts_sec(BASE_UNIX_SEC));
    rows.push(main);
    for index in 0..OVERFLOW_OLDER_ROWS {
        let at = BASE_UNIX_SEC - (index as i64 + 1) * MINUTE_SECS;
        let mut older = thread_row(
            &format!("t-old-{index:02}"),
            &format!("Old {index:02}"),
            at,
            at,
        );
        older.last_person_message_at = Some(ts_sec(at));
        rows.push(older);
    }
    rows
}

fn rename_test_rows() -> Vec<ThreadRow> {
    let top = thread_row(TOP_ID, "Top row", BASE_UNIX_SEC - 10, BASE_UNIX_SEC - 10);
    let fallback = thread_row(
        FALLBACK_ID,
        FALLBACK_TITLE_OLD,
        BASE_UNIX_SEC - 20,
        BASE_UNIX_SEC - 10 * MINUTE_SECS,
    );
    let mut msg = thread_row(
        MESSAGE_ID,
        MESSAGE_TITLE_OLD,
        BASE_UNIX_SEC - 30,
        BASE_UNIX_SEC - 10 * MINUTE_SECS,
    );
    msg.last_person_message_at = Some(ts_sec(BASE_UNIX_SEC - 5 * MINUTE_SECS));
    let low = thread_row(LOW_ID, "Low row", BASE_UNIX_SEC - 40, BASE_UNIX_SEC - 40);
    vec![top, fallback, msg, low]
}

// Sidebar thread list. Title change keeps order and moves fallback time only. 09-A3-03.
#[gpui::test]
fn b4_b14_a3_rename_keeps_order_and_moves_fallback_time_only(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at_clock(cx, "rename-fallback", BASE_UNIX_SEC);
    let rows = rename_test_rows();
    apply_catalog(&mut visual, window, rows.clone());
    let tree_before = support::a11y_tree(&mut visual);
    assert_row_time(&tree_before, FALLBACK_TITLE_OLD, "10m");
    assert_row_time(&tree_before, MESSAGE_TITLE_OLD, "5m");
    let before = [
        row_y(&mut visual, TOP_ID),
        row_y(&mut visual, FALLBACK_ID),
        row_y(&mut visual, MESSAGE_ID),
        row_y(&mut visual, LOW_ID),
    ];
    assert_y_above(TOP_ID, before[0], FALLBACK_ID, before[1]);
    assert_y_above(FALLBACK_ID, before[1], MESSAGE_ID, before[2]);
    assert_y_above(MESSAGE_ID, before[2], LOW_ID, before[3]);

    let mut renamed = rows;
    renamed[1].title = FALLBACK_TITLE_NEW.to_string();
    renamed[1].updated_at = Some(ts_sec(BASE_UNIX_SEC - RECENT_UPDATE_OFFSET_SECS));
    renamed[2].title = MESSAGE_TITLE_NEW.to_string();
    renamed[2].updated_at = Some(ts_sec(BASE_UNIX_SEC - RECENT_UPDATE_OFFSET_SECS));
    apply_catalog(&mut visual, window, renamed);

    let tree_after = support::a11y_tree(&mut visual);
    assert_row_absent(&tree_after, FALLBACK_TITLE_OLD);
    assert_row_absent(&tree_after, MESSAGE_TITLE_OLD);
    assert_row_time(&tree_after, FALLBACK_TITLE_NEW, texts::THREAD_TIME_NOW);
    assert_row_time(&tree_after, MESSAGE_TITLE_NEW, "5m");
    let after = [
        row_y(&mut visual, TOP_ID),
        row_y(&mut visual, FALLBACK_ID),
        row_y(&mut visual, MESSAGE_ID),
        row_y(&mut visual, LOW_ID),
    ];
    assert_y_near(TOP_ID, before[0], after[0]);
    assert_y_near(FALLBACK_ID, before[1], after[1]);
    assert_y_near(MESSAGE_ID, before[2], after[2]);
    assert_y_near(LOW_ID, before[3], after[3]);
    assert_y_above(TOP_ID, after[0], FALLBACK_ID, after[1]);
    assert_y_above(FALLBACK_ID, after[1], MESSAGE_ID, after[2]);
    assert_y_above(MESSAGE_ID, after[2], LOW_ID, after[3]);
}

// Sidebar thread list. Latest activity time picks newest source or update fallback. 09-A8-02.
#[gpui::test]
fn b11_a8_latest_activity_time_picks_newest_source_and_falls_back(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at_clock(cx, "activity-sources", BASE_UNIX_SEC);
    apply_catalog(&mut visual, window, source_test_rows());
    let tree = support::a11y_tree(&mut visual);
    assert_row_time(&tree, "Message newest", "2m");
    assert_row_time(&tree, "Request newest", "3m");
    assert_row_time(&tree, "Start newest", "4m");
    assert_row_time(&tree, "Finish newest", "5m");
    assert_row_time(&tree, "Fallback no run", "6m");
    assert_row_time(&tree, "Fallback empty run", "7m");
}

// Sidebar thread list. Activity time ticks across now, minutes, hours and days. 09-A8-03.
#[gpui::test]
fn b12_a8_activity_time_ticks_across_now_minutes_hours_and_days(cx: &mut TestAppContext) {
    let start_sec = BASE_UNIX_SEC + START_SECOND_OFFSET;
    let (_dir, window, mut visual) = open_at_clock(cx, "activity-tick", start_sec);
    apply_catalog(&mut visual, window, aligned_overflow_rows());
    let oldest_id = format!("t-old-{:02}", OVERFLOW_OLDER_ROWS - 1);
    assert!(
        support::bounds_of(&mut visual, &thread_row_id(&oldest_id)).is_none(),
        "expected {oldest_id} to overflow below the sidebar viewport"
    );
    let tree = support::a11y_tree(&mut visual);
    assert_row_time(&tree, "Aligned main", texts::THREAD_TIME_NOW);

    tick_clock(
        &mut visual,
        BASE_UNIX_SEC + BEFORE_FIRST_MINUTE_OFFSET,
        BEFORE_FIRST_MINUTE_STEP_SECS,
    );
    assert_row_time(
        &support::a11y_tree(&mut visual),
        "Aligned main",
        texts::THREAD_TIME_NOW,
    );

    let steps = [
        (AT_FIRST_MINUTE_OFFSET, AT_FIRST_MINUTE_STEP_SECS, "1m"),
        (AT_SECOND_MINUTE_OFFSET, MINUTE_STEP_SECS, "2m"),
        (AT_LAST_MINUTE_OFFSET, MINUTE_STEP_SECS, "59m"),
        (AT_FIRST_HOUR_OFFSET, MINUTE_STEP_SECS, "1h"),
        (AT_LAST_HOUR_OFFSET, MINUTE_STEP_SECS, "23h"),
        (AT_FIRST_DAY_OFFSET, MINUTE_STEP_SECS, "1d"),
    ];
    for (offset, step, expected) in steps {
        tick_clock(&mut visual, BASE_UNIX_SEC + offset, step);
        assert_row_time(&support::a11y_tree(&mut visual), "Aligned main", expected);
    }
}

// Sidebar thread list. Rows with different offsets tick at their own boundaries. 09-A8-03.
#[gpui::test]
fn b12_a8_staggered_activity_rows_tick_at_their_own_boundaries(cx: &mut TestAppContext) {
    let start_sec = BASE_UNIX_SEC + START_SECOND_OFFSET;
    let (_dir, window, mut visual) = open_at_clock(cx, "activity-staggered", start_sec);
    let mut row_one = thread_row("t-one", "Row one", BASE_UNIX_SEC, BASE_UNIX_SEC);
    row_one.last_person_message_at = Some(ts_sec(BASE_UNIX_SEC));
    let older_at = BASE_UNIX_SEC - STAGGERED_ROW_OFFSET_SECS;
    let mut row_two = thread_row("t-two", "Row two", older_at, older_at);
    row_two.last_person_message_at = Some(ts_sec(older_at));
    apply_catalog(&mut visual, window, vec![row_one, row_two]);

    let tree = support::a11y_tree(&mut visual);
    assert_row_time(&tree, "Row one", texts::THREAD_TIME_NOW);
    assert_row_time(&tree, "Row two", texts::THREAD_TIME_NOW);

    tick_clock(
        &mut visual,
        BASE_UNIX_SEC + STAGGERED_FIRST_TICK_OFFSET,
        STAGGERED_FIRST_STEP_SECS,
    );
    let tree = support::a11y_tree(&mut visual);
    assert_row_time(&tree, "Row one", texts::THREAD_TIME_NOW);
    assert_row_time(&tree, "Row two", "1m");

    tick_clock(
        &mut visual,
        BASE_UNIX_SEC + BEFORE_FIRST_MINUTE_OFFSET,
        STAGGERED_BEFORE_ROW_ONE_STEP_SECS,
    );
    let tree = support::a11y_tree(&mut visual);
    assert_row_time(&tree, "Row one", texts::THREAD_TIME_NOW);
    assert_row_time(&tree, "Row two", "1m");

    tick_clock(
        &mut visual,
        BASE_UNIX_SEC + AT_FIRST_MINUTE_OFFSET,
        AT_FIRST_MINUTE_STEP_SECS,
    );
    let tree = support::a11y_tree(&mut visual);
    assert_row_time(&tree, "Row one", "1m");
    assert_row_time(&tree, "Row two", "1m");
}

// Sidebar thread list. Rows have no menu button and keys open the menu. 09-A37-02.
#[gpui::test]
fn b73_a37_row_has_no_menu_button_and_keys_open_row_menu(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at_clock(cx, "row-menu-keys", BASE_UNIX_SEC);
    let ids = ["row-a", "row-b", "row-c"];
    let rows = vec![
        thread_row("row-a", "First row", BASE_UNIX_SEC - 10, BASE_UNIX_SEC - 10),
        thread_row(
            "row-b",
            "Second row",
            BASE_UNIX_SEC - 20,
            BASE_UNIX_SEC - 20,
        ),
        thread_row("row-c", "Third row", BASE_UNIX_SEC - 30, BASE_UNIX_SEC - 30),
    ];
    apply_catalog(&mut visual, window, rows);
    support::activate(&mut visual);
    assert_only_expected_sidebar_buttons(&mut visual, &ids);

    let target = row_bounds(&mut visual, "row-b");
    visual.simulate_mouse_move(target.center(), None::<MouseButton>, Modifiers::none());
    draw_settled(&mut visual);
    assert_only_expected_sidebar_buttons(&mut visual, &ids);

    with_main_view(&mut visual, window, |view, window, cx| {
        let handle = view.thread_row_focus_handle("row-b").expect("row handle");
        window.focus(&handle, cx);
    });
    draw_settled(&mut visual);
    let focused = with_main_view(&mut visual, window, |view, window, _| {
        view.thread_row_focus_handle("row-b")
            .is_some_and(|handle| handle.is_focused(window))
    });
    assert!(focused, "expected row-b to hold keyboard focus");
    assert_only_expected_sidebar_buttons(&mut visual, &ids);

    #[cfg(not(target_os = "macos"))]
    {
        assert_keyboard_menu_opens_and_closes(&mut visual, window, target, "contextmenu");
        assert_keyboard_menu_opens_and_closes(&mut visual, window, target, "shift-f10");
    }
}
