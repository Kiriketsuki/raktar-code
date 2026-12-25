//! GPUI window tests for timeline drag resize safety and post-layout follow resume.
//! Covers spec 08 B66 and spec 11 B28.

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Bounds, Context, Modifiers, MouseButton, Pixels, TestAppContext,
    VisualTestContext, point, px, size,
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
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;
const RESIZED_HEIGHT: f32 = 380.0;
const SETTLE_LIMIT: usize = 20;
const PIXEL_TOLERANCE: f32 = 1.0;
const PAGE_THUMB_SHARE_TOLERANCE: f32 = 10.0;
const REGULAR_ROW_COUNT: usize = 24;
const TALL_LAST_ROW_LINES: usize = 12;
const FOLDABLE_ROW_LINES: usize = 40;
const TWENTY_SCREEN_LINES: usize = 600;
const SMALL_UP_STEPS: usize = 5;
const TOP_BAND_NUDGE_PX: f32 = 4.0;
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

fn message_item(ordinal: usize, line_count: usize) -> Value {
    let text = (1..=line_count)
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

fn thread_with_tall_last_row() -> ThreadData {
    let mut items: Vec<Value> = (1..=REGULAR_ROW_COUNT)
        .map(|n| message_item(n, 3))
        .collect();
    items.push(message_item(REGULAR_ROW_COUNT + 1, TALL_LAST_ROW_LINES));
    let projection = json!({
        "thread": {"thread_id": THREAD_ONE, "title": "Thread 00"},
        "runs": [],
        "pending_requests": [],
        "items": items,
        "has_older_items": false,
        "older_page_token": null,
    });
    ThreadData {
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
    let route = Route::Thread {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: THREAD_ONE.to_string(),
    };
    with_main(&mut visual, window, |view, window, cx| {
        set_connected(view, cx);
        view.welcome_start_without_agent(cx);
        view.apply_catalog_data(live_catalog(), cx);
        view.open_route(route, window, cx);
        view.apply_thread_data(Some(thread_with_tall_last_row()), cx);
        view.poll_at(ZERO, cx);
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

#[gpui::test]
fn b66_window_resize_during_timeline_drag_cancels_drag_and_keeps_thumb_in_track(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fixture(cx, "timeline-resize-drag");
    let (_, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    assert!(with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.timeline_scroll_bar_dragging(cx)
    }));

    fix.visual
        .simulate_resize(size(px(WINDOW_WIDTH as f32), px(RESIZED_HEIGHT)));
    settle(&mut fix.visual);

    assert!(!with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.timeline_scroll_bar_dragging(cx)
    }));
    let (bar_after, thumb_after) = bar_and_thumb(&mut fix.visual);
    assert!(
        thumb_after.origin.y.as_f32() >= bar_after.origin.y.as_f32() - PIXEL_TOLERANCE
            && thumb_after.bottom().as_f32() <= bar_after.bottom().as_f32() + PIXEL_TOLERANCE,
        "thumb overflowed resized track: bar={bar_after:?}, thumb={thumb_after:?}"
    );
}

#[gpui::test]
fn b28_pagedown_and_drag_near_tall_last_row_resume_follow_after_layout(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "timeline-follow-after-layout");
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.composer_view()
            .expect("composer")
            .update(cx, |composer, cx| composer.focus(window, cx));
    });
    settle(&mut fix.visual);

    // Move up slightly so the tall last row stays partially visible while follow is off.
    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    let slightly_up = thumb.center().y - px(SMALL_UP_STEPS as f32 * 8.0);
    fix.visual.simulate_mouse_move(
        point(thumb.center().x, slightly_up),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    fix.visual.simulate_mouse_up(
        point(thumb.center().x, slightly_up),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some());

    // Page Down reaches the live end; post-layout follow check must hide Scroll to end.
    support::press(&mut fix.visual, "pagedown");
    settle(&mut fix.visual);
    assert!(
        support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_none(),
        "expected PageDown past tall last row to resume follow"
    );

    // Repeat with thumb drag down to just inside the end band.
    let (_, end_thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(end_thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    fix.visual.simulate_mouse_move(
        point(end_thumb.center().x, slightly_up),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some());

    let near_bottom = bar.bottom() - px(end_thumb.size.height.as_f32() / 2.0 + 1.5);
    fix.visual.simulate_mouse_move(
        point(end_thumb.center().x, near_bottom),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    fix.visual.simulate_mouse_up(
        point(end_thumb.center().x, near_bottom),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    assert!(
        support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_none(),
        "expected thumb drag near end of tall last row to resume follow"
    );
}

fn assistant_long_item(ordinal: usize, line_count: usize) -> Value {
    let text = (1..=line_count)
        .map(|line| format!("Answer paragraph line {line} with enough text to stay tall.  "))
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

fn thread_data_with(
    revision: u64,
    items: Vec<Value>,
    has_older: bool,
    token: Option<&str>,
) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": THREAD_ONE, "title": "Thread 00"},
        "runs": [],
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
        title: Some("Thread 00".to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

#[gpui::test]
fn b66_three_rows_with_twenty_screen_row_moves_thumb_by_first_row_part(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "timeline-three-rows-20-screens");
    let data = thread_data_with(
        2,
        vec![
            message_item(1, 2),
            assistant_long_item(2, TWENTY_SCREEN_LINES),
            message_item(3, 2),
        ],
        false,
        None,
    );
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.apply_thread_data(Some(data), cx);
        view.composer_view()
            .expect("composer")
            .update(cx, |composer, cx| composer.focus(window, cx));
    });
    settle(&mut fix.visual);

    support::press(&mut fix.visual, "home");
    settle(&mut fix.visual);
    let (bar, thumb_top) = bar_and_thumb(&mut fix.visual);
    assert!(
        (thumb_top.origin.y.as_f32() - bar.origin.y.as_f32()).abs() <= PIXEL_TOLERANCE,
        "expected thumb at top: bar={bar:?}, thumb={thumb_top:?}"
    );

    let mut previous_y = thumb_top.origin.y.as_f32();
    for step in 0..4 {
        support::press(&mut fix.visual, "pagedown");
        settle(&mut fix.visual);
        let (_, next_thumb) = bar_and_thumb(&mut fix.visual);
        assert!(
            next_thumb.origin.y.as_f32() > previous_y,
            "step {step}: expected thumb to advance inside 20-screen row: prev={previous_y}, next={}",
            next_thumb.origin.y.as_f32()
        );
        previous_y = next_thumb.origin.y.as_f32();
    }

    let (_, cur_thumb) = bar_and_thumb(&mut fix.visual);
    let mid_y = bar.origin.y + px(bar.size.height.as_f32() * 0.6);
    fix.visual
        .simulate_mouse_down(cur_thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    fix.visual.simulate_mouse_move(
        point(cur_thumb.center().x, mid_y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    let (_, dragged) = bar_and_thumb(&mut fix.visual);
    assert!(dragged.origin.y.as_f32() > previous_y);
    fix.visual.simulate_mouse_up(
        point(cur_thumb.center().x, mid_y),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(&mut fix.visual);
}

#[gpui::test]
fn b28_new_message_before_layout_drops_pending_follow_and_fold_keeps_pageup_share(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fixture(cx, "timeline-drop-pending-and-fold");
    let mut items: Vec<Value> = (1..=REGULAR_ROW_COUNT)
        .map(|n| {
            message_item(
                n,
                if n == REGULAR_ROW_COUNT {
                    FOLDABLE_ROW_LINES
                } else {
                    3
                },
            )
        })
        .collect();
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.apply_thread_data(Some(thread_data_with(2, items.clone(), false, None)), cx);
        view.composer_view()
            .expect("composer")
            .update(cx, |composer, cx| composer.focus(window, cx));
    });
    settle(&mut fix.visual);

    // Drag slightly off end (inside measured rows, past 48 px band) so Page Down would reach
    // the end band, press Page Down without settling, then deliver a new message before layout.
    let (_, thumb) = bar_and_thumb(&mut fix.visual);
    let slightly_up = thumb.center().y - px(24.0);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    fix.visual.simulate_mouse_move(
        point(thumb.center().x, slightly_up),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    fix.visual.simulate_mouse_up(
        point(thumb.center().x, slightly_up),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    assert!(support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some());
    support::press(&mut fix.visual, "pagedown");
    items.push(message_item(REGULAR_ROW_COUNT + 1, 2));
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.apply_thread_data(Some(thread_data_with(3, items, false, None)), cx);
    });
    settle(&mut fix.visual);
    assert!(
        support::bounds_of(&mut fix.visual, SCROLL_TO_END_ID).is_some(),
        "new message before layout must drop pending follow check"
    );

    // Toggle a folded row open, jump to End, and verify Page Up still tracks its row share.
    support::press(&mut fix.visual, "end");
    settle(&mut fix.visual);
    let fold_selector = format!("timeline-fold-m{REGULAR_ROW_COUNT}");
    let fold_bounds = support::bounds_of(&mut fix.visual, &fold_selector).expect("fold button");
    fix.visual
        .simulate_mouse_down(fold_bounds.center(), MouseButton::Left, Modifiers::none());
    fix.visual
        .simulate_mouse_up(fold_bounds.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.composer_view()
            .expect("composer")
            .update(cx, |composer, cx| composer.focus(window, cx));
    });
    settle(&mut fix.visual);

    let (bar, thumb_before) = bar_and_thumb(&mut fix.visual);
    let (rows_before, scrollable) = with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.timeline_scroll_row_position(cx)
    });
    support::press(&mut fix.visual, "pageup");
    settle(&mut fix.visual);
    let (_, thumb_after) = bar_and_thumb(&mut fix.visual);
    let (rows_after, _) = with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.timeline_scroll_row_position(cx)
    });
    let travel = (bar.size.height.as_f32() - thumb_before.size.height.as_f32()).max(1.0);
    let expected = (rows_before - rows_after).max(0.0) / scrollable.max(1.0) * travel;
    let actual = thumb_before.origin.y.as_f32() - thumb_after.origin.y.as_f32();
    assert!(
        (actual - expected).abs() <= PAGE_THUMB_SHARE_TOLERANCE,
        "after opening fold, thumb jumped off share: actual={actual}, expected={expected}"
    );
}

// Removing the `self.bar_target.should_auto_load_at(distance)` guard in
// `crates/raktar-app/src/timeline_view/timeline_history_host.rs` (`maybe_auto_load_older`)
// makes this test fail when dragging slightly inside the 96 px top band after a 0-row page.
#[gpui::test]
fn b66_b31_upper_band_drag_loads_once_until_leaving_band(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "timeline-upper-band-rearm");
    let port = RecordingPort::default();
    let installed = port.clone();
    let items: Vec<Value> = (1..=30).map(|n| message_item(n, 3)).collect();
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.set_timeline_history_port(Box::new(installed), cx);
        view.apply_thread_data(Some(thread_data_with(2, items, true, Some("p1"))), cx);
    });
    settle(&mut fix.visual);

    let (bar, thumb) = bar_and_thumb(&mut fix.visual);
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    fix.visual.simulate_mouse_move(
        point(thumb.center().x, bar.origin.y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    assert_eq!(port.requests().len(), 1);
    let req_id = port.requests()[0].request_id;
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        assert!(view.finish_timeline_history_load(
            req_id,
            THREAD_ONE,
            "p1",
            Ok(HistoryPageOutcome {
                items: Vec::new(),
                has_older_items: true,
                next_cursor: Some("p2".to_string()),
            }),
            cx,
        ));
    });
    settle(&mut fix.visual);

    // Move past grab while staying inside the 96 px top band, then back to top.
    let inside_band_y = bar.origin.y + px(thumb.size.height.as_f32() / 2.0 + TOP_BAND_NUDGE_PX);
    fix.visual.simulate_mouse_move(
        point(thumb.center().x, inside_band_y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    fix.visual.simulate_mouse_move(
        point(thumb.center().x, bar.origin.y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    assert_eq!(
        port.requests().len(),
        1,
        "dragging inside the 96 px top band must not fire a second load"
    );

    // Leave the top band, then return to top: re-arm allows the second load.
    let mid_y = bar.origin.y + px(bar.size.height.as_f32() / 2.0);
    fix.visual.simulate_mouse_move(
        point(thumb.center().x, mid_y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    fix.visual.simulate_mouse_move(
        point(thumb.center().x, bar.origin.y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    assert_eq!(
        port.requests().len(),
        2,
        "leaving the top band and returning must re-arm auto-load"
    );
    fix.visual.simulate_mouse_up(
        point(thumb.center().x, bar.origin.y),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(&mut fix.visual);
}

#[gpui::test]
fn b66_two_fit_rows_hide_bar_single_giant_row_shows_bar_track_pages_and_non_left_keeps_focus(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fixture(cx, "timeline-two-fit-one-giant-bar-clicks");
    let two_fit = thread_data_with(2, vec![message_item(1, 1), message_item(2, 1)], false, None);
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.apply_thread_data(Some(two_fit), cx);
        view.composer_view()
            .expect("composer")
            .update(cx, |composer, cx| composer.focus(window, cx));
    });
    settle(&mut fix.visual);
    assert!(
        support::bounds_of(&mut fix.visual, TIMELINE_SCROLL_BAR_ID).is_none(),
        "two short rows that fit must hide the scroll bar"
    );

    let one_giant = thread_data_with(
        3,
        vec![assistant_long_item(1, TWENTY_SCREEN_LINES)],
        false,
        None,
    );
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.apply_thread_data(Some(one_giant), cx);
    });
    settle(&mut fix.visual);
    let (bar, thumb_at_end) = bar_and_thumb(&mut fix.visual);
    assert!(
        (thumb_at_end.bottom().as_f32() - bar.bottom().as_f32()).abs() <= PIXEL_TOLERANCE,
        "single 20-screen row at live end must show thumb at bottom: bar={bar:?}, thumb={thumb_at_end:?}"
    );

    // Right-click and middle-click on the timeline bar must not steal composer focus (Finding 7).
    assert!(support::composer::composer_focused(
        &mut fix.visual,
        fix.window
    ));
    for button in [MouseButton::Right, MouseButton::Middle] {
        fix.visual
            .simulate_mouse_down(bar.center(), button, Modifiers::none());
        fix.visual
            .simulate_mouse_up(bar.center(), button, Modifiers::none());
        settle(&mut fix.visual);
        assert!(
            support::composer::composer_focused(&mut fix.visual, fix.window),
            "{button:?} click on timeline bar stole composer focus"
        );
    }

    // Track press above thumb scrolls up by one page without starting a drag (Part C.5).
    let track_above = point(bar.center().x, bar.origin.y + px(8.0));
    fix.visual
        .simulate_mouse_down(track_above, MouseButton::Left, Modifiers::none());
    fix.visual
        .simulate_mouse_up(track_above, MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    assert!(!with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.timeline_scroll_bar_dragging(cx)
    }));
    let (_, thumb_after_track) = bar_and_thumb(&mut fix.visual);
    assert!(
        thumb_after_track.origin.y < thumb_at_end.origin.y,
        "track press above thumb must scroll up one page"
    );

    // Page Up also scrolls the single 20-screen row further up from the live end.
    support::press(&mut fix.visual, "pageup");
    settle(&mut fix.visual);
    let (_, thumb_after_pageup) = bar_and_thumb(&mut fix.visual);
    assert!(
        thumb_after_pageup.origin.y < thumb_after_track.origin.y,
        "pageup must scroll single 20-screen row up"
    );
}
