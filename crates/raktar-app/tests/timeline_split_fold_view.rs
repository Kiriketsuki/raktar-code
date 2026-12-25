//! Window checks for split folds of an ended run. Spec 11 B18, B20, B25, B27, B79 and A26.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Context, KeyUpEvent, Keystroke, Modifiers, MouseButton,
    Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, Window, point, px,
    size,
};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};

const ENV_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const THREAD_ONE: &str = "t1";
const THREAD_TWO: &str = "t2";
const FIRST_GROUP_SELECTOR: &str = "timeline-fold-row-fold:group:r1:c1";
const SECOND_GROUP_SELECTOR: &str = "timeline-fold-row-fold:group:r1:c6";
const FIRST_FOLD_SELECTOR: &str = "timeline-fold-row-fold:run:r1";
const SECOND_FOLD_SELECTOR: &str = "timeline-fold-row-fold:split:r1:u2";
const FIRST_FOLD_LABEL: &str = "Run ended after 20s";
const SECOND_FOLD_LABEL: &str = "Worked for 8s";
const SCROLL_TO_END_SELECTOR: &str = "timeline-scroll-to-end";
const STATE_CLOSED: &str = "Closed";
const STATE_OPEN: &str = "Open";
const RUN_STARTED: &str = "2026-01-15T17:00:00Z";
const RUN_ENDED: &str = "2026-01-15T17:00:20Z";
const CMD_ONE_START: &str = "2026-01-15T17:00:01Z";
const CMD_ONE_END: &str = "2026-01-15T17:00:05Z";
const STEER_TIME: &str = "2026-01-15T17:00:12Z";
const CMD_TWO_START: &str = "2026-01-15T17:00:13Z";
const CMD_TWO_END: &str = "2026-01-15T17:00:17Z";
const RUN_TWO_STARTED: &str = "2026-01-15T17:00:25Z";
const DRAW_PASSES: usize = 3;
const FOCUS_TAB_LIMIT: usize = 80;
const SCROLL_LIMIT: usize = 180;
const SCROLL_STEP_PX: f32 = 16.0;
const CLICK_MIN_Y: f32 = 120.0;
const CLICK_MAX_Y: f32 = 320.0;
const VIEW_WIDTH: f32 = 1000.0;
const VIEW_HEIGHT: f32 = 500.0;
const PLACE_TOLERANCE: f32 = 1.0;
const BEFORE_CMDS: u64 = 5;
const AFTER_CMDS: u64 = 5;
const TRAILING_ROWS: u64 = 20;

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

fn command(id: &str, ordinal: u64, title: &str, created: &str, updated: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ONE,
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "command",
        "status": "completed",
        "body": {"title": title, "created_at": created},
        "updated_at": updated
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

fn ended_run(id: &str, ordinal: u64, started: &str, completed: &str) -> Value {
    json!({
        "run_id": id,
        "ordinal": ordinal,
        "status": "completed",
        "user_message_id": "u1",
        "started_at": started,
        "completed_at": completed
    })
}

fn running_run(id: &str, ordinal: u64, user_id: &str, started: &str) -> Value {
    json!({
        "run_id": id,
        "ordinal": ordinal,
        "status": "running",
        "user_message_id": user_id,
        "started_at": started
    })
}

fn split_items() -> Vec<Value> {
    vec![
        message("u1", THREAD_ONE, "r1", "user", 1, "start", RUN_STARTED),
        command("c1", 2, "first command", CMD_ONE_START, CMD_ONE_END),
        message("u2", THREAD_ONE, "r1", "user", 3, "steer", STEER_TIME),
        command("c2", 4, "second command", CMD_TWO_START, CMD_TWO_END),
        message("a1", THREAD_ONE, "r1", "assistant", 5, "done", RUN_ENDED),
    ]
}

fn split_thread(revision: u64) -> ThreadData {
    let runs = vec![ended_run("r1", 1, RUN_STARTED, RUN_ENDED)];
    thread_data(THREAD_ONE, revision, runs, split_items())
}

fn other_thread() -> ThreadData {
    let items = vec![message(
        "o1",
        THREAD_TWO,
        "r9",
        "user",
        1,
        "other",
        RUN_STARTED,
    )];
    thread_data(THREAD_TWO, 1, vec![], items)
}

fn push_commands(
    items: &mut Vec<Value>,
    start_id: u64,
    start_ordinal: u64,
    count: u64,
    title: &str,
    created: &str,
    updated: &str,
) {
    for offset in 0..count {
        let id = start_id + offset;
        let ordinal = start_ordinal + offset;
        items.push(command(&format!("c{id}"), ordinal, title, created, updated));
    }
}

fn push_trailing_notices(items: &mut Vec<Value>, start_ordinal: u64, count: u64) {
    for offset in 0..count {
        let id = offset + 1;
        items.push(json!({
            "item_id": format!("n{id}"),
            "thread_id": THREAD_ONE,
            "run_id": "r1",
            "ordinal": start_ordinal + offset,
            "type": "notice",
            "status": "completed",
            "body": {"text": format!("trailing notice {id}")},
            "updated_at": RUN_ENDED
        }));
    }
}

fn t1_message(id: &str, role: &str, ordinal: u64, text: &str, time: &str) -> Value {
    message(id, THREAD_ONE, "r1", role, ordinal, text, time)
}

fn overflow_items() -> Vec<Value> {
    let mut items = vec![t1_message("u1", "user", 1, "start", RUN_STARTED)];
    let (s1, e1) = (CMD_ONE_START, CMD_ONE_END);
    push_commands(&mut items, 1, 2, BEFORE_CMDS, "before", s1, e1);
    let steer_ord = BEFORE_CMDS + 2;
    items.push(t1_message("u2", "user", steer_ord, "steer", STEER_TIME));
    let (s2, e2) = (CMD_TWO_START, CMD_TWO_END);
    push_commands(
        &mut items,
        BEFORE_CMDS + 1,
        steer_ord + 1,
        AFTER_CMDS,
        "after",
        s2,
        e2,
    );
    let final_ord = steer_ord + AFTER_CMDS + 1;
    items.push(t1_message("a1", "assistant", final_ord, "done", RUN_ENDED));
    push_trailing_notices(&mut items, final_ord + 1, TRAILING_ROWS);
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
    let keystroke = Keystroke::parse(key).expect("keystroke");
    visual.simulate_keystrokes(key);
    visual.simulate_event(KeyUpEvent { keystroke });
    draw(visual);
}

fn a11y_tree(visual: &mut VisualTestContext) -> String {
    visual.simulate_accessibility_activation();
    draw(visual);
    visual
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default()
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

// Tab key binding in the main window comes with #526.
fn focus_control(visual: &mut VisualTestContext, label: &str) {
    visual.update(|window, cx| window.blur(cx));
    draw(visual);
    for _ in 0..FOCUS_TAB_LIMIT {
        let tree = a11y_tree(visual);
        if focused_label(&tree).as_deref() == Some(label) {
            return;
        }
        visual.update(|window, cx| window.focus_next(cx));
        draw(visual);
    }
    panic!("the control {label} did not take keyboard focus");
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

fn assert_row_keeps_place_on_end(
    cx: &mut TestAppContext,
    target_selector: &'static str,
    above_selector: &'static str,
) {
    let (window, mut visual) = open_window(cx);
    let running = thread_data(
        THREAD_ONE,
        1,
        vec![running_run("r1", 1, "u1", RUN_STARTED)],
        overflow_items(),
    );
    open_thread(&mut visual, window, running);
    visual.simulate_resize(size(px(VIEW_WIDTH), px(VIEW_HEIGHT)));
    draw(&mut visual);
    open_group_when_clickable(&mut visual, SECOND_GROUP_SELECTOR);
    open_group_when_clickable(&mut visual, FIRST_GROUP_SELECTOR);
    let before = scroll_down_until_top(&mut visual, target_selector, above_selector);
    assert!(visual.debug_bounds(SCROLL_TO_END_SELECTOR).is_some());
    let ended = thread_data(
        THREAD_ONE,
        2,
        vec![ended_run("r1", 1, RUN_STARTED, RUN_ENDED)],
        overflow_items(),
    );
    update_thread(&mut visual, window, ended);
    let after = visual
        .debug_bounds(target_selector)
        .expect("row bounds after run ends");
    let moved = (before.origin.y.as_f32() - after.origin.y.as_f32()).abs();
    assert!(
        moved <= PLACE_TOLERANCE,
        "row {target_selector} moved: before.origin.y={} after.origin.y={}",
        before.origin.y.as_f32(),
        after.origin.y.as_f32()
    );
    for hidden in [
        "timeline-tool-row-c1",
        "timeline-tool-row-c5",
        "timeline-tool-row-c6",
        "timeline-tool-row-c10",
    ] {
        assert!(visual.debug_bounds(hidden).is_none());
    }
    assert!(visual.debug_bounds(SCROLL_TO_END_SELECTOR).is_some());
}

#[gpui::test]
fn b79_a26_split_fold_shows_two_rows_and_opens_second_only(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, split_thread(1));
    let u1 = visual.debug_bounds("timeline-row-u1").expect("u1 bounds");
    let first = visual
        .debug_bounds(FIRST_FOLD_SELECTOR)
        .expect("first fold bounds");
    let u2 = visual.debug_bounds("timeline-row-u2").expect("u2 bounds");
    let second = visual
        .debug_bounds(SECOND_FOLD_SELECTOR)
        .expect("second fold bounds");
    let a1 = visual.debug_bounds("timeline-row-a1").expect("a1 bounds");
    assert!(u1.origin.y < first.origin.y);
    assert!(first.origin.y < u2.origin.y);
    assert!(u2.origin.y < second.origin.y);
    assert!(second.origin.y < a1.origin.y);
    assert!(visual.debug_bounds("timeline-tool-row-c1").is_none());
    assert!(visual.debug_bounds("timeline-tool-row-c2").is_none());
    let closed_tree = a11y_tree(&mut visual);
    assert_fold_node(&closed_tree, FIRST_FOLD_LABEL, STATE_CLOSED, STATE_OPEN);
    assert_fold_node(&closed_tree, SECOND_FOLD_LABEL, STATE_CLOSED, STATE_OPEN);
    click_selector(&mut visual, SECOND_FOLD_SELECTOR);
    assert!(visual.debug_bounds("timeline-tool-row-c1").is_none());
    assert!(visual.debug_bounds("timeline-tool-row-c2").is_some());
    let opened_tree = a11y_tree(&mut visual);
    assert_fold_node(&opened_tree, FIRST_FOLD_LABEL, STATE_CLOSED, STATE_OPEN);
    assert_fold_node(&opened_tree, SECOND_FOLD_LABEL, STATE_OPEN, STATE_CLOSED);
}

#[gpui::test]
fn b18_b20_b79_split_fold_a11y_and_keyboard_toggle(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, split_thread(1));
    let initial_tree = a11y_tree(&mut visual);
    assert_fold_node(&initial_tree, FIRST_FOLD_LABEL, STATE_CLOSED, STATE_OPEN);
    assert_fold_node(&initial_tree, SECOND_FOLD_LABEL, STATE_CLOSED, STATE_OPEN);
    focus_control(&mut visual, SECOND_FOLD_LABEL);
    press_key(&mut visual, "enter");
    assert!(visual.debug_bounds("timeline-tool-row-c1").is_none());
    assert!(visual.debug_bounds("timeline-tool-row-c2").is_some());
    let after_enter = a11y_tree(&mut visual);
    assert_fold_node(&after_enter, FIRST_FOLD_LABEL, STATE_CLOSED, STATE_OPEN);
    assert_fold_node(&after_enter, SECOND_FOLD_LABEL, STATE_OPEN, STATE_CLOSED);
    assert_eq!(
        focused_label(&after_enter).as_deref(),
        Some(SECOND_FOLD_LABEL)
    );
    press_key(&mut visual, "space");
    assert!(visual.debug_bounds("timeline-tool-row-c1").is_none());
    assert!(visual.debug_bounds("timeline-tool-row-c2").is_none());
    let after_space = a11y_tree(&mut visual);
    assert_fold_node(&after_space, FIRST_FOLD_LABEL, STATE_CLOSED, STATE_OPEN);
    assert_fold_node(&after_space, SECOND_FOLD_LABEL, STATE_CLOSED, STATE_OPEN);
    assert_eq!(
        focused_label(&after_space).as_deref(),
        Some(SECOND_FOLD_LABEL)
    );
}

#[gpui::test]
fn b25_b79_return_to_thread_keeps_only_the_opened_split_fold(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, split_thread(1));
    click_selector(&mut visual, SECOND_FOLD_SELECTOR);
    assert!(visual.debug_bounds("timeline-tool-row-c1").is_none());
    assert!(visual.debug_bounds("timeline-tool-row-c2").is_some());
    open_thread(&mut visual, window, other_thread());
    assert!(visual.debug_bounds("timeline-row-o1").is_some());
    open_thread(&mut visual, window, split_thread(2));
    assert!(visual.debug_bounds("timeline-tool-row-c1").is_none());
    assert!(visual.debug_bounds("timeline-tool-row-c2").is_some());
    let tree = a11y_tree(&mut visual);
    assert_fold_node(&tree, FIRST_FOLD_LABEL, STATE_CLOSED, STATE_OPEN);
    assert_fold_node(&tree, SECOND_FOLD_LABEL, STATE_OPEN, STATE_CLOSED);
}

#[gpui::test]
fn b20_b79_newer_run_closes_only_the_first_fold(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, split_thread(1));
    click_selector(&mut visual, FIRST_FOLD_SELECTOR);
    click_selector(&mut visual, SECOND_FOLD_SELECTOR);
    assert!(visual.debug_bounds("timeline-tool-row-c1").is_some());
    assert!(visual.debug_bounds("timeline-tool-row-c2").is_some());
    let mut items = split_items();
    items.push(message(
        "u3",
        THREAD_ONE,
        "r2",
        "user",
        6,
        "next run",
        RUN_TWO_STARTED,
    ));
    let runs = vec![
        ended_run("r1", 1, RUN_STARTED, RUN_ENDED),
        running_run("r2", 2, "u3", RUN_TWO_STARTED),
    ];
    update_thread(&mut visual, window, thread_data(THREAD_ONE, 2, runs, items));
    assert!(visual.debug_bounds("timeline-tool-row-c1").is_none());
    assert!(visual.debug_bounds("timeline-tool-row-c2").is_some());
    let tree = a11y_tree(&mut visual);
    assert_fold_node(&tree, FIRST_FOLD_LABEL, STATE_CLOSED, STATE_OPEN);
    assert_fold_node(&tree, SECOND_FOLD_LABEL, STATE_OPEN, STATE_CLOSED);
}

#[gpui::test]
fn b27_b47_ending_split_run_keeps_steer_row_place(cx: &mut TestAppContext) {
    assert_row_keeps_place_on_end(cx, "timeline-row-u2", "timeline-tool-row-c5");
}

#[gpui::test]
fn b27_b47_ending_split_run_keeps_final_row_place(cx: &mut TestAppContext) {
    assert_row_keeps_place_on_end(cx, "timeline-row-a1", "timeline-tool-row-c10");
}
