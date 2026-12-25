mod support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, Bounds, Context, Entity, FocusHandle, Hsla, Modifiers, Pixels, TestAppContext,
    VisualTestContext, Window, div, rgb,
};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::control_look::{
    focus_mark_visible, focus_origin_watcher, handle_window_tab, install_focus_origin,
};
use raktar_app::control_look_rule::{ControlCursor, ControlKind, FocusOrigin, control_look_plan};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::message_text_view::MessageTextView;
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::texts;
use raktar_app::theme::{DARK_PALETTE, LIGHT_PALETTE, Palette, Theme, palette_for};
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};
use support::connected_snapshot;

const MAX_TAB_STEPS: usize = 60;
const DRAW_FRAMES: usize = 3;
const COLOR_TOLERANCE: f32 = 0.01;
const MIN_ALPHA: f32 = 0.9;
const ORIGIN_TOLERANCE: f32 = 2.0;
const PLACE_TOLERANCE: f32 = 1.0;
const LONG_CODE_LEN: usize = 1800;
const TOOL_OUTPUT_LINES: usize = 40;
const APPROVE_SELECTOR: &str = "timeline-approval-approve-req-1";
const DECLINE_SELECTOR: &str = "timeline-approval-decline-req-1";
const TOOL_ROW_SELECTOR: &str = "timeline-tool-row-c1";
const TOOL_DETAIL_SELECTOR: &str = "timeline-tool-detail-c1";
const TOOL_DETAIL_TEXT_SELECTOR: &str = "timeline-tool-detail-text-c1";
const SHORT_TOOL_ROW_SELECTOR: &str = "timeline-tool-row-c2";
const SHORT_TOOL_DETAIL_SELECTOR: &str = "timeline-tool-detail-c2";
const THOUGHT_ROW_SELECTOR: &str = "timeline-tool-row-th1";
const THOUGHT_DETAIL_SELECTOR: &str = "timeline-tool-detail-th1";
const THOUGHT_DETAIL_TEXT_SELECTOR: &str = "timeline-tool-detail-text-th1";
const SHORT_THOUGHT_ROW_SELECTOR: &str = "timeline-tool-row-th2";
const SHORT_THOUGHT_DETAIL_SELECTOR: &str = "timeline-tool-detail-th2";
const USER_ROW_SELECTOR: &str = "timeline-row-u1";
const USER_COPY_SELECTOR: &str = "timeline-copy-u1";
const USER_FOLD_SELECTOR: &str = "timeline-fold-u1";
const USER_TIME_SELECTOR: &str = "timeline-time-u1";
const ASSISTANT_ROW_SELECTOR: &str = "timeline-row-a1";
const ASSISTANT_COPY_SELECTOR: &str = "timeline-copy-a1";
const WRAP_SELECTOR: &str = "message-text-wrap-0";
const COPY_SELECTOR: &str = "message-text-copy-0";
const ROLE_BUTTON: &str = "Button";
const ASSISTANT_REPLY_TEXT: &str = "Assistant reply";
const SHORT_TOOL_OUTPUT: &str = "ok";
const SHORT_THOUGHT_TEXT: &str = "brief thought";
const MESSAGE_TIME_TEXT: &str = "2026-01-15T17:00:00Z";
const THOUGHT_LINES: usize = 40;
const SCROLL_END_TOLERANCE: f32 = 2.0;

type Calls = Rc<RefCell<Vec<ApprovalAnswerCall>>>;

struct RecordingPort {
    calls: Calls,
}

impl RecordingPort {
    fn new() -> (Self, Calls) {
        let calls = Rc::new(RefCell::new(Vec::new()));
        (
            Self {
                calls: Rc::clone(&calls),
            },
            calls,
        )
    }
}

impl ApprovalAnswerPort for RecordingPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.calls.borrow_mut().push(call);
        Ok(())
    }
}

struct CodeBlockHarness {
    root_focus: FocusHandle,
    text_view: Entity<MessageTextView>,
}

impl CodeBlockHarness {
    fn new(cx: &mut Context<Self>, text: String) -> Self {
        install_focus_origin(cx);
        let text_view = cx.new(|cx| MessageTextView::new(text, false, cx));
        Self {
            root_focus: cx.focus_handle(),
            text_view,
        }
    }
}

impl Render for CodeBlockHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = palette_for(cx);
        if window.focused(cx).is_none() {
            window.focus(&self.root_focus, cx);
        }
        div()
            .id("code-block-harness")
            .track_focus(&self.root_focus)
            .relative()
            .size_full()
            .bg(rgb(palette.background))
            .on_key_down(|event, window, cx| {
                if handle_window_tab(event, window, cx) {
                    cx.stop_propagation();
                }
            })
            .child(focus_origin_watcher())
            .child(self.text_view.clone())
    }
}

fn draw_frames(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_FRAMES {
        support::draw(visual);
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

fn open_connected_window(cx: &mut TestAppContext) -> (AnyWindowHandle, VisualTestContext, Calls) {
    let (port, calls) = RecordingPort::new();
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
    with_main(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.apply_shell_event(connected_snapshot("local"), Duration::ZERO, cx);
        view.set_timeline_answer_port(Box::new(port), cx);
        view.poll_at(Duration::ZERO, cx);
    });
    draw_frames(&mut visual);
    (window, visual, calls)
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

fn open_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, data: ThreadData) {
    with_main(visual, window, |view, window, cx| {
        view.open_route(thread_route(), window, cx);
        view.apply_catalog_data(catalog(), cx);
        view.apply_thread_data(Some(data), cx);
    });
    draw_frames(visual);
}

fn approval_thread() -> ThreadData {
    let pending = vec![json!({
        "request_id": "req-1",
        "kind": "command",
        "state": "pending",
        "answer_state": "live",
        "created_at": "t"
    })];
    let items = vec![json!({
        "item_id": "request:req-1",
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": 1,
        "type": "approval_request",
        "status": "waiting",
        "body": {
            "request_id": "req-1",
            "kind": "command",
            "detail": "cargo test",
            "reason": null,
            "paths_unknown": false,
            "started_at": "t"
        },
        "updated_at": "t"
    })];
    thread_data(Vec::new(), pending, items)
}

fn tool_thread() -> ThreadData {
    let output = "line\n".repeat(TOOL_OUTPUT_LINES);
    let runs = vec![json!({"run_id": "r1", "ordinal": 1, "status": "running"})];
    let items = vec![json!({
        "item_id": "c1",
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": 1,
        "type": "command",
        "status": "completed",
        "body": {"title": "Run tests", "output": output},
        "updated_at": "t"
    })];
    thread_data(runs, Vec::new(), items)
}

fn thread_data(runs: Vec<Value>, pending: Vec<Value>, items: Vec<Value>) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": "t1", "title": "Alpha"},
        "runs": runs,
        "pending_requests": pending,
        "items": items
    });
    ThreadData {
        environment_id: Some("local".to_string()),
        thread_id: "t1".to_string(),
        revision: 1,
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

fn focused_handle(visual: &mut VisualTestContext) -> Option<FocusHandle> {
    visual.update(|window, cx| window.focused(cx))
}

fn is_focused(visual: &mut VisualTestContext, handle: &FocusHandle) -> bool {
    visual.update(|window, _| handle.is_focused(window))
}

fn row_mark_visible(visual: &mut VisualTestContext, handle: &FocusHandle) -> bool {
    visual.update(|window, cx| focus_mark_visible(handle, ControlKind::Row, window, cx))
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

fn tab_until_mark(
    visual: &mut VisualTestContext,
    selector: &'static str,
    palette: Palette,
) -> bool {
    for _ in 0..MAX_TAB_STEPS {
        support::press(visual, "tab");
        draw_frames(visual);
        if has_focus_mark_quad(visual, selector, palette) {
            return true;
        }
    }
    false
}

fn assert_same_bounds(label: &str, before: Bounds<Pixels>, after: Bounds<Pixels>) {
    let dx = (before.origin.x.as_f32() - after.origin.x.as_f32()).abs();
    let dy = (before.origin.y.as_f32() - after.origin.y.as_f32()).abs();
    let dw = (before.size.width.as_f32() - after.size.width.as_f32()).abs();
    let dh = (before.size.height.as_f32() - after.size.height.as_f32()).abs();
    assert!(
        dx <= PLACE_TOLERANCE
            && dy <= PLACE_TOLERANCE
            && dw <= PLACE_TOLERANCE
            && dh <= PLACE_TOLERANCE,
        "{label} moved or resized: before={before:?} after={after:?}",
    );
}

#[gpui::test]
fn b60_b61_approval_card_tab_reaches_actions_and_enter_answers(cx: &mut TestAppContext) {
    let (window, mut visual, calls) = open_connected_window(cx);
    open_thread(&mut visual, window, approval_thread());

    let approve_before = visual.debug_bounds(APPROVE_SELECTOR).expect("approve");
    assert!(tab_until_mark(&mut visual, APPROVE_SELECTOR, LIGHT_PALETTE));
    let approve_after = visual.debug_bounds(APPROVE_SELECTOR).expect("approve");
    assert_same_bounds(APPROVE_SELECTOR, approve_before, approve_after);

    support::press(&mut visual, "tab");
    draw_frames(&mut visual);
    assert!(has_focus_mark_quad(
        &mut visual,
        DECLINE_SELECTOR,
        LIGHT_PALETTE
    ));

    support::press(&mut visual, "shift-tab");
    draw_frames(&mut visual);
    assert!(has_focus_mark_quad(
        &mut visual,
        APPROVE_SELECTOR,
        LIGHT_PALETTE
    ));

    support::press(&mut visual, "enter");
    draw_frames(&mut visual);
    assert_eq!(calls.borrow().len(), 1);
    assert!(!has_focus_mark_quad(
        &mut visual,
        APPROVE_SELECTOR,
        LIGHT_PALETTE
    ));
}

#[gpui::test]
fn b60_b63_disabled_approval_buttons_are_skipped_by_tab_and_ignore_click(cx: &mut TestAppContext) {
    let (window, mut visual, calls) = open_connected_window(cx);
    open_thread(&mut visual, window, approval_thread());

    // Start answering so both Approve and Decline become disabled.
    assert!(tab_until_mark(&mut visual, APPROVE_SELECTOR, LIGHT_PALETTE));
    support::press(&mut visual, "enter");
    draw_frames(&mut visual);
    assert_eq!(calls.borrow().len(), 1);

    for _ in 0..MAX_TAB_STEPS {
        support::press(&mut visual, "tab");
        draw_frames(&mut visual);
        assert!(!has_focus_mark_quad(
            &mut visual,
            APPROVE_SELECTOR,
            LIGHT_PALETTE
        ));
        assert!(!has_focus_mark_quad(
            &mut visual,
            DECLINE_SELECTOR,
            LIGHT_PALETTE
        ));
    }

    let approve_bounds = visual.debug_bounds(APPROVE_SELECTOR).expect("approve");
    visual.simulate_click(approve_bounds.center(), Modifiers::none());
    draw_frames(&mut visual);
    let decline_bounds = visual.debug_bounds(DECLINE_SELECTOR).expect("decline");
    visual.simulate_click(decline_bounds.center(), Modifiers::none());
    draw_frames(&mut visual);
    assert_eq!(calls.borrow().len(), 1);
}

#[gpui::test]
fn b60_b61_code_block_tab_reaches_wrap_and_copy_and_activates_by_keys(cx: &mut TestAppContext) {
    let line = "x".repeat(LONG_CODE_LEN);
    let markdown = format!("```rust title=\"Sample\"\n{line}\n```");
    cx.update(|app| app.set_global(Theme::light()));
    let (view, visual) = cx.add_window_view(|_, cx| CodeBlockHarness::new(cx, markdown));
    support::activate(visual);
    draw_frames(visual);

    assert!(tab_until_mark(visual, WRAP_SELECTOR, LIGHT_PALETTE));
    support::press(visual, "space");
    draw_frames(visual);
    let text_view = view.read_with(visual, |harness, _| harness.text_view.clone());
    assert!(!text_view.read_with(visual, |tv, _| tv.model().wrap_enabled(0)));

    support::press(visual, "tab");
    draw_frames(visual);
    assert!(has_focus_mark_quad(visual, COPY_SELECTOR, LIGHT_PALETTE));
    support::press(visual, "enter");
    draw_frames(visual);
    let clipboard = visual.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(clipboard, Some(line));

    let wrap_bounds = visual.debug_bounds(WRAP_SELECTOR).expect("wrap bounds");
    visual.simulate_click(wrap_bounds.center(), Modifiers::none());
    draw_frames(visual);
    assert!(!has_focus_mark_quad(visual, WRAP_SELECTOR, LIGHT_PALETTE));

    visual.update(|_, app| app.set_global(Theme::dark()));
    draw_frames(visual);
    assert!(tab_until_mark(visual, COPY_SELECTOR, DARK_PALETTE));
}

#[gpui::test]
fn b60_b61_tool_row_tab_shows_mark_and_enter_expands_and_collapses(cx: &mut TestAppContext) {
    let (window, mut visual, _calls) = open_connected_window(cx);
    open_thread(&mut visual, window, tool_thread());

    let row_before = visual.debug_bounds(TOOL_ROW_SELECTOR).expect("tool row");
    visual.simulate_click(row_before.center(), Modifiers::none());
    draw_frames(&mut visual);
    let tool_handle = focused_handle(&mut visual).expect("tool handle");
    assert!(visual.debug_bounds(TOOL_DETAIL_SELECTOR).is_some());
    assert!(!row_mark_visible(&mut visual, &tool_handle));

    visual.simulate_click(row_before.center(), Modifiers::none());
    draw_frames(&mut visual);
    assert!(visual.debug_bounds(TOOL_DETAIL_SELECTOR).is_none());

    support::press(&mut visual, "tab");
    draw_frames(&mut visual);
    assert!(!is_focused(&mut visual, &tool_handle));

    support::press(&mut visual, "shift-tab");
    draw_frames(&mut visual);
    assert!(is_focused(&mut visual, &tool_handle));
    assert!(row_mark_visible(&mut visual, &tool_handle));
    let row_after = visual.debug_bounds(TOOL_ROW_SELECTOR).expect("tool row");
    assert_same_bounds(TOOL_ROW_SELECTOR, row_before, row_after);

    support::press(&mut visual, "enter");
    draw_frames(&mut visual);
    assert!(visual.debug_bounds(TOOL_DETAIL_SELECTOR).is_some());

    support::press(&mut visual, "enter");
    draw_frames(&mut visual);
    assert!(visual.debug_bounds(TOOL_DETAIL_SELECTOR).is_none());
}

fn r5_messages_thread(user_text: &str) -> ThreadData {
    let runs = vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})];
    let items = vec![
        json!({
            "item_id": "u1",
            "thread_id": "t1",
            "run_id": "r1",
            "ordinal": 1,
            "type": "message",
            "status": "completed",
            "body": {
                "role": "user",
                "maker": "user",
                "text": user_text,
                "created_at": MESSAGE_TIME_TEXT
            },
            "updated_at": MESSAGE_TIME_TEXT
        }),
        json!({
            "item_id": "a1",
            "thread_id": "t1",
            "run_id": "r1",
            "ordinal": 2,
            "type": "message",
            "status": "completed",
            "body": {
                "role": "assistant",
                "maker": "assistant",
                "text": ASSISTANT_REPLY_TEXT,
                "created_at": MESSAGE_TIME_TEXT
            },
            "updated_at": MESSAGE_TIME_TEXT
        }),
    ];
    thread_data(runs, Vec::new(), items)
}

fn msg_item(id: &str, ordinal: u64, text: &str) -> Value {
    json!({"item_id": id, "thread_id": "t1", "run_id": "r1", "ordinal": ordinal, "type": "message", "status": "completed", "body": {"role": "assistant", "maker": "assistant", "text": text, "created_at": MESSAGE_TIME_TEXT}, "updated_at": MESSAGE_TIME_TEXT})
}

fn two_tool_details_thread() -> ThreadData {
    let output = "line\n".repeat(TOOL_OUTPUT_LINES);
    let runs = vec![json!({"run_id": "r1", "ordinal": 1, "status": "running"})];
    let items = vec![
        json!({"item_id": "c1", "thread_id": "t1", "run_id": "r1", "ordinal": 1, "type": "command", "status": "completed", "body": {"title": "Long command", "output": output}, "updated_at": MESSAGE_TIME_TEXT}),
        msg_item("m-sep", 2, "Next check"),
        json!({"item_id": "c2", "thread_id": "t1", "run_id": "r1", "ordinal": 3, "type": "command", "status": "completed", "body": {"title": "Short command", "output": SHORT_TOOL_OUTPUT}, "updated_at": MESSAGE_TIME_TEXT}),
    ];
    thread_data(runs, Vec::new(), items)
}

fn two_thoughts_thread() -> ThreadData {
    let long_thought = "thought line\n\n".repeat(THOUGHT_LINES);
    let runs = vec![json!({"run_id": "r1", "ordinal": 1, "status": "running"})];
    let items = vec![
        json!({"item_id": "th1", "thread_id": "t1", "run_id": "r1", "ordinal": 1, "type": "reasoning", "status": "completed", "body": {"text": long_thought}, "updated_at": MESSAGE_TIME_TEXT}),
        msg_item("m-sep-th", 2, "Next thought"),
        json!({"item_id": "th2", "thread_id": "t1", "run_id": "r1", "ordinal": 3, "type": "reasoning", "status": "completed", "body": {"text": SHORT_THOUGHT_TEXT}, "updated_at": MESSAGE_TIME_TEXT}),
    ];
    thread_data(runs, Vec::new(), items)
}

fn has_copy_button_role(visual: &mut VisualTestContext) -> bool {
    visual.simulate_accessibility_activation();
    draw_frames(visual);
    let raw = support::a11y_tree(visual);
    let Ok(root) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    root.get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|nodes| nodes.values())
        .any(|node| {
            let Some(aria) = node.get("aria") else {
                return false;
            };
            aria.get("role").and_then(Value::as_str) == Some(ROLE_BUTTON)
                && aria.get("label").and_then(Value::as_str)
                    == Some(texts::TIMELINE_COPY_ARIA_LABEL)
        })
}

fn assert_non_empty_bounds(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("bounds");
    assert!(
        bounds.size.width.as_f32() > 0.0 && bounds.size.height.as_f32() > 0.0,
        "{selector} has empty bounds: {bounds:?}",
    );
}

fn tab_to_user_copy_skipping_rows(visual: &mut VisualTestContext) -> bool {
    for _ in 0..MAX_TAB_STEPS {
        support::press(visual, "tab");
        draw_frames(visual);
        assert!(!has_focus_mark_quad(
            visual,
            USER_ROW_SELECTOR,
            LIGHT_PALETTE
        ));
        assert!(!has_focus_mark_quad(
            visual,
            ASSISTANT_ROW_SELECTOR,
            LIGHT_PALETTE
        ));
        if has_focus_mark_quad(visual, USER_COPY_SELECTOR, LIGHT_PALETTE) {
            return true;
        }
    }
    false
}

fn open_row_by_click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("row bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    draw_frames(visual);
}

fn text_top_after_key(
    visual: &mut VisualTestContext,
    key: &'static str,
    text_selector: &'static str,
) -> Bounds<Pixels> {
    support::press(visual, key);
    draw_frames(visual);
    visual.debug_bounds(text_selector).expect("detail text")
}

fn assert_scroll_box_keys(
    visual: &mut VisualTestContext,
    box_selector: &'static str,
    text_selector: &'static str,
) {
    let box_bounds = visual.debug_bounds(box_selector).expect("scroll box");
    let start_y = visual
        .debug_bounds(text_selector)
        .expect("start text")
        .origin
        .y
        .as_f32();
    let down_y = text_top_after_key(visual, "down", text_selector)
        .origin
        .y
        .as_f32();
    assert!(
        down_y < start_y,
        "down did not scroll: {start_y} -> {down_y}"
    );
    let page_y = text_top_after_key(visual, "pagedown", text_selector)
        .origin
        .y
        .as_f32();
    assert!(
        page_y < down_y,
        "pagedown did not scroll: {down_y} -> {page_y}"
    );
    let end_bounds = text_top_after_key(visual, "end", text_selector);
    assert!(end_bounds.origin.y.as_f32() <= page_y);
    assert!(end_bounds.bottom().as_f32() <= box_bounds.bottom().as_f32() + SCROLL_END_TOLERANCE);
    let home_y = text_top_after_key(visual, "home", text_selector)
        .origin
        .y
        .as_f32();
    assert!((home_y - start_y).abs() <= PLACE_TOLERANCE);
    let _ = text_top_after_key(visual, "down", text_selector);
    let up_y = text_top_after_key(visual, "up", text_selector)
        .origin
        .y
        .as_f32();
    assert!((up_y - start_y).abs() <= PLACE_TOLERANCE);
}

fn assert_never_focused_by_tab(visual: &mut VisualTestContext, selector: &'static str) {
    for _ in 0..MAX_TAB_STEPS {
        support::press(visual, "tab");
        draw_frames(visual);
        assert!(
            !has_focus_mark_quad(visual, selector, LIGHT_PALETTE),
            "{selector} should not be a tab stop",
        );
    }
}

#[gpui::test]
fn r5_b60_b61_b9_message_rows_skip_tab_copy_has_size_and_focus_shows_time(cx: &mut TestAppContext) {
    let user_text = "line\n".repeat(TOOL_OUTPUT_LINES);
    let (window, mut visual, _calls) = open_connected_window(cx);
    open_thread(&mut visual, window, r5_messages_thread(&user_text));
    assert!(visual.debug_bounds(USER_COPY_SELECTOR).is_none());
    assert!(visual.debug_bounds(ASSISTANT_COPY_SELECTOR).is_none());
    assert!(visual.debug_bounds(USER_TIME_SELECTOR).is_none());
    // U4: copy button always keeps its role and name, has no hand/fill when hidden,
    // and Show more keeps its exact place.
    assert!(has_copy_button_role(&mut visual));
    let hidden_plan = control_look_plan(ControlKind::HiddenButton, FocusOrigin::Pointer, true);
    assert_eq!(hidden_plan.cursor, ControlCursor::Default);
    assert!(!hidden_plan.hover_fill);
    let fold_before = visual
        .debug_bounds(USER_FOLD_SELECTOR)
        .expect("fold before");

    assert!(tab_to_user_copy_skipping_rows(&mut visual));
    let fold_after = visual.debug_bounds(USER_FOLD_SELECTOR).expect("fold after");
    assert_same_bounds(USER_FOLD_SELECTOR, fold_before, fold_after);
    assert_non_empty_bounds(&mut visual, USER_COPY_SELECTOR);
    assert!(has_copy_button_role(&mut visual));
    assert!(visual.debug_bounds(USER_TIME_SELECTOR).is_some());
    support::press(&mut visual, "enter");
    draw_frames(&mut visual);
    let copied_user = visual.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied_user.as_deref(), Some(user_text.as_str()));

    support::press(&mut visual, "tab");
    draw_frames(&mut visual);
    assert!(has_focus_mark_quad(
        &mut visual,
        USER_FOLD_SELECTOR,
        LIGHT_PALETTE
    ));
    assert!(visual.debug_bounds(USER_TIME_SELECTOR).is_some());

    support::press(&mut visual, "tab");
    draw_frames(&mut visual);
    assert!(has_focus_mark_quad(
        &mut visual,
        ASSISTANT_COPY_SELECTOR,
        LIGHT_PALETTE
    ));
    assert!(visual.debug_bounds(USER_TIME_SELECTOR).is_none());
    assert_non_empty_bounds(&mut visual, ASSISTANT_COPY_SELECTOR);
    assert!(has_copy_button_role(&mut visual));
    support::press(&mut visual, "enter");
    draw_frames(&mut visual);
    let copied_agent = visual.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied_agent.as_deref(), Some(ASSISTANT_REPLY_TEXT));
}

#[gpui::test]
fn r7_b67_overflowing_tool_detail_is_tab_stop_and_scrolls_with_keys(cx: &mut TestAppContext) {
    let (window, mut visual, _calls) = open_connected_window(cx);
    open_thread(&mut visual, window, two_tool_details_thread());
    open_row_by_click(&mut visual, SHORT_TOOL_ROW_SELECTOR);
    open_row_by_click(&mut visual, TOOL_ROW_SELECTOR);
    assert!(visual.debug_bounds(TOOL_DETAIL_SELECTOR).is_some());
    assert!(visual.debug_bounds(SHORT_TOOL_DETAIL_SELECTOR).is_some());

    assert!(tab_until_mark(
        &mut visual,
        TOOL_DETAIL_SELECTOR,
        LIGHT_PALETTE
    ));
    assert_scroll_box_keys(&mut visual, TOOL_DETAIL_SELECTOR, TOOL_DETAIL_TEXT_SELECTOR);
    assert_never_focused_by_tab(&mut visual, SHORT_TOOL_DETAIL_SELECTOR);
}

#[gpui::test]
fn r7_b67_overflowing_thought_detail_is_tab_stop_and_scrolls_with_keys(cx: &mut TestAppContext) {
    let (window, mut visual, _calls) = open_connected_window(cx);
    open_thread(&mut visual, window, two_thoughts_thread());
    open_row_by_click(&mut visual, SHORT_THOUGHT_ROW_SELECTOR);
    open_row_by_click(&mut visual, THOUGHT_ROW_SELECTOR);
    assert!(visual.debug_bounds(THOUGHT_DETAIL_SELECTOR).is_some());
    assert!(visual.debug_bounds(SHORT_THOUGHT_DETAIL_SELECTOR).is_some());

    assert!(tab_until_mark(
        &mut visual,
        THOUGHT_DETAIL_SELECTOR,
        LIGHT_PALETTE
    ));
    assert_scroll_box_keys(
        &mut visual,
        THOUGHT_DETAIL_SELECTOR,
        THOUGHT_DETAIL_TEXT_SELECTOR,
    );
    assert_never_focused_by_tab(&mut visual, SHORT_THOUGHT_DETAIL_SELECTOR);
}
