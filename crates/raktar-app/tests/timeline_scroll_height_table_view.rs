//! GPUI window tests for height-table dragging, Findings 5 and 6, and variable-height lists.

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers,
    MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, TestAppContext,
    VisualTestContext, point, px,
};
use jiff::Timestamp;
use raktar_app::control_look::install_focus_origin;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::message_text_model::PARSE_MIN_INTERVAL;
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::{
    CatalogData, ItemOverride, ItemOverrides, ProjectRow, Route, ThreadData, ThreadRow,
};
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::timeline_history::{HistoryLoadPort, HistoryLoadRequest, HistoryPageOutcome};
use raktar_app::timeline_view::TIMELINE_SCROLL_BAR_ID;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CatalogPhase, ConnectionState, ThreadPhase};
use serde_json::{Value, json};
use support::composer::{TempDir, with_main_view as with_main};

const ENVIRONMENT_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const THREAD_ONE: &str = "t-00";
const TIMELINE_THUMB_ID: &str = "scroll-bar-timeline-thumb";
const SCROLL_TO_END_ID: &str = "timeline-scroll-to-end";
const TOOL_HEADER_ID: &str = "timeline-tool-header-c25";
const TOOL_DETAIL_ID: &str = "timeline-tool-detail-c25";
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;
const SETTLE_LIMIT: usize = 10;
const MAX_TAB_STEPS: usize = 80;
const TWENTY_SCREEN_LINES: usize = 600;
const PIXEL_TOLERANCE: f32 = 1.0;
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
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor Notes".to_string(),
            workspace_root: String::new(),
            updated_at: Some(ts(-5_000)),
        }]
        .into(),
        threads: vec![ThreadRow {
            thread_id: THREAD_ONE.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Thread 00".to_string(),
            created_at: Some(ts(-1_000)),
            updated_at: Some(ts(-1_000)),
            ..ThreadRow::default()
        }]
        .into(),
    }
}

fn user_item(ordinal: usize, lines: usize) -> Value {
    let text = (1..=lines)
        .map(|line| format!("Message {ordinal} line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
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
            "text": text,
            "created_at": "2027-01-15T08:00:00Z"
        },
        "updated_at": "2027-01-15T08:00:00Z"
    })
}

fn assistant_item(id: &str, ordinal: usize, status: &str, text: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ONE,
        "run_id": format!("r{ordinal}"),
        "ordinal": ordinal as u64,
        "type": "message",
        "status": status,
        "body": {
            "role": "assistant",
            "maker": "agent",
            "text": text,
            "created_at": "2027-01-15T08:00:00Z"
        },
        "updated_at": "2027-01-15T08:00:00Z"
    })
}

fn giant_assistant_item(ordinal: usize) -> Value {
    let text = (1..=TWENTY_SCREEN_LINES)
        .map(|line| format!("Giant row line {line} with enough words to stay tall.  "))
        .collect::<Vec<_>>()
        .join("\n");
    assistant_item(&format!("a{ordinal}"), ordinal, "completed", &text)
}

fn command_item(id: &str, ordinal: usize, output_lines: usize) -> Value {
    let output = (1..=output_lines)
        .map(|line| format!("output line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    json!({
        "item_id": id,
        "thread_id": THREAD_ONE,
        "run_id": "r-tool",
        "ordinal": ordinal as u64,
        "type": "command",
        "status": "completed",
        "body": {"title": "Run checks", "output": output},
        "updated_at": "2027-01-15T08:00:00Z"
    })
}

fn thread_data(
    revision: u64,
    items: Vec<Value>,
    runs: Vec<Value>,
    has_older: bool,
    token: Option<&str>,
) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": THREAD_ONE, "title": THREAD_ONE},
        "runs": runs,
        "pending_requests": [],
        "items": items,
        "has_older_items": has_older,
        "older_page_token": token,
    });
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ONE.to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some(THREAD_ONE.to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn init_window(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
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
        let runtime = AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(FileStateStore::new(dir.path())),
            Instant::now(),
        );
        app.set_global(runtime);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    (dir, window, visual)
}

fn open_fixture(
    cx: &mut TestAppContext,
    name: &str,
    initial: ThreadData,
    port: Option<RecordingPort>,
) -> Fixture {
    let (dir, window, mut visual) = init_window(cx, name);
    let route = Route::Thread {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: THREAD_ONE.to_string(),
    };
    with_main(&mut visual, window, |view, window, cx| {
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
        view.welcome_start_without_agent(cx);
        if let Some(installed) = port {
            view.set_timeline_history_port(Box::new(installed), cx);
        }
        view.apply_catalog_data(live_catalog(), cx);
        view.open_route(route, window, cx);
        view.apply_thread_data(Some(initial), cx);
        view.poll_at(ZERO, cx);
        view.composer_view()
            .expect("composer")
            .update(cx, |composer, cx| composer.focus(window, cx));
    });
    settle(&mut visual);
    Fixture {
        _dir: dir,
        window,
        visual,
    }
}

fn bar_and_thumb(visual: &mut VisualTestContext) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let bar = support::bounds_of(visual, TIMELINE_SCROLL_BAR_ID).expect("timeline bar");
    let thumb = support::bounds_of(visual, TIMELINE_THUMB_ID).expect("timeline thumb");
    (bar, thumb)
}

fn drag_to(visual: &mut VisualTestContext, x: Pixels, y: Pixels) {
    visual.simulate_mouse_move(point(x, y), Some(MouseButton::Left), Modifiers::none());
    settle(visual);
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

fn top_visible_message(visual: &mut VisualTestContext, start: usize, end: usize) -> (String, f32) {
    let mut best: Option<(String, f32)> = None;
    for ordinal in start..=end {
        let selector = format!("timeline-row-m{ordinal}");
        if let Some(bounds) = support::bounds_of(visual, &selector) {
            let y = bounds.origin.y.as_f32();
            if best.as_ref().is_none_or(|(_, top)| y < *top) {
                best = Some((selector, y));
            }
        }
    }
    best.expect("visible message row")
}

fn assert_steady(
    visual: &mut VisualTestContext,
    anchor_id: &str,
    anchor_y: f32,
    thumb_y: f32,
    thumb_h: f32,
) {
    let row = support::bounds_of(visual, anchor_id).expect("anchor row visible");
    assert!((row.origin.y.as_f32() - anchor_y).abs() <= PIXEL_TOLERANCE);
    let (_, thumb) = bar_and_thumb(visual);
    assert!((thumb.origin.y.as_f32() - thumb_y).abs() <= PIXEL_TOLERANCE);
    assert!((thumb.size.height.as_f32() - thumb_h).abs() <= PIXEL_TOLERANCE);
}

#[gpui::test]
fn b66_drag_nine_short_and_one_giant_row_top_to_end_and_back(cx: &mut TestAppContext) {
    let mut items: Vec<Value> = (1..=9).map(|n| user_item(n, 1)).collect();
    items.push(giant_assistant_item(10));
    let data = thread_data(1, items, Vec::new(), false, None);
    let mut fix = open_fixture(cx, "drag-9-short-1-giant", data, None);

    support::press(&mut fix.visual, "home");
    settle(&mut fix.visual);
    assert!(support::bounds_of(&mut fix.visual, "timeline-row-m1").is_some());

    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    let mut prev_y = with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.timeline_scroll_row_position(cx).0
    });
    for frac in [0.25_f32, 0.5, 0.75, 1.0] {
        let y = bar.origin.y + px(bar.size.height.as_f32() * frac);
        drag_to(&mut fix.visual, thumb.center().x, y);
        let next_y = with_main(&mut fix.visual, fix.window, |v, _, cx| {
            v.timeline_scroll_row_position(cx).0
        });
        assert!(next_y >= prev_y - PIXEL_TOLERANCE);
        prev_y = next_y;
    }
    assert!(support::bounds_of(&mut fix.visual, "timeline-row-a10").is_some());

    for frac in [0.75_f32, 0.5, 0.25, 0.0] {
        let y = bar.origin.y + px(bar.size.height.as_f32() * frac);
        drag_to(&mut fix.visual, thumb.center().x, y);
    }
    assert!(support::bounds_of(&mut fix.visual, "timeline-row-m1").is_some());
    fix.visual
        .simulate_mouse_up(bar.origin, MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
}

#[gpui::test]
fn b66_release_far_from_unknown_tall_row_settles_once(cx: &mut TestAppContext) {
    let mut items: Vec<Value> = (1..=20).map(|n| user_item(n, 2)).collect();
    items.push(giant_assistant_item(21));
    items.extend((22..=41).map(|n| user_item(n, 2)));
    let data = thread_data(1, items, Vec::new(), false, None);
    let mut fix = open_fixture(cx, "release-far-unknown-giant", data, None);

    // Opened at live end (m35..m41): a21 is far above and unmeasured.
    assert!(support::bounds_of(&mut fix.visual, "timeline-row-a21").is_none());
    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    let drop_y = bar.origin.y + px(bar.size.height.as_f32() * 0.52);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    fix.visual.simulate_mouse_move(
        point(thumb.center().x, drop_y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    fix.visual.simulate_mouse_up(
        point(thumb.center().x, drop_y),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(&mut fix.visual);

    assert!(!with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.timeline_scroll_bar_dragging(cx)
    }));
    let settled_y = with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.timeline_scroll_row_position(cx).0
    });
    settle(&mut fix.visual);
    let later_y = with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.timeline_scroll_row_position(cx).0
    });
    assert!((later_y - settled_y).abs() <= PIXEL_TOLERANCE);
}

fn stream_override(base: &ThreadData, revision: u64, text: &str) -> ThreadData {
    let mut overrides = ItemOverrides::new();
    overrides.insert(Arc::new(ItemOverride {
        item_id: "a50".to_string(),
        item: assistant_item("a50", 50, "running", text),
    }));
    let mut next = base.clone();
    next.revision = revision;
    next.item_overrides = Some(Arc::new(overrides));
    next
}

fn deliver_mid_drag_stream_row_and_older(
    fix: &mut Fixture,
    base: &ThreadData,
    items: &mut Vec<Value>,
    runs: Vec<Value>,
    req_id: u64,
    steady: (&str, f32, f32, f32),
) {
    let (anchor_id, anchor_y, held_y, held_h) = steady;
    let grown = (1..=12)
        .map(|n| format!("Streaming paragraph {n}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.apply_thread_data(Some(stream_override(base, 2, &grown)), cx);
    });
    fix.visual.run_until_parked();
    fix.visual.executor().advance_clock(PARSE_MIN_INTERVAL);
    settle(&mut fix.visual);
    assert_steady(&mut fix.visual, anchor_id, anchor_y, held_y, held_h);

    items.push(user_item(51, 2));
    with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.apply_thread_data(
            Some(thread_data(3, items.clone(), runs, true, Some("p1"))),
            cx,
        );
    });
    settle(&mut fix.visual);
    assert_steady(&mut fix.visual, anchor_id, anchor_y, held_y, held_h);

    let older: Vec<Value> = (1..=20).map(|n| user_item(n, 2)).collect();
    with_main(&mut fix.visual, fix.window, |v, _, cx| {
        assert!(v.finish_timeline_history_load(
            req_id,
            THREAD_ONE,
            "p1",
            Ok(HistoryPageOutcome {
                items: older,
                has_older_items: true,
                next_cursor: Some("p2".to_string()),
            }),
            cx,
        ));
    });
    settle(&mut fix.visual);
    assert_steady(&mut fix.visual, anchor_id, anchor_y, held_y, held_h);
}

#[gpui::test]
fn b66_drag_with_new_text_new_row_and_older_page_in_middle(cx: &mut TestAppContext) {
    let port = RecordingPort::default();
    let mut items: Vec<Value> = (21..=49).map(|n| user_item(n, 2)).collect();
    items.push(assistant_item("a50", 50, "running", "Streaming line 1"));
    let runs = vec![json!({"run_id": "r50", "ordinal": 50_u64, "status": "running"})];
    let base = thread_data(1, items.clone(), runs.clone(), true, Some("p1"));
    let mut fix = open_fixture(
        cx,
        "drag-mid-stream-row-older",
        base.clone(),
        Some(port.clone()),
    );

    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    drag_to(&mut fix.visual, thumb.center().x, bar.origin.y);
    assert_eq!(port.requests().len(), 1);
    let mid_y = bar.origin.y + px(bar.size.height.as_f32() * 0.5);
    drag_to(&mut fix.visual, thumb.center().x, mid_y);

    let (anchor_id, anchor_y) = top_visible_message(&mut fix.visual, 21, 49);
    let (_, held) = bar_and_thumb(&mut fix.visual);
    let req_id = port.requests()[0].request_id;
    deliver_mid_drag_stream_row_and_older(
        &mut fix,
        &base,
        &mut items,
        runs,
        req_id,
        (
            &anchor_id,
            anchor_y,
            held.origin.y.as_f32(),
            held.size.height.as_f32(),
        ),
    );
    fix.visual.simulate_mouse_up(
        point(thumb.center().x, mid_y),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(&mut fix.visual);
}

// Removing `stop_follow_now: is_following` for `MovedUp` or mapping `AtEnd` to `JumpToEnd`
// in `timeline_scroll_model.rs::pending_scroll_for_kind` makes this test fail.
#[gpui::test]
fn b28_up_step_inside_end_band_and_track_end_keep_released_at_end(cx: &mut TestAppContext) {
    let mut items: Vec<Value> = (1..=25).map(|n| user_item(n, 3)).collect();
    let initial = thread_data(1, items.clone(), Vec::new(), false, None);
    let mut fix = open_fixture(cx, "released-at-end-guard", initial, None);

    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.leave_follow_at_end(cx);
    });
    settle(&mut fix.visual);
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_none());

    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    drag_to(
        &mut fix.visual,
        thumb.center().x,
        thumb.center().y - px(2.0),
    );
    assert!(
        support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_none(),
        "tiny up drag inside end band must not flip Released(at_end=true) to at_end=false"
    );

    drag_to(&mut fix.visual, thumb.center().x, bar.bottom());
    fix.visual.simulate_mouse_up(
        point(thumb.center().x, bar.bottom()),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(&mut fix.visual);

    items.push(user_item(26, 3));
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.apply_thread_data(Some(thread_data(2, items, Vec::new(), false, None)), cx);
    });
    settle(&mut fix.visual);
    assert!(
        support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some(),
        "new message must show Scroll to end because track end did not turn follow on"
    );
}

fn resume_follow_without_end_sentinel(visual: &mut VisualTestContext) {
    let (bar, thumb) = bar_and_thumb(visual);
    visual.simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(visual);
    drag_to(visual, thumb.center().x, thumb.center().y - px(36.0));
    assert!(support::bounds_of(visual, SCROLL_TO_END_ID).is_some());
    let near_end = bar.bottom() - px(thumb.size.height.as_f32() / 2.0 + 2.0);
    drag_to(visual, thumb.center().x, near_end);
    visual.simulate_mouse_up(
        point(thumb.center().x, near_end),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(visual);
    assert!(support::bounds_of(visual, SCROLL_TO_END_ID).is_none());
}

fn assert_collapse_drops_pending_follow(fix: &mut Fixture) {
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.composer_view()
            .expect("composer")
            .update(cx, |composer, cx| composer.focus(window, cx));
    });
    settle(&mut fix.visual);
    support::press(&mut fix.visual, "end");
    settle(&mut fix.visual);
    focus_element_by_tab(&mut fix.visual, TOOL_HEADER_ID);
    // 4 Up steps (80 px) move past the 48 px end band while keeping open c25 (~190 px) visible.
    for _ in 0..4 {
        support::press(&mut fix.visual, "up");
        settle(&mut fix.visual);
    }
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some());
    assert!(support::bounds_of(&mut fix.visual, TOOL_HEADER_ID).is_some());

    let (_, mid_thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(mid_thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    let down_pos = point(mid_thumb.center().x, mid_thumb.center().y + px(3.0));
    let enter = Keystroke::parse("enter").expect("enter");
    // Dispatch drag move, Enter collapse and release in one update_window (no frame between).
    fix.visual
        .update_window(fix.window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: down_pos,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::none(),
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: enter.clone(),
                    is_held: false,
                    prefer_character_input: false,
                }),
                cx,
            );
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: enter }), cx);
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: down_pos,
                    button: MouseButton::Left,
                    modifiers: Modifiers::none(),
                    click_count: 1,
                }),
                cx,
            );
        })
        .expect("atomic drag move, enter collapse and release");
    settle(&mut fix.visual);
    assert!(support::bounds_of(&mut fix.visual, TOOL_DETAIL_ID).is_none());
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some());
}

// Removing `should_follow_end()` or `clear_pending_follow()` in
// `timeline_view/tool_row_host.rs::toggle_tool_row` makes this test fail.
#[gpui::test]
fn b28_tool_toggle_during_drag_and_before_layout_follow_guards(cx: &mut TestAppContext) {
    let mut items: Vec<Value> = (1..=24).map(|n| user_item(n, 3)).collect();
    items.push(command_item("c25", 25, 16));
    let runs = vec![json!({"run_id": "r-tool", "ordinal": 25_u64, "status": "running"})];
    let data = thread_data(1, items, runs, false, None);
    let mut fix = open_fixture(cx, "tool-toggle-guards", data, None);

    resume_follow_without_end_sentinel(&mut fix.visual);
    focus_element_by_tab(&mut fix.visual, TOOL_HEADER_ID);
    let (_, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    let header_before = support::bounds_of(&mut fix.visual, TOOL_HEADER_ID)
        .expect("tool header")
        .origin
        .y
        .as_f32();
    support::press(&mut fix.visual, "enter");
    settle(&mut fix.visual);
    assert!(support::bounds_of(&mut fix.visual, TOOL_DETAIL_ID).is_some());
    let header_after = support::bounds_of(&mut fix.visual, TOOL_HEADER_ID)
        .expect("tool header after open")
        .origin
        .y
        .as_f32();
    assert!((header_after - header_before).abs() <= PIXEL_TOLERANCE);
    fix.visual
        .simulate_mouse_up(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);

    assert_collapse_drops_pending_follow(&mut fix);
}
