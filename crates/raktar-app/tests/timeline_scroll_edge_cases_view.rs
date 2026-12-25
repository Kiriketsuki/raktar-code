//! GPUI window tests for timeline drag resize safety and post-layout follow resume.
//! Covers spec 08 B66 and spec 11 B28.

mod support;

use std::sync::Arc;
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
const SETTLE_LIMIT: usize = 8;
const PIXEL_TOLERANCE: f32 = 1.0;
const REGULAR_ROW_COUNT: usize = 24;
const TALL_LAST_ROW_LINES: usize = 12;
const SMALL_UP_STEPS: usize = 5;
const ZERO: Duration = Duration::ZERO;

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
