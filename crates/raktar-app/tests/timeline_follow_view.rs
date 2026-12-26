mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Context, Modifiers, Pixels, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, Window, point, px, size,
};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::message_text_model::PARSE_MIN_INTERVAL;
use raktar_app::route_view::{
    CatalogData, ItemOverride, ItemOverrides, ProjectRow, Route, ThreadData, ThreadRow,
};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::theme::TOP_BAR_HEIGHT;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};

const PIXEL_TOLERANCE: f32 = 1.0;
const DRAW_PASSES: usize = 3;
const SETTLE_ATTEMPTS: usize = 8;
const SHORT_WINDOW_WIDTH: f32 = 800.0;
const SHORT_WINDOW_HEIGHT: f32 = 500.0;
const SCROLL_POINT_X: f32 = 400.0;
const SCROLL_POINT_Y: f32 = 250.0;
const SCROLL_UP_LINES: f32 = 20.0;
const LONG_THREAD_ROWS: usize = 30;
const STREAM_PARAGRAPH_COUNT: usize = 30;
const LAST_STREAM_BLOCK_SELECTOR: &str = "timeline-row-a31-29";
const STREAM_END_ROW_ORDINAL: u64 = 31;
const AFTER_STREAM_ORDINAL: u64 = 32;
const AFTER_SCROLL_ORDINAL: u64 = 31;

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
    with_main(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    (window, visual)
}

fn draw(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        visual.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        visual.run_until_parked();
    }
}

fn draw_until_selector(visual: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    for _ in 0..SETTLE_ATTEMPTS {
        draw(visual);
        if let Some(bounds) = visual.debug_bounds(selector) {
            return bounds;
        }
    }
    panic!("selector {selector} did not appear after {SETTLE_ATTEMPTS} settle passes");
}

fn with_main(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>),
) {
    visual
        .update_window(window, |root, window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main window");
            view.update(cx, |view, cx| change(view, window, cx));
        })
        .expect("update main window");
}

fn thread_route() -> Route {
    Route::Thread {
        environment_id: "env-1".to_string(),
        thread_id: "t1".to_string(),
    }
}

fn catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Work".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow {
            thread_id: "t1".to_string(),
            project_id: "p1".to_string(),
            title: "Alpha".to_string(),
            retired: false,
            created_at: None,
            last_person_message_at: None,
            ..Default::default()
        }]
        .into(),
    }
}

fn message(id: &str, run_id: &str, role: &str, ordinal: u64, status: &str, text: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": run_id,
        "ordinal": ordinal,
        "type": "message",
        "status": status,
        "body": {"role": role, "maker": "user", "text": text, "created_at": "t"},
        "updated_at": "t2"
    })
}

fn run_value(run_id: &str, ordinal: u64, status: &str) -> Value {
    json!({"run_id": run_id, "ordinal": ordinal, "status": status})
}

fn thread_data(revision: u64, runs: Vec<Value>, items: Vec<Value>) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": "t1", "title": "Alpha"},
        "runs": runs,
        "pending_requests": [],
        "items": items
    });
    ThreadData {
        environment_id: None,
        thread_id: "t1".to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Alpha".to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn open_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, data: ThreadData) {
    with_main(visual, window, |view, window, cx| {
        view.open_route(thread_route(), window, cx);
        view.apply_catalog_data(catalog(), cx);
        view.apply_thread_data(Some(data), cx);
    });
    draw(visual);
}

fn apply_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, data: ThreadData) {
    with_main(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(data), cx);
    });
    draw(visual);
}

fn scroll_up(visual: &mut VisualTestContext) {
    let position = point(px(SCROLL_POINT_X), px(SCROLL_POINT_Y));
    visual.simulate_mouse_move(position, None::<gpui::MouseButton>, Modifiers::default());
    draw(visual);
    visual.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0.0, SCROLL_UP_LINES)),
        ..Default::default()
    });
    draw(visual);
}

fn assert_close(label: &str, actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() <= PIXEL_TOLERANCE,
        "{label}: actual={actual}, expected={expected}, tolerance={PIXEL_TOLERANCE}"
    );
}

fn assert_in_viewport(label: &str, bounds: Bounds<Pixels>, composer_top: f32) {
    let top = bounds.origin.y.as_f32();
    let bottom = bounds.bottom().as_f32();
    assert!(
        top >= TOP_BAR_HEIGHT - PIXEL_TOLERANCE && bottom <= composer_top + PIXEL_TOLERANCE,
        "{label}: row_top={top}, row_bottom={bottom}, top_bar={TOP_BAR_HEIGHT}, composer_top={composer_top}"
    );
}

fn long_user_items(count: usize) -> Vec<Value> {
    (1..=count)
        .map(|n| message(&format!("u{n}"), "r1", "user", n as u64, "completed", "row"))
        .collect()
}

fn stream_paragraphs(count: usize) -> String {
    (1..=count)
        .map(|n| format!("stream {n}"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn streaming_override(base: &ThreadData, revision: u64, text: &str) -> ThreadData {
    let item = message(
        "a31",
        "r2",
        "assistant",
        STREAM_END_ROW_ORDINAL,
        "running",
        text,
    );
    let mut overrides = ItemOverrides::new();
    overrides.insert(Arc::new(ItemOverride {
        item_id: "a31".to_string(),
        item,
    }));
    let mut next = base.clone();
    next.revision = revision;
    next.item_overrides = Some(Arc::new(overrides));
    next
}

fn grow_stream(visual: &mut VisualTestContext, window: AnyWindowHandle, data: ThreadData) {
    with_main(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(data), cx);
    });
    visual.run_until_parked();
    visual.executor().advance_clock(PARSE_MIN_INTERVAL);
    visual.run_until_parked();
    draw(visual);
}

fn items_after_stream(grown: &str) -> Vec<Value> {
    let mut items = long_user_items(LONG_THREAD_ROWS);
    items.push(message(
        "a31",
        "r2",
        "assistant",
        STREAM_END_ROW_ORDINAL,
        "running",
        grown,
    ));
    items.push(message(
        "u32",
        "r3",
        "user",
        AFTER_STREAM_ORDINAL,
        "completed",
        "after stream",
    ));
    items
}

fn composer_top(visual: &mut VisualTestContext) -> f32 {
    visual
        .debug_bounds("text-field")
        .expect("composer field")
        .origin
        .y
        .as_f32()
}

fn streaming_base() -> ThreadData {
    let mut items = long_user_items(LONG_THREAD_ROWS);
    items.push(message(
        "a31",
        "r2",
        "assistant",
        STREAM_END_ROW_ORDINAL,
        "running",
        "stream 1",
    ));
    thread_data(1, vec![run_value("r2", 2, "running")], items)
}

fn top_visible_row(visual: &mut VisualTestContext, composer_top: f32) -> (String, f32) {
    (1..=LONG_THREAD_ROWS)
        .filter_map(|index| {
            let selector = format!("timeline-row-u{index}");
            support::bounds_of(visual, &selector).map(|bounds| (selector, bounds))
        })
        .filter(|(_, bounds)| {
            bounds.origin.y.as_f32() >= TOP_BAR_HEIGHT - PIXEL_TOLERANCE
                && bounds.bottom().as_f32() <= composer_top + PIXEL_TOLERANCE
        })
        .min_by(|(_, left), (_, right)| left.origin.y.as_f32().total_cmp(&right.origin.y.as_f32()))
        .map(|(selector, bounds)| (selector, bounds.origin.y.as_f32()))
        .expect("visible top row after scroll up")
}

// Read the answer. Check follow keeps growing streaming text and new rows in view. 11 A8, B25, B26.
#[gpui::test]
fn b26_a8_follow_on_keeps_streaming_end_in_view(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let base = streaming_base();
    open_thread(&mut visual, window, base.clone());
    visual.simulate_resize(size(px(SHORT_WINDOW_WIDTH), px(SHORT_WINDOW_HEIGHT)));
    draw(&mut visual);
    let bottom = composer_top(&mut visual);
    let grown = stream_paragraphs(STREAM_PARAGRAPH_COUNT);
    grow_stream(&mut visual, window, streaming_override(&base, 2, &grown));
    let end_bounds = draw_until_selector(&mut visual, LAST_STREAM_BLOCK_SELECTOR);
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_none());
    assert_in_viewport("streamed end block", end_bounds, bottom);
    apply_thread(
        &mut visual,
        window,
        thread_data(
            3,
            vec![run_value("r2", 2, "running")],
            items_after_stream(&grown),
        ),
    );
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_none());
    let new_row = visual
        .debug_bounds("timeline-row-u32")
        .expect("new row u32");
    assert_in_viewport("new row after stream", new_row, bottom);
}

// Read the answer. Check released follow keeps the top row steady on growth. 11 A8, B27, B28, E17.
#[gpui::test]
fn b27_e17_a8_follow_off_keeps_top_row_steady_on_growth(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let base = streaming_base();
    open_thread(&mut visual, window, base.clone());
    visual.simulate_resize(size(px(SHORT_WINDOW_WIDTH), px(SHORT_WINDOW_HEIGHT)));
    draw(&mut visual);
    let bottom = composer_top(&mut visual);
    scroll_up(&mut visual);
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_some());
    let (top_selector, top_y_before) = top_visible_row(&mut visual, bottom);
    let grown = stream_paragraphs(STREAM_PARAGRAPH_COUNT);
    grow_stream(&mut visual, window, streaming_override(&base, 2, &grown));
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_some());
    let after_grow =
        support::bounds_of(&mut visual, &top_selector).expect("top row after stream growth");
    assert_close(
        "top row y after stream growth",
        after_grow.origin.y.as_f32(),
        top_y_before,
    );
    apply_thread(
        &mut visual,
        window,
        thread_data(
            3,
            vec![run_value("r2", 2, "running")],
            items_after_stream(&grown),
        ),
    );
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_some());
    let after_row = support::bounds_of(&mut visual, &top_selector).expect("top row after new row");
    assert_close(
        "top row y after new row",
        after_row.origin.y.as_f32(),
        top_y_before,
    );
}

// Read the answer. Check scroll-to-end shows the last row and resumes follow. 11 A8, B28, B29.
#[gpui::test]
fn b28_b29_a8_scroll_to_end_shows_last_row_and_resumes_follow(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let items = long_user_items(LONG_THREAD_ROWS);
    open_thread(&mut visual, window, thread_data(1, vec![], items.clone()));
    visual.simulate_resize(size(px(SHORT_WINDOW_WIDTH), px(SHORT_WINDOW_HEIGHT)));
    draw(&mut visual);
    let bottom = composer_top(&mut visual);
    scroll_up(&mut visual);
    let control = visual
        .debug_bounds("timeline-scroll-to-end")
        .expect("scroll control");
    visual.simulate_click(control.center(), Modifiers::default());
    draw(&mut visual);
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_none());
    let last_row = visual
        .debug_bounds("timeline-row-u30")
        .expect("last row u30");
    assert_in_viewport("last row after scroll-to-end", last_row, bottom);
    let mut updated = items;
    updated.push(message(
        "u31",
        "r1",
        "user",
        AFTER_SCROLL_ORDINAL,
        "completed",
        "new end row",
    ));
    apply_thread(&mut visual, window, thread_data(2, vec![], updated));
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_none());
    let next_row = visual
        .debug_bounds("timeline-row-u31")
        .expect("new row u31");
    assert_in_viewport("new row after resumed follow", next_row, bottom);
}
