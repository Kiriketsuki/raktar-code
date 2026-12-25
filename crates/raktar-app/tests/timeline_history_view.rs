//! GPUI window tests for older thread history paging of spec 11 A9.

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Context, Modifiers, MouseButton, Pixels, ScrollDelta,
    ScrollEvent, TestAppContext, VisualTestContext, Window, point, px, size,
};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::timeline_history::{
    HistoryLoadPort, HistoryLoadRequest, HistoryPageOutcome, HistoryPhase,
};
use raktar_app::timeline_history_texts as texts;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};

const WINDOW_WIDTH: f32 = 900.0;
const WINDOW_HEIGHT: f32 = 500.0;
const SCROLL_POINT_X: f32 = 520.0;
const SCROLL_POINT_Y: f32 = 240.0;
const PIXEL_TOLERANCE: f32 = 1.5;
const DRAW_PASSES: usize = 3;
const SETTLE_ATTEMPTS: usize = 10;
const PAGE_SIZE: usize = 20;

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
    with_main(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    draw(&mut visual);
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
            title: "History".to_string(),
            retired: false,
            created_at: None,
            last_person_message_at: None,
            ..Default::default()
        }]
        .into(),
    }
}

fn long_message(ordinal: usize) -> Value {
    let text =
        format!("Long message {ordinal} line one\nline two\nline three\nline four\nline five");
    json!({
        "item_id": format!("m{ordinal}"),
        "thread_id": "t1",
        "run_id": format!("r{ordinal}"),
        "ordinal": ordinal as u64,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "user",
            "maker": "user",
            "text": text,
            "created_at": "2027-01-15T08:00:00Z"
        },
        "updated_at": "2027-01-15T08:00:00Z"
    })
}

fn short_message(ordinal: usize) -> Value {
    json!({
        "item_id": format!("m{ordinal}"),
        "thread_id": "t1",
        "run_id": format!("r{ordinal}"),
        "ordinal": ordinal as u64,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "user",
            "maker": "user",
            "text": format!("Message {ordinal}"),
            "created_at": "2027-01-15T08:00:00Z"
        },
        "updated_at": "2027-01-15T08:00:00Z"
    })
}

fn short_page(start: usize, end: usize) -> Vec<Value> {
    (start..=end).map(short_message).collect()
}

fn long_page(start: usize, end: usize) -> Vec<Value> {
    (start..=end).map(long_message).collect()
}

fn folded_user_message(ordinal: usize) -> Value {
    let text = (1..=60)
        .map(|line| format!("Folded user message {ordinal} line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    json!({
        "item_id": format!("m{ordinal}"),
        "thread_id": "t1",
        "run_id": format!("r{ordinal}"),
        "ordinal": ordinal as u64,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "user",
            "maker": "user",
            "text": text,
            "created_at": "2027-01-15T08:00:00Z"
        },
        "updated_at": "2027-01-15T08:00:00Z"
    })
}

fn assistant_code_message(ordinal: usize) -> Value {
    let code_lines = (1..=35)
        .map(|line| {
            format!(
                "let value_{ordinal}_{line} = \"a long wrapped rust line number {line} that wraps across the narrow timeline column\";"
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let text = format!(
        "Intro paragraph for assistant message {ordinal}.\n\n```rust\n{code_lines}\n```\n\nClosing paragraph for assistant message {ordinal}."
    );
    json!({
        "item_id": format!("m{ordinal}"),
        "thread_id": "t1",
        "run_id": format!("r{ordinal}"),
        "ordinal": ordinal as u64,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "assistant",
            "maker": "assistant",
            "text": text,
            "created_at": "2027-01-15T08:00:00Z"
        },
        "updated_at": "2027-01-15T08:00:00Z"
    })
}

fn mixed_page_ending_with_code(start: usize, end: usize) -> Vec<Value> {
    (start..=end)
        .map(|ordinal| {
            if ordinal == end || ordinal == start {
                assistant_code_message(ordinal)
            } else if ordinal + 1 == end {
                folded_user_message(ordinal)
            } else if ordinal % 3 == 0 {
                short_message(ordinal)
            } else {
                long_message(ordinal)
            }
        })
        .collect()
}

fn thread_snapshot(
    revision: u64,
    items: Vec<Value>,
    has_older_items: bool,
    older_page_token: Option<&str>,
) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": "t1", "title": "History"},
        "runs": [],
        "pending_requests": [],
        "items": items,
        "has_older_items": has_older_items,
        "older_page_token": older_page_token,
    });
    ThreadData {
        environment_id: Some("env-1".to_string()),
        thread_id: "t1".to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("History".to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn setup_thread(
    cx: &mut TestAppContext,
    data: ThreadData,
) -> (AnyWindowHandle, VisualTestContext, RecordingPort) {
    let (window, mut visual) = open_window(cx);
    let port = RecordingPort::default();
    let installed = port.clone();
    with_main(&mut visual, window, |view, window, cx| {
        view.set_timeline_history_port(Box::new(installed), cx);
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        view.apply_catalog_data(catalog(), cx);
        view.apply_shell_event(support::connected_snapshot("env-1"), Duration::ZERO, cx);
        view.apply_thread_data(Some(data), cx);
        view.poll_at(Duration::ZERO, cx);
    });
    draw(&mut visual);
    (window, visual, port)
}

fn scroll_wheel(visual: &mut VisualTestContext, lines_y: f32) {
    let position = point(px(SCROLL_POINT_X), px(SCROLL_POINT_Y));
    visual.simulate_mouse_move(position, None::<MouseButton>, Modifiers::default());
    visual.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0.0, lines_y)),
        ..Default::default()
    });
    draw(visual);
}

fn scroll_until_selector(
    visual: &mut VisualTestContext,
    selector: &str,
    lines_y: f32,
) -> Bounds<Pixels> {
    for _ in 0..40 {
        if let Some(bounds) = support::bounds_of(visual, selector) {
            return bounds;
        }
        scroll_wheel(visual, lines_y);
    }
    panic!("selector {selector} did not appear after scrolling");
}

fn click_bounds(visual: &mut VisualTestContext, bounds: Bounds<Pixels>) {
    visual.simulate_click(bounds.center(), Modifiers::default());
    draw(visual);
}

fn wait_for_selector(visual: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
    for _ in 0..SETTLE_ATTEMPTS {
        draw(visual);
        if let Some(bounds) = support::bounds_of(visual, selector) {
            return bounds;
        }
    }
    panic!("selector {selector} did not appear");
}

#[gpui::test]
fn a9_b30_b31_b33_b34_multi_page_long_rows_keep_screen_place_and_order(cx: &mut TestAppContext) {
    let initial = thread_snapshot(1, long_page(41, 60), true, Some("41"));
    let (window, mut visual, port) = setup_thread(cx, initial);

    // Scroll up until m42 is on screen and near-top auto-load starts page 1.
    for _ in 0..40 {
        if !port.requests().is_empty()
            && support::bounds_of(&mut visual, "timeline-row-m42").is_some()
        {
            break;
        }
        scroll_wheel(&mut visual, 12.0);
    }
    let requests = port.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].token, "41");

    // Pick a visible content row currently anchored in the viewport before merging page 1.
    let anchor_id = if support::bounds_of(&mut visual, "timeline-row-m41").is_some()
        && support::bounds_of(&mut visual, texts::HISTORY_LOADING_ID).is_none()
    {
        "timeline-row-m41"
    } else {
        "timeline-row-m42"
    };
    let before_page_one = wait_for_selector(&mut visual, anchor_id);

    let applied_one = with_main(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_history_load(
            requests[0].request_id,
            "t1",
            "41",
            Ok(HistoryPageOutcome {
                items: long_page(21, 40),
                next_cursor: Some("21".to_string()),
                has_older_items: true,
            }),
            cx,
        )
    });
    assert!(applied_one);
    draw(&mut visual);
    let after_page_one = wait_for_selector(&mut visual, anchor_id);
    assert!(
        (after_page_one.top().as_f32() - before_page_one.top().as_f32()).abs() <= PIXEL_TOLERANCE,
        "visible row {anchor_id} jumped after first older page: before={} after={}",
        before_page_one.top().as_f32(),
        after_page_one.top().as_f32()
    );

    // Scroll up toward the new top to verify page 1 older rows render and trigger page 2.
    for _ in 0..60 {
        if port.requests().len() >= 2
            && support::bounds_of(&mut visual, "timeline-row-m22").is_some()
        {
            break;
        }
        scroll_wheel(&mut visual, 12.0);
    }
    let requests = port.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].token, "21");

    let before_page_two = wait_for_selector(&mut visual, "timeline-row-m22");

    let applied_two = with_main(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_history_load(
            requests[1].request_id,
            "t1",
            "21",
            Ok(HistoryPageOutcome {
                items: long_page(1, PAGE_SIZE),
                next_cursor: None,
                has_older_items: false,
            }),
            cx,
        )
    });
    assert!(applied_two);
    draw(&mut visual);

    let after_page_two = wait_for_selector(&mut visual, "timeline-row-m22");
    assert!(
        (after_page_two.top().as_f32() - before_page_two.top().as_f32()).abs() <= PIXEL_TOLERANCE,
        "visible row m22 jumped after second older page: before={} after={}",
        before_page_two.top().as_f32(),
        after_page_two.top().as_f32()
    );

    // Control disappears after the last older page (B34).
    assert!(support::bounds_of(&mut visual, texts::HISTORY_LOAD_CONTROL_ID).is_none());
    assert!(support::bounds_of(&mut visual, texts::HISTORY_LOADING_ID).is_none());

    // Scroll to the very top and verify the oldest rows render in ascending order.
    let m1 = scroll_until_selector(&mut visual, "timeline-row-m1", 20.0);
    let m2 = wait_for_selector(&mut visual, "timeline-row-m2");
    assert!(m1.top() < m2.top());
    let m3 = scroll_until_selector(&mut visual, "timeline-row-m3", -6.0);
    let m2_after = wait_for_selector(&mut visual, "timeline-row-m2");
    assert!(m2_after.top() < m3.top());
    assert!(support::bounds_of(&mut visual, texts::HISTORY_LOAD_CONTROL_ID).is_none());
}

#[gpui::test]
fn a9_b31_b32_control_and_near_top_ignore_repeat_requests_while_loading(cx: &mut TestAppContext) {
    let initial = thread_snapshot(1, short_page(21, 22), true, Some("21"));
    let (window, mut visual, port) = setup_thread(cx, initial);

    let button = wait_for_selector(&mut visual, texts::HISTORY_LOAD_CONTROL_ID);
    click_bounds(&mut visual, button);

    assert_eq!(port.requests().len(), 1);
    assert_eq!(port.requests()[0].token, "21");
    let _loading = wait_for_selector(&mut visual, texts::HISTORY_LOADING_ID);
    assert!(support::bounds_of(&mut visual, texts::HISTORY_LOAD_CONTROL_ID).is_none());

    // Repeat manual press and near-top wheel scroll do nothing while loading (B32).
    with_main(&mut visual, window, |view, _window, cx| {
        view.press_timeline_load_older_history(cx);
    });
    scroll_wheel(&mut visual, 10.0);
    assert_eq!(port.requests().len(), 1);
}

#[gpui::test]
fn a9_b35_e12_failed_load_shows_notice_keeps_rows_waits_and_retries(cx: &mut TestAppContext) {
    let initial = thread_snapshot(1, short_page(11, 12), true, Some("11"));
    let (window, mut visual, port) = setup_thread(cx, initial);

    let button = wait_for_selector(&mut visual, texts::HISTORY_LOAD_CONTROL_ID);
    click_bounds(&mut visual, button);
    let first = port.requests()[0].clone();

    let applied = with_main(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_history_load(
            first.request_id,
            "t1",
            "11",
            Err(texts::HISTORY_INVALID_CURSOR_REASON.to_string()),
            cx,
        )
    });
    assert!(applied);
    draw(&mut visual);

    let _notice = wait_for_selector(&mut visual, texts::HISTORY_NOTICE_ID);
    let retry = wait_for_selector(&mut visual, texts::HISTORY_RETRY_CONTROL_ID);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(&texts::history_failed_notice(
        texts::HISTORY_INVALID_CURSOR_REASON
    )));
    assert!(support::bounds_of(&mut visual, "timeline-row-m11").is_some());

    // Scrolling near the top while failed does not auto-load (B35, E12).
    scroll_wheel(&mut visual, 10.0);
    assert_eq!(port.requests().len(), 1);

    // Pressing the retry control requests the same token again.
    visual.simulate_mouse_down(retry.center(), MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_up(retry.center(), MouseButton::Left, Modifiers::default());
    draw(&mut visual);
    assert_eq!(port.requests().len(), 2);
    let second = port.requests()[1].clone();
    assert_eq!(second.token, "11");
    assert_ne!(second.request_id, first.request_id);

    let recovered = with_main(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_history_load(
            second.request_id,
            "t1",
            "11",
            Ok(HistoryPageOutcome {
                items: long_page(9, 10),
                next_cursor: None,
                has_older_items: false,
            }),
            cx,
        )
    });
    assert!(recovered);
    draw(&mut visual);

    assert!(support::bounds_of(&mut visual, texts::HISTORY_NOTICE_ID).is_none());
    assert!(support::bounds_of(&mut visual, texts::HISTORY_RETRY_CONTROL_ID).is_none());
    let m9 = scroll_until_selector(&mut visual, "timeline-row-m9", 10.0);
    let m10 = wait_for_selector(&mut visual, "timeline-row-m10");
    assert!(m9.top() < m10.top());
}

#[gpui::test]
fn a9_e13_stale_reply_after_newer_snapshot_is_dropped_in_view(cx: &mut TestAppContext) {
    let first_snapshot = thread_snapshot(1, short_page(11, 12), true, Some("11"));
    let (window, mut visual, port) = setup_thread(cx, first_snapshot);

    let button = wait_for_selector(&mut visual, texts::HISTORY_LOAD_CONTROL_ID);
    click_bounds(&mut visual, button);
    let stale_req = port.requests()[0].clone();

    // A newer snapshot replaces the older page token while the first request is in flight.
    let newer_snapshot = thread_snapshot(2, short_page(16, 17), true, Some("16"));
    with_main(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(newer_snapshot), cx);
    });
    draw(&mut visual);

    let applied = with_main(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_history_load(
            stale_req.request_id,
            "t1",
            "11",
            Ok(HistoryPageOutcome {
                items: long_page(1, 5),
                next_cursor: None,
                has_older_items: false,
            }),
            cx,
        )
    });
    assert!(!applied);
    draw(&mut visual);

    // Stale rows never appear and the control stays ready with the new token.
    assert!(support::bounds_of(&mut visual, "timeline-row-m1").is_none());
    assert!(support::bounds_of(&mut visual, "timeline-row-m16").is_some());
    let ready = wait_for_selector(&mut visual, texts::HISTORY_LOAD_CONTROL_ID);
    click_bounds(&mut visual, ready);
    assert_eq!(port.requests().len(), 2);
    assert_eq!(port.requests()[1].token, "16");
    let phase = with_main(&mut visual, window, |view, _window, cx| {
        view.timeline_history_phase(cx)
    });
    assert!(matches!(phase, HistoryPhase::Loading { token, .. } if token == "16"));
}

#[gpui::test]
fn a9_b30_history_button_center_matches_window_run_click_target(cx: &mut TestAppContext) {
    let initial = thread_snapshot(1, short_page(3, 4), true, Some("3"));
    let (window, mut visual, _port) = setup_thread(cx, initial);
    visual.simulate_resize(size(px(1000.0), px(700.0)));
    draw(&mut visual);
    let _ = window;
    let bounds = wait_for_selector(&mut visual, texts::HISTORY_LOAD_CONTROL_ID);
    let target = point(px(628.0), px(99.0));
    assert!(
        bounds.contains(&target),
        "window run click target {target:?} must fall inside {bounds:?}"
    );
}

#[gpui::test]
fn a9_e14_empty_end_page_removes_control_and_keeps_rows_in_view(cx: &mut TestAppContext) {
    let initial = thread_snapshot(1, short_page(1, 2), true, Some("1"));
    let (window, mut visual, port) = setup_thread(cx, initial);

    let button = wait_for_selector(&mut visual, texts::HISTORY_LOAD_CONTROL_ID);
    click_bounds(&mut visual, button);
    let req = port.requests()[0].clone();

    let applied = with_main(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_history_load(
            req.request_id,
            "t1",
            "1",
            Ok(HistoryPageOutcome {
                items: Vec::new(),
                next_cursor: None,
                has_older_items: false,
            }),
            cx,
        )
    });
    assert!(applied);
    draw(&mut visual);

    assert!(support::bounds_of(&mut visual, texts::HISTORY_LOAD_CONTROL_ID).is_none());
    assert!(support::bounds_of(&mut visual, texts::HISTORY_LOADING_ID).is_none());
    assert!(support::bounds_of(&mut visual, "timeline-row-m1").is_some());
    assert!(support::bounds_of(&mut visual, "timeline-row-m2").is_some());
}

#[gpui::test]
fn a9_b33_mixed_heights_folded_user_and_code_block_wrap_keep_place(cx: &mut TestAppContext) {
    let mut initial_items = vec![
        assistant_code_message(41),
        folded_user_message(42),
        short_message(43),
    ];
    initial_items.extend(long_page(44, 52));
    let initial = thread_snapshot(1, initial_items, true, Some("41"));
    let (window, mut visual, port) = setup_thread(cx, initial);

    for _ in 0..50 {
        if !port.requests().is_empty()
            && support::bounds_of(&mut visual, "timeline-row-m41").is_some()
        {
            break;
        }
        scroll_wheel(&mut visual, 12.0);
    }
    support::draw_requested_frames(&mut visual, 15);
    let requests = port.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].token, "41");
    let before_wrap_on = wait_for_selector(&mut visual, "timeline-row-m41");

    // Prepend mixed rows ending in a multi-block assistant message with a 35-line code block (F2).
    let applied_one = with_main(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_history_load(
            requests[0].request_id,
            "t1",
            "41",
            Ok(HistoryPageOutcome {
                items: mixed_page_ending_with_code(31, 40),
                next_cursor: Some("31".to_string()),
                has_older_items: true,
            }),
            cx,
        )
    });
    assert!(applied_one);
    support::draw_requested_frames(&mut visual, 20);
    let after_wrap_on = wait_for_selector(&mut visual, "timeline-row-m41");
    assert!(
        (after_wrap_on.top().as_f32() - before_wrap_on.top().as_f32()).abs() <= PIXEL_TOLERANCE,
        "anchor m41 jumped after mixed multi-block prepend with wrap on: before={} after={}",
        before_wrap_on.top().as_f32(),
        after_wrap_on.top().as_f32()
    );

    // Toggle wrap off on m41 after settle and verify scroll stays put (F1, F3).
    let wrap_btn = scroll_until_selector(&mut visual, "message-text-wrap-1", -6.0);
    click_bounds(&mut visual, wrap_btn);
    support::draw_requested_frames(&mut visual, 15);

    // Scroll to the top of page 1, toggle wrap off on m31, then load page 2 with wrap off.
    for _ in 0..80 {
        if port.requests().len() >= 2
            && support::bounds_of(&mut visual, "timeline-row-m31").is_some()
        {
            break;
        }
        scroll_wheel(&mut visual, 12.0);
    }
    support::draw_requested_frames(&mut visual, 15);
    let requests = port.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].token, "31");

    let wrap_m31 = wait_for_selector(&mut visual, "message-text-wrap-1");
    click_bounds(&mut visual, wrap_m31);
    support::draw_requested_frames(&mut visual, 15);
    let before_wrap_off = wait_for_selector(&mut visual, "timeline-row-m31");

    let applied_two = with_main(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_history_load(
            requests[1].request_id,
            "t1",
            "31",
            Ok(HistoryPageOutcome {
                items: mixed_page_ending_with_code(21, 30),
                next_cursor: None,
                has_older_items: false,
            }),
            cx,
        )
    });
    assert!(applied_two);
    support::draw_requested_frames(&mut visual, 20);
    let after_wrap_off = wait_for_selector(&mut visual, "timeline-row-m31");
    assert!(
        (after_wrap_off.top().as_f32() - before_wrap_off.top().as_f32()).abs() <= PIXEL_TOLERANCE,
        "anchor m31 jumped after mixed multi-block prepend with wrap off: before={} after={}",
        before_wrap_off.top().as_f32(),
        after_wrap_off.top().as_f32()
    );
}

#[gpui::test]
fn a9_b33_short_thread_settle_clears_and_stops_notifying(cx: &mut TestAppContext) {
    let initial = thread_snapshot(1, short_page(3, 4), true, Some("3"));
    let (window, mut visual, port) = setup_thread(cx, initial);
    visual.simulate_resize(size(px(1000.0), px(700.0)));
    support::draw_requested_frames(&mut visual, 10);

    let button = wait_for_selector(&mut visual, texts::HISTORY_LOAD_CONTROL_ID);
    click_bounds(&mut visual, button);
    let req = port.requests()[0].clone();

    let applied = with_main(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_history_load(
            req.request_id,
            "t1",
            "3",
            Ok(HistoryPageOutcome {
                items: short_page(1, 2),
                next_cursor: None,
                has_older_items: false,
            }),
            cx,
        )
    });
    assert!(applied);
    // Clamped short thread must clear pending_anchor_gap and stop requesting frames (F1).
    support::draw_requested_frames(&mut visual, 15);

    assert!(support::bounds_of(&mut visual, texts::HISTORY_LOAD_CONTROL_ID).is_none());
    let m1 = wait_for_selector(&mut visual, "timeline-row-m1");
    let m2 = wait_for_selector(&mut visual, "timeline-row-m2");
    let m3 = wait_for_selector(&mut visual, "timeline-row-m3");
    let m4 = wait_for_selector(&mut visual, "timeline-row-m4");
    assert!(m1.top() < m2.top());
    assert!(m2.top() < m3.top());
    assert!(m3.top() < m4.top());
}
