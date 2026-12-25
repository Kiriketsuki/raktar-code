//! GPUI window tests for timeline Home loading all older pages. Spec 11 A23, B27, B31, B35.

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Context, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
};
use jiff::Timestamp;
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadData, ThreadRow};
use raktar_app::control_look::install_focus_origin;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::storage::FileStateStore;
use raktar_app::text_field::Position;
use raktar_app::theme::Theme;
use raktar_app::timeline_history::{
    HistoryLoadPort, HistoryLoadRequest, HistoryPageOutcome, HistoryPhase,
};
use raktar_app::timeline_history_texts::{HISTORY_LOADING_ID, HISTORY_RETRY_CONTROL_ID};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CatalogPhase, ConnectionState, ThreadPhase};
use serde_json::{Value, json};
use support::composer::{TempDir, with_main_view as with_main};

const ENVIRONMENT_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const THREAD_ONE: &str = "t-00";
const THREAD_TWO: &str = "t-01";
const SCROLL_TO_END_ID: &str = "timeline-scroll-to-end";
const TIMELINE_LIST_ID: &str = "timeline-list";
const TOOL_HEADER_ID: &str = "timeline-tool-header-c41";
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;
const SETTLE_LIMIT: usize = 8;
const MAX_TAB_STEPS: usize = 60;
const LINES_PER_MESSAGE: usize = 4;
const TOP_MARGIN_LIMIT: f32 = 40.0;
const PIXEL_TOLERANCE: f32 = 1.0;
const WHEEL_DOWN_DELTA: f32 = -120.0;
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

fn live_catalog() -> CatalogData {
    let rows = vec![
        ThreadRow {
            thread_id: THREAD_ONE.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Thread 00".to_string(),
            created_at: Some(ts(-1_000)),
            updated_at: Some(ts(-1_000)),
            ..ThreadRow::default()
        },
        ThreadRow {
            thread_id: THREAD_TWO.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Thread 01".to_string(),
            created_at: Some(ts(-2_000)),
            updated_at: Some(ts(-2_000)),
            ..ThreadRow::default()
        },
    ];
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor Notes".to_string(),
            workspace_root: String::new(),
            updated_at: Some(ts(-5_000)),
        }]
        .into(),
        threads: rows.into(),
    }
}

fn message_item(thread_id: &str, ordinal: usize) -> Value {
    let body = (1..=LINES_PER_MESSAGE)
        .map(|line| format!("Message {ordinal} line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    json!({
        "item_id": format!("m{ordinal}"),
        "thread_id": thread_id,
        "run_id": format!("r{ordinal}"),
        "ordinal": ordinal as u64,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "user",
            "maker": "user",
            "text": body,
            "created_at": "2027-01-15T08:00:00Z"
        },
        "updated_at": "2027-01-15T08:00:00Z"
    })
}

fn assistant_item(thread_id: &str, id: &str, ordinal: u64, text: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": thread_id,
        "run_id": "r41",
        "ordinal": ordinal,
        "type": "message",
        "status": "running",
        "body": {
            "role": "assistant",
            "maker": "agent",
            "text": text,
            "created_at": "2027-01-15T08:00:00Z"
        },
        "updated_at": "2027-01-15T08:00:00Z"
    })
}

fn tool_item(thread_id: &str) -> Value {
    json!({
        "item_id": "c41",
        "thread_id": thread_id,
        "run_id": "r41",
        "ordinal": 41_u64,
        "type": "command",
        "status": "completed",
        "body": {"title": "Run checks", "output": "ok"},
        "updated_at": "2027-01-15T08:00:00Z"
    })
}

fn page_items(range: std::ops::RangeInclusive<usize>) -> Vec<Value> {
    range.map(|n| message_item(THREAD_ONE, n)).collect()
}

fn thread_snapshot(
    thread_id: &str,
    revision: u64,
    items: Vec<Value>,
    runs: Vec<Value>,
    older_token: Option<&str>,
) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": thread_id, "title": thread_id},
        "runs": runs,
        "pending_requests": [],
        "items": items,
        "has_older_items": older_token.is_some(),
        "older_page_token": older_token,
    });
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: thread_id.to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some(thread_id.to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn set_connection(view: &mut MainWindow, state: ConnectionState, cx: &mut Context<MainWindow>) {
    let snapshot = ShellSnapshot {
        view: LocalConnectionView {
            state,
            identity: Some(ENVIRONMENT_ID.to_string()),
            ..LocalConnectionView::initial()
        },
        server_ready: state == ConnectionState::Connected,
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
        set_connection(view, ConnectionState::Connected, cx);
        view.welcome_start_without_agent(cx);
        view.set_timeline_history_port(Box::new(installed), cx);
        view.apply_catalog_data(live_catalog(), cx);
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

fn open_thread(fix: &mut Fixture, thread_id: &str, data: ThreadData) {
    let route = Route::Thread {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: thread_id.to_string(),
    };
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.open_route(route, window, cx);
        view.apply_thread_data(Some(data), cx);
    });
    settle(&mut fix.visual);
}

fn focus_composer(fix: &mut Fixture) {
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.composer_view()
            .expect("composer")
            .update(cx, |composer, cx| composer.focus(window, cx));
    });
    settle(&mut fix.visual);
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
        support::press(visual, "tab");
        settle(visual);
    }
    let current = focused_element_id(visual);
    panic!("tab did not reach {target}: focused={current:?}");
}

fn press_and_settle(visual: &mut VisualTestContext, key: &'static str) {
    support::press(visual, key);
    settle(visual);
}

fn click_left(visual: &mut VisualTestContext, pos: Point<Pixels>) {
    let modifiers = Modifiers::none();
    visual.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: pos,
        modifiers,
        click_count: 1,
        first_mouse: false,
    });
    visual.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: pos,
        modifiers,
        click_count: 1,
    });
    settle(visual);
}

fn deliver_page(
    fix: &mut Fixture,
    request: &HistoryLoadRequest,
    range: std::ops::RangeInclusive<usize>,
    next_cursor: Option<&str>,
) -> bool {
    let outcome = Ok(HistoryPageOutcome {
        items: page_items(range),
        next_cursor: next_cursor.map(str::to_string),
        has_older_items: next_cursor.is_some(),
    });
    let applied = with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.finish_timeline_history_load(
            request.request_id,
            &request.thread_id,
            &request.token,
            outcome,
            cx,
        )
    });
    settle(&mut fix.visual);
    applied
}

fn fail_page(fix: &mut Fixture, request: &HistoryLoadRequest, reason: &str) {
    let applied = with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.finish_timeline_history_load(
            request.request_id,
            &request.thread_id,
            &request.token,
            Err(reason.to_string()),
            cx,
        )
    });
    assert!(applied);
    settle(&mut fix.visual);
}

fn going_to_start(fix: &mut Fixture) -> bool {
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.timeline_is_going_to_start(cx)
    })
}

fn assert_first_message_at_top(visual: &mut VisualTestContext) {
    let list = support::bounds_of(visual, TIMELINE_LIST_ID).expect("timeline list");
    let first = support::bounds_of(visual, "timeline-row-m1").expect("first message");
    assert!(
        first.origin.y.as_f32() <= list.origin.y.as_f32() + TOP_MARGIN_LIMIT,
        "expected m1 near top: list_top={}, m1_top={}",
        list.origin.y.as_f32(),
        first.origin.y.as_f32()
    );
}

fn deliver_three_pages_and_verify(fix: &mut Fixture, base_requests: usize) {
    let r1 = fix.port.requests()[base_requests].clone();
    assert_eq!(r1.token, "p1");
    assert!(deliver_page(fix, &r1, 21..=30, Some("p2")));
    assert_eq!(fix.port.requests().len(), base_requests + 2);
    assert!(going_to_start(fix));
    assert!(support::bounds_of(&mut fix.visual, HISTORY_LOADING_ID).is_some());

    let r2 = fix.port.requests()[base_requests + 1].clone();
    assert_eq!(r2.token, "p2");
    assert!(deliver_page(fix, &r2, 11..=20, Some("p3")));
    assert_eq!(fix.port.requests().len(), base_requests + 3);
    assert!(going_to_start(fix));

    let r3 = fix.port.requests()[base_requests + 2].clone();
    assert_eq!(r3.token, "p3");
    assert!(deliver_page(fix, &r3, 1..=10, None));
    assert_eq!(fix.port.requests().len(), base_requests + 3);
    assert!(!going_to_start(fix));
    assert!(support::bounds_of(&mut fix.visual, HISTORY_LOADING_ID).is_none());
    assert_first_message_at_top(&mut fix.visual);
}

#[gpui::test]
fn a23_home_from_timeline_loads_three_pages_keeps_loading_and_shows_first_message(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fixture(cx, "home-timeline-pages");
    let mut items = page_items(31..=40);
    items.push(tool_item(THREAD_ONE));
    let runs = vec![json!({"run_id": "r41", "ordinal": 41_u64, "status": "running"})];
    open_thread(
        &mut fix,
        THREAD_ONE,
        thread_snapshot(THREAD_ONE, 1, items.clone(), runs.clone(), Some("p1")),
    );

    focus_element_by_tab(&mut fix.visual, TOOL_HEADER_ID);
    press_and_settle(&mut fix.visual, "home");
    assert_eq!(fix.port.requests().len(), 1);
    assert!(going_to_start(&mut fix));
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some());
    let loading_before =
        support::bounds_of(&mut fix.visual, HISTORY_LOADING_ID).expect("loading header");

    // Streaming agent output during Home load must not move the view or start a second request.
    items.push(assistant_item(
        THREAD_ONE,
        "a42",
        42,
        "line 1\nline 2\nline 3\nline 4\nline 5",
    ));
    let updated = thread_snapshot(THREAD_ONE, 2, items, runs, Some("p1"));
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.apply_thread_data(Some(updated), cx);
    });
    settle(&mut fix.visual);
    let loading_after =
        support::bounds_of(&mut fix.visual, HISTORY_LOADING_ID).expect("loading header after");
    assert!(
        (loading_after.origin.y.as_f32() - loading_before.origin.y.as_f32()).abs()
            <= PIXEL_TOLERANCE
    );
    assert_eq!(fix.port.requests().len(), 1);

    deliver_three_pages_and_verify(&mut fix, 0);
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some());
}

#[gpui::test]
fn a23_home_from_empty_composer_loads_three_pages_and_with_text_moves_only_cursor(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fixture(cx, "home-composer-pages");
    let data = thread_snapshot(THREAD_ONE, 1, page_items(31..=40), Vec::new(), Some("p1"));
    open_thread(&mut fix, THREAD_ONE, data);
    focus_composer(&mut fix);

    press_and_settle(&mut fix.visual, "home");
    assert_eq!(fix.port.requests().len(), 1);
    assert!(going_to_start(&mut fix));
    assert!(support::bounds_of(&mut fix.visual, HISTORY_LOADING_ID).is_some());
    deliver_three_pages_and_verify(&mut fix, 0);

    press_and_settle(&mut fix.visual, "end");
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_none());

    fix.visual.simulate_input("hello");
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
    assert!(support::bounds_of(&mut fix.visual, "timeline-row-m1").is_none());
    assert_eq!(fix.port.requests().len(), 3);
}

#[gpui::test]
fn a23_home_cancels_on_end_and_on_wheel_in_the_middle(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "home-cancel-end-wheel");
    let data = thread_snapshot(THREAD_ONE, 1, page_items(31..=40), Vec::new(), Some("p1"));
    open_thread(&mut fix, THREAD_ONE, data);
    focus_composer(&mut fix);

    press_and_settle(&mut fix.visual, "home");
    assert_eq!(fix.port.requests().len(), 1);
    assert!(going_to_start(&mut fix));

    press_and_settle(&mut fix.visual, "end");
    assert!(!going_to_start(&mut fix));
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_none());

    let r1 = fix.port.requests()[0].clone();
    assert!(deliver_page(&mut fix, &r1, 21..=30, Some("p2")));
    assert_eq!(fix.port.requests().len(), 1);
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_none());

    press_and_settle(&mut fix.visual, "home");
    assert_eq!(fix.port.requests().len(), 2);
    assert!(going_to_start(&mut fix));

    let list = support::bounds_of(&mut fix.visual, TIMELINE_LIST_ID).expect("timeline list");
    fix.visual
        .simulate_mouse_move(list.center(), None, Modifiers::none());
    fix.visual.simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(WHEEL_DOWN_DELTA))),
        ..Default::default()
    });
    settle(&mut fix.visual);
    assert!(!going_to_start(&mut fix));

    let r2 = fix.port.requests()[1].clone();
    assert!(deliver_page(&mut fix, &r2, 11..=20, Some("p3")));
    assert_eq!(fix.port.requests().len(), 2);
}

#[gpui::test]
fn a23_home_stops_on_failed_second_page_and_retry_loads_one_page(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "home-failed-retry");
    let data = thread_snapshot(THREAD_ONE, 1, page_items(31..=40), Vec::new(), Some("p1"));
    open_thread(&mut fix, THREAD_ONE, data);
    focus_composer(&mut fix);

    press_and_settle(&mut fix.visual, "home");
    let r1 = fix.port.requests()[0].clone();
    assert!(deliver_page(&mut fix, &r1, 21..=30, Some("p2")));
    assert_eq!(fix.port.requests().len(), 2);

    let r2 = fix.port.requests()[1].clone();
    fail_page(&mut fix, &r2, "server timed out");
    assert!(!going_to_start(&mut fix));
    assert_eq!(fix.port.requests().len(), 2);
    assert!(support::bounds_of(&mut fix.visual, HISTORY_LOADING_ID).is_none());
    let retry = support::bounds_of(&mut fix.visual, HISTORY_RETRY_CONTROL_ID).expect("retry");
    let phase = with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.timeline_history_phase(cx)
    });
    assert!(matches!(phase, HistoryPhase::Failed { ref token, .. } if token == "p2"));

    click_left(&mut fix.visual, retry.center());
    assert_eq!(fix.port.requests().len(), 3);
    assert!(!going_to_start(&mut fix));

    let r3 = fix.port.requests()[2].clone();
    assert_eq!(r3.token, "p2");
    assert!(deliver_page(&mut fix, &r3, 11..=20, Some("p3")));
    assert_eq!(fix.port.requests().len(), 3);
    let next_phase = with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.timeline_history_phase(cx)
    });
    assert_eq!(
        next_phase,
        HistoryPhase::Ready {
            token: "p3".to_string()
        }
    );
}

#[gpui::test]
fn a23_home_cancels_on_thread_change_and_connection_loss(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "home-thread-conn");
    let data_one = thread_snapshot(THREAD_ONE, 1, page_items(31..=40), Vec::new(), Some("p1"));
    let data_two = thread_snapshot(
        THREAD_TWO,
        1,
        vec![message_item(THREAD_TWO, 1)],
        Vec::new(),
        None,
    );
    open_thread(&mut fix, THREAD_ONE, data_one.clone());
    focus_composer(&mut fix);

    press_and_settle(&mut fix.visual, "home");
    assert_eq!(fix.port.requests().len(), 1);
    assert!(going_to_start(&mut fix));

    open_thread(&mut fix, THREAD_TWO, data_two);
    assert!(!going_to_start(&mut fix));
    let r1 = fix.port.requests()[0].clone();
    assert!(!deliver_page(&mut fix, &r1, 21..=30, Some("p2")));
    assert_eq!(fix.port.requests().len(), 1);

    open_thread(&mut fix, THREAD_ONE, data_one);
    focus_composer(&mut fix);
    press_and_settle(&mut fix.visual, "home");
    assert_eq!(fix.port.requests().len(), 2);
    assert!(going_to_start(&mut fix));

    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        set_connection(view, ConnectionState::Reconnecting, cx);
    });
    settle(&mut fix.visual);
    assert!(!going_to_start(&mut fix));

    let r2 = fix.port.requests()[1].clone();
    assert!(deliver_page(&mut fix, &r2, 21..=30, Some("p2")));
    assert_eq!(fix.port.requests().len(), 2);
}

#[gpui::test]
fn a23_home_cancels_on_snapshot_reset_manual_load_token_cycle_and_keeps_on_bare_thumb_click(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fixture(cx, "home-guards-and-bare-click");
    let data = thread_snapshot(THREAD_ONE, 1, page_items(31..=40), Vec::new(), Some("p1"));
    open_thread(&mut fix, THREAD_ONE, data);
    focus_composer(&mut fix);

    press_and_settle(&mut fix.visual, "home");
    assert_eq!(fix.port.requests().len(), 1);
    assert!(going_to_start(&mut fix));

    // Bare click and release on the timeline thumb without moving keeps Home active.
    let thumb =
        support::bounds_of(&mut fix.visual, "scroll-bar-timeline-thumb").expect("timeline thumb");
    click_left(&mut fix.visual, thumb.center());
    assert!(going_to_start(&mut fix));

    // Snapshot with a new history boundary resets and cancels Home.
    let reset_data = thread_snapshot(THREAD_ONE, 2, page_items(31..=40), Vec::new(), Some("p1b"));
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.apply_thread_data(Some(reset_data), cx);
    });
    settle(&mut fix.visual);
    assert!(!going_to_start(&mut fix));

    // Manual Load older history while Home is active cancels Home and stops chaining.
    // Removing GoToStartCancelReason::ManualLoad in timeline_view/timeline_history_host.rs
    // (press_load_older_history) makes this assertion fail.
    press_and_settle(&mut fix.visual, "home");
    assert_eq!(fix.port.requests().len(), 2);
    assert!(going_to_start(&mut fix));
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.press_timeline_load_older_history(cx);
    });
    settle(&mut fix.visual);
    assert!(!going_to_start(&mut fix));
    let in_flight = fix.port.requests()[1].clone();
    assert!(deliver_page(&mut fix, &in_flight, 21..=30, Some("p2")));
    assert_eq!(fix.port.requests().len(), 2);

    // Home stops when a server cycles tokens (p2 -> p3 -> p2).
    press_and_settle(&mut fix.visual, "home");
    assert_eq!(fix.port.requests().len(), 3);
    assert!(going_to_start(&mut fix));
    let req_p2 = fix.port.requests()[2].clone();
    assert!(deliver_page(&mut fix, &req_p2, 11..=20, Some("p3")));
    assert_eq!(fix.port.requests().len(), 4);
    let req_p3 = fix.port.requests()[3].clone();
    assert!(deliver_page(&mut fix, &req_p3, 1..=10, Some("p2")));
    assert!(!going_to_start(&mut fix));
    assert_eq!(fix.port.requests().len(), 4);
}
