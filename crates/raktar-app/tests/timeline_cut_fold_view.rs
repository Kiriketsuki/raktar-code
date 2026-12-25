//! Window checks for cut-work folds of superseded attempts. Spec 11 B18 to B20, B25, B27, B79, B80 and A26.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Context, Hsla, Modifiers, MouseButton, Pixels, Point,
    ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, Window, point, px, rgb, size,
};
use raktar_app::fold_texts::CUT_WORK_LABEL;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::theme::{LIGHT_PALETTE, Palette, Theme};
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};

const ENV_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const THREAD_ONE: &str = "t1";
const THREAD_TWO: &str = "t2";
const RUN_ID: &str = "r1";
const ATT_ONE: &str = "att1";
const ATT_TWO: &str = "att2";
const ATT_THREE: &str = "att3";
const STATUS_ROW_SELECTOR: &str = "timeline-tool-row-run-status:r1";
const FIRST_GROUP_SELECTOR: &str = "timeline-fold-row-fold:group:r1:c1";
const CUT_FOLD_SELECTOR: &str = "timeline-fold-row-fold:cut:r1:att1";
const RUN_FOLD_SELECTOR: &str = "timeline-fold-row-fold:run:r1";
const SPLIT_U2_SELECTOR: &str = "timeline-fold-row-fold:split:r1:u2";
const SPLIT_U3_SELECTOR: &str = "timeline-fold-row-fold:split:r1:u3";
const SCROLL_TO_END_SELECTOR: &str = "timeline-scroll-to-end";
const RUN_ENDED_LABEL: &str = "Run ended after 20s";
const SPLIT_WORKED_LABEL: &str = "Worked for 10s";
const STATE_CLOSED: &str = "Closed";
const STATE_OPEN: &str = "Open";
const TIME_0: &str = "2026-01-15T17:00:00Z";
const TIME_1: &str = "2026-01-15T17:00:02Z";
const TIME_2: &str = "2026-01-15T17:00:05Z";
const TIME_3: &str = "2026-01-15T17:00:08Z";
const TIME_4: &str = "2026-01-15T17:00:10Z";
const TIME_5: &str = "2026-01-15T17:00:13Z";
const TIME_6: &str = "2026-01-15T17:00:16Z";
const TIME_7: &str = "2026-01-15T17:00:20Z";
const DRAW_PASSES: usize = 3;
const FOCUS_TAB_LIMIT: usize = 80;
const SCROLL_LIMIT: usize = 180;
const SCROLL_STEP_PX: f32 = 16.0;
const CLICK_MIN_Y: f32 = 120.0;
const CLICK_MAX_Y: f32 = 320.0;
const VIEW_WIDTH: f32 = 1000.0;
const VIEW_HEIGHT: f32 = 500.0;
const PLACE_TOLERANCE: f32 = 1.0;
const COLOR_TOLERANCE: f32 = 0.01;
const MIN_ALPHA: f32 = 0.9;
const ORIGIN_TOLERANCE: f32 = 2.0;
const CUT_CMD_COUNT: u64 = 5;
const TRAILING_NOTICES: u64 = 20;

fn open_window(cx: &mut TestAppContext) -> (AnyWindowHandle, VisualTestContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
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
    visual.update(|window, _| window.activate_window());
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

fn thread_route(thread_id: &str) -> Route {
    Route::Thread {
        environment_id: ENV_ID.to_string(),
        thread_id: thread_id.to_string(),
    }
}

fn catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Work".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![
            thread_row(THREAD_ONE, "Alpha"),
            thread_row(THREAD_TWO, "Beta"),
        ]
        .into(),
    }
}

fn thread_row(thread_id: &str, title: &str) -> ThreadRow {
    ThreadRow {
        thread_id: thread_id.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: title.to_string(),
        retired: false,
        created_at: None,
        last_person_message_at: None,
        ..Default::default()
    }
}

fn attempt(id: &str, ordinal: u64, status: &str, reason: &str) -> Value {
    json!({
        "attempt_id": id,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "status": status,
        "reason": reason,
        "provider_conversation_id": "conv-1"
    })
}

fn run_value(status: &str, completed_at: Option<&str>, attempts: Vec<Value>) -> Value {
    let current = attempts
        .last()
        .and_then(|value| value.get("attempt_id"))
        .and_then(Value::as_str);
    let mut run = json!({
        "run_id": RUN_ID,
        "ordinal": 1,
        "status": status,
        "user_message_id": "u1",
        "started_at": TIME_0,
        "attempts": attempts
    });
    if let Some(done) = completed_at {
        run["completed_at"] = json!(done);
    }
    if let Some(current_id) = current {
        run["current_attempt"] = json!(current_id);
    }
    run
}

fn steered_run(status: &str, completed_at: Option<&str>, second_status: &str) -> Vec<Value> {
    vec![run_value(
        status,
        completed_at,
        vec![
            attempt(ATT_ONE, 1, "superseded", "initial"),
            attempt(ATT_TWO, 2, second_status, "steer_restart"),
        ],
    )]
}

fn double_steered_run() -> Vec<Value> {
    vec![run_value(
        "completed",
        Some(TIME_7),
        vec![
            attempt(ATT_ONE, 1, "superseded", "initial"),
            attempt(ATT_TWO, 2, "superseded", "steer_restart"),
            attempt(ATT_THREE, 3, "completed", "steer_restart"),
        ],
    )]
}

fn message(
    id: &str,
    thread_id: &str,
    run_id: &str,
    role: &str,
    ordinal: u64,
    text: &str,
    time: &str,
) -> Value {
    let maker = if role == "user" { "user" } else { "agent" };
    json!({
        "item_id": id,
        "thread_id": thread_id,
        "run_id": run_id,
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {"role": role, "maker": maker, "text": text, "created_at": time},
        "updated_at": time
    })
}

fn command(
    id: &str,
    thread_id: &str,
    attempt_id: &str,
    ordinal: u64,
    status: &str,
    start: &str,
    end: &str,
) -> Value {
    json!({
        "item_id": id,
        "thread_id": thread_id,
        "run_id": RUN_ID,
        "attempt_id": attempt_id,
        "ordinal": ordinal,
        "type": "command",
        "status": status,
        "body": {"title": id, "created_at": start},
        "updated_at": end
    })
}

fn assistant(id: &str, attempt_id: &str, ordinal: u64, text: &str, time: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ONE,
        "run_id": RUN_ID,
        "attempt_id": attempt_id,
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {"role": "assistant", "maker": "agent", "text": text, "created_at": time},
        "updated_at": time
    })
}

fn error_item(id: &str, thread_id: &str, attempt_id: &str, ordinal: u64, time: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": thread_id,
        "run_id": RUN_ID,
        "attempt_id": attempt_id,
        "ordinal": ordinal,
        "type": "error",
        "status": "failed",
        "body": {"tag": "turn-failed", "message": "failed", "created_at": time},
        "updated_at": time
    })
}

fn notice_item(id: &str, ordinal: u64, time: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ONE,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": "notice",
        "status": "completed",
        "body": {"text": format!("trailing notice {id}")},
        "updated_at": time
    })
}

fn thread_data(thread_id: &str, revision: u64, runs: Vec<Value>, items: Vec<Value>) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": thread_id, "title": "Alpha"},
        "runs": runs,
        "pending_requests": [],
        "items": items
    });
    ThreadData {
        environment_id: None,
        thread_id: thread_id.to_string(),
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

fn steered_items(with_c3: bool, with_final: bool) -> Vec<Value> {
    let mut items = vec![
        message("u1", THREAD_ONE, RUN_ID, "user", 1, "start", TIME_0),
        command("c1", THREAD_ONE, ATT_ONE, 2, "completed", TIME_1, TIME_2),
        command("c2", THREAD_ONE, ATT_ONE, 3, "cancelled", TIME_2, TIME_3),
        message("u2", THREAD_ONE, RUN_ID, "user", 4, "steer", TIME_4),
    ];
    if with_c3 {
        let status = if with_final { "completed" } else { "running" };
        items.push(command(
            "c3", THREAD_ONE, ATT_TWO, 5, status, TIME_5, TIME_6,
        ));
    }
    if with_final {
        items.push(assistant("a1", ATT_TWO, 6, "done", TIME_7));
    }
    items
}

fn other_thread() -> ThreadData {
    let items = vec![message("o1", THREAD_TWO, "r9", "user", 1, "other", TIME_0)];
    thread_data(THREAD_TWO, 1, vec![], items)
}

fn overflow_items(with_steer: bool) -> Vec<Value> {
    let mut items = vec![message(
        "u1", THREAD_ONE, RUN_ID, "user", 1, "start", TIME_0,
    )];
    for offset in 0..CUT_CMD_COUNT {
        let id = offset + 1;
        let status = if with_steer && id == CUT_CMD_COUNT {
            "cancelled"
        } else {
            "completed"
        };
        items.push(command(
            &format!("c{id}"),
            THREAD_ONE,
            ATT_ONE,
            id + 1,
            status,
            TIME_1,
            TIME_2,
        ));
    }
    let notice_start = CUT_CMD_COUNT + 2;
    for offset in 0..TRAILING_NOTICES {
        let id = offset + 1;
        items.push(notice_item(
            &format!("n{id}"),
            notice_start + offset,
            TIME_3,
        ));
    }
    if with_steer {
        let steer_ord = notice_start + TRAILING_NOTICES;
        items.push(message(
            "u2", THREAD_ONE, RUN_ID, "user", steer_ord, "steer", TIME_4,
        ));
    }
    items
}

fn open_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, data: ThreadData) {
    let route = thread_route(&data.thread_id);
    with_main(visual, window, |view, window, cx| {
        view.open_route(route, window, cx);
        view.apply_catalog_data(catalog(), cx);
        view.apply_thread_data(Some(data), cx);
    });
    draw(visual);
}

fn update_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, data: ThreadData) {
    with_main(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(data), cx);
    });
    draw(visual);
}

fn click_selector(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds: Bounds<Pixels> = visual.debug_bounds(selector).expect("selector bounds");
    let target: Point<Pixels> = bounds.center();
    visual.simulate_click(target, Modifiers::default());
    draw(visual);
}

fn press_key(visual: &mut VisualTestContext, key: &'static str) {
    support::press(visual, key);
    draw(visual);
}

fn node_by_label(tree: &str, label: &str) -> Option<Value> {
    let root: Value = serde_json::from_str(tree).ok()?;
    let nodes = root.get("nodes")?.as_object()?;
    nodes
        .values()
        .find(|node| {
            node.get("aria")
                .and_then(|aria| aria.get("label"))
                .and_then(Value::as_str)
                == Some(label)
        })
        .cloned()
}

fn focused_label(tree: &str) -> Option<String> {
    let root: Value = serde_json::from_str(tree).ok()?;
    let focus = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(focus)?
        .get("aria")?
        .get("label")?
        .as_str()
        .map(str::to_string)
}

fn assert_fold_node(tree: &str, label: &str, expected: &str, other: &str) {
    let node = node_by_label(tree, label).expect("fold node in a11y tree");
    let text = node.to_string();
    assert!(
        text.to_ascii_lowercase().contains("button"),
        "expected button role for {label}: {text}"
    );
    let wanted = format!("\"{expected}\"");
    let unwanted = format!("\"{other}\"");
    assert!(
        text.contains(&wanted),
        "expected state {expected} for {label}: {text}"
    );
    assert!(
        !text.contains(&unwanted),
        "unexpected state {other} for {label}: {text}"
    );
}

fn has_focus_mark_quad(
    visual: &mut VisualTestContext,
    selector: &'static str,
    palette: Palette,
) -> bool {
    let Some(bounds) = visual.debug_bounds(selector) else {
        return false;
    };
    let mark = Hsla::from(rgb(palette.focus_mark));
    visual.update(|window, _| {
        let scale = window.scale_factor();
        window.painted_quads().into_iter().any(|quad| {
            let matches_color = (quad.border_color.h - mark.h).abs() < COLOR_TOLERANCE
                && (quad.border_color.s - mark.s).abs() < COLOR_TOLERANCE
                && (quad.border_color.l - mark.l).abs() < COLOR_TOLERANCE
                && quad.border_color.a > MIN_ALPHA;
            let dx = (quad.bounds.origin.x.0 - bounds.origin.x.as_f32() * scale).abs();
            let dy = (quad.bounds.origin.y.0 - bounds.origin.y.as_f32() * scale).abs();
            matches_color && dx <= ORIGIN_TOLERANCE && dy <= ORIGIN_TOLERANCE
        })
    })
}

fn tab_to_control(visual: &mut VisualTestContext, label: &str) {
    for _ in 0..FOCUS_TAB_LIMIT {
        let tree = support::a11y_tree(visual);
        if focused_label(&tree).as_deref() == Some(label) {
            return;
        }
        press_key(visual, "tab");
    }
    panic!("the control {label} did not take tab focus");
}

fn scroll_step(visual: &mut VisualTestContext, at: Point<Pixels>, delta_y: f32) {
    visual.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.0), px(delta_y))),
        ..Default::default()
    });
    draw(visual);
}

fn open_group_when_clickable(visual: &mut VisualTestContext, selector: &'static str) {
    let at = point(px(VIEW_WIDTH * 0.5), px(VIEW_HEIGHT * 0.5));
    visual.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
    draw(visual);
    for _ in 0..SCROLL_LIMIT {
        if let Some(bounds) = visual.debug_bounds(selector) {
            let y = bounds.origin.y.as_f32();
            if (CLICK_MIN_Y..=CLICK_MAX_Y).contains(&y) {
                click_selector(visual, selector);
                return;
            }
        }
        scroll_step(visual, at, SCROLL_STEP_PX);
    }
    panic!("could not bring {selector} into view to click");
}

fn scroll_down_until_top(
    visual: &mut VisualTestContext,
    target_selector: &'static str,
    above_selector: &'static str,
) -> Bounds<Pixels> {
    let at = point(px(VIEW_WIDTH * 0.5), px(VIEW_HEIGHT * 0.5));
    visual.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
    draw(visual);
    for _ in 0..SCROLL_LIMIT {
        if let Some(bounds) = visual.debug_bounds(target_selector)
            && visual.debug_bounds(above_selector).is_none()
        {
            return bounds;
        }
        scroll_step(visual, at, -SCROLL_STEP_PX);
    }
    panic!("could not scroll {target_selector} to top above {above_selector}");
}

fn scroll_up_until_visible(
    visual: &mut VisualTestContext,
    target_selector: &'static str,
) -> Bounds<Pixels> {
    let at = point(px(VIEW_WIDTH * 0.5), px(VIEW_HEIGHT * 0.5));
    visual.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
    draw(visual);
    for _ in 0..SCROLL_LIMIT {
        if let Some(bounds) = visual.debug_bounds(target_selector) {
            return bounds;
        }
        scroll_step(visual, at, SCROLL_STEP_PX);
    }
    panic!("could not scroll up to {target_selector}");
}

fn model_row_ids(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Vec<String> {
    let mut ids = Vec::new();
    with_main(visual, window, |view, _window, cx| {
        ids = view.timeline_row_ids(cx);
    });
    ids
}

fn assert_cut_commands_hidden(visual: &mut VisualTestContext) {
    assert!(visual.debug_bounds("timeline-tool-row-c1").is_none());
    assert!(visual.debug_bounds("timeline-tool-row-c2").is_none());
}

fn assert_ended_order(visual: &mut VisualTestContext) {
    let u1 = visual.debug_bounds("timeline-row-u1").expect("u1 bounds");
    let run_fold = visual
        .debug_bounds(RUN_FOLD_SELECTOR)
        .expect("run fold bounds");
    let u2 = visual.debug_bounds("timeline-row-u2").expect("u2 bounds");
    let split = visual
        .debug_bounds(SPLIT_U2_SELECTOR)
        .expect("split fold bounds");
    let a1 = visual.debug_bounds("timeline-row-a1").expect("a1 bounds");
    assert!(u1.origin.y < run_fold.origin.y);
    assert!(run_fold.origin.y < u2.origin.y);
    assert!(u2.origin.y < split.origin.y);
    assert!(split.origin.y < a1.origin.y);
}

fn assert_working_order(visual: &mut VisualTestContext) {
    let u1 = visual.debug_bounds("timeline-row-u1").expect("u1 bounds");
    let status = visual.debug_bounds(STATUS_ROW_SELECTOR).expect("status");
    let cut = visual.debug_bounds(CUT_FOLD_SELECTOR).expect("cut fold");
    let u2 = visual.debug_bounds("timeline-row-u2").expect("u2 bounds");
    assert!(u1.origin.y < status.origin.y);
    assert!(status.origin.y < cut.origin.y);
    assert!(cut.origin.y < u2.origin.y);
}

#[gpui::test]
fn b79_b80_a26_cut_work_row_while_working_then_ended_flow(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let working = thread_data(
        THREAD_ONE,
        1,
        steered_run("running", None, "running"),
        steered_items(false, false),
    );
    open_thread(&mut visual, window, working);
    assert_working_order(&mut visual);
    assert_cut_commands_hidden(&mut visual);
    let live_tree = support::a11y_tree(&mut visual);
    assert_fold_node(&live_tree, CUT_WORK_LABEL, STATE_CLOSED, STATE_OPEN);
    let ended = thread_data(
        THREAD_ONE,
        2,
        steered_run("completed", Some(TIME_7), "completed"),
        steered_items(true, true),
    );
    update_thread(&mut visual, window, ended);
    assert_ended_order(&mut visual);
    assert!(visual.debug_bounds(CUT_FOLD_SELECTOR).is_none());
    assert_cut_commands_hidden(&mut visual);
    assert!(visual.debug_bounds("timeline-tool-row-c3").is_none());
    let ended_tree = support::a11y_tree(&mut visual);
    assert_fold_node(&ended_tree, RUN_ENDED_LABEL, STATE_CLOSED, STATE_OPEN);
    assert_fold_node(&ended_tree, SPLIT_WORKED_LABEL, STATE_CLOSED, STATE_OPEN);
    click_selector(&mut visual, SPLIT_U2_SELECTOR);
    assert!(visual.debug_bounds("timeline-tool-row-c3").is_some());
    assert!(visual.debug_bounds(CUT_FOLD_SELECTOR).is_none());
    let split_tree = support::a11y_tree(&mut visual);
    assert_fold_node(&split_tree, RUN_ENDED_LABEL, STATE_CLOSED, STATE_OPEN);
    assert_fold_node(&split_tree, SPLIT_WORKED_LABEL, STATE_OPEN, STATE_CLOSED);
    click_selector(&mut visual, RUN_FOLD_SELECTOR);
    assert!(visual.debug_bounds(CUT_FOLD_SELECTOR).is_some());
    assert_cut_commands_hidden(&mut visual);
    click_selector(&mut visual, CUT_FOLD_SELECTOR);
    assert!(visual.debug_bounds("timeline-tool-row-c1").is_some());
    assert!(visual.debug_bounds("timeline-tool-row-c2").is_some());
}

fn check_double_steer_in_window(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let items = vec![
        message("u1", THREAD_ONE, RUN_ID, "user", 1, "start", TIME_0),
        command("c1", THREAD_ONE, ATT_ONE, 2, "cancelled", TIME_1, TIME_2),
        message("u2", THREAD_ONE, RUN_ID, "user", 3, "steer one", TIME_3),
        message("u3", THREAD_ONE, RUN_ID, "user", 4, "steer two", TIME_4),
        command("c2", THREAD_ONE, ATT_THREE, 5, "completed", TIME_5, TIME_6),
        assistant("a1", ATT_THREE, 6, "done", TIME_7),
    ];
    let data = thread_data(THREAD_ONE, 1, double_steered_run(), items);
    open_thread(visual, window, data);
    let u2 = visual.debug_bounds("timeline-row-u2").expect("u2 bounds");
    let u3 = visual.debug_bounds("timeline-row-u3").expect("u3 bounds");
    let split = visual
        .debug_bounds(SPLIT_U3_SELECTOR)
        .expect("split u3 bounds");
    let a1 = visual.debug_bounds("timeline-row-a1").expect("a1 bounds");
    assert!(visual.debug_bounds(SPLIT_U2_SELECTOR).is_none());
    assert!(u2.origin.y < u3.origin.y);
    assert!(u3.origin.y < split.origin.y);
    assert!(split.origin.y < a1.origin.y);
    click_selector(visual, RUN_FOLD_SELECTOR);
    assert!(visual.debug_bounds(CUT_FOLD_SELECTOR).is_some());
}

fn check_failed_run_in_window(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let items = vec![
        message("u1", THREAD_TWO, RUN_ID, "user", 1, "start", TIME_0),
        command("c1", THREAD_TWO, ATT_ONE, 2, "completed", TIME_1, TIME_2),
        command("c2", THREAD_TWO, ATT_ONE, 3, "cancelled", TIME_2, TIME_3),
        message("u2", THREAD_TWO, RUN_ID, "user", 4, "steer", TIME_4),
        command("c3", THREAD_TWO, ATT_TWO, 5, "completed", TIME_5, TIME_6),
        error_item("e1", THREAD_TWO, ATT_TWO, 6, TIME_7),
    ];
    let data = thread_data(
        THREAD_TWO,
        1,
        steered_run("failed", Some(TIME_7), "failed"),
        items,
    );
    open_thread(visual, window, data);
    assert!(visual.debug_bounds(CUT_FOLD_SELECTOR).is_none());
    let closed_tree = support::a11y_tree(visual);
    assert!(!closed_tree.contains(CUT_WORK_LABEL));
    click_selector(visual, RUN_FOLD_SELECTOR);
    assert!(visual.debug_bounds(CUT_FOLD_SELECTOR).is_none());
    assert!(visual.debug_bounds(FIRST_GROUP_SELECTOR).is_some());
    let open_tree = support::a11y_tree(visual);
    assert!(!open_tree.contains(CUT_WORK_LABEL));
}

#[gpui::test]
fn b80_a26_double_steer_and_failed_run_in_window(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    check_double_steer_in_window(&mut visual, window);
    check_failed_run_in_window(&mut visual, window);
}

#[gpui::test]
fn b80_cut_work_fold_a11y_tab_order_and_keyboard_toggle(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let working = thread_data(
        THREAD_ONE,
        1,
        steered_run("running", None, "running"),
        steered_items(false, false),
    );
    open_thread(&mut visual, window, working);
    tab_to_control(&mut visual, CUT_WORK_LABEL);
    assert!(has_focus_mark_quad(
        &mut visual,
        CUT_FOLD_SELECTOR,
        LIGHT_PALETTE
    ));
    let before_enter = support::a11y_tree(&mut visual);
    assert_fold_node(&before_enter, CUT_WORK_LABEL, STATE_CLOSED, STATE_OPEN);
    press_key(&mut visual, "enter");
    assert!(visual.debug_bounds("timeline-tool-row-c1").is_some());
    assert!(visual.debug_bounds("timeline-tool-row-c2").is_some());
    let after_enter = support::a11y_tree(&mut visual);
    assert_fold_node(&after_enter, CUT_WORK_LABEL, STATE_OPEN, STATE_CLOSED);
    assert_eq!(focused_label(&after_enter).as_deref(), Some(CUT_WORK_LABEL));
    press_key(&mut visual, "space");
    assert_cut_commands_hidden(&mut visual);
    let after_space = support::a11y_tree(&mut visual);
    assert_fold_node(&after_space, CUT_WORK_LABEL, STATE_CLOSED, STATE_OPEN);
    assert_eq!(focused_label(&after_space).as_deref(), Some(CUT_WORK_LABEL));
}

#[gpui::test]
fn b25_b80_return_to_thread_keeps_cut_work_fold_open(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let working = thread_data(
        THREAD_ONE,
        1,
        steered_run("running", None, "running"),
        steered_items(false, false),
    );
    open_thread(&mut visual, window, working);
    click_selector(&mut visual, CUT_FOLD_SELECTOR);
    assert!(visual.debug_bounds("timeline-tool-row-c1").is_some());
    assert!(visual.debug_bounds("timeline-tool-row-c2").is_some());
    open_thread(&mut visual, window, other_thread());
    assert!(visual.debug_bounds("timeline-row-o1").is_some());
    let returned = thread_data(
        THREAD_ONE,
        2,
        steered_run("running", None, "running"),
        steered_items(false, false),
    );
    open_thread(&mut visual, window, returned);
    assert!(visual.debug_bounds("timeline-tool-row-c1").is_some());
    assert!(visual.debug_bounds("timeline-tool-row-c2").is_some());
    let tree = support::a11y_tree(&mut visual);
    assert_fold_node(&tree, CUT_WORK_LABEL, STATE_OPEN, STATE_CLOSED);
}

fn assert_cut_fold_replaced_commands(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let ids = model_row_ids(visual, window);
    assert!(ids.iter().any(|id| id == "fold:cut:r1:att1"));
    for hidden_id in ["c1", "c2", "c3", "c4", "c5"] {
        assert!(!ids.iter().any(|id| id == hidden_id));
    }
    let _ = scroll_up_until_visible(visual, CUT_FOLD_SELECTOR);
    let tree = support::a11y_tree(visual);
    assert_fold_node(&tree, CUT_WORK_LABEL, STATE_CLOSED, STATE_OPEN);
    for id in 1..=CUT_CMD_COUNT {
        assert!(support::bounds_of(visual, &format!("timeline-tool-row-c{id}")).is_none());
    }
}

#[gpui::test]
fn b27_b80_cut_work_fold_in_middle_of_work_keeps_reading_place(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let running = thread_data(
        THREAD_ONE,
        1,
        vec![run_value(
            "running",
            None,
            vec![attempt(ATT_ONE, 1, "running", "initial")],
        )],
        overflow_items(false),
    );
    open_thread(&mut visual, window, running);
    visual.simulate_resize(size(px(VIEW_WIDTH), px(VIEW_HEIGHT)));
    draw(&mut visual);
    open_group_when_clickable(&mut visual, FIRST_GROUP_SELECTOR);
    let before = scroll_down_until_top(&mut visual, "timeline-tool-row-n1", "timeline-tool-row-c5");
    assert!(visual.debug_bounds(SCROLL_TO_END_SELECTOR).is_some());
    let steered = thread_data(
        THREAD_ONE,
        2,
        steered_run("running", None, "running"),
        overflow_items(true),
    );
    update_thread(&mut visual, window, steered);
    let after = visual
        .debug_bounds("timeline-tool-row-n1")
        .expect("n1 bounds after steer");
    let moved = (before.origin.y.as_f32() - after.origin.y.as_f32()).abs();
    assert!(
        moved <= PLACE_TOLERANCE,
        "row timeline-tool-row-n1 moved: before={} after={}",
        before.origin.y.as_f32(),
        after.origin.y.as_f32()
    );
    assert!(visual.debug_bounds(SCROLL_TO_END_SELECTOR).is_some());
    assert_cut_fold_replaced_commands(&mut visual, window);
}
