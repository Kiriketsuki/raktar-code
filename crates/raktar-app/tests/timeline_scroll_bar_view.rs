//! GPUI window tests for the timeline scroll bar of spec 08 B66, A35 and spec 11 B25 to B33.

mod support;

use std::collections::HashSet;
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Context, Modifiers, MouseButton, Pixels, TestAppContext,
    VisualTestContext, Window, point, px, size,
};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::message_text_model::PARSE_MIN_INTERVAL;
use raktar_app::route_view::{
    CatalogData, ItemOverride, ItemOverrides, ProjectRow, Route, ThreadData, ThreadRow,
};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::theme::{
    SCROLL_BAR_HIT_WIDTH, SCROLL_BAR_WIDTH, SCROLL_THUMB_MIN_HEIGHT, TOP_BAR_HEIGHT,
};
use raktar_app::timeline_history::{HistoryLoadPort, HistoryLoadRequest, HistoryPageOutcome};
use raktar_app::timeline_view::TIMELINE_SCROLL_BAR_ID;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};

const PIXEL_TOLERANCE: f32 = 1.0;
const SETTLE_FRAME_LIMIT: usize = 8;
const WINDOW_WIDTH: f32 = 900.0;
const WINDOW_HEIGHT: f32 = 500.0;
const SHORT_ROW_COUNT: usize = 1;
const LONG_ROW_COUNT: usize = 32;
const STREAM_BASE_ROWS: usize = 30;
const STREAM_PARAGRAPH_COUNT: usize = 30;
const HISTORY_INITIAL_START: usize = 21;
const HISTORY_INITIAL_END: usize = 50;
const HISTORY_OLDER_START: usize = 1;
const HISTORY_OLDER_END: usize = 20;
const STREAM_ROW_ORDINAL: u64 = 31;
const AFTER_STREAM_ORDINAL: u64 = 32;
const RUNNING_RUN_ORDINAL: u64 = 2;
const QUEUED_RUN_ORDINAL: u64 = 3;
const MAX_TAB_STEPS: usize = 80;
const DRAG_NUDGE_PX: f32 = 40.0;
const PAST_TOP_Y: f32 = -40.0;
const WIGGLE_TOP_Y: f32 = -20.0;
const AT_TOP_Y: f32 = 0.0;
const OUTSIDE_X: f32 = 2000.0;
const OUTSIDE_Y: f32 = 2000.0;
const TIMELINE_HIT_ID: &str = "scroll-bar-timeline-hit";
const TIMELINE_THUMB_ID: &str = "scroll-bar-timeline-thumb";
const SCROLL_TO_END_ID: &str = "timeline-scroll-to-end";
const COMPOSER_FIELD_ID: &str = "text-field";
const ENV_ID: &str = "env-1";
const THREAD_ONE: &str = "t1";
const THREAD_TWO: &str = "t2";
const TIMESTAMP: &str = "2026-12-24T12:00:00Z";
const PAGE_ONE_TOKEN: &str = "p1";
const PAGE_TWO_TOKEN: &str = "p2";
const SCROLL_BAR_ROLE: &str = "ScrollBar";
const ROW_PREFIX: &str = "timeline-row-";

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

fn thread_route(thread_id: &str) -> Route {
    Route::Thread {
        environment_id: ENV_ID.to_string(),
        thread_id: thread_id.to_string(),
    }
}

fn catalog_with(thread_ids: &[&str]) -> CatalogData {
    let threads: Vec<ThreadRow> = thread_ids
        .iter()
        .map(|thread_id| ThreadRow {
            thread_id: (*thread_id).to_string(),
            project_id: "p1".to_string(),
            title: (*thread_id).to_string(),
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

fn message(
    thread_id: &str,
    item_id: &str,
    run_id: &str,
    role: &str,
    ordinal: u64,
    status: &str,
    text: &str,
) -> Value {
    json!({
        "item_id": item_id,
        "thread_id": thread_id,
        "run_id": run_id,
        "ordinal": ordinal,
        "type": "message",
        "status": status,
        "body": {
            "role": role,
            "maker": "user",
            "text": text,
            "created_at": TIMESTAMP
        },
        "updated_at": TIMESTAMP
    })
}

fn user_items(thread_id: &str, prefix: &str, range: RangeInclusive<usize>) -> Vec<Value> {
    range
        .map(|ordinal| {
            let text = format!("Row {ordinal} line one\nRow {ordinal} line two");
            message(
                thread_id,
                &format!("{prefix}{ordinal}"),
                "r1",
                "user",
                ordinal as u64,
                "completed",
                &text,
            )
        })
        .collect()
}

fn run_json(
    thread_id: &str,
    run_id: &str,
    ordinal: u64,
    msg_id: &str,
    status: &str,
    queued_text: Option<&str>,
) -> Value {
    let mut run = json!({
        "run_id": run_id, "thread_id": thread_id, "ordinal": ordinal,
        "user_message_id": msg_id, "status": status, "provider": "local",
        "model": "m1", "requested_at": TIMESTAMP, "started_at": null,
        "completed_at": null, "on_hold": false
    });
    if let Some(text) = queued_text {
        run["queued_message"] = json!({
            "message_id": msg_id, "maker": "user", "text": text, "created_at": TIMESTAMP
        });
    }
    run
}

fn plain_thread(thread_id: &str, revision: u64, count: usize) -> ThreadData {
    thread_data(
        thread_id,
        revision,
        vec![],
        user_items(thread_id, "u", 1..=count),
        false,
        None,
    )
}

fn history_queue_thread() -> ThreadData {
    let runs = vec![
        run_json(
            THREAD_ONE,
            "r2",
            RUNNING_RUN_ORDINAL,
            "u32",
            "running",
            None,
        ),
        run_json(
            THREAD_ONE,
            "r3",
            QUEUED_RUN_ORDINAL,
            "qm1",
            "queued",
            Some("queued note"),
        ),
    ];
    thread_data(
        THREAD_ONE,
        1,
        runs,
        user_items(THREAD_ONE, "u", 1..=LONG_ROW_COUNT),
        true,
        Some(PAGE_ONE_TOKEN),
    )
}

fn finish_older_page(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    request_id: u64,
) -> bool {
    with_main(visual, window, |view, _window, cx| {
        view.finish_timeline_history_load(
            request_id,
            THREAD_ONE,
            PAGE_ONE_TOKEN,
            Ok(HistoryPageOutcome {
                items: user_items(THREAD_ONE, "m", HISTORY_OLDER_START..=HISTORY_OLDER_END),
                next_cursor: Some(PAGE_TWO_TOKEN.to_string()),
                has_older_items: true,
            }),
            cx,
        )
    })
}

fn thread_data(
    thread_id: &str,
    revision: u64,
    runs: Vec<Value>,
    items: Vec<Value>,
    has_older_items: bool,
    older_page_token: Option<&str>,
) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": thread_id, "title": thread_id},
        "runs": runs,
        "pending_requests": [],
        "items": items,
        "has_older_items": has_older_items,
        "older_page_token": older_page_token
    });
    ThreadData {
        environment_id: Some(ENV_ID.to_string()),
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

fn open_thread(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    catalog: CatalogData,
    data: ThreadData,
    port: Option<RecordingPort>,
) {
    let thread_id = data.thread_id.clone();
    with_main(visual, window, |view, window, cx| {
        if let Some(installed) = port {
            view.set_timeline_history_port(Box::new(installed), cx);
        }
        view.open_route(thread_route(&thread_id), window, cx);
        view.apply_catalog_data(catalog, cx);
        view.apply_shell_event(support::connected_snapshot(ENV_ID), Duration::ZERO, cx);
        view.apply_thread_data(Some(data), cx);
        view.poll_at(Duration::ZERO, cx);
    });
    settle(visual);
}

fn apply_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, data: ThreadData) {
    with_main(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(data), cx);
    });
    settle(visual);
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

fn top_visible_row(
    visual: &mut VisualTestContext,
    prefix: &str,
    range: RangeInclusive<usize>,
    bottom_limit: f32,
) -> (String, f32) {
    range
        .filter_map(|index| {
            let selector = format!("{ROW_PREFIX}{prefix}{index}");
            support::bounds_of(visual, &selector).map(|bounds| (selector, bounds))
        })
        .filter(|(_, bounds)| {
            bounds.origin.y.as_f32() >= TOP_BAR_HEIGHT - PIXEL_TOLERANCE
                && bounds.bottom().as_f32() <= bottom_limit + PIXEL_TOLERANCE
        })
        .min_by(|(_, left), (_, right)| left.origin.y.as_f32().total_cmp(&right.origin.y.as_f32()))
        .map(|(selector, bounds)| (selector, bounds.origin.y.as_f32()))
        .expect("visible top row")
}

fn grab_thumb(visual: &mut VisualTestContext) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let (bar, thumb) = bar_and_thumb(visual);
    visual.simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::default());
    settle(visual);
    (bar, thumb)
}

fn drag_to_y(visual: &mut VisualTestContext, x: Pixels, y: Pixels) {
    visual.simulate_mouse_move(point(x, y), Some(MouseButton::Left), Modifiers::default());
    settle(visual);
}

fn release_outside(visual: &mut VisualTestContext) {
    visual.simulate_mouse_up(
        point(px(OUTSIDE_X), px(OUTSIDE_Y)),
        MouseButton::Left,
        Modifiers::default(),
    );
    settle(visual);
}

fn focused_element_id(tree_json: &str) -> Option<String> {
    let root: Value = serde_json::from_str(tree_json).ok()?;
    let focus_key = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(focus_key)?
        .get("element_id")?
        .as_str()
        .map(|raw| support::normalize_element_id(raw).to_string())
}

fn assert_bar_a11y_role(visual: &mut VisualTestContext) {
    let raw = support::a11y_tree(visual);
    assert!(
        raw.contains("\"role\": \"ScrollBar\""),
        "expected ScrollBar role in a11y tree"
    );
    let root: Value = serde_json::from_str(&raw).expect("parse a11y json");
    let role = root
        .get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|nodes| nodes.values())
        .find(|node| {
            node.get("element_id")
                .and_then(Value::as_str)
                .map(support::normalize_element_id)
                == Some(TIMELINE_HIT_ID)
        })
        .and_then(|node| node.pointer("/aria/role"))
        .and_then(Value::as_str);
    assert_eq!(role, Some(SCROLL_BAR_ROLE));
}

fn assert_bar_is_not_tab_stop(visual: &mut VisualTestContext) {
    let mut seen = HashSet::new();
    for _ in 0..MAX_TAB_STEPS {
        support::press(visual, "tab");
        settle(visual);
        let tree = support::a11y_tree(visual);
        if let Some(focused) = focused_element_id(&tree) {
            assert_ne!(focused, TIMELINE_SCROLL_BAR_ID);
            assert_ne!(focused, TIMELINE_HIT_ID);
            assert_ne!(focused, TIMELINE_THUMB_ID);
            if !seen.insert(focused) {
                return;
            }
        }
    }
}

fn streaming_base() -> ThreadData {
    let mut items = user_items(THREAD_ONE, "u", 1..=STREAM_BASE_ROWS);
    items.push(message(
        THREAD_ONE,
        "a31",
        "r2",
        "assistant",
        STREAM_ROW_ORDINAL,
        "running",
        "stream 1",
    ));
    let runs = vec![run_json(
        THREAD_ONE,
        "r2",
        RUNNING_RUN_ORDINAL,
        "u30",
        "running",
        None,
    )];
    thread_data(THREAD_ONE, 1, runs, items, false, None)
}

fn stream_paragraphs(count: usize) -> String {
    (1..=count)
        .map(|index| format!("stream paragraph {index}"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn stream_override(base: &ThreadData, revision: u64, text: &str) -> ThreadData {
    let item = message(
        THREAD_ONE,
        "a31",
        "r2",
        "assistant",
        STREAM_ROW_ORDINAL,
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
    settle(visual);
}

fn data_after_stream_and_queue(grown: &str) -> ThreadData {
    let mut items = user_items(THREAD_ONE, "u", 1..=STREAM_BASE_ROWS);
    items.push(message(
        THREAD_ONE,
        "a31",
        "r2",
        "assistant",
        STREAM_ROW_ORDINAL,
        "running",
        grown,
    ));
    items.push(message(
        THREAD_ONE,
        "u32",
        "r3",
        "user",
        AFTER_STREAM_ORDINAL,
        "completed",
        "after stream",
    ));
    let runs = vec![
        run_json(
            THREAD_ONE,
            "r2",
            RUNNING_RUN_ORDINAL,
            "u30",
            "running",
            None,
        ),
        run_json(
            THREAD_ONE,
            "r3",
            QUEUED_RUN_ORDINAL,
            "qm1",
            "queued",
            Some("queued note"),
        ),
    ];
    thread_data(THREAD_ONE, 3, runs, items, false, None)
}

fn assert_view_and_thumb_steady(
    visual: &mut VisualTestContext,
    top_selector: &str,
    top_y: f32,
    thumb_y: f32,
    thumb_h: f32,
    stage: &str,
) {
    let row = support::bounds_of(visual, top_selector).expect("anchor row still visible");
    assert_close(&format!("top row y {stage}"), row.origin.y.as_f32(), top_y);
    let (_, thumb) = bar_and_thumb(visual);
    assert_close(
        &format!("thumb y {stage}"),
        thumb.origin.y.as_f32(),
        thumb_y,
    );
    assert_close(
        &format!("thumb height {stage}"),
        thumb.size.height.as_f32(),
        thumb_h,
    );
}

// Check visibility, size, role and Tab stop rules. Spec 08 B66, A35.
#[gpui::test]
fn b66_a35_timeline_bar_hides_when_short_shows_when_long_no_tab_stop_and_role(
    cx: &mut TestAppContext,
) {
    let (window, mut visual) = open_window(cx);
    let short = plain_thread(THREAD_ONE, 1, SHORT_ROW_COUNT);
    open_thread(
        &mut visual,
        window,
        catalog_with(&[THREAD_ONE]),
        short,
        None,
    );
    assert!(visual.debug_bounds(TIMELINE_SCROLL_BAR_ID).is_none());

    apply_thread(
        &mut visual,
        window,
        plain_thread(THREAD_ONE, 2, LONG_ROW_COUNT),
    );
    let (bar, thumb) = bar_and_thumb(&mut visual);
    assert_close("bar width", bar.size.width.as_f32(), SCROLL_BAR_HIT_WIDTH);
    assert_close("thumb width", thumb.size.width.as_f32(), SCROLL_BAR_WIDTH);
    assert!(
        thumb.size.height.as_f32() >= SCROLL_THUMB_MIN_HEIGHT,
        "thumb height {} < {}",
        thumb.size.height.as_f32(),
        SCROLL_THUMB_MIN_HEIGHT
    );
    assert_bar_a11y_role(&mut visual);
    assert_bar_is_not_tab_stop(&mut visual);
}

// Check dragging with header, rows and queue tail. Spec 08 B66 and spec 11 B27 to B29.
#[gpui::test]
fn b66_b27_b28_b29_timeline_drag_with_header_rows_and_tail_stops_and_starts_follow(
    cx: &mut TestAppContext,
) {
    let (window, mut visual) = open_window(cx);
    let data = history_queue_thread();
    open_thread(
        &mut visual,
        window,
        catalog_with(&[THREAD_ONE]),
        data,
        Some(RecordingPort::default()),
    );
    assert!(visual.debug_bounds(SCROLL_TO_END_ID).is_none());
    let bottom = composer_top(&mut visual);
    let (before_id, before_y) = top_visible_row(&mut visual, "u", 1..=LONG_ROW_COUNT, bottom);
    let (bar, thumb) = grab_thumb(&mut visual);
    assert!(is_dragging(&mut visual, window));
    let grab_row = support::bounds_of(&mut visual, &before_id).expect("row after grab");
    assert_close("top row y after grab", grab_row.origin.y.as_f32(), before_y);

    let mid_y = bar.origin.y + px(bar.size.height.as_f32() / 2.0);
    drag_to_y(&mut visual, thumb.center().x, mid_y);
    assert!(visual.debug_bounds(SCROLL_TO_END_ID).is_some());
    drag_to_y(&mut visual, thumb.center().x, bar.bottom());
    assert!(visual.debug_bounds(SCROLL_TO_END_ID).is_none());
    release_outside(&mut visual);
    assert!(!is_dragging(&mut visual, window));
}

// Check stream growth and queued items keep view and thumb steady during drag. Spec 08 B66.
#[gpui::test]
fn b66_new_text_and_queue_item_during_drag_move_neither_view_nor_thumb(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let base = streaming_base();
    open_thread(
        &mut visual,
        window,
        catalog_with(&[THREAD_ONE]),
        base.clone(),
        None,
    );
    let (bar, thumb) = grab_thumb(&mut visual);
    let mid_y = bar.origin.y + px(bar.size.height.as_f32() / 2.0);
    drag_to_y(&mut visual, thumb.center().x, mid_y);
    let bottom = composer_top(&mut visual);
    let (top_id, top_y) = top_visible_row(&mut visual, "u", 1..=STREAM_BASE_ROWS, bottom);
    let (_, held_thumb) = bar_and_thumb(&mut visual);
    let held_y = held_thumb.origin.y.as_f32();
    let held_h = held_thumb.size.height.as_f32();

    let grown = stream_paragraphs(STREAM_PARAGRAPH_COUNT);
    grow_stream(&mut visual, window, stream_override(&base, 2, &grown));
    assert_view_and_thumb_steady(&mut visual, &top_id, top_y, held_y, held_h, "after stream");
    apply_thread(&mut visual, window, data_after_stream_and_queue(&grown));
    assert_view_and_thumb_steady(&mut visual, &top_id, top_y, held_y, held_h, "after queue");
    release_outside(&mut visual);
    assert!(!is_dragging(&mut visual, window));
}

// Check upper-end drag loads one page and keeps view steady. Spec 08 B66, spec 11 B31, B33.
#[gpui::test]
fn b66_b31_b33_drag_to_upper_end_loads_one_page_and_view_stays(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let port = RecordingPort::default();
    let initial = thread_data(
        THREAD_ONE,
        1,
        vec![],
        user_items(THREAD_ONE, "m", HISTORY_INITIAL_START..=HISTORY_INITIAL_END),
        true,
        Some(PAGE_ONE_TOKEN),
    );
    let catalog = catalog_with(&[THREAD_ONE]);
    open_thread(&mut visual, window, catalog, initial, Some(port.clone()));
    let (bar, thumb) = grab_thumb(&mut visual);
    drag_to_y(&mut visual, thumb.center().x, bar.origin.y);
    drag_to_y(&mut visual, thumb.center().x, px(PAST_TOP_Y));
    let requests = port.requests();
    assert_eq!(requests.len(), 1);
    let bottom = composer_top(&mut visual);
    let range = HISTORY_INITIAL_START..=HISTORY_INITIAL_END;
    let (anchor_id, anchor_y) = top_visible_row(&mut visual, "m", range, bottom);
    let (_, top_thumb) = bar_and_thumb(&mut visual);
    let top_thumb_y = top_thumb.origin.y.as_f32();
    assert!(finish_older_page(
        &mut visual,
        window,
        requests[0].request_id
    ));
    settle(&mut visual);
    drag_to_y(&mut visual, thumb.center().x, px(WIGGLE_TOP_Y));
    drag_to_y(&mut visual, thumb.center().x, px(AT_TOP_Y));
    assert_eq!(port.requests().len(), 1);
    let anchor_after = support::bounds_of(&mut visual, &anchor_id).expect("anchor after load");
    assert_close(
        "anchor y after load",
        anchor_after.origin.y.as_f32(),
        anchor_y,
    );
    let (_, final_thumb) = bar_and_thumb(&mut visual);
    assert_close("thumb y at top", final_thumb.origin.y.as_f32(), top_thumb_y);
    // Dragging down after prepend reanchors smoothly downward without jumping up to m1.
    let down_after_prepend = bar.origin.y + px(final_thumb.size.height.as_f32() / 2.0 + 36.0);
    drag_to_y(&mut visual, thumb.center().x, down_after_prepend);
    assert!(
        support::bounds_of(&mut visual, "timeline-row-m1").is_none(),
        "dragging down after prepend must not jump up to m1"
    );
    release_outside(&mut visual);
    assert!(!is_dragging(&mut visual, window));
}

// Check thread change and window deactivation end drag state. Spec 08 B66.
#[gpui::test]
fn b66_thread_change_and_window_deactivation_end_timeline_drag(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let catalog = catalog_with(&[THREAD_ONE, THREAD_TWO]);
    let first = plain_thread(THREAD_ONE, 1, LONG_ROW_COUNT);
    open_thread(&mut visual, window, catalog, first, None);
    let (_, thumb_one) = grab_thumb(&mut visual);
    let nudge_one = thumb_one.center().y - px(DRAG_NUDGE_PX);
    drag_to_y(&mut visual, thumb_one.center().x, nudge_one);
    assert!(is_dragging(&mut visual, window));

    let second = plain_thread(THREAD_TWO, 1, LONG_ROW_COUNT);
    with_main(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route(THREAD_TWO), window, cx);
        view.apply_thread_data(Some(second), cx);
    });
    settle(&mut visual);
    assert!(!is_dragging(&mut visual, window));

    let (_, thumb_two) = grab_thumb(&mut visual);
    let nudge_two = thumb_two.center().y - px(DRAG_NUDGE_PX);
    drag_to_y(&mut visual, thumb_two.center().x, nudge_two);
    assert!(is_dragging(&mut visual, window));
    visual.deactivate_window();
    settle(&mut visual);
    assert!(!is_dragging(&mut visual, window));
}
