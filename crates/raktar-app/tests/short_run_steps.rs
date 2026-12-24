mod support;

use support::composer::*;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Background, Bounds, Modifiers, MouseButton, Pixels, Quad, ScrollDelta,
    ScrollEvent, TestAppContext, VisualTestContext, point, px, rgb, size,
};
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ProjectRow, ThreadRow};
use raktar_app::letter_tile::letter_tile;
use raktar_app::main_window::open_main_window;
use raktar_app::route_view::{Route, ThreadData};
use raktar_app::stop_host::StopCall;
use raktar_app::theme::{
    LETTER_TILE_COLORS, LETTER_TILE_RADIUS, LETTER_TILE_SIZE, TOP_BAR_HEIGHT, letter_tile_color,
};
use raktar_app::tool_row_texts;
use raktar_app::tool_rows::ToolRowKind;
use raktar_client::{CatalogPhase, EmergencyStopInput, StopThreadInput, ThreadPhase};
use serde_json::{Value, json};

const PIXEL_TOLERANCE: f32 = 1.0;
const DRAW_PASSES: usize = 3;
const SCROLL_PASSES: usize = 12;
const SHORT_WINDOW_WIDTH: f32 = 900.0;
const SHORT_WINDOW_HEIGHT: f32 = 400.0;
const SCROLL_POINT_X: f32 = 500.0;
const SCROLL_POINT_Y: f32 = 180.0;
const SCROLL_UP_LINES: f32 = 20.0;
const RUN_ID: &str = "r1";
const PROJECT_TITLE: &str = "Harbor Notes";
const PROJECT_TITLE_VARIANT: &str = "  harbor notes  ";
const PROJECT_SIGNS: &str = "HN";
const THREAD_TITLE: &str = "Release plan";
const TIMESTAMP: &str = "2026-12-23T18:00:00Z";
const GROUP_FOLD_SELECTOR: &str = "timeline-fold-row-fold:group:r1:tool-1";
const INTERRUPTED_ROW_SELECTOR: &str = "timeline-tool-row-run-stop:r1";
const SIX_TOOL_COUNT: usize = 6;
const OVERFLOW_TOOL_COUNT: usize = 30;

const SIX_TOOLS: [(&str, &str, &str, &str); SIX_TOOL_COUNT] = [
    (
        "tool-1",
        "command",
        "Run check command",
        "timeline-tool-row-tool-1",
    ),
    (
        "tool-2",
        "file_read",
        "Read harbor notes",
        "timeline-tool-row-tool-2",
    ),
    (
        "tool-3",
        "file_change",
        "Edit harbor notes",
        "timeline-tool-row-tool-3",
    ),
    (
        "tool-4",
        "search",
        "Find harbor token",
        "timeline-tool-row-tool-4",
    ),
    (
        "tool-5",
        "web_search",
        "Query harbor docs",
        "timeline-tool-row-tool-5",
    ),
    (
        "tool-6",
        "other_tool",
        "Sync harbor index",
        "timeline-tool-row-tool-6",
    ),
];

const FIRST_OVERFLOW_SELECTOR: &str = "timeline-tool-row-tool-1";
const LAST_OVERFLOW_SELECTOR: &str = "timeline-tool-row-tool-30";

#[derive(Default)]
struct RecordingStopCall {
    stops: Mutex<Vec<(String, StopThreadInput)>>,
}

impl RecordingStopCall {
    fn stops(&self) -> Vec<(String, StopThreadInput)> {
        self.stops.lock().expect("stops lock").clone()
    }
}

impl StopCall for RecordingStopCall {
    fn start_stop(&self, command_id: String, input: StopThreadInput) {
        self.stops
            .lock()
            .expect("stops lock")
            .push((command_id, input));
    }

    fn start_emergency_stop(&self, _command_id: String, _input: EmergencyStopInput) {}
}

struct LogicalRect {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

impl LogicalRect {
    fn from_quad(quad: &Quad, scale_factor: f32) -> Self {
        Self {
            left: quad.bounds.origin.x.as_f32() / scale_factor,
            top: quad.bounds.origin.y.as_f32() / scale_factor,
            width: quad.bounds.size.width.as_f32() / scale_factor,
            height: quad.bounds.size.height.as_f32() / scale_factor,
        }
    }

    fn right(&self) -> f32 {
        self.left + self.width
    }

    fn bottom(&self) -> f32 {
        self.top + self.height
    }
}

fn assert_close(label: &str, actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() <= PIXEL_TOLERANCE,
        "{label}: actual={actual}, expected={expected}, tolerance={PIXEL_TOLERANCE}"
    );
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
}

fn catalog_with_project(project_title: &str, run_status: Option<&str>) -> CatalogData {
    let mut thread = ThreadRow::plain(THREAD_ID, PROJECT_ID, THREAD_TITLE);
    if let Some(status) = run_status {
        thread.presented_run = Some(PresentedRunRow {
            run_id: RUN_ID.to_string(),
            status: status.to_string(),
            ..PresentedRunRow::default()
        });
    }
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: project_title.to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![thread].into(),
    }
}

fn run_projection(status: &str, stopped_by: Option<&str>, items: Vec<Value>) -> Value {
    let mut run = json!({
        "run_id": RUN_ID,
        "thread_id": THREAD_ID,
        "ordinal": 1,
        "user_message_id": "u1",
        "status": status,
        "provider": "fake",
        "model": "model",
        "requested_at": TIMESTAMP,
        "started_at": null,
        "completed_at": null,
        "on_hold": false
    });
    if let Some(actor) = stopped_by {
        run["stopped_by"] = json!(actor);
    }
    json!({
        "thread": {"thread_id": THREAD_ID, "title": THREAD_TITLE, "status": status},
        "runs": [run],
        "pending_requests": [],
        "items": items
    })
}

fn thread_data_rev(revision: u64, projection: Value) -> ThreadData {
    ThreadData {
        thread_id: THREAD_ID.to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some(THREAD_TITLE.to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn tool_item(item_id: &str, ordinal: u64, wire_type: &str, title: &str) -> Value {
    json!({
        "item_id": item_id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": wire_type,
        "status": "running",
        "body": {
            "title": title,
            "created_at": TIMESTAMP
        },
        "updated_at": TIMESTAMP
    })
}

fn assistant_item(item_id: &str, ordinal: u64, text: &str) -> Value {
    json!({
        "item_id": item_id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "assistant",
            "maker": "agent",
            "text": text,
            "created_at": TIMESTAMP
        },
        "updated_at": TIMESTAMP
    })
}

fn open_thread_with_project(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    project_title: &str,
    run_status: Option<&str>,
    projection: Value,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
    let catalog = catalog_with_project(project_title, run_status);
    with_main_view(visual, window, |view, window, cx| {
        view.apply_catalog_data(catalog, cx);
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    support::draw(visual);
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data_rev(1, projection)), cx);
    });
    support::activate(visual);
    draw_settled(visual);
}

fn reopen_window(cx: &mut TestAppContext, dir: &TempDir) -> (AnyWindowHandle, VisualTestContext) {
    install_runtime(cx, raktar_app::storage::FileStateStore::new(dir.path()));
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    draw_settled(&mut visual);
    (window, visual)
}

fn top_bar_tile_candidates(visual: &mut VisualTestContext) -> (Bounds<Pixels>, Vec<(Quad, f32)>) {
    let drag = visual
        .debug_bounds("top-bar-drag")
        .expect("top bar drag bounds");
    let (quads, scale_factor) = visual.update(|window, _| {
        let scale = window.scale_factor();
        (window.painted_quads(), scale)
    });
    let drag_left = drag.left().as_f32();
    let drag_right = drag.right().as_f32();
    let candidates = quads
        .into_iter()
        .filter(|quad| {
            let rect = LogicalRect::from_quad(quad, scale_factor);
            let inside_x = rect.left >= drag_left - PIXEL_TOLERANCE
                && rect.right() <= drag_right + PIXEL_TOLERANCE;
            let inside_y =
                rect.top >= -PIXEL_TOLERANCE && rect.bottom() <= TOP_BAR_HEIGHT + PIXEL_TOLERANCE;
            let right_size = (rect.width - LETTER_TILE_SIZE).abs() <= PIXEL_TOLERANCE
                && (rect.height - LETTER_TILE_SIZE).abs() <= PIXEL_TOLERANCE;
            inside_x && inside_y && right_size
        })
        .map(|quad| (quad, scale_factor))
        .collect();
    (drag, candidates)
}

fn find_tile_quad(
    visual: &mut VisualTestContext,
    expected_bg: Background,
) -> (Bounds<Pixels>, Quad, f32) {
    let (drag, candidates) = top_bar_tile_candidates(visual);
    let matching: Vec<(Quad, f32)> = candidates
        .iter()
        .filter(|(quad, _)| quad.background == expected_bg)
        .copied()
        .collect();
    assert!(
        !matching.is_empty(),
        "expected a tile quad matching {expected_bg:?} in top bar {drag:?}, found none among {} candidates",
        candidates.len()
    );
    // GPUI splits a rounded background into one interior quad and four border strips with identical bounds.
    let tile_bounds = matching[0].0.bounds;
    assert!(
        matching.iter().all(|(quad, _)| quad.bounds == tile_bounds),
        "expected one tile location in top bar {drag:?}, found multiple bounds among {} matching quads",
        matching.len()
    );
    let (quad, scale_factor) = matching
        .iter()
        .copied()
        .find(|(quad, _)| quad.corner_radii.top_left.as_f32() > 0.0)
        .expect("rounded corner strip quad for letter tile");
    (drag, quad, scale_factor)
}

fn assert_tile_corners(quad: &Quad, scale_factor: f32) {
    let corners = quad.corner_radii;
    assert_close(
        "tile top-left radius",
        corners.top_left.as_f32() / scale_factor,
        LETTER_TILE_RADIUS,
    );
    assert_close(
        "tile top-right radius",
        corners.top_right.as_f32() / scale_factor,
        LETTER_TILE_RADIUS,
    );
    assert_close(
        "tile bottom-right radius",
        corners.bottom_right.as_f32() / scale_factor,
        LETTER_TILE_RADIUS,
    );
    assert_close(
        "tile bottom-left radius",
        corners.bottom_left.as_f32() / scale_factor,
        LETTER_TILE_RADIUS,
    );
}

fn click_selector(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    draw_settled(visual);
}

fn scroll_up_once(visual: &mut VisualTestContext) {
    let position = point(px(SCROLL_POINT_X), px(SCROLL_POINT_Y));
    visual.simulate_mouse_move(position, None::<MouseButton>, Modifiers::default());
    support::draw(visual);
    visual.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0.0, SCROLL_UP_LINES)),
        ..Default::default()
    });
    draw_settled(visual);
}

fn overflow_tool_items() -> Vec<Value> {
    let mut items = vec![user_item("u1", "Run many tools")];
    for index in 0..OVERFLOW_TOOL_COUNT {
        let (_, wire_type, _, _) = SIX_TOOLS[index % SIX_TOOL_COUNT];
        let id = format!("tool-{}", index + 1);
        let title = format!("Tool row {}", index + 1);
        items.push(tool_item(&id, (index + 2) as u64, wire_type, &title));
    }
    items
}

// Add a project. Top bar draws letter tile before the project name. 07 B34, B37, B40, A17.
#[gpui::test]
fn step_12_top_bar_draws_letter_tile_before_project_name(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "step-12-tile", |_| {});
    let tile = letter_tile(PROJECT_TITLE);
    assert_eq!(tile.signs, PROJECT_SIGNS);
    let expected_bg = Background::from(rgb(letter_tile_color(tile.color_index)));
    open_thread_with_project(
        &mut visual,
        window,
        PROJECT_TITLE,
        None,
        run_projection("completed", None, vec![user_item("u1", "hello")]),
    );
    let project_title = with_main_view(&mut visual, window, |view, _window, cx| {
        view.top_bar_content(cx).project_title
    });
    assert_eq!(project_title.as_deref(), Some(PROJECT_TITLE));
    let (drag, quad, scale_factor) = find_tile_quad(&mut visual, expected_bg);
    let rect = LogicalRect::from_quad(&quad, scale_factor);
    assert_close("tile width", rect.width, LETTER_TILE_SIZE);
    assert_close("tile height", rect.height, LETTER_TILE_SIZE);
    assert_tile_corners(&quad, scale_factor);
    assert_close(
        "tile sits at left edge of top bar",
        rect.left,
        drag.left().as_f32(),
    );
    let space_right = drag.right().as_f32() - rect.right();
    assert!(
        space_right > 0.0,
        "tile leaves room on its right for project title: tile_right={}, drag_right={}",
        rect.right(),
        drag.right().as_f32()
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains(PROJECT_SIGNS));
}

// Add a project. Top bar hides the letter tile when no project is open. 07 B34, A17.
#[gpui::test]
fn step_12_top_bar_draws_no_letter_tile_without_project(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "step-12-no-tile", |_| {});
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
        view.apply_catalog_data(CatalogData::default(), cx);
        view.open_route(Route::Home, window, cx);
    });
    draw_settled(&mut visual);
    let project_title = with_main_view(&mut visual, window, |view, _window, cx| {
        view.top_bar_content(cx).project_title
    });
    assert!(project_title.is_none());
    let (drag, candidates) = top_bar_tile_candidates(&mut visual);
    let palette_hits: Vec<Background> = candidates
        .iter()
        .map(|(quad, _)| quad.background)
        .filter(|bg| {
            LETTER_TILE_COLORS
                .iter()
                .any(|color| Background::from(rgb(*color)) == *bg)
        })
        .collect();
    assert!(
        palette_hits.is_empty(),
        "no tile quad should draw on home route inside {drag:?}, found {palette_hits:?}"
    );
}

// Close and start again. Letter tile keeps its colour after restart and case normalization. 07 B39, A17.
#[gpui::test]
fn step_32_letter_tile_keeps_same_colour_after_restart(cx: &mut TestAppContext) {
    let expected = Background::from(rgb(letter_tile_color(
        letter_tile(PROJECT_TITLE).color_index,
    )));
    let (dir, window, mut visual) = open_window(cx, "step-32-restart", |_| {});
    let empty_run = run_projection("completed", None, vec![user_item("u1", "hello")]);
    open_thread_with_project(&mut visual, window, PROJECT_TITLE, None, empty_run.clone());
    let (_, before_quad, _) = find_tile_quad(&mut visual, expected);
    let before_bg = before_quad.background;
    assert_eq!(before_bg, expected);
    drop(visual);
    cx.update(|app| app.shutdown());

    let (second_window, mut second_visual) = reopen_window(cx, &dir);
    open_thread_with_project(
        &mut second_visual,
        second_window,
        PROJECT_TITLE,
        None,
        empty_run.clone(),
    );
    let (_, after_quad, _) = find_tile_quad(&mut second_visual, expected);
    assert_eq!(after_quad.background, before_bg);
    drop(second_visual);
    cx.update(|app| app.shutdown());

    let (third_window, mut third_visual) = reopen_window(cx, &dir);
    open_thread_with_project(
        &mut third_visual,
        third_window,
        PROJECT_TITLE_VARIANT,
        None,
        empty_run,
    );
    let (_, variant_quad, _) = find_tile_quad(&mut third_visual, expected);
    assert_eq!(variant_quad.background, before_bg);
}

fn assert_interrupted_row_after_message(visual: &mut VisualTestContext) {
    let message_bounds = visual
        .debug_bounds("timeline-row-m1")
        .expect("assistant message row bounds");
    let stop_bounds = visual
        .debug_bounds(INTERRUPTED_ROW_SELECTOR)
        .expect("interrupted run row bounds");
    assert!(
        stop_bounds.origin.y.as_f32() >= message_bounds.bottom().as_f32() - PIXEL_TOLERANCE,
        "interrupted row sits after content: stop_top={}, message_bottom={}",
        stop_bounds.origin.y.as_f32(),
        message_bounds.bottom().as_f32()
    );
    let tree = support::a11y_tree(visual);
    assert!(
        tree.contains(tool_row_texts::STOPPED_BY_PERSON),
        "a11y tree missing {:?}: {tree}",
        tool_row_texts::STOPPED_BY_PERSON
    );
}

// Stop. Stop button sends a stop call and renders the person stop row. 11 B64, A22, A25.
#[gpui::test]
fn step_29_stop_button_shows_person_stopped_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "step-29-stop", |_| {});
    let items = vec![
        user_item("u1", "Start the job"),
        assistant_item("m1", 2, "Working on it"),
    ];
    open_thread_with_project(
        &mut visual,
        window,
        PROJECT_TITLE,
        Some("running"),
        run_projection("running", None, items.clone()),
    );
    let calls = Arc::new(RecordingStopCall::default());
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_stop_call(calls.clone());
    });
    assert!(visual.debug_bounds("composer-stop").is_some());
    click_selector(&mut visual, "composer-stop");
    let stops = calls.stops();
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0].1.thread_id, THREAD_ID);

    let interrupted_catalog = catalog_with_project(PROJECT_TITLE, Some("interrupted"));
    let interrupted_projection = run_projection("interrupted", Some("person"), items);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(interrupted_catalog, cx);
        view.apply_thread_data(Some(thread_data_rev(2, interrupted_projection)), cx);
    });
    draw_settled(&mut visual);
    assert_interrupted_row_after_message(&mut visual);
}

fn assert_six_tool_icons() {
    let icons = [
        ToolRowKind::Command.icon(),
        ToolRowKind::FileRead.icon(),
        ToolRowKind::FileChange.icon(),
        ToolRowKind::Search.icon(),
        ToolRowKind::WebSearch.icon(),
        ToolRowKind::OtherTool.icon(),
    ];
    let expected_icons = [
        tool_row_texts::ICON_COMMAND,
        tool_row_texts::ICON_FILE_READ,
        tool_row_texts::ICON_FILE_CHANGE,
        tool_row_texts::ICON_SEARCH,
        tool_row_texts::ICON_WEB_SEARCH,
        tool_row_texts::ICON_OTHER_TOOL,
    ];
    assert_eq!(icons, expected_icons);
    for (index, icon) in icons.iter().enumerate() {
        assert!(!icon.is_empty());
        assert_ne!(*icon, tool_row_texts::MARK_CLOSED);
        assert_ne!(*icon, tool_row_texts::MARK_OPEN);
        for other in icons.iter().skip(index + 1) {
            assert_ne!(icon, other, "tool icons must be distinct");
        }
    }
}

// Read the answer. Run rows draw all six tool kinds with icons and labels. 11 B15, B18, A6.
#[gpui::test]
fn step_57_run_rows_show_all_six_tool_kinds_with_labels_and_icons(cx: &mut TestAppContext) {
    assert_six_tool_icons();
    let (_dir, window, mut visual) = open_window(cx, "step-57-six-tools", |_| {});
    let mut items = vec![user_item("u1", "Run six tool kinds")];
    for (index, (id, wire_type, title, _)) in SIX_TOOLS.iter().enumerate() {
        items.push(tool_item(id, (index + 2) as u64, wire_type, title));
    }
    open_thread_with_project(
        &mut visual,
        window,
        PROJECT_TITLE,
        Some("running"),
        run_projection("running", None, items),
    );
    click_selector(&mut visual, GROUP_FOLD_SELECTOR);

    let mut previous_top: Option<f32> = None;
    for (_, _, _, selector) in SIX_TOOLS {
        let bounds = visual.debug_bounds(selector).expect("tool row bounds");
        assert!(
            bounds.size.width.as_f32() > 0.0 && bounds.size.height.as_f32() > 0.0,
            "{selector} has empty bounds: {bounds:?}"
        );
        let top = bounds.origin.y.as_f32();
        if let Some(prev) = previous_top {
            assert!(
                top > prev,
                "{selector} order wrong: top={top}, previous_top={prev}"
            );
        }
        previous_top = Some(top);
    }

    let tree = support::a11y_tree(&mut visual);
    for (_, _, title, _) in SIX_TOOLS {
        assert!(
            tree.contains(title),
            "a11y tree missing tool label {title:?}"
        );
    }
    assert!(tree.contains(tool_row_texts::STATE_RUNNING));
}

fn scroll_up_until_visible(visual: &mut VisualTestContext, selector: &'static str) -> bool {
    for _ in 0..SCROLL_PASSES {
        scroll_up_once(visual);
        if visual.debug_bounds(selector).is_some() {
            return true;
        }
    }
    false
}

// Read the answer. Many tool rows overflow a short window and scroll cleanly. 11 B15, B18, A6.
#[gpui::test]
fn step_57_tool_rows_overflow_short_window_and_scroll(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "step-57-overflow", |_| {});
    visual.simulate_resize(size(px(SHORT_WINDOW_WIDTH), px(SHORT_WINDOW_HEIGHT)));
    draw_settled(&mut visual);
    open_thread_with_project(
        &mut visual,
        window,
        PROJECT_TITLE,
        Some("running"),
        run_projection("running", None, overflow_tool_items()),
    );
    click_selector(&mut visual, GROUP_FOLD_SELECTOR);

    let last = visual
        .debug_bounds(LAST_OVERFLOW_SELECTOR)
        .expect("last tool row visible at live end");
    let composer_top = visual
        .debug_bounds("composer-stop")
        .expect("composer stop bounds")
        .origin
        .y
        .as_f32();
    assert!(
        last.origin.y.as_f32() >= TOP_BAR_HEIGHT - PIXEL_TOLERANCE
            && last.bottom().as_f32() <= composer_top + PIXEL_TOLERANCE,
        "last tool row out of viewport: top={}, bottom={}, top_bar={TOP_BAR_HEIGHT}, composer_top={composer_top}",
        last.origin.y.as_f32(),
        last.bottom().as_f32()
    );
    assert!(
        visual.debug_bounds(FIRST_OVERFLOW_SELECTOR).is_none(),
        "first tool row should start outside the short window"
    );
    assert!(
        scroll_up_until_visible(&mut visual, FIRST_OVERFLOW_SELECTOR),
        "scrolling up did not reveal the first tool row"
    );
    assert!(
        visual.debug_bounds(LAST_OVERFLOW_SELECTOR).is_none(),
        "last tool row should leave the short window after scrolling up"
    );
}
