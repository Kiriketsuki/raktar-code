mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};
use support::connected_snapshot;

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Context, Modifiers, TestAppContext, VisualTestContext,
    Window, point, px, size,
};
use gpui::{ScrollDelta, ScrollEvent};
use raktar_app::local_time::{ClockStyle, LocalZone, PresentTime, format_server_time};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::preferences::{ClockFormat, DevicePreferences};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::sidebar_view::SIDEBAR_PANEL_ID;
use raktar_app::timeline_rows::EarlyMessage;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::ThreadPhase;
use serde_json::{Value, json};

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
    for _ in 0..3 {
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
        phase: raktar_client::CatalogPhase::Live,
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

fn message(
    id: &str,
    role: &str,
    ordinal: u64,
    status: &str,
    text: &str,
    created: &str,
    updated: &str,
) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "message",
        "status": status,
        "body": {"role": role, "maker": "user", "text": text, "created_at": created},
        "updated_at": updated
    })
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

fn center(bounds: Bounds<gpui::Pixels>) -> gpui::Point<gpui::Pixels> {
    bounds.center()
}

fn hover_at(visual: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    visual.simulate_mouse_move(at, None::<gpui::MouseButton>, Modifiers::default());
    draw(visual);
    draw(visual);
}

fn copy_flow(
    visual: &mut VisualTestContext,
    row_selector: &'static str,
    button_selector: &'static str,
) -> Option<String> {
    let row = visual.debug_bounds(row_selector)?;
    hover_at(visual, center(row));
    let button = visual.debug_bounds(button_selector)?;
    visual.simulate_mouse_move(
        center(button),
        None::<gpui::MouseButton>,
        Modifiers::default(),
    );
    draw(visual);
    let button = visual.debug_bounds(button_selector)?;
    visual.simulate_click(center(button), Modifiers::default());
    draw(visual);
    visual.read_from_clipboard().and_then(|item| item.text())
}

fn long_text(lines: usize) -> String {
    (1..=lines)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn a13_data() -> ThreadData {
    thread_data(
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})],
        vec![
            message("u1", "user", 1, "completed", "hello", "t", "x"),
            message("a1", "assistant", 2, "completed", "answer", "t", "t2"),
            message("u2", "user", 3, "completed", &long_text(60), "t", "x"),
        ],
    )
}

#[gpui::test]
fn b9_b11_b46_b47_a13_rows_headings_column_and_box(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, a13_data());
    visual.simulate_resize(size(px(1600.), px(900.)));
    draw(&mut visual);
    let row = visual.debug_bounds("timeline-row-u1").expect("user row");
    assert!((row.size.width.as_f32() - 736.0).abs() < 1.0);
    let box_bounds = visual
        .debug_bounds("timeline-user-box-u1")
        .expect("user box");
    assert!(box_bounds.size.width.as_f32() <= 736.0 * 0.8 + 1.0);
    visual.simulate_resize(size(px(639.), px(700.)));
    draw(&mut visual);
    let narrow = visual.debug_bounds("timeline-row-u1").expect("narrow row");
    assert!((narrow.origin.x.as_f32() - 12.0).abs() < 1.0);
    assert!((narrow.size.width.as_f32() - 615.0).abs() < 1.0);
    visual.simulate_accessibility_activation();
    draw(&mut visual);
    let tree = visual
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default();
    assert!(tree.contains("You"));
    assert!(tree.contains("Raktar Code"));
}

#[gpui::test]
fn b47_a13_long_user_message_folds_and_opens(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, a13_data());
    visual.simulate_resize(size(px(1000.), px(900.)));
    draw(&mut visual);
    let folded = visual
        .debug_bounds("timeline-user-text-u2")
        .expect("folded text");
    assert!(folded.size.height.as_f32() <= 176.0 + 1.0);
    let fold = visual
        .debug_bounds("timeline-fold-u2")
        .expect("fold control");
    visual.simulate_click(center(fold), Modifiers::default());
    draw(&mut visual);
    let open = visual
        .debug_bounds("timeline-user-text-u2")
        .expect("open text");
    assert!(open.size.height.as_f32() > 176.0 + 1.0);
}

fn block_answer(blocks: usize) -> String {
    (1..=blocks)
        .map(|index| format!("answer block {index}"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn tab_stop_count(visual: &mut VisualTestContext) -> usize {
    visual.simulate_accessibility_activation();
    draw(visual);
    let tree = visual
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default();
    let value: Value = serde_json::from_str(&tree).unwrap_or(Value::Null);
    value
        .get("frame")
        .and_then(|frame| frame.get("tab_stop_count"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize
}

#[gpui::test]
fn z8_long_answer_has_one_message_focus_place(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let runs = vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})];
    let long = thread_data(
        1,
        runs.clone(),
        vec![message(
            "a1",
            "assistant",
            1,
            "completed",
            &block_answer(8),
            "t",
            "t2",
        )],
    );
    open_thread(&mut visual, window, long);
    for _ in 0..4 {
        draw(&mut visual);
    }
    let many = tab_stop_count(&mut visual);
    let short = thread_data(
        2,
        runs,
        vec![message(
            "a1",
            "assistant",
            1,
            "completed",
            "one block",
            "t",
            "t2",
        )],
    );
    open_thread(&mut visual, window, short);
    for _ in 0..4 {
        draw(&mut visual);
    }
    let one = tab_stop_count(&mut visual);
    assert!(many > 0);
    assert_eq!(many, one);
}

#[gpui::test]
fn z3_column_width_uses_the_area_beside_the_sidebar(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let data = thread_data(
        1,
        vec![],
        vec![message("u1", "user", 1, "completed", "hello", "t", "t")],
    );
    open_thread(&mut visual, window, data);
    visual.simulate_resize(size(px(1024.), px(700.)));
    draw(&mut visual);
    let docked = visual.debug_bounds("timeline-row-u1").expect("docked row");
    assert!((docked.size.width.as_f32() - 672.0).abs() < 1.0);
    assert!(docked.origin.x.as_f32() - 256.0 >= 47.5);
    assert!(1024.0 - docked.right().as_f32() >= 47.5);
    with_main(&mut visual, window, |view, window, cx| {
        view.toggle_sidebar(window, cx);
    });
    draw(&mut visual);
    let closed = visual.debug_bounds("timeline-row-u1").expect("closed row");
    assert!((closed.size.width.as_f32() - 736.0).abs() < 1.0);
    assert!(closed.origin.x.as_f32() >= 47.5);
    assert!(1024.0 - closed.right().as_f32() >= 47.5);
    visual.simulate_resize(size(px(700.), px(700.)));
    draw(&mut visual);
    with_main(&mut visual, window, |view, window, cx| {
        view.toggle_sidebar(window, cx);
    });
    draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    let overlay = visual.debug_bounds("timeline-row-u1").expect("overlay row");
    assert!((overlay.size.width.as_f32() - 604.0).abs() < 1.0);
    assert!(overlay.origin.x.as_f32() >= 47.5);
    assert!(700.0 - overlay.right().as_f32() >= 47.5);
}

#[gpui::test]
fn z3_draft_and_thread_share_one_column_in_one_window(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    visual.simulate_resize(size(px(1024.), px(700.)));
    draw(&mut visual);
    with_main(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot("env-1"), Duration::ZERO, cx);
        view.apply_catalog_data(catalog(), cx);
    });
    draw(&mut visual);
    with_main(&mut visual, window, |view, _window, _cx| {
        assert!(matches!(view.route(), Route::Draft { .. }));
    });
    assert!(visual.debug_bounds("draft-view").is_some());
    let draft_column = visual
        .debug_bounds("text-field")
        .expect("draft composer field")
        .size
        .width
        .as_f32();
    assert!(draft_column > 0.0);
    let data = ThreadData {
        environment_id: Some("env-1".to_string()),
        ..a13_data()
    };
    open_thread(&mut visual, window, data);
    let thread_column = visual
        .debug_bounds("timeline-row-u1")
        .expect("thread row")
        .size
        .width
        .as_f32();
    assert!((draft_column - thread_column).abs() < 1.0);
}

#[gpui::test]
fn z9_user_footer_sits_below_the_box_and_holds_its_height(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, hover_fixture());
    let box_before = visual
        .debug_bounds("timeline-user-box-u1")
        .expect("user box");
    let footer_before = visual
        .debug_bounds("timeline-user-footer-u1")
        .expect("user footer");
    assert!(
        footer_before.origin.y.as_f32()
            >= box_before.origin.y.as_f32() + box_before.size.height.as_f32() - 0.1
    );
    let row_before = visual.debug_bounds("timeline-row-u1").expect("user row");
    assert!(visual.debug_bounds("timeline-copy-u1").is_none());
    hover_at(&mut visual, center(row_before));
    let row_after = visual
        .debug_bounds("timeline-row-u1")
        .expect("hovered user row");
    let box_after = visual
        .debug_bounds("timeline-user-box-u1")
        .expect("hovered user box");
    let footer_after = visual
        .debug_bounds("timeline-user-footer-u1")
        .expect("hovered user footer");
    assert!(visual.debug_bounds("timeline-copy-u1").is_some());
    assert!((row_before.size.height.as_f32() - row_after.size.height.as_f32()).abs() < 0.1);
    assert!((box_before.size.height.as_f32() - box_after.size.height.as_f32()).abs() < 0.1);
    assert!((footer_before.origin.y.as_f32() - footer_after.origin.y.as_f32()).abs() < 0.1);
    assert!((footer_before.size.height.as_f32() - footer_after.size.height.as_f32()).abs() < 0.1);
}

#[gpui::test]
fn b60_a17_user_and_last_agent_message_copy_controls(cx: &mut TestAppContext) {
    let data = thread_data(
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})],
        vec![
            message("u1", "user", 1, "completed", "typed\ntext", "t", "x"),
            message("a1", "assistant", 2, "completed", "first", "t", "t1"),
            message("a2", "assistant", 3, "completed", "**last**", "t", "t2"),
        ],
    );
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, data);
    let copied = copy_flow(&mut visual, "timeline-row-u1", "timeline-copy-u1");
    assert_eq!(copied.as_deref(), Some("typed\ntext"));
    let copied = copy_flow(&mut visual, "timeline-row-a2", "timeline-copy-a2");
    assert_eq!(copied.as_deref(), Some("**last**"));
    let fold = visual
        .debug_bounds("timeline-fold-row-fold:run:r1")
        .expect("run fold");
    visual.simulate_click(center(fold), Modifiers::default());
    draw(&mut visual);
    let row = visual
        .debug_bounds("timeline-row-a1")
        .expect("first agent row");
    hover_at(&mut visual, center(row));
    assert!(visual.debug_bounds("timeline-copy-a1").is_none());
}

fn hover_fixture() -> ThreadData {
    thread_data(
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})],
        vec![
            message("u1", "user", 1, "completed", "typed\ntext", "t", "x"),
            message("a1", "assistant", 2, "completed", "first", "t", "t1"),
            message("a2", "assistant", 3, "completed", "**last**", "t", "t2"),
        ],
    )
}

#[gpui::test]
fn b60_a17_row_height_stays_the_same_on_hover(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, hover_fixture());
    visual.simulate_accessibility_activation();
    draw(&mut visual);
    let tree = visual
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default();
    assert!(tree.contains(raktar_app::texts::TIMELINE_COPY_ARIA_LABEL));
    let before = visual.debug_bounds("timeline-row-a2").expect("row a2");
    assert!(visual.debug_bounds("timeline-copy-a2").is_none());
    hover_at(&mut visual, center(before));
    let after = visual
        .debug_bounds("timeline-row-a2")
        .expect("hovered row a2");
    assert!((before.size.height.as_f32() - after.size.height.as_f32()).abs() < 0.1);
    assert!(visual.debug_bounds("timeline-copy-a2").is_some());
    let tree = visual
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default();
    assert!(tree.contains(raktar_app::texts::TIMELINE_COPY_ARIA_LABEL));
}

#[gpui::test]
fn b60_a17_row_below_keeps_its_place_when_row_above_is_hovered(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, hover_fixture());
    let below = visual.debug_bounds("timeline-row-a2").expect("row a2");
    let above = visual.debug_bounds("timeline-row-u1").expect("row u1");
    hover_at(&mut visual, center(above));
    let after = visual
        .debug_bounds("timeline-row-a2")
        .expect("row a2 after hover");
    assert!((below.origin.y.as_f32() - after.origin.y.as_f32()).abs() < 0.1);
    assert!((below.size.height.as_f32() - after.size.height.as_f32()).abs() < 0.1);
}

#[gpui::test]
fn b8_a4_early_send_row_shows_at_live_end(cx: &mut TestAppContext) {
    let data = thread_data(
        1,
        vec![],
        vec![message("u1", "user", 1, "completed", "old", "x", "x")],
    );
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, data);
    with_main(&mut visual, window, |view, _window, cx| {
        view.set_early_message(
            Some(EarlyMessage {
                message_id: "u2".to_string(),
                text: "new".to_string(),
                created_at: None,
            }),
            cx,
        );
    });
    draw(&mut visual);
    assert!(visual.debug_bounds("timeline-row-u2").is_some());
}

#[gpui::test]
fn b36_e1_a10_empty_thread_shows_the_empty_note(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let data = thread_data(1, vec![], vec![]);
    open_thread(&mut visual, window, data);
    assert!(visual.debug_bounds("timeline-empty").is_some());
    assert!(visual.debug_bounds("timeline-row-u1").is_none());
}

#[gpui::test]
fn b27_b28_b29_a8_scroll_up_shows_the_scroll_to_end_control(cx: &mut TestAppContext) {
    let items = (1..=30)
        .map(|n| message(&format!("u{n}"), "user", n, "completed", "row", "t", "t"))
        .collect();
    let data = thread_data(1, vec![], items);
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, data);
    visual.simulate_resize(size(px(800.), px(500.)));
    draw(&mut visual);
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_none());
    visual.simulate_mouse_move(
        point(px(400.), px(250.)),
        None::<gpui::MouseButton>,
        Modifiers::default(),
    );
    draw(&mut visual);
    visual.simulate_event(ScrollEvent {
        position: point(px(400.), px(250.)),
        delta: ScrollDelta::Lines(point(0., 20.)),
        ..Default::default()
    });
    draw(&mut visual);
    let control = visual
        .debug_bounds("timeline-scroll-to-end")
        .expect("scroll control");
    visual.simulate_click(center(control), Modifiers::default());
    draw(&mut visual);
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_none());
}

#[gpui::test]
fn b17_b19_b220_a69_time_text_follows_clock_preference(cx: &mut TestAppContext) {
    let timestamp = "2026-01-15T17:00:00Z";
    let now = PresentTime::now().unwrap_or(PresentTime::from_unix_seconds(0));
    let zone = LocalZone::system();
    let expected24 =
        format_server_time(timestamp, &zone, now, ClockStyle::TwentyFourHour).expect("24 hour");
    let expected12 =
        format_server_time(timestamp, &zone, now, ClockStyle::TwelveHour).expect("12 hour");
    cx.update(|app| {
        app.set_global(
            DevicePreferences::defaults().with_clock_format(ClockFormat::TwentyFourHour),
        );
    });
    let data = thread_data(
        1,
        vec![],
        vec![message("u1", "user", 1, "completed", "hi", timestamp, "x")],
    );
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, data);
    let row = visual.debug_bounds("timeline-row-u1").expect("row");
    hover_at(&mut visual, center(row));
    visual.simulate_accessibility_activation();
    draw(&mut visual);
    let tree = visual
        .update(|w, _| w.debug_a11y_tree_json())
        .unwrap_or_default();
    assert!(tree.contains(&expected24.time));
    assert!(tree.contains(&expected24.hint));
    cx.update(|app| {
        app.set_global(DevicePreferences::defaults().with_clock_format(ClockFormat::TwelveHour));
    });
    draw(&mut visual);
    let tree = visual
        .update(|w, _| w.debug_a11y_tree_json())
        .unwrap_or_default();
    assert!(tree.contains(&expected12.time));
    assert!(tree.contains(&expected12.hint));
}

#[gpui::test]
fn b17_b220_settings_clock_format_updates_timeline_times(cx: &mut TestAppContext) {
    let timestamp = "2026-01-15T17:00:00Z";
    let now = PresentTime::now().unwrap_or(PresentTime::from_unix_seconds(0));
    let zone = LocalZone::system();
    let expected24 =
        format_server_time(timestamp, &zone, now, ClockStyle::TwentyFourHour).expect("24 hour");
    let expected12 =
        format_server_time(timestamp, &zone, now, ClockStyle::TwelveHour).expect("12 hour");
    cx.update(|app| {
        app.set_global(
            DevicePreferences::defaults().with_clock_format(ClockFormat::TwentyFourHour),
        );
    });
    let data = thread_data(
        1,
        vec![],
        vec![message("u1", "user", 1, "completed", "hi", timestamp, "x")],
    );
    let (window, mut visual) = open_window(cx);
    open_thread(&mut visual, window, data);
    visual.simulate_resize(size(px(1200.0), px(900.0)));
    draw(&mut visual);
    with_main(&mut visual, window, |view, window, cx| {
        view.open_settings(None, window, cx);
    });
    draw(&mut visual);
    let clock12 = visual.debug_bounds("settings-clock-12").expect("clock 12");
    visual.simulate_click(center(clock12), Modifiers::default());
    draw(&mut visual);
    let close = visual.debug_bounds("settings-close").expect("close");
    visual.simulate_click(center(close), Modifiers::default());
    draw(&mut visual);
    let row = visual.debug_bounds("timeline-row-u1").expect("row");
    hover_at(&mut visual, center(row));
    visual.simulate_accessibility_activation();
    draw(&mut visual);
    let tree = visual
        .update(|w, _| w.debug_a11y_tree_json())
        .unwrap_or_default();
    assert!(!tree.contains(&expected24.time));
    assert!(tree.contains(&expected12.time));
    assert!(tree.contains(&expected12.hint));
}
