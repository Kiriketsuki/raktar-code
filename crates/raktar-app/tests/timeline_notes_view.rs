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
use raktar_app::texts;
use raktar_app::theme::{TIMELINE_MESSAGE_BOX_FRACTION, TOP_BAR_HEIGHT};
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ThreadNote, ThreadPhase};
use serde_json::{Value, json};

const PIXEL_TOLERANCE: f32 = 1.0;
const DRAW_PASSES: usize = 3;
const SETTLE_ATTEMPTS: usize = 8;
const WIDE_WINDOW_WIDTH: f32 = 1600.0;
const WIDE_WINDOW_HEIGHT: f32 = 900.0;
const TALL_WINDOW_WIDTH: f32 = 1000.0;
const TALL_WINDOW_HEIGHT: f32 = 900.0;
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

const LONG_ROW_SELECTORS: [&str; LONG_THREAD_ROWS] = [
    "timeline-row-u1",
    "timeline-row-u2",
    "timeline-row-u3",
    "timeline-row-u4",
    "timeline-row-u5",
    "timeline-row-u6",
    "timeline-row-u7",
    "timeline-row-u8",
    "timeline-row-u9",
    "timeline-row-u10",
    "timeline-row-u11",
    "timeline-row-u12",
    "timeline-row-u13",
    "timeline-row-u14",
    "timeline-row-u15",
    "timeline-row-u16",
    "timeline-row-u17",
    "timeline-row-u18",
    "timeline-row-u19",
    "timeline-row-u20",
    "timeline-row-u21",
    "timeline-row-u22",
    "timeline-row-u23",
    "timeline-row-u24",
    "timeline-row-u25",
    "timeline-row-u26",
    "timeline-row-u27",
    "timeline-row-u28",
    "timeline-row-u29",
    "timeline-row-u30",
];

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

fn thread_data(
    revision: u64,
    note: Option<ThreadNote>,
    runs: Vec<Value>,
    items: Vec<Value>,
) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": "t1", "title": "Alpha"},
        "runs": runs,
        "pending_requests": [],
        "items": items
    });
    ThreadData {
        thread_id: "t1".to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Alpha".to_string()),
        note,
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

fn hover_center(visual: &mut VisualTestContext, bounds: Bounds<Pixels>) {
    visual.simulate_mouse_move(
        bounds.center(),
        None::<gpui::MouseButton>,
        Modifiers::default(),
    );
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

fn queued_data(revision: u64, statuses: [&str; 3], items: Vec<Value>) -> ThreadData {
    thread_data(
        revision,
        None,
        vec![
            run_value("r1", 1, statuses[0]),
            run_value("r2", 2, statuses[1]),
            run_value("r3", 3, statuses[2]),
        ],
        items,
    )
}

fn assert_user_box_geometry(user_row: Bounds<Pixels>, user_box: Bounds<Pixels>) {
    assert_close(
        "user box right edge",
        user_box.right().as_f32(),
        user_row.right().as_f32(),
    );
    assert!(
        user_box.origin.x.as_f32() > user_row.origin.x.as_f32() + PIXEL_TOLERANCE,
        "user box must stand right of row left: box_x={}, row_x={}",
        user_box.origin.x.as_f32(),
        user_row.origin.x.as_f32()
    );
    let max_width = user_row.size.width.as_f32() * TIMELINE_MESSAGE_BOX_FRACTION;
    assert!(
        user_box.size.width.as_f32() <= max_width + PIXEL_TOLERANCE,
        "user box width exceeded limit: width={}, max={max_width}",
        user_box.size.width.as_f32()
    );
    assert_close(
        "user box top edge has no visible name",
        user_box.origin.y.as_f32(),
        user_row.origin.y.as_f32(),
    );
}

fn assert_inside_row(label: &str, inner: Bounds<Pixels>, row: Bounds<Pixels>) {
    assert!(
        inner.origin.y.as_f32() >= row.origin.y.as_f32() - PIXEL_TOLERANCE
            && inner.bottom().as_f32() <= row.bottom().as_f32() + PIXEL_TOLERANCE,
        "{label}: inner_top={}, inner_bottom={}, row_top={}, row_bottom={}",
        inner.origin.y.as_f32(),
        inner.bottom().as_f32(),
        row.origin.y.as_f32(),
        row.bottom().as_f32()
    );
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
    thread_data(1, None, vec![run_value("r2", 2, "running")], items)
}

fn top_visible_row(visual: &mut VisualTestContext, composer_top: f32) -> (&'static str, f32) {
    LONG_ROW_SELECTORS
        .iter()
        .copied()
        .filter_map(|selector| {
            visual
                .debug_bounds(selector)
                .map(|bounds| (selector, bounds))
        })
        .filter(|(_, bounds)| {
            bounds.origin.y.as_f32() >= TOP_BAR_HEIGHT - PIXEL_TOLERANCE
                && bounds.bottom().as_f32() <= composer_top + PIXEL_TOLERANCE
        })
        .min_by(|(_, left), (_, right)| left.origin.y.as_f32().total_cmp(&right.origin.y.as_f32()))
        .map(|(selector, bounds)| (selector, bounds.origin.y.as_f32()))
        .expect("visible top row after scroll up")
}

// Read the answer. Check user box alignment, missing answer box, and hidden names. 11 B9, B11, B46, B47, A13.
#[gpui::test]
fn b47_a13_user_box_right_answer_left_and_no_visible_names(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let data = thread_data(
        1,
        None,
        vec![run_value("r1", 1, "completed")],
        vec![
            message("u1", "r1", "user", 1, "completed", "hello"),
            message("a1", "r1", "assistant", 2, "completed", "answer"),
        ],
    );
    open_thread(&mut visual, window, data);
    visual.simulate_resize(size(px(WIDE_WINDOW_WIDTH), px(WIDE_WINDOW_HEIGHT)));
    draw(&mut visual);
    let user_row = visual.debug_bounds("timeline-row-u1").expect("user row");
    let user_box = visual
        .debug_bounds("timeline-user-box-u1")
        .expect("user box");
    assert_user_box_geometry(user_row, user_box);
    assert!(visual.debug_bounds("timeline-user-box-a1").is_none());
    let answer_row = visual.debug_bounds("timeline-row-a1").expect("answer row");
    let answer_text = visual
        .debug_bounds("timeline-assistant-text-a1")
        .expect("answer text");
    assert_close(
        "answer text left edge",
        answer_text.origin.x.as_f32(),
        answer_row.origin.x.as_f32(),
    );
    assert_close(
        "answer text top edge has no visible name",
        answer_text.origin.y.as_f32(),
        answer_row.origin.y.as_f32(),
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::TIMELINE_USER_HEADING));
    assert!(tree.contains(texts::APP_DISPLAY_NAME));
}

// Read the answer. Check failed and cancelled user messages keep rows and text. 11 A4, B10, E7.
// The status mark text lacks an accessibility role and debug selector today.
#[gpui::test]
fn b10_e7_a4_failed_and_cancelled_user_messages_keep_text(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let data = thread_data(
        1,
        None,
        vec![],
        vec![
            message("u1", "r1", "user", 1, "failed", "failed request"),
            message("u2", "r2", "user", 2, "cancelled", "cancelled request"),
        ],
    );
    open_thread(&mut visual, window, data);
    visual.simulate_resize(size(px(TALL_WINDOW_WIDTH), px(TALL_WINDOW_HEIGHT)));
    draw(&mut visual);
    assert!(visual.debug_bounds("timeline-row-u1").is_some());
    assert!(visual.debug_bounds("timeline-user-box-u1").is_some());
    assert!(visual.debug_bounds("timeline-user-footer-u1").is_some());
    assert!(visual.debug_bounds("timeline-row-u2").is_some());
    assert!(visual.debug_bounds("timeline-user-box-u2").is_some());
    assert!(visual.debug_bounds("timeline-user-footer-u2").is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("failed request"));
    assert!(tree.contains("cancelled request"));
}

// Read the answer. Check queued messages stay hidden until their run starts. 11 A4, B7, E9.
#[gpui::test]
fn b7_e9_a4_queued_message_hides_until_run_starts(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let items = vec![
        message("u1", "r1", "user", 1, "completed", "first"),
        message("u2", "r2", "user", 2, "completed", "waiting first"),
        message("u3", "r3", "user", 3, "completed", "waiting second"),
    ];
    let queued = queued_data(1, ["completed", "queued", "queued"], items.clone());
    open_thread(&mut visual, window, queued);
    visual.simulate_resize(size(px(TALL_WINDOW_WIDTH), px(TALL_WINDOW_HEIGHT)));
    draw(&mut visual);
    assert!(visual.debug_bounds("timeline-row-u1").is_some());
    assert!(visual.debug_bounds("timeline-row-u2").is_none());
    assert!(visual.debug_bounds("timeline-row-u3").is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains("waiting first"));
    assert!(!tree.contains("waiting second"));
    let preparing = queued_data(2, ["completed", "preparing", "queued"], items.clone());
    apply_thread(&mut visual, window, preparing);
    assert!(visual.debug_bounds("timeline-row-u2").is_some());
    assert!(visual.debug_bounds("timeline-row-u3").is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("waiting first"));
    assert!(!tree.contains("waiting second"));
    let running = queued_data(3, ["completed", "completed", "running"], items);
    apply_thread(&mut visual, window, running);
    assert!(visual.debug_bounds("timeline-row-u3").is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("waiting second"));
}

const NON_COMPLETED_SELECTORS: [(&str, &str, &str); 3] = [
    (
        "timeline-row-a2",
        "timeline-empty-response-a2",
        "timeline-time-a2",
    ),
    (
        "timeline-row-a3",
        "timeline-empty-response-a3",
        "timeline-time-a3",
    ),
    (
        "timeline-row-a4",
        "timeline-empty-response-a4",
        "timeline-time-a4",
    ),
];

fn assistant_states_data() -> ThreadData {
    thread_data(
        1,
        None,
        vec![
            run_value("r1", 1, "completed"),
            run_value("r2", 2, "failed"),
            run_value("r3", 3, "interrupted"),
            run_value("r4", 4, "cancelled"),
        ],
        vec![
            message("a1", "r1", "assistant", 1, "completed", ""),
            message("a2", "r2", "assistant", 2, "failed", "failed answer"),
            message("a3", "r3", "assistant", 3, "interrupted", "stopped answer"),
            message("a4", "r4", "assistant", 4, "cancelled", "cancelled answer"),
        ],
    )
}

// Read the answer. Check empty answer note and other assistant end states. 11 A5, B11, B12, B13, E6.
// The note and status mark texts lack accessibility roles today.
#[gpui::test]
fn b11_b12_b13_e6_a5_empty_and_non_completed_assistant_rows(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, assistant_states_data());
    visual.simulate_resize(size(px(TALL_WINDOW_WIDTH), px(TALL_WINDOW_HEIGHT)));
    draw(&mut visual);
    let empty_row = visual.debug_bounds("timeline-row-a1").expect("empty row");
    let empty_note = visual
        .debug_bounds("timeline-empty-response-a1")
        .expect("empty response note");
    assert_inside_row("empty note inside row", empty_note, empty_row);
    hover_center(&mut visual, empty_row);
    assert!(visual.debug_bounds("timeline-copy-a1").is_none());
    for (row_id, empty_id, time_id) in NON_COMPLETED_SELECTORS {
        let bounds = visual.debug_bounds(row_id).expect("assistant row");
        assert!(visual.debug_bounds(empty_id).is_none());
        hover_center(&mut visual, bounds);
        assert!(visual.debug_bounds(time_id).is_none());
    }
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("failed answer"));
    assert!(tree.contains("stopped answer"));
    assert!(tree.contains("cancelled answer"));
}

// Read the answer. Check thread notes show below kept rows. 11 A7, A11, E15, E16, 14 A10.
// The note line text lacks an accessibility role today.
#[gpui::test]
fn a7_a11_14_a10_thread_notes_show_below_kept_rows(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let runs = vec![run_value("r1", 1, "completed")];
    let items = vec![
        message("u1", "r1", "user", 1, "completed", "hello"),
        message("a1", "r1", "assistant", 2, "completed", "answer"),
    ];
    open_thread(
        &mut visual,
        window,
        thread_data(1, None, runs.clone(), items.clone()),
    );
    visual.simulate_resize(size(px(TALL_WINDOW_WIDTH), px(TALL_WINDOW_HEIGHT)));
    draw(&mut visual);
    assert!(visual.debug_bounds("timeline-note").is_none());
    for (index, note) in [ThreadNote::Loading, ThreadNote::Syncing, ThreadNote::Failed]
        .into_iter()
        .enumerate()
    {
        let revision = (index + 2) as u64;
        apply_thread(
            &mut visual,
            window,
            thread_data(revision, Some(note), runs.clone(), items.clone()),
        );
        assert!(visual.debug_bounds("timeline-row-u1").is_some());
        let answer_row = visual.debug_bounds("timeline-row-a1").expect("answer row");
        let note_bounds = visual.debug_bounds("timeline-note").expect("timeline note");
        assert!(
            note_bounds.origin.y.as_f32() >= answer_row.bottom().as_f32() - PIXEL_TOLERANCE,
            "note must sit below rows for {note:?}: note_top={}, answer_bottom={}",
            note_bounds.origin.y.as_f32(),
            answer_row.bottom().as_f32()
        );
        let tree = support::a11y_tree(&mut visual);
        assert!(tree.contains("hello"));
        assert!(tree.contains("answer"));
    }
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
            None,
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
    let after_grow = visual
        .debug_bounds(top_selector)
        .expect("top row after stream growth");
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
            None,
            vec![run_value("r2", 2, "running")],
            items_after_stream(&grown),
        ),
    );
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_some());
    let after_row = visual
        .debug_bounds(top_selector)
        .expect("top row after new row");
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
    open_thread(
        &mut visual,
        window,
        thread_data(1, None, vec![], items.clone()),
    );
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
    apply_thread(&mut visual, window, thread_data(2, None, vec![], updated));
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_none());
    let next_row = visual
        .debug_bounds("timeline-row-u31")
        .expect("new row u31");
    assert_in_viewport("new row after resumed follow", next_row, bottom);
}

// Read the answer. Check an unknown item kind renders no row and keeps known order. 11 A11, E10.
#[gpui::test]
fn e10_a11_unknown_item_kind_skips_row_and_keeps_order(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let unknown = json!({
        "item_id": "unknown-1",
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": 2,
        "type": "future_unknown_widget",
        "status": "completed",
        "body": {"text": "secret widget"},
        "updated_at": "t"
    });
    let data = thread_data(
        1,
        None,
        vec![run_value("r1", 1, "completed")],
        vec![
            message("u1", "r1", "user", 1, "completed", "before unknown"),
            unknown,
            message("a1", "r1", "assistant", 3, "completed", "after unknown"),
        ],
    );
    open_thread(&mut visual, window, data);
    visual.simulate_resize(size(px(TALL_WINDOW_WIDTH), px(TALL_WINDOW_HEIGHT)));
    draw(&mut visual);
    assert!(visual.debug_bounds("timeline-row-unknown-1").is_none());
    let first = visual.debug_bounds("timeline-row-u1").expect("first row");
    let second = visual.debug_bounds("timeline-row-a1").expect("second row");
    assert!(
        second.origin.y.as_f32() >= first.bottom().as_f32() - PIXEL_TOLERANCE,
        "known rows must stay in order: second_top={}, first_bottom={}",
        second.origin.y.as_f32(),
        first.bottom().as_f32()
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("before unknown"));
    assert!(tree.contains("after unknown"));
    assert!(!tree.contains("secret widget"));
}
