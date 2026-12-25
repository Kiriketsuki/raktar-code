mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Background, Bounds, Context, Modifiers, Pixels, Quad,
    TestAppContext, VisualTestContext, Window, px, rgb, size,
};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::texts;
use raktar_app::theme::{CONTENT_GAP, Theme};
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ThreadNote, ThreadPhase};
use serde_json::{Value, json};

const PIXEL_TOLERANCE: f32 = 1.0;
const USER_BOX_MAX_FRACTION: f32 = 0.8;
const LONG_USER_WORD_REPEATS: usize = 60;
const DRAW_PASSES: usize = 3;
const WIDE_WINDOW_WIDTH: f32 = 1600.0;
const WIDE_WINDOW_HEIGHT: f32 = 900.0;
const TALL_WINDOW_WIDTH: f32 = 1000.0;
const TALL_WINDOW_HEIGHT: f32 = 900.0;
const LONG_NOTE_WINDOW_WIDTH: f32 = 1000.0;
const LONG_NOTE_WINDOW_HEIGHT: f32 = 600.0;
const LONG_NOTE_MESSAGE_COUNT: usize = 40;
const LAST_LONG_ROW_SELECTOR: &str = "timeline-row-m40";
const TIMELINE_BODY_SELECTOR: &str = "timeline-body";
const TIMELINE_NOTE_ROW_SELECTOR: &str = "timeline-note-row";
const TIMELINE_NOTE_SELECTOR: &str = "timeline-note";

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
        environment_id: None,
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

fn assert_close(label: &str, actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() <= PIXEL_TOLERANCE,
        "{label}: actual={actual}, expected={expected}, tolerance={PIXEL_TOLERANCE}"
    );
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
    let max_width = user_row.size.width.as_f32() * USER_BOX_MAX_FRACTION;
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

fn quad_matches_bounds(quad: &Quad, scale: f32, bounds: Bounds<Pixels>) -> bool {
    let left = quad.bounds.origin.x.as_f32() / scale;
    let top = quad.bounds.origin.y.as_f32() / scale;
    let width = quad.bounds.size.width.as_f32() / scale;
    let height = quad.bounds.size.height.as_f32() / scale;
    (left - bounds.origin.x.as_f32()).abs() <= PIXEL_TOLERANCE
        && (top - bounds.origin.y.as_f32()).abs() <= PIXEL_TOLERANCE
        && (width - bounds.size.width.as_f32()).abs() <= PIXEL_TOLERANCE
        && (height - bounds.size.height.as_f32()).abs() <= PIXEL_TOLERANCE
}

fn quad_inside_bounds(quad: &Quad, scale: f32, bounds: Bounds<Pixels>) -> bool {
    let left = quad.bounds.origin.x.as_f32() / scale;
    let top = quad.bounds.origin.y.as_f32() / scale;
    let right = left + quad.bounds.size.width.as_f32() / scale;
    let bottom = top + quad.bounds.size.height.as_f32() / scale;
    left >= bounds.origin.x.as_f32() - PIXEL_TOLERANCE
        && right <= bounds.right().as_f32() + PIXEL_TOLERANCE
        && top >= bounds.origin.y.as_f32() - PIXEL_TOLERANCE
        && bottom <= bounds.bottom().as_f32() + PIXEL_TOLERANCE
}

fn assert_user_filled_and_answer_unfilled(
    visual: &mut VisualTestContext,
    user_box: Bounds<Pixels>,
    answer_row: Bounds<Pixels>,
) {
    let (quads, scale, palette) = visual.update(|window, cx| {
        let theme = cx
            .try_global::<Theme>()
            .copied()
            .unwrap_or_else(Theme::light);
        (window.painted_quads(), window.scale_factor(), theme.palette)
    });
    let box_bg = Background::from(rgb(palette.sidebar));
    let page_bg = Background::from(rgb(palette.background));
    assert!(
        quads
            .iter()
            .any(|quad| quad.background == box_bg && quad_matches_bounds(quad, scale, user_box)),
        "user message box did not paint a filled background quad at {user_box:?}"
    );
    let answer_fills: Vec<&Quad> = quads
        .iter()
        .filter(|quad| {
            !quad.background.is_transparent()
                && quad.background != page_bg
                && quad_inside_bounds(quad, scale, answer_row)
        })
        .collect();
    assert!(
        answer_fills.is_empty(),
        "assistant answer painted unexpected box fill inside {answer_row:?}: {answer_fills:?}"
    );
}

fn has_exact_aria_label(tree: &str, expected: &str) -> bool {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    root.get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|nodes| nodes.values())
        .any(|node| {
            node.get("aria")
                .and_then(|aria| aria.get("label"))
                .and_then(Value::as_str)
                == Some(expected)
        })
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

fn assert_answer_layout(visual: &mut VisualTestContext, user_box: Bounds<Pixels>) {
    assert!(visual.debug_bounds("timeline-user-box-a1").is_none());
    let answer_row = visual.debug_bounds("timeline-row-a1").expect("answer row");
    let answer_text = visual
        .debug_bounds("timeline-assistant-text-a1")
        .expect("answer text");
    assert_user_filled_and_answer_unfilled(visual, user_box, answer_row);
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
}

// Read the answer. Check user filled box, missing answer box, 0.8 width cap, and hidden names. 11 B9, B11, B46, B47, A13.
#[gpui::test]
fn b47_a13_user_box_right_answer_left_and_no_visible_names(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let long_user = "harbor ".repeat(LONG_USER_WORD_REPEATS);
    let data = thread_data(
        1,
        None,
        vec![run_value("r1", 1, "completed")],
        vec![
            message("u1", "r1", "user", 1, "completed", "hello"),
            message("a1", "r1", "assistant", 2, "completed", "answer"),
            message("u2", "r1", "user", 3, "completed", &long_user),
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
    let long_row = visual
        .debug_bounds("timeline-row-u2")
        .expect("long user row");
    let long_box = visual
        .debug_bounds("timeline-user-box-u2")
        .expect("long user box");
    assert_user_box_geometry(long_row, long_box);
    assert!(
        long_box.size.width.as_f32() > long_row.size.width.as_f32() * 0.5,
        "long user box width {} did not reach cap test range",
        long_box.size.width.as_f32()
    );
    assert_answer_layout(&mut visual, user_box);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::TIMELINE_USER_HEADING));
    assert!(tree.contains(texts::APP_DISPLAY_NAME));
}

// Read the answer. Check failed and cancelled user messages keep rows, text and status marks. 11 A4, B10, E7.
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
    let footer_one = visual
        .debug_bounds("timeline-user-footer-u1")
        .expect("failed footer");
    let mark_one = visual
        .debug_bounds("timeline-status-u1")
        .expect("failed status mark");
    assert_inside_row("failed mark in footer", mark_one, footer_one);
    let footer_two = visual
        .debug_bounds("timeline-user-footer-u2")
        .expect("cancelled footer");
    let mark_two = visual
        .debug_bounds("timeline-status-u2")
        .expect("cancelled status mark");
    assert_inside_row("cancelled mark in footer", mark_two, footer_two);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("failed request"));
    assert!(tree.contains("cancelled request"));
    assert!(has_exact_aria_label(&tree, texts::TIMELINE_STATUS_FAILED));
    assert!(has_exact_aria_label(
        &tree,
        texts::TIMELINE_STATUS_CANCELLED
    ));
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

const NON_COMPLETED_SELECTORS: [(&str, &str, &str, &str, &str); 3] = [
    (
        "timeline-row-a2",
        "timeline-empty-response-a2",
        "timeline-time-a2",
        "timeline-status-a2",
        texts::TIMELINE_STATUS_FAILED,
    ),
    (
        "timeline-row-a3",
        "timeline-empty-response-a3",
        "timeline-time-a3",
        "timeline-status-a3",
        texts::TIMELINE_STATUS_INTERRUPTED,
    ),
    (
        "timeline-row-a4",
        "timeline-empty-response-a4",
        "timeline-time-a4",
        "timeline-status-a4",
        texts::TIMELINE_STATUS_CANCELLED,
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

// Read the answer. Check empty answer note and other assistant end status marks. 11 A5, B11, B12, B13, E6.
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
    for (row_id, empty_id, time_id, status_id, _) in NON_COMPLETED_SELECTORS {
        let bounds = visual.debug_bounds(row_id).expect("assistant row");
        assert!(visual.debug_bounds(empty_id).is_none());
        let mark = visual
            .debug_bounds(status_id)
            .expect("assistant status mark");
        assert_inside_row("assistant mark inside row", mark, bounds);
        hover_center(&mut visual, bounds);
        assert!(visual.debug_bounds(time_id).is_none());
    }
    let tree = support::a11y_tree(&mut visual);
    assert!(has_exact_aria_label(
        &tree,
        texts::TIMELINE_EMPTY_RESPONSE_NOTE
    ));
    assert!(tree.contains("failed answer"));
    assert!(tree.contains("stopped answer"));
    assert!(tree.contains("cancelled answer"));
    for (_, _, _, _, expected_mark) in NON_COMPLETED_SELECTORS {
        assert!(
            has_exact_aria_label(&tree, expected_mark),
            "missing status mark {expected_mark:?}"
        );
    }
}

// Read the answer. Check all three thread notes show their words below kept rows. 11 A7, A11, E15, E16, 14 A10.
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
    let notes = [
        (ThreadNote::Loading, texts::TIMELINE_LOADING_NOTE),
        (ThreadNote::Syncing, texts::TIMELINE_SYNCING_NOTE),
        (ThreadNote::Failed, texts::TIMELINE_FAILED_NOTE),
    ];
    for (index, (note, expected_text)) in notes.into_iter().enumerate() {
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
        assert!(
            has_exact_aria_label(&tree, expected_text),
            "missing thread note words {expected_text:?}"
        );
    }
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

fn long_note_runs() -> Vec<Value> {
    (1..=(LONG_NOTE_MESSAGE_COUNT / 2))
        .map(|index| run_value(&format!("r{index}"), index as u64, "completed"))
        .collect()
}

fn long_note_items() -> Vec<Value> {
    (1..=LONG_NOTE_MESSAGE_COUNT)
        .map(|index| {
            let role = if index % 2 == 1 { "user" } else { "assistant" };
            let run_id = format!("r{}", index.div_ceil(2));
            let id = format!("m{index}");
            let text = format!("Long thread message {index}");
            message(&id, &run_id, role, index as u64, "completed", &text)
        })
        .collect()
}

fn assert_row_visible_in_body(label: &str, row: Bounds<Pixels>, body: Bounds<Pixels>) {
    assert!(
        row.origin.y.as_f32() >= body.origin.y.as_f32() - PIXEL_TOLERANCE
            && row.bottom().as_f32() <= body.bottom().as_f32() + PIXEL_TOLERANCE,
        "{label}: row_top={}, row_bottom={}, body_top={}, body_bottom={}",
        row.origin.y.as_f32(),
        row.bottom().as_f32(),
        body.origin.y.as_f32(),
        body.bottom().as_f32()
    );
}

fn assert_note_row_layout(visual: &mut VisualTestContext, body_before: Bounds<Pixels>) {
    let body_after = visual
        .debug_bounds(TIMELINE_BODY_SELECTOR)
        .expect("timeline body after note");
    let note_row = visual
        .debug_bounds(TIMELINE_NOTE_ROW_SELECTOR)
        .expect("timeline note row");
    let note_label = visual
        .debug_bounds(TIMELINE_NOTE_SELECTOR)
        .expect("timeline note label");
    let last_after = visual
        .debug_bounds(LAST_LONG_ROW_SELECTOR)
        .expect("last row with note");
    let height_drop = body_before.size.height.as_f32() - body_after.size.height.as_f32();
    assert_close(
        "list height drops only by note row height",
        height_drop,
        note_row.size.height.as_f32(),
    );
    assert_close(
        "note row takes only its own height",
        note_row.size.height.as_f32(),
        note_label.size.height.as_f32() + 2.0 * CONTENT_GAP,
    );
    assert_row_visible_in_body("last row stays visible with note", last_after, body_after);
    assert!(
        note_row.origin.y.as_f32() >= body_after.bottom().as_f32() - PIXEL_TOLERANCE,
        "note row must sit below list: note_top={}, body_bottom={}",
        note_row.origin.y.as_f32(),
        body_after.bottom().as_f32()
    );
    let tree = support::a11y_tree(visual);
    assert!(has_exact_aria_label(&tree, texts::TIMELINE_SYNCING_NOTE));
}

// Keep the list height and last row visible when a timeline note shows. Issue 733.
#[gpui::test]
fn note_row_keeps_list_height_and_last_row_visible(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    visual.simulate_resize(size(
        px(LONG_NOTE_WINDOW_WIDTH),
        px(LONG_NOTE_WINDOW_HEIGHT),
    ));
    draw(&mut visual);
    let runs = long_note_runs();
    let items = long_note_items();
    open_thread(
        &mut visual,
        window,
        thread_data(1, None, runs.clone(), items.clone()),
    );
    let body_before = visual
        .debug_bounds(TIMELINE_BODY_SELECTOR)
        .expect("timeline body before note");
    let last_before = visual
        .debug_bounds(LAST_LONG_ROW_SELECTOR)
        .expect("last row before note");
    assert_row_visible_in_body("last row before note", last_before, body_before);

    apply_thread(
        &mut visual,
        window,
        thread_data(2, Some(ThreadNote::Syncing), runs.clone(), items.clone()),
    );
    assert_note_row_layout(&mut visual, body_before);

    apply_thread(&mut visual, window, thread_data(3, None, runs, items));
    let body_restored = visual
        .debug_bounds(TIMELINE_BODY_SELECTOR)
        .expect("timeline body restored");
    assert!(visual.debug_bounds(TIMELINE_NOTE_ROW_SELECTOR).is_none());
    assert_close(
        "list height returns when note clears",
        body_restored.size.height.as_f32(),
        body_before.size.height.as_f32(),
    );
}
