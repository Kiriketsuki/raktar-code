//! GPUI window test for timeline scroll bar drag with 10,000 variable height rows.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Context, Modifiers, MouseButton, Pixels, TestAppContext,
    VisualTestContext, Window, point, px, size,
};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::theme::{SCROLL_THUMB_MIN_HEIGHT, TOP_BAR_HEIGHT};
use raktar_app::timeline_view::TIMELINE_SCROLL_BAR_ID;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};

const PIXEL_TOLERANCE: f32 = 1.0;
const SETTLE_FRAME_LIMIT: usize = 20;
const WINDOW_WIDTH: f32 = 1000.0;
const WINDOW_HEIGHT: f32 = 600.0;
const SMALL_ROW_COUNT: usize = 200;
const LARGE_ROW_COUNT: usize = 10_000;
const MIDDLE_MIN_ROW: usize = 2_000;
const MIDDLE_MAX_ROW: usize = 8_000;
const LINE_COUNTS: [usize; 5] = [1, 2, 4, 6, 9];
const DRAG_SAMPLE_STEPS: usize = 6;
const SAMPLE_START_FRACTION: f32 = 0.2;
const SAMPLE_SPAN_FRACTION: f32 = 0.6;
const FRAME_TIME_FLOOR_MS: f64 = 1.0;
const FRAME_TIME_RATIO_LIMIT: f64 = 10.0;
const NEAR_END_MIN_ROW: usize = 8_000;
const DRAG_NEAR_END_FRACTION: f32 = 0.95;
const RESIZED_WIDTH: f32 = 880.0;
const MAX_SINGLE_PAGE_PX: f32 = 1_000.0;
const PAGE_THUMB_SHARE_TOLERANCE: f32 = 10.0;
const OUTSIDE_X: f32 = 2000.0;
const OUTSIDE_Y: f32 = 2000.0;
const TIMELINE_THUMB_ID: &str = "scroll-bar-timeline-thumb";
const SCROLL_TO_END_ID: &str = "timeline-scroll-to-end";
const COMPOSER_FIELD_ID: &str = "text-field";
const FIRST_ROW_ID: &str = "timeline-row-u1";
const LAST_ROW_ID: &str = "timeline-row-u10000";
const ENV_ID: &str = "env-1";
const SMALL_THREAD_ID: &str = "t-small";
const LARGE_THREAD_ID: &str = "t-large";
const TIMESTAMP: &str = "2026-12-24T12:00:00Z";

fn open_window(cx: &mut TestAppContext) -> (AnyWindowHandle, VisualTestContext) {
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(initial_placement(None, None, None, &[])),
            None,
            Instant::now(),
        ));
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    visual.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    visual.update(|window, _| window.activate_window());
    with_main(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    settle(&mut visual);
    (window, visual)
}

fn settle(visual: &mut VisualTestContext) {
    support::draw(visual);
    for _ in 0..SETTLE_FRAME_LIMIT {
        visual.run_until_parked();
        let next = visual.update(|window, cx| window.simulate_next_frame(cx));
        if next == 0 {
            break;
        }
        support::draw(visual);
    }
    visual.run_until_parked();
}

fn with_main<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) -> R,
) -> R {
    visual
        .update_window(window, |root, window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main window");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn catalog() -> CatalogData {
    let threads: Vec<ThreadRow> = [SMALL_THREAD_ID, LARGE_THREAD_ID]
        .into_iter()
        .map(|thread_id| ThreadRow {
            thread_id: thread_id.to_string(),
            project_id: "p1".to_string(),
            title: thread_id.to_string(),
            retired: false,
            created_at: None,
            last_person_message_at: None,
            ..Default::default()
        })
        .collect();
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Work".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: threads.into(),
    }
}

fn variable_text(ordinal: usize) -> String {
    let line_count = LINE_COUNTS[(ordinal - 1) % LINE_COUNTS.len()];
    (1..=line_count)
        .map(|line| format!("Row {ordinal} line {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn variable_thread_data(thread_id: &str, count: usize) -> ThreadData {
    let items: Vec<Value> = (1..=count)
        .map(|ordinal| {
            json!({
                "item_id": format!("u{ordinal}"),
                "thread_id": thread_id,
                "run_id": "r1",
                "ordinal": ordinal as u64,
                "type": "message",
                "status": "completed",
                "body": {
                    "role": "user",
                    "maker": "user",
                    "text": variable_text(ordinal),
                    "created_at": TIMESTAMP
                },
                "updated_at": TIMESTAMP
            })
        })
        .collect();
    let projection = json!({
        "thread": {"thread_id": thread_id, "title": thread_id},
        "runs": [],
        "pending_requests": [],
        "items": items
    });
    ThreadData {
        environment_id: Some(ENV_ID.to_string()),
        thread_id: thread_id.to_string(),
        revision: 1,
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

fn open_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, data: ThreadData) {
    let route = Route::Thread {
        environment_id: ENV_ID.to_string(),
        thread_id: data.thread_id.clone(),
    };
    with_main(visual, window, |view, window, cx| {
        view.open_route(route, window, cx);
        view.apply_catalog_data(catalog(), cx);
        view.apply_shell_event(support::connected_snapshot(ENV_ID), Duration::ZERO, cx);
        view.apply_thread_data(Some(data), cx);
        view.poll_at(Duration::ZERO, cx);
    });
    settle(visual);
}

fn bar_and_thumb(visual: &mut VisualTestContext) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let bar = visual
        .debug_bounds(TIMELINE_SCROLL_BAR_ID)
        .expect("timeline scroll bar");
    let thumb = visual
        .debug_bounds(TIMELINE_THUMB_ID)
        .expect("timeline scroll bar thumb");
    (bar, thumb)
}

fn composer_top(visual: &mut VisualTestContext) -> f32 {
    visual
        .debug_bounds(COMPOSER_FIELD_ID)
        .expect("composer field")
        .origin
        .y
        .as_f32()
}

fn is_dragging(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main(visual, window, |view, _window, cx| {
        view.timeline_scroll_bar_dragging(cx)
    })
}

fn assert_close(label: &str, actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() <= PIXEL_TOLERANCE,
        "{label}: actual={actual}, expected={expected}, tolerance={PIXEL_TOLERANCE}"
    );
}

fn assert_in_viewport(label: &str, bounds: Bounds<Pixels>, bottom_limit: f32) {
    let top = bounds.origin.y.as_f32();
    let bottom = bounds.bottom().as_f32();
    assert!(
        top >= TOP_BAR_HEIGHT - PIXEL_TOLERANCE && bottom <= bottom_limit + PIXEL_TOLERANCE,
        "{label}: row_top={top}, row_bottom={bottom}, top_bar={TOP_BAR_HEIGHT}, composer_top={bottom_limit}"
    );
}

fn drag_to_y(visual: &mut VisualTestContext, x: Pixels, y: Pixels) {
    visual.simulate_mouse_move(point(x, y), Some(MouseButton::Left), Modifiers::default());
    settle(visual);
}

fn find_middle_row(visual: &mut VisualTestContext, bottom_limit: f32) -> (usize, Bounds<Pixels>) {
    (MIDDLE_MIN_ROW..=MIDDLE_MAX_ROW)
        .find_map(|index| {
            let selector = format!("timeline-row-u{index}");
            let bounds = support::bounds_of(visual, &selector)?;
            let overlaps = bounds.bottom().as_f32() > TOP_BAR_HEIGHT
                && bounds.origin.y.as_f32() < bottom_limit;
            overlaps.then_some((index, bounds))
        })
        .expect("visible row near the middle of 10,000 rows")
}

fn measure_drag_frame_ms(visual: &mut VisualTestContext) -> f64 {
    let (bar, thumb) = bar_and_thumb(visual);
    visual.simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::default());
    settle(visual);
    let mut total = Duration::ZERO;
    for step in 0..DRAG_SAMPLE_STEPS {
        let fraction =
            SAMPLE_START_FRACTION + SAMPLE_SPAN_FRACTION * (step as f32 / DRAG_SAMPLE_STEPS as f32);
        let target = point(
            thumb.center().x,
            bar.origin.y + px(bar.size.height.as_f32() * fraction),
        );
        let started = Instant::now();
        visual.simulate_mouse_move(target, Some(MouseButton::Left), Modifiers::default());
        visual.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        visual.run_until_parked();
        total += started.elapsed();
    }
    visual.simulate_mouse_up(
        point(px(OUTSIDE_X), px(OUTSIDE_Y)),
        MouseButton::Left,
        Modifiers::default(),
    );
    settle(visual);
    total.as_secs_f64() * 1000.0 / DRAG_SAMPLE_STEPS as f64
}

fn check_large_drag_stops(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let (bar, thumb) = bar_and_thumb(visual);
    let thumb_h = thumb.size.height.as_f32();
    assert!(
        thumb_h >= SCROLL_THUMB_MIN_HEIGHT,
        "thumb height {thumb_h} < {SCROLL_THUMB_MIN_HEIGHT}"
    );
    let bottom = composer_top(visual);
    visual.simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::default());
    settle(visual);

    drag_to_y(visual, thumb.center().x, bar.origin.y);
    let first = visual.debug_bounds(FIRST_ROW_ID).expect("first row u1");
    assert_in_viewport("first row at top", first, bottom);

    let mid_y = bar.origin.y + px(bar.size.height.as_f32() / 2.0);
    drag_to_y(visual, thumb.center().x, mid_y);
    let (_, moved_thumb) = bar_and_thumb(visual);
    let expected_thumb_y = (mid_y.as_f32() - thumb_h / 2.0)
        .clamp(bar.origin.y.as_f32(), bar.bottom().as_f32() - thumb_h);
    assert_close(
        "thumb y at middle",
        moved_thumb.origin.y.as_f32(),
        expected_thumb_y,
    );
    let (middle_index, _middle_bounds) = find_middle_row(visual, bottom);
    assert!(
        (MIDDLE_MIN_ROW..=MIDDLE_MAX_ROW).contains(&middle_index),
        "middle row index {middle_index} outside range"
    );
    assert!(visual.debug_bounds(FIRST_ROW_ID).is_none());
    assert!(visual.debug_bounds(LAST_ROW_ID).is_none());

    drag_to_y(visual, thumb.center().x, bar.bottom());
    let last = visual.debug_bounds(LAST_ROW_ID).expect("last row u10000");
    assert_in_viewport("last row at bottom", last, bottom);
    assert!(visual.debug_bounds(SCROLL_TO_END_ID).is_none());
    visual.simulate_mouse_up(
        point(px(OUTSIDE_X), px(OUTSIDE_Y)),
        MouseButton::Left,
        Modifiers::default(),
    );
    settle(visual);
    assert!(!is_dragging(visual, window));
}

// Check drag across 10,000 variable height rows stays accurate and bounded. Spec 08 B66.
#[gpui::test]
fn b66_timeline_10000_variable_height_rows_drag_middle_and_ends_and_bounded_frame_time(
    cx: &mut TestAppContext,
) {
    let (window, mut visual) = open_window(cx);
    open_thread(
        &mut visual,
        window,
        variable_thread_data(SMALL_THREAD_ID, SMALL_ROW_COUNT),
    );
    let small_ms = measure_drag_frame_ms(&mut visual);

    open_thread(
        &mut visual,
        window,
        variable_thread_data(LARGE_THREAD_ID, LARGE_ROW_COUNT),
    );
    check_large_drag_stops(&mut visual, window);
    let large_ms = measure_drag_frame_ms(&mut visual);
    let ratio = large_ms / small_ms.max(FRAME_TIME_FLOOR_MS);
    assert!(
        ratio <= FRAME_TIME_RATIO_LIMIT,
        "drag frame time grew too much: small_ms={small_ms:.3}, large_ms={large_ms:.3}, ratio={ratio:.2}"
    );
}

fn assert_pagedown_from_start_tracks_share(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    stage: &str,
) {
    support::press(visual, "home");
    settle(visual);
    let (bar, thumb_before) = bar_and_thumb(visual);
    let (y_before, total) = with_main(visual, window, |view, _, cx| {
        view.timeline_scroll_row_position(cx)
    });
    support::press(visual, "pagedown");
    settle(visual);
    let (_, thumb_after) = bar_and_thumb(visual);
    let (y_after, _) = with_main(visual, window, |view, _, cx| {
        view.timeline_scroll_row_position(cx)
    });
    let moved_px = y_after - y_before;
    assert!(
        moved_px > 0.0 && moved_px < MAX_SINGLE_PAGE_PX,
        "{stage}: expected one page move, moved_px={moved_px}"
    );
    let travel = (bar.size.height.as_f32() - thumb_before.size.height.as_f32()).max(1.0);
    let expected_share = moved_px / total.max(1.0) * travel;
    let jump = thumb_after.origin.y.as_f32() - thumb_before.origin.y.as_f32();
    assert!(
        jump >= -PIXEL_TOLERANCE && jump <= expected_share + PAGE_THUMB_SHARE_TOLERANCE,
        "{stage}: thumb jumped beyond share: jump={jump}, expected_share={expected_share}"
    );
}

#[gpui::test]
fn b66_10000_variable_height_pagedown_from_start_moves_thumb_by_share_and_drag_reaches_95_percent(
    cx: &mut TestAppContext,
) {
    let (window, mut visual) = open_window(cx);
    open_thread(
        &mut visual,
        window,
        variable_thread_data(LARGE_THREAD_ID, LARGE_ROW_COUNT),
    );
    with_main(&mut visual, window, |view, window, cx| {
        view.composer_view()
            .expect("composer")
            .update(cx, |composer, cx| composer.focus(window, cx));
    });
    settle(&mut visual);

    assert_pagedown_from_start_tracks_share(&mut visual, window, "initial width");
    visual.simulate_resize(size(px(RESIZED_WIDTH), px(WINDOW_HEIGHT)));
    settle(&mut visual);
    assert_pagedown_from_start_tracks_share(&mut visual, window, "after width change");

    support::press(&mut visual, "end");
    settle(&mut visual);
    let (bar, end_thumb) = bar_and_thumb(&mut visual);
    let thumb_h = end_thumb.size.height.as_f32();
    let travel = (bar.size.height.as_f32() - thumb_h).max(0.0);
    visual.simulate_mouse_down(end_thumb.center(), MouseButton::Left, Modifiers::default());
    settle(&mut visual);
    drag_to_y(&mut visual, end_thumb.center().x, bar.origin.y);
    let target_y = bar.origin.y + px(thumb_h / 2.0 + travel * DRAG_NEAR_END_FRACTION);
    drag_to_y(&mut visual, end_thumb.center().x, target_y);
    let (_, moved_thumb) = bar_and_thumb(&mut visual);
    assert_close(
        "thumb y at 95%",
        moved_thumb.origin.y.as_f32(),
        (target_y.as_f32() - thumb_h / 2.0)
            .clamp(bar.origin.y.as_f32(), bar.bottom().as_f32() - thumb_h),
    );
    let bottom = px(composer_top(&mut visual));
    let near_end_visible = (NEAR_END_MIN_ROW..=LARGE_ROW_COUNT).any(|index| {
        let selector = format!("timeline-row-u{index}");
        support::bounds_of(&mut visual, &selector)
            .is_some_and(|bounds| bounds.bottom() > px(TOP_BAR_HEIGHT) && bounds.origin.y < bottom)
    });
    assert!(near_end_visible, "expected 95% drag near end of 10k rows");
    visual.simulate_mouse_up(
        point(px(OUTSIDE_X), px(OUTSIDE_Y)),
        MouseButton::Left,
        Modifiers::default(),
    );
    settle(&mut visual);
}
