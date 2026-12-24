mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext,
    Window, point, px, size,
};
use jiff::Timestamp;
use raktar_app::catalog_data::{
    CatalogData, PendingRequestRow, PresentedRunRow, ProjectRow, ServerVisitTime, ThreadRow,
};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_time::{ClockStyle, LocalZone, PresentTime, format_server_time};
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::preferences::{ClockFormat, DevicePreferences};
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::sidebar_view::SIDEBAR_LIST_ID;
use raktar_app::storage::FileStateStore;
use raktar_app::texts;
use raktar_app::thread_list_view::thread_row_id;
use raktar_app::thread_status::{
    STATUS_CANCELLED, STATUS_COMPLETED, STATUS_FAILED, STATUS_INTERRUPTED, STATUS_PREPARING,
    STATUS_QUEUED, STATUS_RUNNING, STATUS_STARTING,
};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CatalogPhase, ConnectionState};
use serde_json::Value;

const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;
const SETTINGS_WINDOW_WIDTH: f32 = 1200.0;
const SETTINGS_WINDOW_HEIGHT: f32 = 900.0;
const POSITION_TOLERANCE: f32 = 1.0;

const ENV_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const PROJECT_TITLE: &str = "Harbor Notes";
const SETTINGS_CLOCK_12_ID: &str = "settings-clock-12";
const SETTINGS_CLOSE_ID: &str = "settings-close";
const ROLE_BUTTON: &str = "Button";

const MS_PER_SECOND: i64 = 1_000;
const MS_PER_MINUTE: i64 = 60_000;
const MS_PER_HOUR: i64 = 3_600_000;
const MS_PER_DAY: i64 = 86_400_000;

const OVERFLOW_COUNT: usize = 64;
const MAX_SCROLL_STEPS: usize = 40;
const SCROLL_STEP_Y: f32 = -128.0;

const SECONDS_WORK_OFFSET_MS: i64 = -5 * MS_PER_SECOND;
const MINUTES_WORK_OFFSET_MS: i64 = -(5 * MS_PER_MINUTE + 10 * MS_PER_SECOND);
const HOURS_WORK_OFFSET_MS: i64 = -(2 * MS_PER_HOUR + 10 * MS_PER_MINUTE + 10 * MS_PER_SECOND);

const REST_NOW_OFFSET_MS: i64 = -10 * MS_PER_SECOND;
const REST_FIVE_MINUTES_MS: i64 = -(5 * MS_PER_MINUTE + 10 * MS_PER_SECOND);
const REST_TWO_HOURS_MS: i64 = -(2 * MS_PER_HOUR + 10 * MS_PER_SECOND);
const REST_THREE_DAYS_MS: i64 = -(3 * MS_PER_DAY + 10 * MS_PER_SECOND);

const PRIOR_UPDATE_MS: i64 = -10 * MS_PER_MINUTE;
const RUN_FINISHED_TWO_MIN_MS: i64 = -(2 * MS_PER_MINUTE + 10 * MS_PER_SECOND);
const CREATED_OLD_MS: i64 = -20 * MS_PER_MINUTE;
const REVIVED_OLDER_MS: i64 = -18 * MS_PER_MINUTE;
const CREATED_MID_MS: i64 = -15 * MS_PER_MINUTE;
const CREATED_NEW_MS: i64 = -10 * MS_PER_MINUTE;
const CREATED_LATER_THAN_REVIVED_MS: i64 = -8 * MS_PER_MINUTE;
const REVIVED_NEWEST_MS: i64 = -5 * MS_PER_MINUTE;
const PROJECT_UPDATE_OFFSET_MS: i64 = -10 * MS_PER_SECOND;
const DEFAULT_ROW_UPDATE_MS: i64 = -2 * MS_PER_MINUTE;
const DEFAULT_RUN_REQUEST_MS: i64 = -5 * MS_PER_MINUTE;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-thread-list-steps-{name}-{}-{id}",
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
                .expect("main view");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn open_at(cx: &mut TestAppContext, name: &str) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path.clone());
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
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
    set_connected(&mut visual, window);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    draw(&mut visual);
    (dir, window, visual)
}

fn draw(visual: &mut VisualTestContext) {
    support::draw(visual);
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
    draw(visual);
}

fn apply_catalog(visual: &mut VisualTestContext, window: AnyWindowHandle, data: CatalogData) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(data, cx);
    });
    draw(visual);
}

fn open_route(visual: &mut VisualTestContext, window: AnyWindowHandle, route: Route) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(route, window, cx);
    });
    draw(visual);
}

fn ts(offset_ms: i64) -> Timestamp {
    ts_at(Timestamp::now().as_millisecond() + offset_ms)
}

fn ts_at(millis: i64) -> Timestamp {
    Timestamp::from_millisecond(millis).expect("timestamp")
}

fn project() -> ProjectRow {
    ProjectRow {
        project_id: PROJECT_ID.to_string(),
        title: PROJECT_TITLE.to_string(),
        workspace_root: String::new(),
        updated_at: Some(ts(PROJECT_UPDATE_OFFSET_MS)),
    }
}

fn row(id: &str, title: &str, created_offset_ms: i64) -> ThreadRow {
    ThreadRow {
        thread_id: id.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: title.to_string(),
        created_at: Some(ts(created_offset_ms)),
        updated_at: Some(ts(DEFAULT_ROW_UPDATE_MS)),
        ..Default::default()
    }
}

fn run(status: &str, started: Option<Timestamp>, completed: Option<Timestamp>) -> PresentedRunRow {
    PresentedRunRow {
        run_id: format!("run-{status}"),
        status: status.to_string(),
        requested_at: Some(ts(DEFAULT_RUN_REQUEST_MS)),
        started_at: started,
        completed_at: completed,
    }
}

fn catalog(threads: Vec<ThreadRow>) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![project()].into(),
        threads: threads.into(),
    }
}

fn scroll_sidebar(visual: &mut VisualTestContext, delta_y: f32) {
    let list_bounds = visual
        .debug_bounds(SIDEBAR_LIST_ID)
        .expect("sidebar list bounds");
    visual.simulate_event(gpui::ScrollEvent {
        position: list_bounds.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(delta_y))),
        ..Default::default()
    });
    draw(visual);
}

fn click_id(visual: &mut VisualTestContext, id: &'static str) {
    let bounds: Bounds<Pixels> = visual.debug_bounds(id).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    visual.run_until_parked();
    draw(visual);
}

fn click_row(visual: &mut VisualTestContext, id: &str) {
    let bounds = row_bounds(visual, id);
    visual.simulate_click(bounds.center(), Modifiers::none());
    visual.run_until_parked();
    draw(visual);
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
        diff <= POSITION_TOLERANCE,
        "row {id} moved vertically: before={before:.2}, after={after:.2}, diff={diff:.2}"
    );
}

fn matching_row_labels(tree: &str, title: &str) -> (Vec<String>, Vec<String>) {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree json");
    let nodes = root
        .get("nodes")
        .and_then(Value::as_object)
        .expect("a11y nodes object");
    let prefix = format!("{title}, ");
    let mut all_buttons = Vec::new();
    let mut matches = Vec::new();
    for node in nodes.values() {
        let Some(aria) = node.get("aria") else {
            continue;
        };
        if aria.get("role").and_then(Value::as_str) != Some(ROLE_BUTTON) {
            continue;
        }
        if let Some(label) = aria.get("label").and_then(Value::as_str) {
            all_buttons.push(label.to_string());
            if label == title || label.starts_with(&prefix) {
                matches.push(label.to_string());
            }
        }
    }
    (matches, all_buttons)
}

fn find_row_label(tree: &str, title: &str) -> String {
    let (mut matches, all_buttons) = matching_row_labels(tree, title);
    assert_eq!(
        matches.len(),
        1,
        "expected one button row for {title}, got {matches:?} in {all_buttons:?}"
    );
    matches.remove(0)
}

fn row_parts(tree: &str, title: &str) -> Vec<String> {
    find_row_label(tree, title)
        .split(", ")
        .map(str::to_string)
        .collect()
}

fn assert_row_parts(tree: &str, title: &str, rest: &[&str]) {
    let actual = row_parts(tree, title);
    let mut expected = Vec::with_capacity(rest.len() + 1);
    expected.push(title.to_string());
    expected.extend(rest.iter().map(|part| (*part).to_string()));
    assert_eq!(actual, expected, "row {title} parts mismatch");
}

fn assert_row_absent(tree: &str, title: &str) {
    let (matches, _) = matching_row_labels(tree, title);
    assert!(
        matches.is_empty(),
        "expected no row for {title}, found {matches:?}"
    );
}

fn scroll_to_row(visual: &mut VisualTestContext, id: &str) {
    let key = thread_row_id(id);
    for _ in 0..MAX_SCROLL_STEPS {
        scroll_sidebar(visual, SCROLL_STEP_Y);
        if support::bounds_of(visual, &key).is_some() {
            return;
        }
    }
    panic!("expected scroll to reach row {id}");
}

fn assert_row_inside_list(visual: &mut VisualTestContext, id: &str) {
    let list_bounds = visual
        .debug_bounds(SIDEBAR_LIST_ID)
        .expect("sidebar list bounds");
    let row = row_bounds(visual, id);
    let (list_top, list_bottom) = (
        list_bounds.origin.y.as_f32(),
        list_bounds.origin.y.as_f32() + list_bounds.size.height.as_f32(),
    );
    let (row_top, row_bottom) = (
        row.origin.y.as_f32(),
        row.origin.y.as_f32() + row.size.height.as_f32(),
    );
    assert!(
        row_top >= list_top - POSITION_TOLERANCE && row_bottom <= list_bottom + POSITION_TOLERANCE,
        "{id} bounds ({row_top:.2}..{row_bottom:.2}) outside list ({list_top:.2}..{list_bottom:.2})"
    );
}

fn assert_seconds_in_bracket(parts: &[String], before_ms: i64, start_ms: i64, after_ms: i64) {
    assert_eq!(parts.len(), 3, "starting parts: {parts:?}");
    assert_eq!(parts[1], texts::THREAD_ROW_LABEL_WORKING);
    let elapsed_text = &parts[2];
    let seconds: i64 = elapsed_text
        .strip_suffix('s')
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| panic!("expected seconds format, got {elapsed_text}"));
    let min_seconds = (before_ms - start_ms).max(0) / MS_PER_SECOND;
    let max_seconds = (after_ms - start_ms).max(0) / MS_PER_SECOND;
    assert!(
        (min_seconds..=max_seconds).contains(&seconds),
        "elapsed seconds {seconds} outside {min_seconds}..={max_seconds}"
    );
}

fn active_rows(starting_at: Timestamp) -> Vec<ThreadRow> {
    let mut preparing = row("prep", "Preparing row", CREATED_OLD_MS);
    preparing.presented_run = Some(run(STATUS_PREPARING, None, None));
    let mut queued = row("queue", "Queued row", CREATED_OLD_MS + MS_PER_SECOND);
    queued.presented_run = Some(run(STATUS_QUEUED, None, None));
    let mut starting = row("start", "Starting row", CREATED_OLD_MS + 2 * MS_PER_SECOND);
    starting.presented_run = Some(run(STATUS_STARTING, Some(starting_at), None));
    let mut minutes = row(
        "mins",
        "Running minutes",
        CREATED_OLD_MS + 3 * MS_PER_SECOND,
    );
    minutes.presented_run = Some(run(STATUS_RUNNING, Some(ts(MINUTES_WORK_OFFSET_MS)), None));
    let mut hours = row("hrs", "Running hours", CREATED_OLD_MS + 4 * MS_PER_SECOND);
    hours.presented_run = Some(run(STATUS_RUNNING, Some(ts(HOURS_WORK_OFFSET_MS)), None));
    vec![preparing, queued, starting, minutes, hours]
}

fn assert_focus_clears_unread(
    cx: &mut TestAppContext,
    name: &str,
    status: &str,
    unread_label: &str,
) {
    let (_dir, window, mut visual) = open_at(cx, name);
    let prior = ts(PRIOR_UPDATE_MS);
    let mut running = row("t1", "Focus thread", CREATED_OLD_MS);
    running.updated_at = Some(prior);
    running.presented_run = Some(run(STATUS_RUNNING, Some(prior), None));
    apply_catalog(&mut visual, window, catalog(vec![running.clone()]));
    support::activate(&mut visual);
    click_row(&mut visual, "t1");
    visual.deactivate_window();
    visual.run_until_parked();
    draw(&mut visual);
    assert!(
        !visual.update(|window, _| window.is_window_active()),
        "window should be inactive"
    );
    let finished_at = ts(RUN_FINISHED_TWO_MIN_MS);
    let mut finished = running;
    finished.updated_at = Some(finished_at);
    finished.presented_run = Some(run(status, Some(prior), Some(finished_at)));
    apply_catalog(&mut visual, window, catalog(vec![finished]));
    let tree_inactive = support::a11y_tree(&mut visual);
    assert!(
        !visual.update(|window, _| window.is_window_active()),
        "window should stay inactive"
    );
    assert_row_parts(
        &tree_inactive,
        "Focus thread",
        &[unread_label, texts::THREAD_ROW_OPEN_MARK],
    );
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    draw(&mut visual);
    let tree_active = support::a11y_tree(&mut visual);
    assert_row_parts(
        &tree_active,
        "Focus thread",
        &["2m", texts::THREAD_ROW_OPEN_MARK],
    );
}

// Sidebar thread list. Rows sort newest first by later of creation and revival time. 09 A2, B3, B36.
#[gpui::test]
fn b3_a2_rows_sort_newest_first_using_later_of_created_and_revived(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "sort-order");
    let mut revived = row("z-revived", "Revived oldest", CREATED_OLD_MS);
    revived.revived_at = Some(ts(REVIVED_NEWEST_MS));
    let mut created_later = row(
        "m-created-later",
        "Created later than revived",
        CREATED_LATER_THAN_REVIVED_MS,
    );
    created_later.revived_at = Some(ts(REVIVED_OLDER_MS));
    let newer = row("a-plain", "Newer unrevived", CREATED_NEW_MS);
    let tied_time = ts(CREATED_MID_MS);
    let mut tie_first = row("b-tie", "Tie first", CREATED_MID_MS);
    tie_first.created_at = Some(tied_time);
    let mut tie_second = row("c-tie", "Tie second", CREATED_MID_MS);
    tie_second.created_at = Some(tied_time);
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![tie_second, newer, created_later, revived, tie_first]),
    );
    let y_revived = row_y(&mut visual, "z-revived");
    let y_created_later = row_y(&mut visual, "m-created-later");
    let y_plain = row_y(&mut visual, "a-plain");
    let y_tie_first = row_y(&mut visual, "b-tie");
    let y_tie_second = row_y(&mut visual, "c-tie");
    assert_y_above("z-revived", y_revived, "m-created-later", y_created_later);
    assert_y_above("m-created-later", y_created_later, "a-plain", y_plain);
    assert_y_above("a-plain", y_plain, "b-tie", y_tie_first);
    assert_y_above("b-tie", y_tie_first, "c-tie", y_tie_second);
}

// Sidebar thread list. Overflow list keeps top order and scrolls to oldest row. 09 A2, B3.
#[gpui::test]
fn b3_a2_overflow_list_keeps_top_order_and_scrolls_to_oldest(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "overflow-order");
    let rows: Vec<ThreadRow> = (0..OVERFLOW_COUNT)
        .map(|index| {
            row(
                &format!("t{index:02}"),
                &format!("Thread {index:02}"),
                CREATED_OLD_MS + index as i64 * MS_PER_SECOND,
            )
        })
        .collect();
    apply_catalog(&mut visual, window, catalog(rows));
    assert_y_above(
        "t63",
        row_y(&mut visual, "t63"),
        "t62",
        row_y(&mut visual, "t62"),
    );
    assert_y_above(
        "t62",
        row_y(&mut visual, "t62"),
        "t61",
        row_y(&mut visual, "t61"),
    );
    assert!(
        support::bounds_of(&mut visual, &thread_row_id("t00")).is_none(),
        "expected oldest row outside viewport before scroll"
    );
    scroll_to_row(&mut visual, "t00");
    assert_y_above(
        "t01",
        row_y(&mut visual, "t01"),
        "t00",
        row_y(&mut visual, "t00"),
    );
    assert_row_inside_list(&mut visual, "t00");
}

// Sidebar thread list. Active statuses show Setting up, Working and elapsed time. 09 A4, A5, B5 to B7.
#[gpui::test]
fn b5_b6_b7_a4_a5_active_rows_show_labels_and_elapsed_time(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "active-labels");
    let before_ms = Timestamp::now().as_millisecond();
    let start_ms = before_ms + SECONDS_WORK_OFFSET_MS;
    apply_catalog(&mut visual, window, catalog(active_rows(ts_at(start_ms))));
    let tree = support::a11y_tree(&mut visual);
    let after_ms = Timestamp::now().as_millisecond();
    assert_row_parts(
        &tree,
        "Preparing row",
        &[texts::THREAD_ROW_LABEL_SETTING_UP],
    );
    assert_row_parts(&tree, "Queued row", &[texts::THREAD_ROW_LABEL_WORKING]);
    let starting_parts = row_parts(&tree, "Starting row");
    assert_seconds_in_bracket(&starting_parts, before_ms, start_ms, after_ms);
    assert_row_parts(
        &tree,
        "Running minutes",
        &[texts::THREAD_ROW_LABEL_WORKING, "5m"],
    );
    assert_row_parts(
        &tree,
        "Running hours",
        &[texts::THREAD_ROW_LABEL_WORKING, "2h 10m"],
    );
}

// Sidebar thread list. Remote title update changes title and keeps row y position. 09 A3, B4, B14.
#[gpui::test]
fn b4_b14_a3_remote_title_update_keeps_row_y_position_and_activity_time(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "title-update");
    let top = row("t-top", "Top row", CREATED_NEW_MS);
    let mut mid = row("t-mid", "Original middle", CREATED_MID_MS);
    mid.last_person_message_at = Some(ts(REST_FIVE_MINUTES_MS));
    mid.updated_at = Some(ts(PRIOR_UPDATE_MS));
    let low = row("t-low", "Low row", CREATED_OLD_MS);
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![top.clone(), mid.clone(), low.clone()]),
    );
    let (y_top_before, y_mid_before, y_low_before) = (
        row_y(&mut visual, "t-top"),
        row_y(&mut visual, "t-mid"),
        row_y(&mut visual, "t-low"),
    );
    assert_y_above("t-top", y_top_before, "t-mid", y_mid_before);
    assert_y_above("t-mid", y_mid_before, "t-low", y_low_before);
    let mut renamed = mid;
    renamed.title = "Renamed middle".to_string();
    renamed.updated_at = Some(ts(0));
    apply_catalog(&mut visual, window, catalog(vec![top, renamed, low]));
    let tree = support::a11y_tree(&mut visual);
    assert_row_absent(&tree, "Original middle");
    assert_row_parts(&tree, "Renamed middle", &["5m"]);
    let (y_top_after, y_mid_after, y_low_after) = (
        row_y(&mut visual, "t-top"),
        row_y(&mut visual, "t-mid"),
        row_y(&mut visual, "t-low"),
    );
    assert_y_near("t-top", y_top_before, y_top_after);
    assert_y_near("t-mid", y_mid_before, y_mid_after);
    assert_y_near("t-low", y_low_before, y_low_after);
    assert_y_above("t-top", y_top_after, "t-mid", y_mid_after);
    assert_y_above("t-mid", y_mid_after, "t-low", y_low_after);
}

// Sidebar thread list. Pending request replaces Working and elapsed time then restores both. 09 A6, B8.
#[gpui::test]
fn b8_a6_pending_request_replaces_working_and_elapsed_time_then_restores(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "pending-toggle");
    let mut running = row("t1", "Pending run", CREATED_OLD_MS);
    running.presented_run = Some(run(STATUS_RUNNING, Some(ts(MINUTES_WORK_OFFSET_MS)), None));
    apply_catalog(&mut visual, window, catalog(vec![running.clone()]));
    let tree_before = support::a11y_tree(&mut visual);
    assert_row_parts(
        &tree_before,
        "Pending run",
        &[texts::THREAD_ROW_LABEL_WORKING, "5m"],
    );
    let mut waiting = running.clone();
    waiting.pending_request = Some(PendingRequestRow {
        request_id: "req-1".to_string(),
        kind: "command".to_string(),
        created_at: Some(ts(REST_NOW_OFFSET_MS)),
    });
    apply_catalog(&mut visual, window, catalog(vec![waiting]));
    let tree_pending = support::a11y_tree(&mut visual);
    assert_row_parts(
        &tree_pending,
        "Pending run",
        &[texts::THREAD_ROW_PENDING_REQUEST],
    );
    apply_catalog(&mut visual, window, catalog(vec![running]));
    let tree_after = support::a11y_tree(&mut visual);
    assert_row_parts(
        &tree_after,
        "Pending run",
        &[texts::THREAD_ROW_LABEL_WORKING, "5m"],
    );
}

// Sidebar thread list. Unread Done and Failed clear after opening each thread. 09 A7, B9. 13 B35, B39, B53.
#[gpui::test]
fn b9_a7_unread_done_and_failed_clear_after_visit(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "unread-visit");
    let (prior, finished_at) = (ts(PRIOR_UPDATE_MS), ts(RUN_FINISHED_TWO_MIN_MS));
    let mut done = row("t-done", "Done row", CREATED_NEW_MS);
    done.updated_at = Some(prior);
    let mut failed = row("t-failed", "Failed row", CREATED_OLD_MS);
    failed.updated_at = Some(finished_at);
    failed.presented_run = Some(run(STATUS_FAILED, Some(prior), Some(finished_at)));
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![done.clone(), failed.clone()]),
    );
    support::activate(&mut visual);
    click_row(&mut visual, "t-done");
    open_route(&mut visual, window, Route::Unknown);
    done.updated_at = Some(finished_at);
    done.presented_run = Some(run(STATUS_COMPLETED, Some(prior), Some(finished_at)));
    apply_catalog(&mut visual, window, catalog(vec![done, failed]));
    let tree = support::a11y_tree(&mut visual);
    assert_row_parts(&tree, "Done row", &[texts::THREAD_ROW_LABEL_DONE]);
    assert_row_parts(&tree, "Failed row", &[texts::THREAD_ROW_LABEL_FAILED]);
    click_row(&mut visual, "t-done");
    let tree = support::a11y_tree(&mut visual);
    assert_row_parts(&tree, "Done row", &["2m", texts::THREAD_ROW_OPEN_MARK]);
    assert_row_parts(&tree, "Failed row", &[texts::THREAD_ROW_LABEL_FAILED]);
    click_row(&mut visual, "t-failed");
    let tree = support::a11y_tree(&mut visual);
    assert_row_parts(&tree, "Done row", &["2m"]);
    assert_row_parts(&tree, "Failed row", &["2m", texts::THREAD_ROW_OPEN_MARK]);
}

// Sidebar thread list. Window focus clears unread Done on an open thread. 09 A7, B9. 13 A19, B35, B39, B53.
#[gpui::test]
fn a19_b53_window_focus_clears_unread_completed(cx: &mut TestAppContext) {
    assert_focus_clears_unread(
        cx,
        "focus-completed",
        STATUS_COMPLETED,
        texts::THREAD_ROW_LABEL_DONE,
    );
}

// Sidebar thread list. Window focus clears unread Failed on an open thread. 09 A7, B9. 13 A19, B35, B39, B53.
#[gpui::test]
fn a19_b53_window_focus_clears_unread_failed(cx: &mut TestAppContext) {
    assert_focus_clears_unread(
        cx,
        "focus-failed",
        STATUS_FAILED,
        texts::THREAD_ROW_LABEL_FAILED,
    );
}

// Sidebar thread list. Resting rows show no status label and show activity time. 09 A8, B10 to B12.
#[gpui::test]
fn b10_b11_b12_a8_rest_rows_show_no_status_label_and_show_activity_time(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "rest-rows");
    let started = ts(PRIOR_UPDATE_MS);
    let finished = ts(RUN_FINISHED_TWO_MIN_MS);
    let mut idle = row("r-idle", "Idle row", CREATED_OLD_MS);
    idle.last_person_message_at = Some(finished);
    let mut done_read = row("r-done", "Done read", CREATED_OLD_MS + MS_PER_SECOND);
    done_read.presented_run = Some(run(STATUS_COMPLETED, Some(started), Some(finished)));
    done_read.last_visited_at = ServerVisitTime::Value(Some(finished));
    let mut failed_read = row(
        "r-failed",
        "Failed read",
        CREATED_OLD_MS + 2 * MS_PER_SECOND,
    );
    failed_read.presented_run = Some(run(STATUS_FAILED, Some(started), Some(finished)));
    failed_read.last_visited_at = ServerVisitTime::Value(Some(finished));
    let mut interrupted = row(
        "r-int",
        "Interrupted row",
        CREATED_OLD_MS + 3 * MS_PER_SECOND,
    );
    interrupted.presented_run = Some(run(STATUS_INTERRUPTED, Some(started), Some(finished)));
    let mut cancelled = row("r-can", "Cancelled row", CREATED_OLD_MS + 4 * MS_PER_SECOND);
    cancelled.presented_run = Some(run(STATUS_CANCELLED, Some(started), Some(finished)));
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![idle, done_read, failed_read, interrupted, cancelled]),
    );
    let tree = support::a11y_tree(&mut visual);
    for title in [
        "Idle row",
        "Done read",
        "Failed read",
        "Interrupted row",
        "Cancelled row",
    ] {
        assert_row_parts(&tree, title, &["2m"]);
    }
}

// Sidebar thread list. Relative activity time covers now, minutes, hours and days. 09 A8, B10 to B12.
// Live minute tick in the window needs a clock hook in thread_list_view.rs.
#[gpui::test]
fn b10_b12_a8_activity_time_shows_now_minutes_hours_and_days(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_at(cx, "time-forms");
    let mut r_now = row("t-now", "Time now", CREATED_NEW_MS);
    r_now.last_person_message_at = Some(ts(REST_NOW_OFFSET_MS));
    let mut r_min = row("t-min", "Time minutes", CREATED_MID_MS);
    r_min.last_person_message_at = Some(ts(REST_FIVE_MINUTES_MS));
    let mut r_hr = row("t-hr", "Time hours", CREATED_OLD_MS);
    r_hr.last_person_message_at = Some(ts(REST_TWO_HOURS_MS));
    let mut r_day = row("t-day", "Time days", CREATED_OLD_MS - MS_PER_SECOND);
    r_day.last_person_message_at = Some(ts(REST_THREE_DAYS_MS));
    apply_catalog(
        &mut visual,
        window,
        catalog(vec![r_now, r_min, r_hr, r_day]),
    );
    let tree = support::a11y_tree(&mut visual);
    assert_row_parts(&tree, "Time now", &[texts::THREAD_TIME_NOW]);
    assert_row_parts(&tree, "Time minutes", &["5m"]);
    assert_row_parts(&tree, "Time hours", &["2h"]);
    assert_row_parts(&tree, "Time days", &["3d"]);
}

// Sidebar thread list. Clock format setting keeps sidebar time relative. 15 A69, B220.
#[gpui::test]
fn b220_a69_settings_clock_format_keeps_sidebar_time_relative(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(
            DevicePreferences::defaults().with_clock_format(ClockFormat::TwentyFourHour),
        );
    });
    let (_dir, window, mut visual) = open_at(cx, "clock-format");
    let activity = ts(REST_FIVE_MINUTES_MS);
    let activity_text = activity.to_string();
    let now = PresentTime::now().unwrap_or(PresentTime::from_unix_seconds(0));
    let zone = LocalZone::system();
    let expected24 =
        format_server_time(&activity_text, &zone, now, ClockStyle::TwentyFourHour).expect("24h");
    let expected12 =
        format_server_time(&activity_text, &zone, now, ClockStyle::TwelveHour).expect("12h");
    let mut item = row("t1", "Clock row", CREATED_OLD_MS);
    item.last_person_message_at = Some(activity);
    apply_catalog(&mut visual, window, catalog(vec![item]));
    let tree_before = support::a11y_tree(&mut visual);
    assert_row_parts(&tree_before, "Clock row", &["5m"]);
    let label_before = find_row_label(&tree_before, "Clock row");
    assert!(!label_before.contains(&expected24.time) && !label_before.contains(&expected12.time));
    visual.simulate_resize(size(px(SETTINGS_WINDOW_WIDTH), px(SETTINGS_WINDOW_HEIGHT)));
    draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(None, window, cx);
    });
    draw(&mut visual);
    click_id(&mut visual, SETTINGS_CLOCK_12_ID);
    assert_eq!(
        visual.update(|_window, cx| cx.global::<DevicePreferences>().clock_format),
        ClockFormat::TwelveHour
    );
    click_id(&mut visual, SETTINGS_CLOSE_ID);
    let tree_after = support::a11y_tree(&mut visual);
    assert_row_parts(&tree_after, "Clock row", &["5m"]);
    let label_after = find_row_label(&tree_after, "Clock row");
    assert!(!label_after.contains(&expected24.time) && !label_after.contains(&expected12.time));
}
