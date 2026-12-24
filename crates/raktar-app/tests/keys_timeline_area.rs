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
use raktar_app::control_look_rule::ControlKind;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::message_text_view::MessageTextView;
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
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
const WRAP_SELECTOR: &str = "message-text-wrap-0";
const COPY_SELECTOR: &str = "message-text-copy-0";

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
    text_view: Entity<MessageTextView>,
}

impl CodeBlockHarness {
    fn new(cx: &mut Context<Self>, text: String) -> Self {
        install_focus_origin(cx);
        let text_view = cx.new(|cx| MessageTextView::new(text, false, cx));
        Self { text_view }
    }
}

impl Render for CodeBlockHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = palette_for(cx);
        div()
            .id("code-block-harness")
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
