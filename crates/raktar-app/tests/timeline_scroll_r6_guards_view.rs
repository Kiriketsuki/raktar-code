//! GPUI window tests guarding Round 6 fixes 1 to 4 (pending follow, correction, end anchor, gap reanchor).

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, KeyDownEvent, Keystroke, Modifiers, MouseButton,
    MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, TestAppContext, VisualTestContext, point,
    px,
};
use jiff::Timestamp;
use raktar_app::control_look::install_focus_origin;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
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
const THREAD_TWO: &str = "t-01";
const TIMELINE_THUMB_ID: &str = "scroll-bar-timeline-thumb";
const SCROLL_TO_END_ID: &str = "timeline-scroll-to-end";
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;
const SETTLE_LIMIT: usize = 10;
const TWENTY_SCREEN_LINES: usize = 600;
const TALL_PREPEND_LINES: usize = 18;
const PIXEL_TOLERANCE: f32 = 1.0;
const MAX_TAB_STEPS: usize = 80;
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

fn catalog_with_other_title(other_title: &str) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor Notes".to_string(),
            workspace_root: String::new(),
            updated_at: Some(ts(-5_000)),
        }]
        .into(),
        threads: vec![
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
                title: other_title.to_string(),
                created_at: Some(ts(-2_000)),
                updated_at: Some(ts(-2_000)),
                ..ThreadRow::default()
            },
        ]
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

fn assistant_lines_item(ordinal: usize, lines: usize) -> Value {
    let text = (1..=lines)
        .map(|line| format!("Answer {ordinal} line {line} with enough words to stay tall.  "))
        .collect::<Vec<_>>()
        .join("\n");
    json!({
        "item_id": format!("a{ordinal}"),
        "thread_id": THREAD_ONE,
        "run_id": format!("r{ordinal}"),
        "ordinal": ordinal as u64,
        "type": "message",
        "status": "completed",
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
    has_older: bool,
    token: Option<&str>,
) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": THREAD_ONE, "title": THREAD_ONE},
        "runs": [],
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
        view.apply_catalog_data(catalog_with_other_title("Thread 01"), cx);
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

fn assert_noop_catalog_keeps_follow(fix: &mut Fixture) {
    support::press(&mut fix.visual, "end");
    settle(&mut fix.visual);
    let (_, end_thumb) = bar_and_thumb(&mut fix.visual);
    let up_y = end_thumb.center().y - px(24.0);
    fix.visual
        .simulate_mouse_down(end_thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    fix.visual.simulate_mouse_move(
        point(end_thumb.center().x, up_y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    fix.visual.simulate_mouse_up(
        point(end_thumb.center().x, up_y),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some());
    // Focus inside the timeline so Page Down hits on_timeline_key_down synchronously
    // before apply_catalog_data runs in the same update_window.
    focus_element_by_tab(&mut fix.visual, SCROLL_TO_END_ID);

    fix.visual
        .update_window(fix.window, |root, window, cx| {
            window.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: Keystroke::parse("pagedown").expect("pagedown"),
                    is_held: false,
                    prefer_character_input: false,
                }),
                cx,
            );
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main window");
            view.update(cx, |v, cx| {
                v.apply_catalog_data(catalog_with_other_title("Thread 01 Renamed"), cx);
            });
        })
        .expect("atomic pagedown and catalog update");
    settle(&mut fix.visual);
    assert!(
        support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_none(),
        "no-op catalog update must not clear decide_follow"
    );
}

// Removing `clear_pending_follow` (keeping full `pending_scroll = None`) or clearing
// unconditionally in `apply_thread_data_and_tail` makes this test fail.
#[gpui::test]
fn r6_1_mid_scroll_update_keeps_older_history_and_noop_catalog_keeps_follow(
    cx: &mut TestAppContext,
) {
    let port = RecordingPort::default();
    let mut items: Vec<Value> = (21..=50).map(|n| user_item(n, 2)).collect();
    let initial = thread_data(1, items.clone(), true, Some("p1"));
    let mut fix = open_fixture(cx, "r6-pending-follow-split", initial, Some(port.clone()));

    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    items.push(user_item(51, 2));
    let next_data = thread_data(2, items, true, Some("p1"));
    let top_pos = point(thumb.center().x, bar.origin.y);
    fix.visual
        .update_window(fix.window, |root, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: top_pos,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::none(),
                }),
                cx,
            );
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main window");
            view.update(cx, |v, cx| v.apply_thread_data(Some(next_data), cx));
        })
        .expect("atomic drag top and thread update");
    settle(&mut fix.visual);
    assert_eq!(port.requests().len(), 1);
    fix.visual
        .simulate_mouse_up(bar.origin, MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);

    assert_noop_catalog_keeps_follow(&mut fix);
}

// Removing `self.cancel()` in `TimelineScrollTarget::end_drag` or the `!self.is_dragging()` guard
// in `apply_one_time_correction` makes this test fail by jumping thousands of pixels after release.
#[gpui::test]
fn r6_2_release_before_prepaint_clears_pending_correction_so_view_does_not_jump(
    cx: &mut TestAppContext,
) {
    let mut items: Vec<Value> = (1..=14).map(|n| user_item(n, 2)).collect();
    items.extend((15..=25).map(|n| assistant_lines_item(n, TWENTY_SCREEN_LINES)));
    items.extend((26..=39).map(|n| user_item(n, 2)));
    let data = thread_data(1, items, false, None);
    let mut fix = open_fixture(cx, "r6-end-drag-clears-correction", data, None);

    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    let drop_pos = point(
        thumb.center().x,
        bar.origin.y + px(bar.size.height.as_f32() * 0.617),
    );
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    // Dispatch move and release in one update_window so GPUI test mode does not draw
    // a frame (which would legitimately run the in-drag correction) before release.
    fix.visual
        .update_window(fix.window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: drop_pos,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::none(),
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: drop_pos,
                    button: MouseButton::Left,
                    modifiers: Modifiers::none(),
                    click_count: 1,
                }),
                cx,
            );
        })
        .expect("atomic drag move and release");
    settle(&mut fix.visual);

    let giant_top = (15..=25)
        .find_map(|n| support::bounds_of(&mut fix.visual, &format!("timeline-row-a{n}")))
        .expect("landed on an unmeasured giant row")
        .origin
        .y
        .as_f32();
    assert!(
        giant_top > -300.0,
        "one-time correction ran after release and jumped into giant row: top={giant_top}"
    );
}

// Removing the backward bounds scan in `timeline_place.rs::scroll_identity` when holding the thumb
// at the live end makes this test fail by jumping the 20-screen row to its top (offset 0).
#[gpui::test]
fn r6_3_thumb_held_at_end_with_giant_last_row_keeps_text_steady_on_new_row(
    cx: &mut TestAppContext,
) {
    let mut items: Vec<Value> = (1..=9).map(|n| user_item(n, 2)).collect();
    items.push(assistant_lines_item(10, TWENTY_SCREEN_LINES));
    let data = thread_data(1, items.clone(), false, None);
    let mut fix = open_fixture(cx, "r6-end-hold-giant-last", data, None);

    let (_, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    let top_before = support::bounds_of(&mut fix.visual, "timeline-row-a10")
        .expect("giant last row visible at end")
        .origin
        .y
        .as_f32();

    items.push(user_item(11, 2));
    with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.apply_thread_data(Some(thread_data(2, items, false, None)), cx);
    });
    settle(&mut fix.visual);
    let top_after = support::bounds_of(&mut fix.visual, "timeline-row-a10")
        .expect("giant row stayed visible")
        .origin
        .y
        .as_f32();
    assert!(
        (top_after - top_before).abs() <= PIXEL_TOLERANCE,
        "text jumped while thumb held at end: before={top_before}, after={top_after}"
    );
    fix.visual
        .simulate_mouse_up(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
}

fn finish_tall_older_page(fix: &mut Fixture, req_id: u64) {
    let mut older: Vec<Value> = (1..=19).map(|n| user_item(n, 2)).collect();
    older.push(assistant_lines_item(20, TALL_PREPEND_LINES));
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
}

// Removing `self.bar_target.reanchor_drag()` in `timeline_history_host.rs::apply_anchor_gap_action`
// makes this test fail by jumping upward on the first downward drag step after a tall prepend.
#[gpui::test]
fn r6_4_mid_drag_prepend_tall_row_reanchors_after_anchor_gap_and_moves_down(
    cx: &mut TestAppContext,
) {
    let port = RecordingPort::default();
    let items: Vec<Value> = (21..=50).map(|n| user_item(n, 2)).collect();
    let initial = thread_data(1, items, true, Some("p1"));
    let mut fix = open_fixture(
        cx,
        "r6-gap-reanchor-tall-prepend",
        initial,
        Some(port.clone()),
    );

    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    drag_to(&mut fix.visual, thumb.center().x, bar.origin.y);
    assert_eq!(port.requests().len(), 1);
    finish_tall_older_page(&mut fix, port.requests()[0].request_id);

    let m21_before = support::bounds_of(&mut fix.visual, "timeline-row-m21")
        .expect("m21 anchored in view")
        .origin
        .y
        .as_f32();
    let (_, top_thumb) = bar_and_thumb(&mut fix.visual);
    let step_down_y = top_thumb.center().y + px(4.0);
    drag_to(&mut fix.visual, top_thumb.center().x, step_down_y);
    let m21_after = support::bounds_of(&mut fix.visual, "timeline-row-m21")
        .expect("m21 moved up on downward drag")
        .origin
        .y
        .as_f32();
    assert!(
        m21_after < m21_before,
        "downward drag after tall prepend jumped backward: before={m21_before}, after={m21_after}"
    );
    fix.visual.simulate_mouse_up(
        point(top_thumb.center().x, step_down_y),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(&mut fix.visual);
}
