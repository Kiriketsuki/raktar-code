//! GPUI window tests verifying timeline frame cost does not scale with row count.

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
use raktar_app::timeline_view::{TIMELINE_SCROLL_BAR_ID, TimelineFrameWork};
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};

const SETTLE_FRAME_LIMIT: usize = 20;
const WINDOW_WIDTH: f32 = 1000.0;
const WINDOW_HEIGHT: f32 = 600.0;
const SMALL_ROW_COUNT: usize = 100;
const LARGE_ROW_COUNT: usize = 10_000;
const MAX_VISIBLE_ROWS_RENDERED: usize = 100;
const MAX_ACTIVE_ROWS_VISITED: usize = 4;
const MAX_ACTIVE_RUN_LOOKUPS: usize = 2;
const MAX_LINK_SOURCES_WHEN_FOCUSED: usize = 2;
const MIDDLE_RENDERED_ROW_TOLERANCE: usize = 4;
const MIDDLE_TRACK_FRACTION: f32 = 0.5;
const DRAG_START_OFFSET_PX: f32 = 8.0;
const DRAG_END_OFFSET_PX: f32 = 80.0;
const CLEAR_CLICK_INSET_PX: f32 = 4.0;
const TAB_PRESS_LIMIT: usize = 40;
const ENV_ID: &str = "env-1";
const SMALL_THREAD_ID: &str = "t-small";
const LARGE_THREAD_ID: &str = "t-large";
const SMALL_ACTIVE_THREAD_ID: &str = "t-small-active";
const LARGE_ACTIVE_THREAD_ID: &str = "t-large-active";
const LINK_SMALL_THREAD_ID: &str = "t-link-small";
const LINK_LARGE_THREAD_ID: &str = "t-link-large";
const SELECT_SMALL_THREAD_ID: &str = "t-select-small";
const SELECT_LARGE_THREAD_ID: &str = "t-select-large";
const TIMELINE_THUMB_ID: &str = "scroll-bar-timeline-thumb";
const THOUGHT_HEADER_ID: &str = "timeline-tool-header-th1";
const THOUGHT_DETAIL_ID: &str = "timeline-tool-detail-th1";
const LINK_ELEMENT_ID: &str = "message-text-link-0";
const LINK_HINT_ID: &str = "message-text-link-hint";
const TIMESTAMP: &str = "2026-12-24T12:00:00Z";
const ACTIVE_START: &str = "2026-12-24T12:00:10Z";
const OUTSIDE_X: f32 = 2000.0;
const OUTSIDE_Y: f32 = 2000.0;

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

fn draw_steady_frame(visual: &mut VisualTestContext, window: AnyWindowHandle) -> TimelineFrameWork {
    let before = with_main(visual, window, |view, _window, cx| {
        let count = view.timeline_render_count(cx);
        view.notify_timeline_frame(cx);
        count
    });
    support::draw(visual);
    visual.run_until_parked();
    with_main(visual, window, |view, _window, cx| {
        let after = view.timeline_render_count(cx);
        assert!(after > before, "expected a timeline render frame to run");
        view.timeline_frame_work(cx)
    })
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
    let threads: Vec<ThreadRow> = [
        SMALL_THREAD_ID,
        LARGE_THREAD_ID,
        SMALL_ACTIVE_THREAD_ID,
        LARGE_ACTIVE_THREAD_ID,
        LINK_SMALL_THREAD_ID,
        LINK_LARGE_THREAD_ID,
        SELECT_SMALL_THREAD_ID,
        SELECT_LARGE_THREAD_ID,
    ]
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

fn message_item(thread_id: &str, id: &str, run_id: &str, ordinal: u64, text: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": thread_id,
        "run_id": run_id,
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "user",
            "maker": "user",
            "text": text,
            "created_at": TIMESTAMP
        },
        "updated_at": TIMESTAMP
    })
}

fn build_thread_data(thread_id: &str, runs: Vec<Value>, items: Vec<Value>) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": thread_id, "title": thread_id},
        "runs": runs,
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

fn active_run_tail(thread_id: &str, count: usize, items: &mut Vec<Value>) -> Vec<Value> {
    let base = count as u64;
    items.push(message_item(thread_id, "u-start", "r1", base + 1, "Start"));
    items.push(json!({
        "item_id": "th1",
        "thread_id": thread_id,
        "run_id": "r1",
        "ordinal": base + 2,
        "type": "reasoning",
        "status": "completed",
        "body": {"text": "Thinking through the change."},
        "updated_at": ACTIVE_START
    }));
    items.push(message_item(thread_id, "u-after", "r1", base + 3, "Follow"));
    let mut runs: Vec<Value> = (1..=count)
        .map(|ordinal| {
            json!({
                "run_id": format!("r-past-{ordinal}"),
                "ordinal": ordinal as u64,
                "status": "completed",
                "started_at": TIMESTAMP,
                "requested_at": TIMESTAMP
            })
        })
        .collect();
    runs.push(json!({
        "run_id": "r1",
        "ordinal": base + 1,
        "status": "running",
        "started_at": ACTIVE_START,
        "requested_at": ACTIVE_START,
        "user_message_id": "u-start"
    }));
    runs
}

fn make_thread_data(thread_id: &str, count: usize, active_run: bool) -> ThreadData {
    let mut items: Vec<Value> = (1..=count)
        .map(|ordinal| {
            let id = format!("u{ordinal}");
            let text = format!("Row message line {ordinal}");
            message_item(thread_id, &id, "r0", ordinal as u64, &text)
        })
        .collect();
    let runs = if active_run {
        active_run_tail(thread_id, count, &mut items)
    } else {
        Vec::new()
    };
    build_thread_data(thread_id, runs, items)
}

fn link_thread_data(thread_id: &str, count: usize) -> ThreadData {
    let mut items: Vec<Value> = (1..count)
        .map(|ordinal| {
            let id = format!("u{ordinal}");
            message_item(thread_id, &id, "r0", ordinal as u64, "Plain line")
        })
        .collect();
    items.push(json!({
        "item_id": format!("a{count}"),
        "thread_id": thread_id,
        "run_id": "r0",
        "ordinal": count as u64,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "assistant",
            "maker": "agent",
            "text": "Read [Example](https://example.com) now",
            "created_at": TIMESTAMP
        },
        "updated_at": TIMESTAMP
    }));
    build_thread_data(thread_id, Vec::new(), items)
}

fn selection_thread_data(thread_id: &str, count: usize) -> ThreadData {
    let mut items: Vec<Value> = (1..count)
        .map(|ordinal| {
            let id = format!("u{ordinal}");
            message_item(thread_id, &id, "r0", ordinal as u64, "Plain line")
        })
        .collect();
    items.push(json!({
        "item_id": format!("a{count}"),
        "thread_id": thread_id,
        "run_id": "r0",
        "ordinal": count as u64,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "assistant",
            "maker": "agent",
            "text": "Selectable assistant message line for drag test.",
            "created_at": TIMESTAMP
        },
        "updated_at": TIMESTAMP
    }));
    build_thread_data(thread_id, Vec::new(), items)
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

fn focus_composer(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main(visual, window, |view, window, cx| {
        view.composer_view()
            .expect("composer")
            .update(cx, |composer, cx| composer.focus(window, cx));
    });
    settle(visual);
}

fn open_thought_row(visual: &mut VisualTestContext) {
    let row = visual
        .debug_bounds(THOUGHT_HEADER_ID)
        .expect("thought header");
    visual.simulate_click(row.center(), Modifiers::none());
    settle(visual);
    assert!(visual.debug_bounds(THOUGHT_DETAIL_ID).is_some());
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

fn assert_row_positions_shared(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    label: &str,
) {
    let shared = with_main(visual, window, |view, _, cx| {
        view.timeline_row_positions_shared(cx)
    });
    assert!(shared, "{label}: row_positions must be shared");
}

fn assert_idle_work_same(label: &str, small: TimelineFrameWork, large: TimelineFrameWork) {
    assert_eq!(small.rows_visited, 0, "{label}: small rows_visited");
    assert_eq!(large.rows_visited, 0, "{label}: large rows_visited");
    assert_eq!(small.run_lookups, 0, "{label}: small run_lookups");
    assert_eq!(large.run_lookups, 0, "{label}: large run_lookups");
    assert_eq!(
        small.link_sources_checked, 0,
        "{label}: small link_sources_checked"
    );
    assert_eq!(
        large.link_sources_checked, 0,
        "{label}: large link_sources_checked"
    );
    assert!(
        small.rows_rendered > 0,
        "{label}: expected visible rows to render"
    );
    assert_eq!(
        small.rows_rendered, large.rows_rendered,
        "{label}: rows_rendered differs"
    );
    assert!(
        large.rows_rendered < MAX_VISIBLE_ROWS_RENDERED,
        "{label}: too many rows rendered: {}",
        large.rows_rendered
    );
}

fn measure_ends(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    thread_id: &str,
    row_count: usize,
) -> (TimelineFrameWork, TimelineFrameWork) {
    open_thread(
        visual,
        window,
        make_thread_data(thread_id, row_count, false),
    );
    assert_row_positions_shared(visual, window, thread_id);
    let end = draw_steady_frame(visual, window);
    focus_composer(visual, window);
    support::press(visual, "home");
    settle(visual);
    let start = draw_steady_frame(visual, window);
    (end, start)
}

#[gpui::test]
fn frame_work_matches_between_100_and_10000_rows_at_ends_and_active_run(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let (small_end, small_start) =
        measure_ends(&mut visual, window, SMALL_THREAD_ID, SMALL_ROW_COUNT);
    let (large_end, large_start) =
        measure_ends(&mut visual, window, LARGE_THREAD_ID, LARGE_ROW_COUNT);
    assert_idle_work_same("idle end", small_end, large_end);
    assert_idle_work_same("idle start", small_start, large_start);

    open_thread(
        &mut visual,
        window,
        make_thread_data(SMALL_ACTIVE_THREAD_ID, SMALL_ROW_COUNT, true),
    );
    open_thought_row(&mut visual);
    let small_active = draw_steady_frame(&mut visual, window);
    assert_row_positions_shared(&mut visual, window, "small active");

    open_thread(
        &mut visual,
        window,
        make_thread_data(LARGE_ACTIVE_THREAD_ID, LARGE_ROW_COUNT, true),
    );
    open_thought_row(&mut visual);
    let large_active = draw_steady_frame(&mut visual, window);
    assert_row_positions_shared(&mut visual, window, "large active");

    assert_eq!(small_active.rows_visited, large_active.rows_visited);
    assert!(large_active.rows_visited <= MAX_ACTIVE_ROWS_VISITED);
    assert!(small_active.run_lookups > 0);
    assert_eq!(small_active.run_lookups, large_active.run_lookups);
    assert!(large_active.run_lookups <= MAX_ACTIVE_RUN_LOOKUPS);
    assert_eq!(small_active.rows_rendered, large_active.rows_rendered);
    assert!(large_active.rows_rendered < MAX_VISIBLE_ROWS_RENDERED);
    assert_eq!(
        small_active.link_sources_checked,
        large_active.link_sources_checked
    );
    assert!(large_active.link_sources_checked < MAX_VISIBLE_ROWS_RENDERED);
}

fn check_link_hover_and_focus(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let link = visual.debug_bounds(LINK_ELEMENT_ID).expect("link bounds");
    visual.simulate_mouse_move(link.center(), None, Modifiers::none());
    settle(visual);
    assert!(visual.debug_bounds(LINK_HINT_ID).is_some());
    let hovered_work = draw_steady_frame(visual, window);
    assert_eq!(hovered_work.link_sources_checked, 1);

    visual.simulate_mouse_move(point(px(OUTSIDE_X), px(OUTSIDE_Y)), None, Modifiers::none());
    settle(visual);
    assert!(visual.debug_bounds(LINK_HINT_ID).is_none());
    let cleared_work = draw_steady_frame(visual, window);
    assert_eq!(cleared_work.link_sources_checked, 0);

    let mut focused = false;
    for _ in 0..TAB_PRESS_LIMIT {
        support::press(visual, "tab");
        settle(visual);
        if visual.debug_bounds(LINK_HINT_ID).is_some() {
            focused = true;
            break;
        }
    }
    assert!(focused, "expected Tab to focus link and show hint");
    let focused_work = draw_steady_frame(visual, window);
    assert!(focused_work.link_sources_checked <= MAX_LINK_SOURCES_WHEN_FOCUSED);
}

fn check_selection_clear(visual: &mut VisualTestContext, window: AnyWindowHandle, count: usize) {
    let selector = format!("timeline-assistant-text-a{count}");
    let row = support::bounds_of(visual, &selector).expect("assistant text bounds");
    let start = point(row.origin.x + px(DRAG_START_OFFSET_PX), row.center().y);
    let end = point(row.origin.x + px(DRAG_END_OFFSET_PX), row.center().y);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    settle(visual);
    let selected = with_main(visual, window, |view, _, cx| {
        view.timeline_has_selection(cx)
    });
    assert!(selected, "expected drag selection on visible row");

    let list = visual
        .debug_bounds("timeline-list")
        .expect("timeline list bounds");
    visual.simulate_click(
        point(list.origin.x + px(CLEAR_CLICK_INSET_PX), row.center().y),
        Modifiers::none(),
    );
    settle(visual);
    let after_clear = with_main(visual, window, |view, _, cx| {
        view.timeline_has_selection(cx)
    });
    assert!(!after_clear, "expected click outside to clear selection");
    let _ = draw_steady_frame(visual, window);
    assert_row_positions_shared(visual, window, "selection clear");
}

fn drag_thumb_to_middle(visual: &mut VisualTestContext) {
    let (bar, thumb) = bar_and_thumb(visual);
    visual.simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(visual);
    let mid_y = bar.origin.y + px(bar.size.height.as_f32() * MIDDLE_TRACK_FRACTION);
    visual.simulate_mouse_move(
        point(thumb.center().x, mid_y),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    settle(visual);
    visual.simulate_mouse_up(
        point(px(OUTSIDE_X), px(OUTSIDE_Y)),
        MouseButton::Left,
        Modifiers::default(),
    );
    settle(visual);
}

#[gpui::test]
fn frame_work_in_middle_link_hints_and_selection_clear(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    open_thread(
        &mut visual,
        window,
        make_thread_data(SMALL_THREAD_ID, SMALL_ROW_COUNT, false),
    );
    let small_end = draw_steady_frame(&mut visual, window);

    open_thread(
        &mut visual,
        window,
        make_thread_data(LARGE_THREAD_ID, LARGE_ROW_COUNT, false),
    );
    drag_thumb_to_middle(&mut visual);
    let large_mid = draw_steady_frame(&mut visual, window);
    assert_eq!(large_mid.rows_visited, 0);
    assert_eq!(large_mid.run_lookups, 0);
    assert_eq!(large_mid.link_sources_checked, 0);
    assert_row_positions_shared(&mut visual, window, "large middle");
    assert!(large_mid.rows_rendered < MAX_VISIBLE_ROWS_RENDERED);
    assert!(
        large_mid.rows_rendered.abs_diff(small_end.rows_rendered) <= MIDDLE_RENDERED_ROW_TOLERANCE,
        "middle rows_rendered={} vs small_end={}",
        large_mid.rows_rendered,
        small_end.rows_rendered
    );

    for (thread_id, count) in [
        (LINK_SMALL_THREAD_ID, SMALL_ROW_COUNT),
        (LINK_LARGE_THREAD_ID, LARGE_ROW_COUNT),
    ] {
        open_thread(&mut visual, window, link_thread_data(thread_id, count));
        check_link_hover_and_focus(&mut visual, window);
    }
    for (thread_id, count) in [
        (SELECT_SMALL_THREAD_ID, SMALL_ROW_COUNT),
        (SELECT_LARGE_THREAD_ID, LARGE_ROW_COUNT),
    ] {
        open_thread(&mut visual, window, selection_thread_data(thread_id, count));
        check_selection_clear(&mut visual, window, count);
    }
}
