//! Window tests for cross-block and cross-message timeline text selection.
//! Covers spec 11 B62, B27, A14 and strict count row 11-A14-07.

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext,
    VisualTestContext, point, px, size,
};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::main_window::{AppRuntime, install_quit_observer, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::timeline_history::{HistoryLoadPort, HistoryLoadRequest, HistoryPageOutcome};
use raktar_app::timeline_selection::{BLOCK_SEPARATOR, EDGE_SCROLL_INTERVAL};
use raktar_app::url_opener::{AppUrlOpener, UrlOpener};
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
const SETTLE_DRAWS: usize = 5;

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

fn msg(id: &str, role: &str, ordinal: u64, text: &str) -> Value {
    msg_in_run(id, "r1", role, ordinal, text)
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
        title: Some("Selection thread".to_string()),
        note: None,
        projection: Some(Arc::new(json!({
            "thread": { "thread_id": "t1", "title": "Selection thread" },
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
        threads: vec![ThreadRow::plain("t1", "p1", "Selection thread")].into(),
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

fn simulate_clicks(
    visual: &mut VisualTestContext,
    position: gpui::Point<gpui::Pixels>,
    click_count: usize,
    modifiers: Modifiers,
) {
    visual.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers,
        click_count,
        first_mouse: false,
    });
    visual.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers,
        click_count,
    });
    support::draw(visual);
}

fn copy_clipboard(visual: &mut VisualTestContext) -> Option<String> {
    visual.simulate_keystrokes(copy_shortcut());
    support::draw(visual);
    visual.read_from_clipboard().and_then(|item| item.text())
}

#[derive(Default, Clone)]
struct RecordingApprovalPort {
    requests: Arc<Mutex<Vec<ApprovalAnswerCall>>>,
}

impl ApprovalAnswerPort for RecordingApprovalPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.requests.lock().expect("requests lock").push(call);
        Ok(())
    }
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

#[gpui::test]
fn b62_a14_11_a14_07_drag_across_blocks_and_messages_copies_with_empty_lines(
    cx: &mut TestAppContext,
) {
    let runs = vec![
        json!({ "run_id": "r1", "ordinal": 1, "status": "completed" }),
        json!({ "run_id": "r2", "ordinal": 2, "status": "completed" }),
    ];
    let items = vec![
        msg_in_run("u1", "r1", "user", 1, "User prompt line"),
        msg_in_run(
            "a1",
            "r1",
            "assistant",
            2,
            "First block text\n\nSecond block text",
        ),
        msg_in_run("a2", "r2", "assistant", 3, "Third message text"),
    ];
    let data = thread_data(1, runs, vec![], items, false, None);
    let (_dir, window, mut visual) = open_window_with_data(cx, "cross-blocks", WINDOW_HEIGHT, data);

    let first = support::bounds_of(&mut visual, "timeline-assistant-text-a1")
        .expect("first assistant block bounds");
    let third = support::bounds_of(&mut visual, "timeline-assistant-text-a2")
        .expect("third message bounds");
    let start = point(first.origin.x + px(INSET_X), first.center().y);
    let end = point(third.right() - px(INSET_X), third.center().y);

    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);

    let copied = copy_clipboard(&mut visual).expect("copied cross-message text");
    assert!(
        copied.contains(&format!(
            "First block text{BLOCK_SEPARATOR}Second block text{BLOCK_SEPARATOR}Third message text"
        )) || (copied.contains("First block text")
            && copied.contains(&format!(
                "{BLOCK_SEPARATOR}Second block text{BLOCK_SEPARATOR}"
            ))
            && copied.contains("Third message")),
        "expected blocks separated by empty lines, got {copied:?}"
    );

    // Click without drag on text clears the active selection.
    simulate_clicks(&mut visual, start, 1, Modifiers::none());
    let has_sel = with_main_view(&mut visual, window, |view, _window, cx| {
        view.timeline_has_selection(cx)
    });
    assert!(!has_sel, "click without drag must clear selection");

    // Drag backward from third message into first message.
    visual.simulate_mouse_down(end, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(start, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(start, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);

    let backward = copy_clipboard(&mut visual).expect("copied backward selection");
    assert!(
        backward.contains("Second block text") && backward.contains(BLOCK_SEPARATOR),
        "expected backward drag across blocks to preserve reading order, got {backward:?}"
    );

    // Click on empty space clears selection.
    let list_bounds = support::bounds_of(&mut visual, "timeline-list").expect("timeline list");
    let empty = point(
        list_bounds.origin.x + px(6.0),
        list_bounds.origin.y + px(6.0),
    );
    simulate_clicks(&mut visual, empty, 1, Modifiers::none());
    let after_empty = with_main_view(&mut visual, window, |view, _window, cx| {
        view.timeline_has_selection(cx)
    });
    assert!(!after_empty, "click on empty space must clear selection");
}

#[gpui::test]
fn b62_a14_11_a14_07_double_click_triple_click_and_shift_click(cx: &mut TestAppContext) {
    let runs = vec![json!({ "run_id": "r1", "ordinal": 1, "status": "completed" })];
    let items = vec![msg(
        "a1",
        "assistant",
        1,
        "alpha beta gamma\n\ndelta epsilon",
    )];
    let data = thread_data(1, runs, vec![], items, false, None);
    let (_dir, _window, mut visual) = open_window_with_data(cx, "click-modes", WINDOW_HEIGHT, data);

    let first = support::bounds_of(&mut visual, "timeline-assistant-text-a1").expect("block 0");
    let second = support::bounds_of(&mut visual, "timeline-assistant-text-a1-1").expect("block 1");

    // Double click selects one word.
    let word_point = point(first.origin.x + px(10.0), first.center().y);
    simulate_clicks(&mut visual, word_point, 2, Modifiers::none());
    let word = copy_clipboard(&mut visual).expect("double-click copied word");
    assert_eq!(word, "alpha");

    // Shift + click extends selection into the second block.
    let shift_target = point(second.right() - px(INSET_X), second.center().y);
    simulate_clicks(&mut visual, shift_target, 1, Modifiers::shift());
    let extended = copy_clipboard(&mut visual).expect("shift-click copied text");
    assert!(
        extended.starts_with("alpha beta gamma\n\ndelta"),
        "expected shift-click to extend across blocks, got {extended:?}"
    );

    // Triple click selects the whole second block.
    let triple_point = point(second.origin.x + px(12.0), second.center().y);
    simulate_clicks(&mut visual, triple_point, 3, Modifiers::none());
    let block = copy_clipboard(&mut visual).expect("triple-click copied block");
    assert_eq!(block, "delta epsilon");
}

#[gpui::test]
fn b62_a14_11_a14_07_tool_row_and_approval_card_keep_presses_and_join_drag(
    cx: &mut TestAppContext,
) {
    let runs = vec![json!({ "run_id": "r1", "ordinal": 1, "status": "running" })];
    let pending = vec![json!({
        "request_id": "req-1",
        "kind": "command",
        "answer_state": "live"
    })];
    let items = vec![
        msg("a1", "assistant", 1, "Top anchor text"),
        json!({
            "item_id": "tool-1",
            "thread_id": "t1",
            "run_id": "r1",
            "ordinal": 2,
            "type": "command",
            "status": "completed",
            "body": { "title": "Run checks", "command": "cargo check", "output": "ok" },
            "updated_at": "2026-12-25T07:00:02Z"
        }),
        json!({
            "item_id": "app-1",
            "thread_id": "t1",
            "run_id": "r1",
            "ordinal": 3,
            "type": "approval_request",
            "status": "waiting",
            "body": { "request_id": "req-1", "kind": "command", "detail": "echo approve-me" },
            "updated_at": "2026-12-25T07:00:03Z"
        }),
        msg("a2", "assistant", 4, "Bottom anchor text"),
    ];
    let data = thread_data(1, runs, pending, items, false, None);
    let (_dir, window, mut visual) =
        open_window_with_data(cx, "controls-drag", WINDOW_HEIGHT, data);
    let port = RecordingApprovalPort::default();
    let requests = port.requests.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.set_timeline_answer_port(Box::new(port), cx);
    });

    // Clicking tool header toggles detail without starting text selection.
    let tool_header =
        support::bounds_of(&mut visual, "timeline-tool-header-tool-1").expect("tool header");
    visual.simulate_click(tool_header.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(
        support::bounds_of(&mut visual, "timeline-tool-detail-tool-1").is_some(),
        "tool header press must still open tool detail"
    );
    let has_sel = with_main_view(&mut visual, window, |view, _window, cx| {
        view.timeline_has_selection(cx)
    });
    assert!(!has_sel, "tool click must not start selection");

    // Dragging from a1 over tool-1 and app-1 to a2 includes their text in order.
    let top = support::bounds_of(&mut visual, "timeline-assistant-text-a1").expect("a1 bounds");
    let bottom = support::bounds_of(&mut visual, "timeline-assistant-text-a2").expect("a2 bounds");
    let start = point(top.origin.x + px(INSET_X), top.center().y);
    let end = point(bottom.right() - px(INSET_X), bottom.center().y);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);

    let copied = copy_clipboard(&mut visual).expect("copied across controls");
    assert!(copied.contains("Top anchor text"), "got {copied:?}");
    assert!(copied.contains("Run checks"), "got {copied:?}");
    assert!(copied.contains("echo approve-me"), "got {copied:?}");
    assert!(copied.contains("Bottom anchor"), "got {copied:?}");

    // Clicking the Approve button on the approval card still works.
    let approve =
        support::bounds_of(&mut visual, "timeline-approval-approve-req-1").expect("approve button");
    visual.simulate_click(approve.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        requests.lock().expect("requests lock").len(),
        1,
        "approval card press must still send approval"
    );
}

#[gpui::test]
fn b62_a14_11_a14_07_drag_across_link_and_selection_stays_on_growth_and_wrap(
    cx: &mut TestAppContext,
) {
    let opened = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&opened);
    cx.update(|app| {
        app.set_global(AppUrlOpener::new(UrlOpener::custom(Arc::new(move |url| {
            sink.lock().expect("opened lock").push(url.to_string());
            Ok(())
        }))));
    });

    let runs = vec![json!({ "run_id": "r1", "ordinal": 1, "status": "running" })];
    let long_code = "let value = 1234567890; ".repeat(20);
    let items = vec![
        msg(
            "a1",
            "assistant",
            1,
            &format!("Read [guide](https://example.org/guide) today.\n\n```rust\n{long_code}\n```"),
        ),
        msg("a2", "assistant", 2, "Streaming reply"),
    ];
    let data = thread_data(1, runs.clone(), vec![], items, false, None);
    let (_dir, window, mut visual) = open_window_with_data(cx, "link-wrap", WINDOW_HEIGHT, data);

    // Link press still opens URL.
    let link = support::bounds_of(&mut visual, "message-text-link-0").expect("link bounds");
    visual.simulate_click(link.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        opened.lock().expect("opened lock").as_slice(),
        &["https://example.org/guide"]
    );

    // Drag across the link from before it to after it copies all text including link label.
    let before = support::bounds_of(&mut visual, "message-text-part-0-0").expect("before link");
    let after = support::bounds_of(&mut visual, "message-text-part-0-2").expect("after link");
    let start = point(before.origin.x + px(2.0), before.center().y);
    let end = point(after.right() - px(2.0), after.center().y);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);

    let first_copy = copy_clipboard(&mut visual).expect("copy across link");
    assert!(
        first_copy.contains("guide"),
        "drag across link must include link text, got {first_copy:?}"
    );

    // Select inside the code block, toggle wrap, and assert the selection stays intact.
    let code_body =
        support::bounds_of(&mut visual, "message-text-code-body-1").expect("code block body");
    let code_start = point(code_body.origin.x + px(12.0), code_body.center().y);
    let code_end = point(code_body.origin.x + px(160.0), code_body.center().y);
    visual.simulate_mouse_down(code_start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(code_end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(code_end, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    let before_wrap = copy_clipboard(&mut visual).expect("copy inside code block before wrap");
    assert!(
        before_wrap.contains("let value") || before_wrap.contains("value"),
        "expected code block text selected before wrap toggle, got {before_wrap:?}"
    );

    let wrap = support::bounds_of(&mut visual, "message-text-wrap-1").expect("wrap button");
    visual.simulate_click(wrap.center(), Modifiers::none());
    support::draw(&mut visual);
    let after_wrap = copy_clipboard(&mut visual).expect("copy inside code block after wrap");
    assert_eq!(
        after_wrap, before_wrap,
        "code block selection must survive toggling wrap"
    );

    // Re-select across the link then grow content below without clicking away.
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    let before_growth = copy_clipboard(&mut visual).expect("copy before growth");

    let grown_items = vec![
        msg(
            "a1",
            "assistant",
            1,
            &format!("Read [guide](https://example.org/guide) today.\n\n```rust\n{long_code}\n```"),
        ),
        msg(
            "a2",
            "assistant",
            2,
            "Streaming reply with more words below",
        ),
        msg("a3", "assistant", 3, "Brand new message below"),
    ];
    let data2 = thread_data(2, runs, vec![], grown_items, false, None);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(data2), cx);
    });
    for _ in 0..SETTLE_DRAWS {
        support::draw(&mut visual);
    }
    let after_growth = copy_clipboard(&mut visual).expect("copy after growth");
    assert_eq!(after_growth, before_growth);
}

#[gpui::test]
fn b27_b62_a14_11_a14_07_edge_scroll_over_many_rows_loads_older_history_and_stops_follow(
    cx: &mut TestAppContext,
) {
    let runs: Vec<Value> = (1..=35u64)
        .map(|n| json!({ "run_id": format!("r-{n}"), "ordinal": n, "status": "completed" }))
        .collect();
    let recent_items: Vec<Value> = (11..=35u64)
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

    let data = thread_data(1, runs, vec![], recent_items, true, Some("page-1"));
    let (_dir, window, mut visual) =
        open_window_with_data(cx, "edge-scroll-older", SHORT_WINDOW_HEIGHT, data);
    let history_port = ScriptedHistoryPort::new();
    let port_handle = history_port.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.set_timeline_history_port(Box::new(history_port), cx);
    });
    support::draw(&mut visual);

    // Verify we start following at the bottom and older rows are not visible.
    let initially_following = with_main_view(&mut visual, window, |view, _window, cx| {
        view.timeline_is_following(cx)
    });
    assert!(initially_following);
    assert!(support::bounds_of(&mut visual, "timeline-row-m-11").is_none());

    let bottom_row =
        support::bounds_of(&mut visual, "timeline-assistant-text-m-35").expect("bottom row m-35");
    let list_bounds = support::bounds_of(&mut visual, "timeline-list").expect("timeline list");

    // Start drag near bottom, then drag past the top edge to trigger edge scroll.
    let start = point(bottom_row.right() - px(INSET_X), bottom_row.center().y);
    let above_top = point(
        bottom_row.origin.x + px(INSET_X),
        list_bounds.top() - px(EDGE_OUTSIDE_OFFSET),
    );
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(above_top, Some(MouseButton::Left), Modifiers::none());
    support::draw(&mut visual);

    let mut older_loaded = false;
    for _ in 0..EDGE_SCROLL_STEPS {
        visual.executor().advance_clock(EDGE_SCROLL_INTERVAL);
        visual.run_until_parked();
        support::draw(&mut visual);
        for req in port_handle.take() {
            older_loaded = true;
            let page = HistoryPageOutcome {
                items: older_items.clone(),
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
            for _ in 0..4 {
                support::draw(&mut visual);
            }
        }
        if older_loaded && support::bounds_of(&mut visual, "timeline-row-m-1").is_some() {
            // Let one more tick settle selection at the top older row.
            visual.executor().advance_clock(EDGE_SCROLL_INTERVAL);
            visual.run_until_parked();
            support::draw(&mut visual);
            break;
        }
    }

    visual.simulate_mouse_up(above_top, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);

    assert!(
        older_loaded,
        "dragging past the top edge must trigger older history load"
    );

    // B27: edge scroll counts as a scroll of the person so follow stopped.
    let still_following = with_main_view(&mut visual, window, |view, _window, cx| {
        view.timeline_is_following(cx)
    });
    assert!(!still_following, "edge scroll up must stop follow (B27)");
    assert!(
        support::bounds_of(&mut visual, "timeline-scroll-to-end").is_some(),
        "scroll-to-end control must show after follow stops"
    );

    assert!(
        support::bounds_of(&mut visual, "timeline-row-m-35").is_none(),
        "starting row must have left the viewport while selection stays intact"
    );

    let copied = copy_clipboard(&mut visual).expect("copied text after edge scroll");
    let idx_older = copied.find("Older message 1");
    let idx_mid = copied.find("Recent message 20");
    let idx_bottom = copied.find("Recent message 35");
    assert!(
        idx_older.is_some() && idx_mid.is_some() && idx_bottom.is_some(),
        "expected older, middle, and bottom rows in copied text, got len={}",
        copied.len()
    );
    assert!(idx_older < idx_mid && idx_mid < idx_bottom);
    assert!(
        copied.contains(&format!(
            "Older message 10{BLOCK_SEPARATOR}Recent message 11"
        )),
        "expected empty line between adjacent messages across history boundary"
    );
}
