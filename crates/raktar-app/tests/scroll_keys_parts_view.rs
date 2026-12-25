//! GPUI window tests for keyboard scrolling in timeline, composer and sidebar.
//! Covers spec 08 B67, B70 and spec 11 B27 to B31, B75, A23.

mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Context, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, VisualTestContext,
};
use jiff::Timestamp;
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadData, ThreadRow};
use raktar_app::control_look::install_focus_origin;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::Route;
use raktar_app::scroll_keys_model::{SCROLL_HOLD_ACCEL_DELAY_MS, SCROLL_HOLD_RAMP_MS};
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::storage::FileStateStore;
use raktar_app::text_field::Position;
use raktar_app::theme::Theme;
use raktar_app::thread_list_view::thread_row_id;
use raktar_app::thread_rename_model::RenameTarget;
use raktar_app::timeline_history::{HistoryLoadPort, HistoryLoadRequest};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CatalogPhase, ConnectionState, ThreadPhase};
use serde_json::{Value, json};
use support::composer::{TempDir, with_main_view as with_main};

const ENVIRONMENT_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const PROJECT_TITLE: &str = "Harbor Notes";
const THREAD_ONE: &str = "t-00";
const SCROLL_TO_END_ID: &str = "timeline-scroll-to-end";
const TIMELINE_THUMB_ID: &str = "scroll-bar-timeline-thumb";
const TIMELINE_BAR_ID: &str = "scroll-bar-timeline";
const TOOL_ROW_ID: &str = "timeline-tool-row-c40";
const TOOL_HEADER_ID: &str = "timeline-tool-header-c40";
const APPROVAL_APPROVE_ID: &str = "timeline-approval-approve-req-1";
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;
const SIDEBAR_COUNT: usize = 40;
const COMPOSER_PREFIX_MESSAGES: usize = 15;
const COMPOSER_TWENTY_SCREEN_LINES: usize = 600;
const TIMELINE_BEFORE_TOOL_MESSAGES: usize = 36;
const TIMELINE_AFTER_TOOL_START: usize = 38;
const TIMELINE_AFTER_TOOL_END: usize = 40;
const APPROVAL_THREAD_MESSAGES: usize = 20;
const TOOL_ORDINAL: u64 = 37;
const SINGLE_MESSAGE_LINE: usize = 1;
const SHORT_MESSAGE_LINES: usize = 2;
const MEDIUM_MESSAGE_LINES: usize = 4;
const MAX_TAB_STEPS: usize = 60;
const PAGE_THUMB_SHARE_TOLERANCE: f32 = 10.0;
const SETTLE_LIMIT: usize = 8;
const PIXEL_TOLERANCE: f32 = 1.0;
const HOLD_FIRST_STEP_MS: u64 = 200;
const HOLD_REPEAT_STEP_MS: u64 = 300;
const HOLD_REPEAT_COUNT: usize = 4;
const THREAD_TIME_STEP_MS: i64 = 1_000;
const PROJECT_TIME_OFFSET_MS: i64 = -10_000;
const LAST_THREAD_MIN_INDEX: usize = 10;
const OLDER_PAGE_TOKEN: &str = "p1";
const HELLO_TEXT: &str = "hello";
const ZERO: Duration = Duration::ZERO;

#[derive(Clone, Default)]
struct RecordingPort {
    requests: Arc<Mutex<Vec<HistoryLoadRequest>>>,
}

impl RecordingPort {
    fn requests(&self) -> Vec<HistoryLoadRequest> {
        self.requests.lock().expect("requests lock").clone()
    }
}

impl HistoryLoadPort for RecordingPort {
    fn start_history_load(&mut self, request: HistoryLoadRequest) -> Result<(), String> {
        self.requests.lock().expect("requests lock").push(request);
        Ok(())
    }
}

struct RecordingAnswerPort {
    calls: Arc<Mutex<Vec<ApprovalAnswerCall>>>,
}

impl ApprovalAnswerPort for RecordingAnswerPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.calls.lock().expect("answer calls").push(call);
        Ok(())
    }
}

struct Fixture {
    _dir: TempDir,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    port: RecordingPort,
}

fn settle(visual: &mut VisualTestContext) {
    support::draw(visual);
    for _ in 0..SETTLE_LIMIT {
        visual.run_until_parked();
        let next = visual.update(|window, cx| window.simulate_next_frame(cx));
        if next == 0 {
            break;
        }
        support::draw(visual);
    }
    visual.run_until_parked();
}

fn ts(offset_ms: i64) -> Timestamp {
    let now = Timestamp::now().as_millisecond();
    Timestamp::from_millisecond(now + offset_ms).expect("timestamp")
}

fn thread_rows(count: usize) -> Vec<ThreadRow> {
    (0..count)
        .map(|i| ThreadRow {
            thread_id: format!("t-{i:02}"),
            project_id: PROJECT_ID.to_string(),
            title: format!("Thread {i:02}"),
            created_at: Some(ts(-(i as i64) * THREAD_TIME_STEP_MS)),
            updated_at: Some(ts(-(i as i64) * THREAD_TIME_STEP_MS)),
            ..ThreadRow::default()
        })
        .collect()
}

fn live_catalog(rows: Vec<ThreadRow>) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: PROJECT_TITLE.to_string(),
            workspace_root: String::new(),
            updated_at: Some(ts(PROJECT_TIME_OFFSET_MS)),
        }]
        .into(),
        threads: rows.into(),
    }
}

fn multiline_body(ordinal: usize, line_count: usize) -> String {
    (1..=line_count)
        .map(|line| format!("Message {ordinal} line {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn message_item(ordinal: usize, line_count: usize) -> Value {
    json!({
        "item_id": format!("m{ordinal}"),
        "thread_id": THREAD_ONE,
        "run_id": format!("r{ordinal}"),
        "ordinal": ordinal as u64,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "user",
            "maker": "user",
            "text": multiline_body(ordinal, line_count),
            "created_at": "2027-01-15T08:00:00Z"
        },
        "updated_at": "2027-01-15T08:00:00Z"
    })
}

fn tool_item() -> Value {
    json!({
        "item_id": "c40",
        "thread_id": THREAD_ONE,
        "run_id": "r-tool",
        "ordinal": TOOL_ORDINAL,
        "type": "command",
        "status": "completed",
        "body": {"title": "Run checks", "output": "ok"},
        "updated_at": "2027-01-15T08:00:00Z"
    })
}

fn thread_snapshot_with_pending(
    items: Vec<Value>,
    runs: Vec<Value>,
    pending_requests: Vec<Value>,
    has_older: bool,
) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": THREAD_ONE, "title": "Thread 00"},
        "runs": runs,
        "pending_requests": pending_requests,
        "items": items,
        "has_older_items": has_older,
        "older_page_token": has_older.then_some(OLDER_PAGE_TOKEN),
    });
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ONE.to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Thread 00".to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn thread_snapshot(items: Vec<Value>, runs: Vec<Value>) -> ThreadData {
    thread_snapshot_with_pending(items, runs, Vec::new(), true)
}

fn set_connected(view: &mut MainWindow, cx: &mut Context<MainWindow>) {
    let snapshot = ShellSnapshot {
        view: LocalConnectionView {
            state: ConnectionState::Connected,
            identity: Some(ENVIRONMENT_ID.to_string()),
            ..LocalConnectionView::initial()
        },
        server_ready: true,
        readiness_seen: true,
    };
    view.apply_shell_event(ShellEvent::Snapshot(snapshot), ZERO, cx);
}

fn open_fixture(cx: &mut TestAppContext, name: &str) -> Fixture {
    let dir = TempDir::new(name);
    let port = RecordingPort::default();
    let installed = port.clone();
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
        install_focus_origin(app);
        let store = Some(FileStateStore::new(dir.path()));
        let runtime = AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            store,
            Instant::now(),
        );
        app.set_global(runtime);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    with_main(&mut visual, window, |view, _, cx| {
        set_connected(view, cx);
        view.welcome_start_without_agent(cx);
        view.set_timeline_history_port(Box::new(installed), cx);
        view.apply_catalog_data(live_catalog(thread_rows(SIDEBAR_COUNT)), cx);
        view.poll_at(ZERO, cx);
    });
    settle(&mut visual);
    Fixture {
        _dir: dir,
        window,
        visual,
        port,
    }
}

fn open_thread(fix: &mut Fixture, data: ThreadData) {
    let route = Route::Thread {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: THREAD_ONE.to_string(),
    };
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.open_route(route, window, cx);
        view.apply_thread_data(Some(data), cx);
    });
    settle(&mut fix.visual);
}

fn timeline_tops(visual: &mut VisualTestContext) -> BTreeMap<String, f32> {
    let mut tops = BTreeMap::new();
    for i in 1..=TIMELINE_AFTER_TOOL_END {
        let key = format!("timeline-row-m{i}");
        if let Some(bounds) = support::bounds_of(visual, &key) {
            tops.insert(key, bounds.origin.y.as_f32());
        }
    }
    for key in [TOOL_ROW_ID, "timeline-row-a16"] {
        if let Some(bounds) = support::bounds_of(visual, key) {
            tops.insert(key.to_string(), bounds.origin.y.as_f32());
        }
    }
    tops
}

fn focused_element_id(visual: &mut VisualTestContext) -> Option<String> {
    let root: Value = serde_json::from_str(&support::a11y_tree(visual)).ok()?;
    let focus_key = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(focus_key)?
        .get("element_id")?
        .as_str()
        .map(|raw| support::normalize_element_id(raw).to_string())
}

fn focus_element_by_tab(visual: &mut VisualTestContext, target: &str) {
    for _ in 0..MAX_TAB_STEPS {
        if focused_element_id(visual).as_deref() == Some(target) {
            return;
        }
        press_and_settle(visual, "tab");
    }
    let current = focused_element_id(visual);
    panic!("tab did not reach {target}: focused={current:?}");
}

fn timeline_thumb_top(visual: &mut VisualTestContext) -> f32 {
    support::bounds_of(visual, TIMELINE_THUMB_ID)
        .expect("timeline thumb")
        .origin
        .y
        .as_f32()
}

fn sidebar_tops(visual: &mut VisualTestContext) -> BTreeMap<String, f32> {
    let mut tops = BTreeMap::new();
    for i in 0..SIDEBAR_COUNT {
        let key = thread_row_id(&format!("t-{i:02}"));
        if let Some(bounds) = support::bounds_of(visual, &key) {
            tops.insert(key, bounds.origin.y.as_f32());
        }
    }
    tops
}

fn common_delta(before: &BTreeMap<String, f32>, after: &BTreeMap<String, f32>) -> f32 {
    before
        .iter()
        .find_map(|(key, before_y)| after.get(key).map(|after_y| *after_y - *before_y))
        .unwrap_or_else(|| {
            panic!("no common visible rows: before={before:?}, after={after:?}");
        })
}

fn assert_tops_unchanged(
    before: &BTreeMap<String, f32>,
    after: &BTreeMap<String, f32>,
    label: &str,
) {
    let mut compared = 0usize;
    for (key, before_y) in before {
        if let Some(after_y) = after.get(key) {
            let diff = (*after_y - *before_y).abs();
            assert!(
                diff <= PIXEL_TOLERANCE,
                "{label} moved row {key}: before={before_y}, after={after_y}"
            );
            compared += 1;
        }
    }
    assert!(compared > 0, "{label}: no common visible rows to compare");
}

fn click_at(visual: &mut VisualTestContext, pos: Point<Pixels>, button: MouseButton) {
    let modifiers = Modifiers::none();
    visual.simulate_event(MouseDownEvent {
        button,
        position: pos,
        modifiers,
        click_count: 1,
        first_mouse: false,
    });
    visual.simulate_event(MouseUpEvent {
        button,
        position: pos,
        modifiers,
        click_count: 1,
    });
    settle(visual);
}

fn thread_index(id: Option<String>) -> usize {
    id.as_deref()
        .and_then(|value| value.strip_prefix("t-"))
        .and_then(|digits| digits.parse::<usize>().ok())
        .unwrap_or_else(|| panic!("invalid thread id: {id:?}"))
}

fn first_visible_thread(fix: &mut Fixture) -> Option<String> {
    with_main(&mut fix.visual, fix.window, |view, _, _| {
        view.thread_list_first_visible_thread()
    })
}

fn press_and_settle(visual: &mut VisualTestContext, key: &'static str) {
    support::press(visual, key);
    settle(visual);
}

fn held_row_step_pair(
    visual: &mut VisualTestContext,
    key: &'static str,
    snapshot: fn(&mut VisualTestContext) -> BTreeMap<String, f32>,
) -> (f32, f32) {
    assert!(
        HOLD_FIRST_STEP_MS + (HOLD_REPEAT_COUNT as u64) * HOLD_REPEAT_STEP_MS
            >= SCROLL_HOLD_ACCEL_DELAY_MS + SCROLL_HOLD_RAMP_MS
    );
    let before_first = snapshot(visual);
    support::key_down(visual, key, false);
    settle(visual);
    let first_delta = common_delta(&before_first, &snapshot(visual)).abs();

    visual
        .executor()
        .advance_clock(Duration::from_millis(HOLD_FIRST_STEP_MS));
    support::key_down(visual, key, true);
    settle(visual);

    let mut last_delta = first_delta;
    for _ in 0..HOLD_REPEAT_COUNT {
        let before = snapshot(visual);
        visual
            .executor()
            .advance_clock(Duration::from_millis(HOLD_REPEAT_STEP_MS));
        support::key_down(visual, key, true);
        settle(visual);
        last_delta = common_delta(&before, &snapshot(visual)).abs();
    }
    support::key_up(visual, key);
    settle(visual);
    (first_delta, last_delta)
}

fn held_thumb_step_pair(fix: &mut Fixture, key: &'static str) -> ((f32, f32), (f32, f32), f32) {
    assert!(
        HOLD_FIRST_STEP_MS + (HOLD_REPEAT_COUNT as u64) * HOLD_REPEAT_STEP_MS
            >= SCROLL_HOLD_ACCEL_DELAY_MS + SCROLL_HOLD_RAMP_MS
    );
    let rows_of = |fix: &mut Fixture| {
        with_main(&mut fix.visual, fix.window, |view, _, cx| {
            view.timeline_scroll_row_position(cx)
        })
    };
    let before_first = timeline_thumb_top(&mut fix.visual);
    let (before_first_rows, scrollable_rows) = rows_of(fix);
    support::key_down(&mut fix.visual, key, false);
    settle(&mut fix.visual);
    let first_thumb = (timeline_thumb_top(&mut fix.visual) - before_first).abs();
    let first_rows = (rows_of(fix).0 - before_first_rows).abs();

    fix.visual
        .executor()
        .advance_clock(Duration::from_millis(HOLD_FIRST_STEP_MS));
    support::key_down(&mut fix.visual, key, true);
    settle(&mut fix.visual);

    let mut last_thumb = first_thumb;
    let mut last_rows = first_rows;
    for _ in 0..HOLD_REPEAT_COUNT {
        let before = timeline_thumb_top(&mut fix.visual);
        let before_rows = rows_of(fix).0;
        fix.visual
            .executor()
            .advance_clock(Duration::from_millis(HOLD_REPEAT_STEP_MS));
        support::key_down(&mut fix.visual, key, true);
        settle(&mut fix.visual);
        last_thumb = (timeline_thumb_top(&mut fix.visual) - before).abs();
        last_rows = (rows_of(fix).0 - before_rows).abs();
    }
    support::key_up(&mut fix.visual, key);
    settle(&mut fix.visual);
    (
        (first_thumb, last_thumb),
        (first_rows, last_rows),
        scrollable_rows,
    )
}

fn assert_timeline_home_and_end(fix: &mut Fixture) {
    press_and_settle(&mut fix.visual, "home");
    assert_eq!(fix.port.requests().len(), 1);
    assert!(support::bounds_of(&mut fix.visual, "timeline-row-m1").is_some());

    press_and_settle(&mut fix.visual, "end");
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_none());
}

fn assert_composer_with_text_keys(fix: &mut Fixture) {
    fix.visual.simulate_input(HELLO_TEXT);
    settle(&mut fix.visual);
    press_and_settle(&mut fix.visual, "home");
    let cursor = with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.composer_view()
            .expect("composer")
            .read(cx)
            .field()
            .read(cx)
            .cursor()
    });
    assert_eq!(cursor, Position::new(0, 0));
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_none());

    press_and_settle(&mut fix.visual, "pageup");
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some());

    let before_shift = timeline_tops(&mut fix.visual);
    press_and_settle(&mut fix.visual, "shift-pageup");
    assert_tops_unchanged(
        &before_shift,
        &timeline_tops(&mut fix.visual),
        "shift-pageup",
    );
}

fn assert_sidebar_navigation_keys(fix: &mut Fixture) {
    press_and_settle(&mut fix.visual, "home");
    assert_eq!(first_visible_thread(fix).as_deref(), Some(THREAD_ONE));

    press_and_settle(&mut fix.visual, "pagedown");
    let after_page_down = first_visible_thread(fix);
    assert!(thread_index(after_page_down) > 0);

    press_and_settle(&mut fix.visual, "end");
    let at_end = first_visible_thread(fix);
    assert!(
        thread_index(at_end.clone()) >= LAST_THREAD_MIN_INDEX,
        "expected end scroll: at_end={at_end:?}"
    );

    let before_up = sidebar_tops(&mut fix.visual);
    press_and_settle(&mut fix.visual, "up");
    assert!(common_delta(&before_up, &sidebar_tops(&mut fix.visual)) > 0.0);

    press_and_settle(&mut fix.visual, "pageup");
    let after_page_up = first_visible_thread(fix);
    assert!(thread_index(after_page_up) < thread_index(at_end));

    press_and_settle(&mut fix.visual, "home");
    assert_eq!(first_visible_thread(fix).as_deref(), Some(THREAD_ONE));
}

fn assert_sidebar_blocked_during_rename_and_menu(fix: &mut Fixture) {
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.start_thread_rename(THREAD_ONE, RenameTarget::SidebarRow, window, cx);
    });
    settle(&mut fix.visual);
    let before_rename = sidebar_tops(&mut fix.visual);
    for key in ["up", "down", "pageup", "pagedown", "home", "end"] {
        press_and_settle(&mut fix.visual, key);
    }
    assert_tops_unchanged(
        &before_rename,
        &sidebar_tops(&mut fix.visual),
        "rename keys",
    );

    press_and_settle(&mut fix.visual, "escape");
    let row = support::bounds_of(&mut fix.visual, &thread_row_id(THREAD_ONE)).expect("row");
    click_at(&mut fix.visual, row.center(), MouseButton::Right);
    assert!(with_main(&mut fix.visual, fix.window, |v, _, _| {
        v.is_row_menu_open()
    }));
    let before_menu = sidebar_tops(&mut fix.visual);
    for key in ["up", "down", "pageup", "pagedown", "home", "end"] {
        press_and_settle(&mut fix.visual, key);
    }
    assert_tops_unchanged(
        &before_menu,
        &sidebar_tops(&mut fix.visual),
        "row menu keys",
    );
}

fn assert_timeline_page_keys_down_then_up(fix: &mut Fixture) {
    let before_down = timeline_thumb_top(&mut fix.visual);
    press_and_settle(&mut fix.visual, "pagedown");
    let after_down = timeline_thumb_top(&mut fix.visual);
    assert!(
        after_down > before_down,
        "expected pagedown thumb move: before={before_down}, after={after_down}"
    );
    press_and_settle(&mut fix.visual, "pageup");
    let after_up = timeline_thumb_top(&mut fix.visual);
    assert!(
        after_up < after_down,
        "expected pageup thumb move: before={after_down}, after={after_up}"
    );
}

#[gpui::test]
fn b67_b75_timeline_focus_keys_scroll_load_history_follow_and_accelerate_when_held(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fixture(cx, "timeline-scroll-keys");
    let mut items: Vec<Value> = (1..=TIMELINE_BEFORE_TOOL_MESSAGES)
        .map(|n| message_item(n, MEDIUM_MESSAGE_LINES))
        .collect();
    items.push(tool_item());
    items.extend(
        (TIMELINE_AFTER_TOOL_START..=TIMELINE_AFTER_TOOL_END)
            .map(|n| message_item(n, SINGLE_MESSAGE_LINE)),
    );
    let runs = vec![json!({"run_id": "r-tool", "ordinal": TOOL_ORDINAL, "status": "running"})];
    open_thread(&mut fix, thread_snapshot(items, runs));

    assert!(support::bounds_of(&mut fix.visual, TOOL_ROW_ID).is_some());
    focus_element_by_tab(&mut fix.visual, TOOL_HEADER_ID);
    assert!(!support::composer::composer_focused(
        &mut fix.visual,
        fix.window
    ));

    let before_up = timeline_tops(&mut fix.visual);
    press_and_settle(&mut fix.visual, "up");
    let up_delta = common_delta(&before_up, &timeline_tops(&mut fix.visual));
    assert!(up_delta > 0.0, "expected up scroll: delta={up_delta}");
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some());

    let (first_step, held_step) = held_row_step_pair(&mut fix.visual, "up", timeline_tops);
    assert!(
        held_step > first_step,
        "expected held up acceleration: first={first_step}, held={held_step}"
    );

    // Scrolling the focused tool row out of view returns focus to the composer (08 B73),
    // and with an empty composer Page Down, Page Up, Home and End keep scrolling (11 B75).
    press_and_settle(&mut fix.visual, "pageup");
    assert!(support::bounds_of(&mut fix.visual, TOOL_ROW_ID).is_none());
    assert!(
        support::composer::composer_focused(&mut fix.visual, fix.window),
        "expected composer focus after focused timeline row scrolled out (08 B73)"
    );
    assert_timeline_page_keys_down_then_up(&mut fix);
    assert_timeline_home_and_end(&mut fix);
}

fn measured_composer_scroll_items() -> Vec<Value> {
    let mut items: Vec<Value> = (1..=COMPOSER_PREFIX_MESSAGES)
        .map(|n| message_item(n, SHORT_MESSAGE_LINES))
        .collect();
    let long_body = (1..=COMPOSER_TWENTY_SCREEN_LINES)
        .map(|line| format!("Answer line {line} with enough words to stay tall.  "))
        .collect::<Vec<_>>()
        .join("\n");
    items.push(json!({
        "item_id": "a16", "thread_id": THREAD_ONE, "run_id": "r16",
        "ordinal": (COMPOSER_PREFIX_MESSAGES + 1) as u64, "type": "message", "status": "completed",
        "body": {"role": "assistant", "maker": "agent", "text": long_body, "created_at": "2027-01-15T08:00:00Z"},
        "updated_at": "2027-01-15T08:00:00Z"
    }));
    items
}

fn assert_measured_pageup_share_and_hold(fix: &mut Fixture) {
    press_and_settle(&mut fix.visual, "end");
    let bar = support::bounds_of(&mut fix.visual, TIMELINE_BAR_ID).expect("bar");
    let thumb = support::bounds_of(&mut fix.visual, TIMELINE_THUMB_ID).expect("thumb");
    let travel = (bar.size.height.as_f32() - thumb.size.height.as_f32()).max(1.0);
    let ((first_thumb, held_thumb), (first_rows, held_rows), scrollable_rows) =
        held_thumb_step_pair(fix, "pageup");
    let expected_share = first_rows / scrollable_rows.max(1.0) * travel;
    assert!(
        (first_thumb - expected_share).abs() <= PAGE_THUMB_SHARE_TOLERANCE,
        "first pageup thumb off row share: first_thumb={first_thumb}, share={expected_share}"
    );
    assert!(first_rows > 0.0, "expected pageup row scroll: {first_rows}");
    assert!(
        held_rows > first_rows,
        "expected held pageup row acceleration: first={first_rows}, held={held_rows}"
    );
    assert!(
        held_thumb > first_thumb,
        "expected held pageup thumb acceleration: first={first_thumb}, held={held_thumb}"
    );
    assert!(fix.port.requests().is_empty());
}

#[gpui::test]
fn b75_a23_composer_scroll_keys_page_home_end_held_and_modifiers_on_measured_row(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fixture(cx, "composer-scroll-keys");
    open_thread(
        &mut fix,
        thread_snapshot(measured_composer_scroll_items(), Vec::new()),
    );
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.composer_view()
            .expect("composer")
            .update(cx, |composer, cx| composer.focus(window, cx));
    });
    settle(&mut fix.visual);

    let start_thumb = timeline_thumb_top(&mut fix.visual);
    press_and_settle(&mut fix.visual, "pageup");
    press_and_settle(&mut fix.visual, "pageup");
    let up_thumb = timeline_thumb_top(&mut fix.visual);
    assert!(up_thumb < start_thumb);
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some());

    press_and_settle(&mut fix.visual, "pagedown");
    let down_thumb = timeline_thumb_top(&mut fix.visual);
    assert!(down_thumb > up_thumb);

    assert_measured_pageup_share_and_hold(&mut fix);
    assert_timeline_home_and_end(&mut fix);
    assert_composer_with_text_keys(&mut fix);
}

#[gpui::test]
fn b67_b73_timeline_arrow_then_approve_with_enter_returns_focus_to_composer(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fixture(cx, "timeline-arrow-approve-b73");
    let calls = Arc::new(Mutex::new(Vec::new()));
    let installed_calls = calls.clone();
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.set_timeline_answer_port(
            Box::new(RecordingAnswerPort {
                calls: installed_calls,
            }),
            cx,
        );
    });
    let mut items: Vec<Value> = (1..=APPROVAL_THREAD_MESSAGES)
        .map(|n| message_item(n, MEDIUM_MESSAGE_LINES))
        .collect();
    let pending = vec![json!({
        "request_id": "req-1",
        "kind": "command",
        "state": "pending",
        "answer_state": "live",
        "created_at": "2027-01-15T08:00:00Z"
    })];
    items.push(json!({
        "item_id": "request:req-1", "thread_id": THREAD_ONE, "run_id": "r21", "ordinal": 21_u64,
        "type": "approval_request", "status": "waiting",
        "body": {
            "request_id": "req-1", "kind": "command", "detail": "cargo test",
            "reason": "Verify tests", "paths_unknown": false, "started_at": "2027-01-15T08:00:00Z"
        },
        "updated_at": "2027-01-15T08:00:00Z"
    }));
    open_thread(
        &mut fix,
        thread_snapshot_with_pending(items, Vec::new(), pending, false),
    );

    focus_element_by_tab(&mut fix.visual, APPROVAL_APPROVE_ID);
    press_and_settle(&mut fix.visual, "up");
    assert!(support::bounds_of(&mut fix.visual, APPROVAL_APPROVE_ID).is_some());

    press_and_settle(&mut fix.visual, "enter");
    assert_eq!(calls.lock().expect("calls").len(), 1);
    assert!(
        support::composer::composer_focused(&mut fix.visual, fix.window),
        "expected composer focus after approving card following an arrow scroll (08 B73)"
    );
}

#[gpui::test]
fn b67_sidebar_focus_keys_scroll_accelerate_and_respect_rename_and_row_menu(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fixture(cx, "sidebar-scroll-keys");
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        let handle = view
            .thread_row_focus_handle(THREAD_ONE)
            .expect("row focus handle");
        window.focus(&handle, cx);
    });
    settle(&mut fix.visual);

    let (first_step, held_step) = held_row_step_pair(&mut fix.visual, "down", sidebar_tops);
    assert!(
        held_step > first_step,
        "expected held down acceleration: first={first_step}, held={held_step}"
    );

    assert_sidebar_navigation_keys(&mut fix);
    assert_sidebar_blocked_during_rename_and_menu(&mut fix);
}
