//! Window tests for timeline selection clipping, lost mouse-up cancellation,
//! and history-loading edge scroll pause/resume.
//! Covers spec 11 B62, B27, B32, A14 and strict count row 11-A14-07.

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size,
};
use raktar_app::main_window::{AppRuntime, install_quit_observer, open_main_window};
use raktar_app::route_view::{
    CatalogData, ProjectRow, Route, ThreadData, ThreadFailure, ThreadRow,
};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::timeline_history::{HistoryLoadPort, HistoryLoadRequest, HistoryPageOutcome};
use raktar_app::timeline_selection::{BLOCK_SEPARATOR, EDGE_SCROLL_INTERVAL};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};
use support::file_preview::{TempDir, with_main_view};

const WINDOW_WIDTH: i32 = 1000;
const WINDOW_HEIGHT: i32 = 640;
const SHORT_WINDOW_HEIGHT: i32 = 460;
const INSET_X: f32 = 4.0;
const EDGE_OUTSIDE_OFFSET: f32 = 160.0;
const EDGE_SCROLL_STEPS: usize = 120;
const IDLE_TICK_CHECKS: usize = 15;
const SETTLE_DRAWS: usize = 5;
const FOLDED_LINE_COUNT: usize = 60;
const OVERFLOW_APPROVAL_LINES: usize = 30;

fn copy_shortcut() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "cmd-c"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "ctrl-c"
    }
}

fn msg_in_run(id: &str, run_id: &str, role: &str, ordinal: u64, text: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": run_id,
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {
            "role": role,
            "maker": if role == "user" { "user" } else { "agent" },
            "text": text,
            "created_at": "2026-12-25T07:00:00Z"
        },
        "updated_at": "2026-12-25T07:00:01Z"
    })
}

fn thread_data(
    revision: u64,
    runs: Vec<Value>,
    pending: Vec<Value>,
    items: Vec<Value>,
    has_older: bool,
    older_token: Option<&str>,
) -> ThreadData {
    ThreadData {
        environment_id: Some("env-1".to_string()),
        thread_id: "t1".to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Selection edge thread".to_string()),
        note: None,
        projection: Some(Arc::new(json!({
            "thread": { "thread_id": "t1", "title": "Selection edge thread" },
            "runs": runs,
            "pending_requests": pending,
            "items": items,
            "has_older_items": has_older,
            "older_page_token": older_token
        }))),
        item_overrides: None,
    }
}

fn open_window_with_data(
    cx: &mut TestAppContext,
    name: &str,
    height: i32,
    data: ThreadData,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        install_quit_observer(app);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    visual.simulate_resize(size(px(WINDOW_WIDTH as f32), px(height as f32)));
    support::activate(&mut visual);
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Project".to_string(),
            workspace_root: dir.path().to_string_lossy().into_owned(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow::plain("t1", "p1", "Selection edge thread")].into(),
    };
    with_main_view(&mut visual, window, |view, window, cx| {
        view.welcome_start_without_agent(cx);
        view.apply_shell_event(support::connected_snapshot("env-1"), Duration::ZERO, cx);
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        view.apply_catalog_data(catalog, cx);
        view.apply_thread_data(Some(data), cx);
        view.poll_at(Duration::ZERO, cx);
    });
    for _ in 0..SETTLE_DRAWS {
        support::draw(&mut visual);
    }
    (dir, window, visual)
}

fn copy_clipboard(visual: &mut VisualTestContext) -> Option<String> {
    visual.simulate_keystrokes(copy_shortcut());
    support::draw(visual);
    visual.read_from_clipboard().and_then(|item| item.text())
}

#[derive(Clone)]
struct ScriptedHistoryPort {
    pending: Arc<Mutex<Vec<HistoryLoadRequest>>>,
}

impl ScriptedHistoryPort {
    fn new() -> Self {
        Self {
            pending: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn take(&self) -> Vec<HistoryLoadRequest> {
        std::mem::take(&mut *self.pending.lock().expect("history lock"))
    }
}

impl HistoryLoadPort for ScriptedHistoryPort {
    fn start_history_load(&mut self, request: HistoryLoadRequest) -> Result<(), String> {
        self.pending.lock().expect("history lock").push(request);
        Ok(())
    }
}

fn many_rows_data(count: u64, has_older: bool) -> ThreadData {
    let runs: Vec<Value> = (1..=count)
        .map(|n| json!({ "run_id": format!("r-{n}"), "ordinal": n, "status": "completed" }))
        .collect();
    let items: Vec<Value> = (11..=count)
        .map(|n| {
            msg_in_run(
                &format!("m-{n}"),
                &format!("r-{n}"),
                "assistant",
                n,
                &format!("Recent message {n}"),
            )
        })
        .collect();
    thread_data(
        1,
        runs,
        vec![],
        items,
        has_older,
        has_older.then_some("page-1"),
    )
}

fn start_top_edge_drag(visual: &mut VisualTestContext, row_selector: &str) {
    let row = support::bounds_of(visual, row_selector).expect("start row bounds");
    let list_bounds = support::bounds_of(visual, "timeline-list").expect("timeline list bounds");
    let start = point(row.right() - px(INSET_X), row.center().y);
    let above_top = point(
        row.origin.x + px(INSET_X),
        list_bounds.top() - px(EDGE_OUTSIDE_OFFSET),
    );
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(above_top, Some(MouseButton::Left), Modifiers::none());
    support::draw(visual);
}

fn assert_no_further_edge_frames(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    label: &str,
) {
    let (dragging, scrolling, renders_before, top_before) =
        with_main_view(visual, window, |view, _window, cx| {
            (
                view.timeline_is_dragging(cx),
                view.timeline_is_edge_scrolling(cx),
                view.timeline_render_count(cx),
                view.timeline_scroll_top_item(cx),
            )
        });
    assert!(!dragging, "{label}: drag must be finished");
    assert!(!scrolling, "{label}: edge scroll task must be stopped");
    for _ in 0..IDLE_TICK_CHECKS {
        visual.executor().advance_clock(EDGE_SCROLL_INTERVAL);
        visual.run_until_parked();
    }
    let (renders_after, top_after) = with_main_view(visual, window, |view, _window, cx| {
        (
            view.timeline_render_count(cx),
            view.timeline_scroll_top_item(cx),
        )
    });
    assert_eq!(
        renders_after, renders_before,
        "{label}: zero timeline frames may be requested after drag stops"
    );
    assert_eq!(
        top_after, top_before,
        "{label}: scroll position must stay idle"
    );
}

#[gpui::test]
fn b62_a14_11_a14_07_drag_below_folded_user_message_and_overflowing_approval_card(
    cx: &mut TestAppContext,
) {
    let folded_text: String = (1..=FOLDED_LINE_COUNT)
        .map(|n| format!("Folded user line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let runs_a = vec![
        json!({ "run_id": "r1", "ordinal": 1, "status": "completed" }),
        json!({ "run_id": "r2", "ordinal": 2, "status": "completed" }),
    ];
    let items_a = vec![
        msg_in_run("u-fold", "r1", "user", 1, &folded_text),
        msg_in_run("a1", "r1", "assistant", 2, "Visible first below fold"),
        msg_in_run("a2", "r2", "assistant", 3, "Visible second below fold"),
    ];
    let (_dir_a, window_a, mut visual_a) = open_window_with_data(
        cx,
        "clipped-folded",
        WINDOW_HEIGHT,
        thread_data(1, runs_a, vec![], items_a, false, None),
    );
    let first_a = support::bounds_of(&mut visual_a, "timeline-assistant-text-a1").expect("a1");
    let second_a = support::bounds_of(&mut visual_a, "timeline-assistant-text-a2").expect("a2");
    let start_a = point(first_a.origin.x + px(INSET_X), first_a.center().y);
    let end_a = point(second_a.right() - px(INSET_X), second_a.center().y);
    visual_a.simulate_mouse_down(start_a, MouseButton::Left, Modifiers::none());
    visual_a.simulate_mouse_move(end_a, Some(MouseButton::Left), Modifiers::none());
    visual_a.simulate_mouse_up(end_a, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual_a);

    let copied_a = copy_clipboard(&mut visual_a).expect("copy below folded user message");
    assert!(
        copied_a.contains("Visible first below fold"),
        "got {copied_a:?}"
    );
    assert!(
        copied_a.contains("Visible second below fold"),
        "got {copied_a:?}"
    );
    assert!(
        !copied_a.contains("Folded user line"),
        "clipped folded user overflow must not hijack drag below it, got {copied_a:?}"
    );

    // Now test directly below an overflowing 30-line waiting approval card.
    let approval_detail: String = (1..=OVERFLOW_APPROVAL_LINES)
        .map(|n| format!("echo approval-cmd-line-{n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let runs_b = vec![
        json!({ "run_id": "r1", "ordinal": 1, "status": "running" }),
        json!({ "run_id": "r2", "ordinal": 2, "status": "completed" }),
    ];
    let pending_b = vec![json!({
        "request_id": "req-over",
        "kind": "command",
        "answer_state": "live"
    })];
    let items_b = vec![
        json!({
            "item_id": "app-over",
            "thread_id": "t1",
            "run_id": "r1",
            "ordinal": 1,
            "type": "approval_request",
            "status": "waiting",
            "body": {
                "request_id": "req-over",
                "kind": "command",
                "detail": approval_detail
            },
            "updated_at": "2026-12-25T07:00:02Z"
        }),
        msg_in_run("b1", "r1", "assistant", 2, "Visible first below approval"),
        msg_in_run("b2", "r2", "assistant", 3, "Visible second below approval"),
    ];
    with_main_view(&mut visual_a, window_a, |view, _window, cx| {
        view.apply_thread_data(
            Some(thread_data(2, runs_b, pending_b, items_b, false, None)),
            cx,
        );
    });
    for _ in 0..SETTLE_DRAWS {
        support::draw(&mut visual_a);
    }

    let first_b = support::bounds_of(&mut visual_a, "timeline-assistant-text-b1").expect("b1");
    let second_b = support::bounds_of(&mut visual_a, "timeline-assistant-text-b2").expect("b2");
    let start_b = point(first_b.origin.x + px(INSET_X), first_b.center().y);
    let end_b = point(second_b.right() - px(INSET_X), second_b.center().y);
    visual_a.simulate_mouse_down(start_b, MouseButton::Left, Modifiers::none());
    visual_a.simulate_mouse_move(end_b, Some(MouseButton::Left), Modifiers::none());
    visual_a.simulate_mouse_up(end_b, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual_a);

    let copied_b = copy_clipboard(&mut visual_a).expect("copy below overflowing approval card");
    assert!(
        copied_b.contains("Visible first below approval"),
        "got {copied_b:?}"
    );
    assert!(
        copied_b.contains("Visible second below approval"),
        "got {copied_b:?}"
    );
    assert!(
        !copied_b.contains("approval-cmd-line"),
        "clipped approval overflow must not hijack drag below it, got {copied_b:?}"
    );
}

#[gpui::test]
fn b27_b62_a14_11_a14_07_lost_mouse_up_stops_drag_and_edge_scroll(cx: &mut TestAppContext) {
    let data = many_rows_data(35, false);
    let (_dir, window, mut visual) =
        open_window_with_data(cx, "lost-mouse-up", SHORT_WINDOW_HEIGHT, data.clone());

    // 1. Window deactivation cancels drag and 16 ms edge scroll with zero further frames.
    start_top_edge_drag(&mut visual, "timeline-assistant-text-m-35");
    assert!(with_main_view(&mut visual, window, |view, _, cx| {
        view.timeline_is_dragging(cx) && view.timeline_is_edge_scrolling(cx)
    }));
    visual.deactivate_window();
    support::draw(&mut visual);
    assert_no_further_edge_frames(&mut visual, window, "window deactivation");

    // Reactivate and restore data for case 2: opening Settings stops drag and edge scroll.
    support::activate(&mut visual);
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_thread_data(Some(data.clone()), cx);
    });
    support::draw(&mut visual);
    start_top_edge_drag(&mut visual, "timeline-assistant-text-m-35");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(None, window, cx);
    });
    support::draw(&mut visual);
    assert_no_further_edge_frames(&mut visual, window, "open settings");

    // Close settings and test case 3: route Loading and Failed stop drag and edge scroll.
    with_main_view(&mut visual, window, |view, window, cx| {
        view.settings_screen()
            .update(cx, |screen, cx| screen.close(window, cx));
    });
    support::draw(&mut visual);
    start_top_edge_drag(&mut visual, "timeline-assistant-text-m-35");
    let loading = ThreadData {
        environment_id: Some("env-1".to_string()),
        thread_id: "t1".to_string(),
        revision: 2,
        phase: ThreadPhase::Synchronizing,
        has_projection: false,
        failure: None,
        absent: false,
        title: Some("Selection edge thread".to_string()),
        note: None,
        projection: None,
        item_overrides: None,
    };
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_thread_data(Some(loading), cx);
    });
    support::draw(&mut visual);
    assert_no_further_edge_frames(&mut visual, window, "route Loading");

    let mut live_rev3 = data.clone();
    live_rev3.revision = 3;
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_thread_data(Some(live_rev3), cx);
    });
    for _ in 0..SETTLE_DRAWS {
        support::draw(&mut visual);
    }
    start_top_edge_drag(&mut visual, "timeline-assistant-text-m-35");
    let failed = ThreadData {
        environment_id: Some("env-1".to_string()),
        thread_id: "t1".to_string(),
        revision: 4,
        phase: ThreadPhase::Synchronizing,
        has_projection: false,
        failure: Some(ThreadFailure {
            cause: "lost connection".to_string(),
        }),
        absent: false,
        title: Some("Selection edge thread".to_string()),
        note: None,
        projection: None,
        item_overrides: None,
    };
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_thread_data(Some(failed), cx);
    });
    support::draw(&mut visual);
    assert_no_further_edge_frames(&mut visual, window, "route Failed");

    // Restore live thread and test case 4: dragged row removed stops drag and edge scroll.
    let mut live_rev5 = data.clone();
    live_rev5.revision = 5;
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_thread_data(Some(live_rev5), cx);
    });
    for _ in 0..SETTLE_DRAWS {
        support::draw(&mut visual);
    }
    start_top_edge_drag(&mut visual, "timeline-assistant-text-m-35");
    let mut without_bottom = many_rows_data(34, false);
    without_bottom.revision = 6;
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_thread_data(Some(without_bottom), cx);
    });
    support::draw(&mut visual);
    assert_no_further_edge_frames(&mut visual, window, "row removed during drag");

    // Case 5 (N3): opening an open_parts sidebar overlay in a narrow window stops drag.
    let mut live_rev7 = data;
    live_rev7.revision = 7;
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_thread_data(Some(live_rev7), cx);
    });
    visual.simulate_resize(size(px(700.0), px(SHORT_WINDOW_HEIGHT as f32)));
    for _ in 0..SETTLE_DRAWS {
        support::draw(&mut visual);
    }
    start_top_edge_drag(&mut visual, "timeline-assistant-text-m-35");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.toggle_sidebar(window, cx);
    });
    support::draw(&mut visual);
    assert_no_further_edge_frames(&mut visual, window, "narrow sidebar open_parts overlay");
}

#[gpui::test]
fn b62_a14_11_a14_07_detail_only_tool_shrink_and_capture_mouse_up_passthrough(
    cx: &mut TestAppContext,
) {
    let runs = vec![json!({ "run_id": "r1", "ordinal": 1, "status": "running" })];
    let tool_full = json!({
        "item_id": "tool-1",
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": 1,
        "type": "command",
        "status": "completed",
        "body": {
            "title": "Run checks",
            "input": "cargo test",
            "output": "long command output text"
        },
        "updated_at": "2026-12-25T07:00:02Z"
    });
    let items = vec![
        msg_in_run("a1", "r1", "assistant", 0, "Anchor above tool"),
        tool_full,
    ];
    let (_dir, window, mut visual) = open_window_with_data(
        cx,
        "detail-shrink-passthrough",
        WINDOW_HEIGHT,
        thread_data(1, runs.clone(), vec![], items.clone(), false, None),
    );

    // Open tool-1, then drag from a1 down over tool-1's output and release on tool header.
    let header = support::bounds_of(&mut visual, "timeline-tool-header-tool-1").expect("header");
    visual.simulate_click(header.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, "timeline-tool-detail-tool-1").is_some());

    let detail = support::bounds_of(&mut visual, "timeline-tool-detail-tool-1").expect("detail");
    let a1 = support::bounds_of(&mut visual, "timeline-assistant-text-a1").expect("a1");
    let start = point(a1.origin.x + px(INSET_X), a1.center().y);
    let inside_detail = point(detail.right() - px(INSET_X), detail.bottom() - px(INSET_X));
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(inside_detail, Some(MouseButton::Left), Modifiers::none());
    support::draw(&mut visual);
    assert!(with_main_view(&mut visual, window, |view, _, cx| {
        view.timeline_has_selection(cx) && view.timeline_is_dragging(cx)
    }));

    // Detail-only update drops output while input stays: ToolRow stays equal and view syncs.
    let renders_before = with_main_view(&mut visual, window, |view, _, cx| {
        view.timeline_render_count(cx)
    });
    let tool_no_output = json!({
        "item_id": "tool-1",
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": 1,
        "type": "command",
        "status": "completed",
        "body": {
            "title": "Run checks",
            "input": "cargo test"
        },
        "updated_at": "2026-12-25T07:00:02Z"
    });
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_thread_data(
            Some(thread_data(
                2,
                runs,
                vec![],
                vec![items[0].clone(), tool_no_output],
                false,
                None,
            )),
            cx,
        );
    });
    support::draw(&mut visual);
    assert!(with_main_view(&mut visual, window, |view, _, cx| {
        !view.timeline_has_selection(cx)
            && !view.timeline_is_dragging(cx)
            && view.timeline_render_count(cx) > renders_before
    }));
    visual.simulate_mouse_move(
        point(a1.right() - px(INSET_X), a1.center().y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    support::draw(&mut visual);
    assert!(
        with_main_view(&mut visual, window, |view, _, cx| {
            !view.timeline_has_selection(cx) && !view.timeline_is_dragging(cx)
        }),
        "left-pressed mouse move after detail-only clear must not revive drag"
    );
    visual.simulate_mouse_up(
        point(a1.right() - px(INSET_X), a1.center().y),
        MouseButton::Left,
        Modifiers::none(),
    );

    // Capture-phase MouseUpEvent finishes drag without swallowing mouse-up for controls below.
    assert!(
        support::bounds_of(&mut visual, "timeline-tool-detail-tool-1").is_some(),
        "tool detail with input must stay open before capture mouse-up check"
    );
    let header_again =
        support::bounds_of(&mut visual, "timeline-tool-header-tool-1").expect("header again");
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(
        header_again.center(),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    visual.simulate_mouse_up(header_again.center(), MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    assert!(with_main_view(&mut visual, window, |view, _, cx| {
        !view.timeline_is_dragging(cx)
    }));
    assert!(
        support::bounds_of(&mut visual, "timeline-tool-detail-tool-1").is_some(),
        "tool detail must still be open before header click"
    );
    visual.simulate_click(header_again.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(
        support::bounds_of(&mut visual, "timeline-tool-detail-tool-1").is_none(),
        "tool header click after capture mouse-up must still close tool detail"
    );
}

#[gpui::test]
fn b27_b32_11_a14_07_edge_scroll_pauses_while_history_loading_and_resumes_on_prepend(
    cx: &mut TestAppContext,
) {
    let data = many_rows_data(35, true);
    let older_items: Vec<Value> = (1..=10u64)
        .map(|n| {
            msg_in_run(
                &format!("m-{n}"),
                &format!("r-{n}"),
                "assistant",
                n,
                &format!("Older message {n}"),
            )
        })
        .collect();
    let (_dir, window, mut visual) =
        open_window_with_data(cx, "edge-loading-pause", SHORT_WINDOW_HEIGHT, data);
    let history_port = ScriptedHistoryPort::new();
    let port_handle = history_port.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.set_timeline_history_port(Box::new(history_port), cx);
    });
    support::draw(&mut visual);

    start_top_edge_drag(&mut visual, "timeline-assistant-text-m-35");

    // Step until history request is issued and edge scroll reaches top and pauses.
    let mut pending_request = None;
    for _ in 0..EDGE_SCROLL_STEPS {
        visual.executor().advance_clock(EDGE_SCROLL_INTERVAL);
        visual.run_until_parked();
        support::draw(&mut visual);
        for req in port_handle.take() {
            pending_request = Some(req);
        }
        let scrolling = with_main_view(&mut visual, window, |view, _, cx| {
            view.timeline_is_edge_scrolling(cx)
        });
        if pending_request.is_some() && !scrolling {
            break;
        }
    }

    let req = pending_request.expect("top edge drag must trigger older history load");
    let (dragging_while_loading, scrolling_while_loading, renders_before) =
        with_main_view(&mut visual, window, |view, _, cx| {
            (
                view.timeline_is_dragging(cx),
                view.timeline_is_edge_scrolling(cx),
                view.timeline_render_count(cx),
            )
        });
    assert!(
        dragging_while_loading,
        "drag must remain active while loading"
    );
    assert!(
        !scrolling_while_loading,
        "edge scroll timer must stop at top while HistoryPhase::Loading waits"
    );

    // Advance many 16 ms intervals while loading stays in flight: zero extra frames.
    for _ in 0..IDLE_TICK_CHECKS {
        visual.executor().advance_clock(EDGE_SCROLL_INTERVAL);
        visual.run_until_parked();
    }
    let renders_after = with_main_view(&mut visual, window, |view, _, cx| {
        view.timeline_render_count(cx)
    });
    assert_eq!(
        renders_after, renders_before,
        "loading at top edge must not spin or notify every 16 ms"
    );

    // Deliver the older page: edge scroll resumes automatically and reaches m-1.
    let page = HistoryPageOutcome {
        items: older_items,
        next_cursor: None,
        has_older_items: false,
    };
    with_main_view(&mut visual, window, |view, _window, cx| {
        let _ = view.finish_timeline_history_load(
            req.request_id,
            &req.thread_id,
            &req.token,
            Ok(page),
            cx,
        );
    });
    assert!(
        with_main_view(&mut visual, window, |view, _, cx| {
            view.timeline_is_edge_scrolling(cx)
        }),
        "edge scroll must resume after older rows prepend while drag continues"
    );

    for _ in 0..EDGE_SCROLL_STEPS {
        visual.executor().advance_clock(EDGE_SCROLL_INTERVAL);
        visual.run_until_parked();
        support::draw(&mut visual);
        if support::bounds_of(&mut visual, "timeline-row-m-1").is_some() {
            visual.executor().advance_clock(EDGE_SCROLL_INTERVAL);
            visual.run_until_parked();
            support::draw(&mut visual);
            break;
        }
    }

    let list_bounds = support::bounds_of(&mut visual, "timeline-list").expect("timeline list");
    let release = point(
        list_bounds.origin.x + px(INSET_X),
        list_bounds.top() - px(EDGE_OUTSIDE_OFFSET),
    );
    visual.simulate_mouse_up(release, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);

    let copied = copy_clipboard(&mut visual).expect("copied text after pause and resume");
    assert!(
        copied.contains("Older message 1"),
        "got len={}",
        copied.len()
    );
    assert!(
        copied.contains(&format!(
            "Older message 10{BLOCK_SEPARATOR}Recent message 11"
        )),
        "expected empty line across older history boundary"
    );
    assert!(copied.contains("Recent message 35"));
}
