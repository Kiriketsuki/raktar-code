//! GPUI window tests for same-frame scroll bar drag and row changes of issue 688.
//! Covers spec 11 B26 to B31, B75 and spec 08 B66.

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers,
    MouseButton, MouseMoveEvent, Pixels, PlatformInput, Point, TestAppContext, VisualTestContext,
    point, px,
};
use jiff::Timestamp;
use raktar_app::control_look::install_focus_origin;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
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
const TOOL_HEADER_ID: &str = "timeline-tool-header-c30";
const TOOL_DETAIL_ID: &str = "timeline-tool-detail-c30";
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;
const SETTLE_LIMIT: usize = 12;
const PIXEL_TOLERANCE: f32 = 1.0;
const MAX_TAB_STEPS: usize = 80;
const TALL_ROW_LINES: usize = 12;
const SHORT_ROW_LINES: usize = 2;
const MEDIUM_ROW_LINES: usize = 3;
const TOOL_OUTPUT_LINES: usize = 16;
const STREAM_PARAGRAPHS: usize = 30;
const SLIGHT_UP_PX: f32 = 80.0;
const TINY_UP_PX: f32 = 2.0;
const DRAG_NUDGE_UP_PX: f32 = 6.0;
const UPPER_THIRD_SHARE: f32 = 0.35;
const MIDDLE_SHARE: f32 = 0.5;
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
    port: Option<Box<dyn HistoryLoadPort>>,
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
            view.set_timeline_history_port(installed, cx);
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

fn dispatch_drag_and_thread_update(fix: &mut Fixture, pos: Point<Pixels>, data: ThreadData) {
    fix.visual
        .update_window(fix.window, |root, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: pos,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::none(),
                }),
                cx,
            );
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main window");
            view.update(cx, |v, cx| v.apply_thread_data(Some(data), cx));
        })
        .expect("atomic drag move and thread update");
}

fn assert_row_at_live_end(visual: &mut VisualTestContext, selector: &str) {
    let (bar, _) = bar_and_thumb(visual);
    let bar_bottom = bar.bottom().as_f32();
    let row = support::bounds_of(visual, selector).unwrap_or_else(|| {
        panic!("expected {selector} in view at live end (bar_bottom={bar_bottom})")
    });
    let row_bottom = row.bottom().as_f32();
    assert!(
        row_bottom <= bar_bottom + PIXEL_TOLERANCE,
        "view moved away from live end for {selector}: row_bottom={row_bottom}, bar_bottom={bar_bottom}"
    );
    assert!(
        support::bounds_of(visual, SCROLL_TO_END_ID).is_none(),
        "scroll to end control stayed visible after drag to end for {selector}"
    );
}

fn stream_override(base: &ThreadData, revision: u64, text: &str) -> ThreadData {
    let mut overrides = ItemOverrides::new();
    overrides.insert(Arc::new(ItemOverride {
        item_id: "a34".to_string(),
        item: assistant_item("a34", 34, "running", text),
    }));
    let mut next = base.clone();
    next.revision = revision;
    next.item_overrides = Some(Arc::new(overrides));
    next
}

fn assert_drag_to_end_with_streaming_text_stays_at_end(fix: &mut Fixture, items: &mut Vec<Value>) {
    items.push(assistant_item("a34", 34, "running", "Streaming line 1"));
    let runs = vec![json!({"run_id": "r34", "ordinal": 34_u64, "status": "running"})];
    let base = thread_data(4, items.clone(), runs, false, None);
    with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.apply_thread_data(Some(base.clone()), cx);
    });
    settle(&mut fix.visual);

    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    drag_to(&mut fix.visual, thumb.center().x, bar.origin.y);

    let grown = (1..=STREAM_PARAGRAPHS)
        .map(|n| format!("Streaming paragraph {n}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let end_pos = point(thumb.center().x, bar.bottom());
    dispatch_drag_and_thread_update(fix, end_pos, stream_override(&base, 5, &grown));
    fix.visual.run_until_parked();
    fix.visual.executor().advance_clock(PARSE_MIN_INTERVAL);
    fix.visual.run_until_parked();
    fix.visual
        .simulate_mouse_up(end_pos, MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);

    let (y, total) = with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.timeline_scroll_row_position(cx)
    });
    assert!(
        (total - y).abs() <= PIXEL_TOLERANCE,
        "streaming text before layout moved view away from live end: y={y}, total={total}"
    );
    assert!(
        support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_none(),
        "scroll to end stayed visible after drag to end with streaming text"
    );
}

fn assert_drag_up_before_release_stops_follow(fix: &mut Fixture, items: &mut Vec<Value>) {
    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    drag_to(&mut fix.visual, thumb.center().x, bar.origin.y);

    items.push(user_item(35, TALL_ROW_LINES));
    let end_pos = point(thumb.center().x, bar.bottom());
    dispatch_drag_and_thread_update(
        fix,
        end_pos,
        thread_data(6, items.clone(), Vec::new(), false, None),
    );
    let up_y = bar.bottom() - px(SLIGHT_UP_PX);
    drag_to(&mut fix.visual, thumb.center().x, up_y);
    fix.visual.simulate_mouse_up(
        point(thumb.center().x, up_y),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    assert!(
        support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some(),
        "moving thumb up before release must stop follow"
    );
}

fn assert_slight_up_drag_to_end_with_new_row_stays_at_end(
    fix: &mut Fixture,
    items: &mut Vec<Value>,
) {
    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    drag_to(
        &mut fix.visual,
        thumb.center().x,
        bar.bottom() - px(SLIGHT_UP_PX),
    );
    items.push(user_item(33, TALL_ROW_LINES));
    let end_pos = point(thumb.center().x, bar.bottom());
    dispatch_drag_and_thread_update(
        fix,
        end_pos,
        thread_data(3, items.clone(), Vec::new(), false, None),
    );
    fix.visual
        .simulate_mouse_up(end_pos, MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    assert_row_at_live_end(&mut fix.visual, "timeline-row-m33");
}

#[gpui::test]
fn b26_b28_b66_drag_to_end_with_new_text_before_layout_stays_at_live_end(cx: &mut TestAppContext) {
    let mut items: Vec<Value> = (1..=29).map(|n| user_item(n, SHORT_ROW_LINES)).collect();
    items.push(user_item(30, TALL_ROW_LINES));
    let initial = thread_data(1, items.clone(), Vec::new(), false, None);
    let mut fix = open_fixture(cx, "same-frame-drag-end-new-text", initial, None);

    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    drag_to(&mut fix.visual, thumb.center().x, bar.origin.y);
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some());

    items.push(user_item(31, TALL_ROW_LINES));
    items.push(user_item(32, TALL_ROW_LINES));
    let end_pos = point(thumb.center().x, bar.bottom());
    dispatch_drag_and_thread_update(
        &mut fix,
        end_pos,
        thread_data(2, items.clone(), Vec::new(), false, None),
    );
    settle(&mut fix.visual);
    fix.visual
        .simulate_mouse_up(end_pos, MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    assert_row_at_live_end(&mut fix.visual, "timeline-row-m32");

    assert_slight_up_drag_to_end_with_new_row_stays_at_end(&mut fix, &mut items);
    assert_drag_to_end_with_streaming_text_stays_at_end(&mut fix, &mut items);
    assert_drag_up_before_release_stops_follow(&mut fix, &mut items);
}

fn dispatch_drag_and_history_load(
    fix: &mut Fixture,
    pos: Point<Pixels>,
    req_id: u64,
    older: Vec<Value>,
) {
    fix.visual
        .update_window(fix.window, |root, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: pos,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::none(),
                }),
                cx,
            );
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main window");
            view.update(cx, |v, cx| {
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
        })
        .expect("atomic drag down and older page arrival");
}

#[gpui::test]
fn b30_b31_b66_older_rows_with_drag_down_same_frame_keeps_upper_band_rearm(
    cx: &mut TestAppContext,
) {
    let port = RecordingPort::default();
    let items: Vec<Value> = (21..=50).map(|n| user_item(n, SHORT_ROW_LINES)).collect();
    let initial = thread_data(1, items, Vec::new(), true, Some("p1"));
    let mut fix = open_fixture(
        cx,
        "same-frame-drag-down-prepend",
        initial,
        Some(Box::new(port.clone())),
    );

    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    drag_to(&mut fix.visual, thumb.center().x, bar.origin.y);
    assert_eq!(port.requests().len(), 1);
    let req_id = port.requests()[0].request_id;

    let mid_pos = point(
        thumb.center().x,
        bar.origin.y + px(bar.size.height.as_f32() * MIDDLE_SHARE),
    );
    let older: Vec<Value> = (1..=20).map(|n| user_item(n, SHORT_ROW_LINES)).collect();
    dispatch_drag_and_history_load(&mut fix, mid_pos, req_id, older);
    settle(&mut fix.visual);

    drag_to(&mut fix.visual, thumb.center().x, bar.origin.y);
    let requests = port.requests();
    assert_eq!(
        requests.len(),
        2,
        "upper band rearm was lost after same-frame drag down and prepend: requests={requests:?}"
    );
    assert_eq!(requests[1].token, "p2");
    fix.visual
        .simulate_mouse_up(bar.origin, MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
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

fn dispatch_enter(window: &mut gpui::Window, cx: &mut gpui::App) {
    let enter = Keystroke::parse("enter").expect("enter");
    window.dispatch_event(
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: enter.clone(),
            is_held: false,
            prefer_character_input: false,
        }),
        cx,
    );
    window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: enter }), cx);
}

fn focus_closed_tool_at_end(fix: &mut Fixture) {
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.composer_view()
            .expect("composer")
            .update(cx, |composer, cx| composer.focus(window, cx));
    });
    settle(&mut fix.visual);
    support::press(&mut fix.visual, "end");
    settle(&mut fix.visual);
    focus_element_by_tab(&mut fix.visual, TOOL_HEADER_ID);
    assert!(
        support::bounds_of(&mut fix.visual, TOOL_DETAIL_ID).is_some(),
        "same-frame Enter in part 1 must open c30"
    );
    support::press(&mut fix.visual, "enter");
    settle(&mut fix.visual);
    support::press(&mut fix.visual, "end");
    settle(&mut fix.visual);
}

fn assert_reanchor_after_pageup_same_frame(fix: &mut Fixture) {
    focus_closed_tool_at_end(fix);
    let (_, end_thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(end_thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);

    let pageup = Keystroke::parse("pageup").expect("pageup");
    fix.visual
        .update_window(fix.window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: pageup,
                    is_held: false,
                    prefer_character_input: false,
                }),
                cx,
            );
            dispatch_enter(window, cx);
        })
        .expect("atomic pageup and tool toggle");
    settle(&mut fix.visual);

    let (y_before, total) = with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.timeline_scroll_row_position(cx)
    });
    let next_y = end_thumb.center().y - px(DRAG_NUDGE_UP_PX);
    drag_to(&mut fix.visual, end_thumb.center().x, next_y);
    let (y_after, _) = with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.timeline_scroll_row_position(cx)
    });
    assert!(
        y_after < y_before,
        "drag up after pageup and reanchor jumped down: y_before={y_before}, y_after={y_after}, total={total}"
    );
    fix.visual.simulate_mouse_up(
        point(end_thumb.center().x, next_y),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(&mut fix.visual);
}

fn dispatch_drag_and_enter(fix: &mut Fixture, pos: Point<Pixels>) {
    fix.visual
        .update_window(fix.window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: pos,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::none(),
                }),
                cx,
            );
            dispatch_enter(window, cx);
        })
        .expect("atomic drag up and tool toggle");
}

#[gpui::test]
fn b66_b75_reanchor_after_scroll_up_same_frame_ignores_stale_end_bounds(cx: &mut TestAppContext) {
    let mut items: Vec<Value> = (1..=29).map(|n| user_item(n, MEDIUM_ROW_LINES)).collect();
    items.push(command_item("c30", 30, TOOL_OUTPUT_LINES));
    let runs = vec![json!({"run_id": "r-tool", "ordinal": 30_u64, "status": "running"})];
    let initial = thread_data(1, items, runs, false, None);
    let mut fix = open_fixture(cx, "same-frame-scroll-up-reanchor", initial, None);

    focus_element_by_tab(&mut fix.visual, TOOL_HEADER_ID);
    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);

    let up_pos = point(
        thumb.center().x,
        bar.origin.y + px(bar.size.height.as_f32() * UPPER_THIRD_SHARE),
    );
    dispatch_drag_and_enter(&mut fix, up_pos);
    settle(&mut fix.visual);

    let (y_before, total) = with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.timeline_scroll_row_position(cx)
    });
    let nudge_y = up_pos.y - px(DRAG_NUDGE_UP_PX);
    drag_to(&mut fix.visual, up_pos.x, nudge_y);
    let (y_after, _) = with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.timeline_scroll_row_position(cx)
    });
    assert!(
        y_after < y_before,
        "drag up after same-frame reanchor jumped down: y_before={y_before}, y_after={y_after}, total={total}"
    );
    fix.visual.simulate_mouse_up(
        point(up_pos.x, nudge_y),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(&mut fix.visual);

    assert_reanchor_after_pageup_same_frame(&mut fix);
}

#[gpui::test]
fn b28_released_at_end_drag_up_two_px_and_end_with_new_row_keeps_follow_off(
    cx: &mut TestAppContext,
) {
    let mut items: Vec<Value> = (1..=25).map(|n| user_item(n, MEDIUM_ROW_LINES)).collect();
    let initial = thread_data(1, items.clone(), Vec::new(), false, None);
    let mut fix = open_fixture(cx, "released-at-end-same-frame-new-row", initial, None);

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
        thumb.center().y - px(TINY_UP_PX),
    );
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_none());

    items.push(user_item(26, MEDIUM_ROW_LINES));
    let end_pos = point(thumb.center().x, bar.bottom());
    dispatch_drag_and_thread_update(
        &mut fix,
        end_pos,
        thread_data(2, items, Vec::new(), false, None),
    );
    fix.visual
        .simulate_mouse_up(end_pos, MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);

    assert!(
        support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some(),
        "released at end must stay off and show Scroll to end after new row before layout"
    );
}

#[gpui::test]
fn b26_b66_b75_pagedown_at_end_while_following_keeps_thumb_at_bottom(cx: &mut TestAppContext) {
    let items: Vec<Value> = (1..=30).map(|n| user_item(n, MEDIUM_ROW_LINES)).collect();
    let initial = thread_data(1, items, Vec::new(), false, None);
    let mut fix = open_fixture(cx, "pagedown-at-end-thumb-bottom", initial, None);

    support::press(&mut fix.visual, "pagedown");
    settle(&mut fix.visual);

    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    let bar_bottom = bar.bottom().as_f32();
    let thumb_bottom = thumb.bottom().as_f32();
    assert!(
        (bar_bottom - thumb_bottom).abs() <= PIXEL_TOLERANCE,
        "thumb moved away from lower end after Page Down at live end: thumb_bottom={thumb_bottom}, bar_bottom={bar_bottom}"
    );
    assert!(
        support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_none(),
        "follow turned off after Page Down at live end"
    );
}
