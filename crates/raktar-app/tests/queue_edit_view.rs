mod support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext, px, size,
};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::chooser_texts;
use raktar_app::composer_texts;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::local_state::ThreadTextKey;
use raktar_app::permission_mode_view::SetPermissionModeCall;
use raktar_app::queue_host::QueueCall;
use raktar_app::queue_texts;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::stop_texts;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::theme::TOP_BAR_HEIGHT;
use raktar_client::{
    ClientError, EditQueuedMessageInput, EditQueuedMessageReply, RemoveQueuedMessageInput,
    RemoveQueuedMessageReply, SetThreadPermissionModeInput,
};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::{Value, json};
use support::composer::*;
use support::stop::{
    RecordingStopCall, apply_catalog, catalog, click_selector, draw_settled, first_visible_row,
    focus_composer, long_items, scroll_to_middle,
};

const PLACE_TOLERANCE: f32 = 1.0;
const NARROW_WIDTH: f32 = 400.0;
const NARROW_HEIGHT: f32 = 700.0;
const FOCUS_TAB_LIMIT: usize = 64;
const ACTIVE_RUN: &str = "r1";
const Q1: &str = "q1";
const Q2: &str = "q2";
const Q3: &str = "q3";
const M1: &str = "qm1";
const M2: &str = "qm2";
const M3: &str = "qm3";
const T1: &str = "first queued note";
const T2: &str = "second queued note";
const T3: &str = "third queued note";
const PRIOR_TEXT: &str = "prior composer text";
const LOCAL_MODES: [&str; 3] = ["ask_first", "accept_edits", "unrestricted"];
const MODE_ROW_ACCEPT_EDITS: &str = "permission-mode-row-1";
const COMPOSER_FIELD_ID: &str = "text-field";
const COMPOSER_SEND_ID: &str = "composer-send";
const SCROLL_TO_END_ID: &str = "timeline-scroll-to-end";
const LAST_LONG_ROW_ID: &str = "timeline-row-m20";
const TIMELINE_ROW_PREFIX: &str = "timeline-row-";
const TIMESTAMP: &str = "2026-12-24T12:00:00Z";
const REVISION_START: u64 = 2;

type AnswerCalls = Rc<RefCell<Vec<ApprovalAnswerCall>>>;

#[derive(Default)]
struct RecordingQueueCall {
    edits: Mutex<Vec<(String, EditQueuedMessageInput)>>,
    removes: Mutex<Vec<(String, RemoveQueuedMessageInput)>>,
}

impl RecordingQueueCall {
    fn edits(&self) -> Vec<(String, EditQueuedMessageInput)> {
        self.edits.lock().expect("edits lock").clone()
    }

    fn removes(&self) -> Vec<(String, RemoveQueuedMessageInput)> {
        self.removes.lock().expect("removes lock").clone()
    }
}

impl QueueCall for RecordingQueueCall {
    fn start_edit_queued_message(&self, id: String, input: EditQueuedMessageInput) {
        self.edits.lock().expect("edits lock").push((id, input));
    }

    fn start_remove_queued_message(&self, id: String, input: RemoveQueuedMessageInput) {
        self.removes.lock().expect("removes lock").push((id, input));
    }
}

struct RecordingAnswerPort {
    calls: AnswerCalls,
}

impl ApprovalAnswerPort for RecordingAnswerPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.calls.borrow_mut().push(call);
        Ok(())
    }
}

#[derive(Default)]
struct RecordingModeCall {
    calls: Mutex<Vec<(String, SetThreadPermissionModeInput)>>,
}

impl RecordingModeCall {
    fn calls(&self) -> Vec<(String, SetThreadPermissionModeInput)> {
        self.calls.lock().expect("mode calls lock").clone()
    }
}

impl SetPermissionModeCall for RecordingModeCall {
    fn start_set_permission_mode(&self, id: String, input: SetThreadPermissionModeInput) {
        self.calls
            .lock()
            .expect("mode calls lock")
            .push((id, input));
    }
}

struct QueueHarness {
    dir: TempDir,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    queue: Arc<RecordingQueueCall>,
    send: Arc<RecordingSendCall>,
    mode: Arc<RecordingModeCall>,
    stops: Arc<RecordingStopCall>,
    answers: AnswerCalls,
    revision: u64,
}

impl QueueHarness {
    fn open(cx: &mut TestAppContext, name: &str, projection: Value) -> Self {
        let (dir, window, mut visual) = open_window(cx, name, |_| {});
        setup_thread(&mut visual, window, projection);
        let queue = Arc::new(RecordingQueueCall::default());
        let send = Arc::new(RecordingSendCall::new(dir.path()));
        let mode = Arc::new(RecordingModeCall::default());
        let stops = Arc::new(RecordingStopCall::default());
        let answers = Rc::new(RefCell::new(Vec::new()));
        let port = RecordingAnswerPort {
            calls: Rc::clone(&answers),
        };
        with_main_view(&mut visual, window, |view, _window, cx| {
            view.apply_environment_data(live_environment(), cx);
            view.set_queue_call(queue.clone());
            view.set_send_call(send.clone());
            view.set_set_permission_mode_call(mode.clone());
            view.set_stop_call(stops.clone());
            view.set_timeline_answer_port(Box::new(port), cx);
        });
        apply_catalog(&mut visual, window, catalog(ACTIVE_RUN, "running"));
        draw_settled(&mut visual);
        Self {
            dir,
            window,
            visual,
            queue,
            send,
            mode,
            stops,
            answers,
            revision: REVISION_START,
        }
    }

    fn apply_proj(&mut self, projection: Value) {
        let mut data = thread_data(THREAD_ID, projection);
        data.revision = self.revision;
        self.revision = self.revision.saturating_add(1);
        with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            view.apply_thread_data(Some(data), cx);
        });
        draw_settled(&mut self.visual);
    }

    fn reply_edit(&mut self, id: String, result: Result<EditQueuedMessageReply, ClientError>) {
        let event = ShellEvent::EditQueuedMessage {
            command_id: id,
            result,
        };
        self.apply_event(event);
    }

    fn reply_remove(&mut self, id: String, result: Result<RemoveQueuedMessageReply, ClientError>) {
        let event = ShellEvent::RemoveQueuedMessage {
            command_id: id,
            result,
        };
        self.apply_event(event);
    }

    fn apply_event(&mut self, event: ShellEvent) {
        with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            view.apply_shell_event(event, Duration::ZERO, cx);
        });
        draw_settled(&mut self.visual);
    }

    fn wait_saved_text(&mut self, expected: Option<&str>) {
        let key = ThreadTextKey::new(ENVIRONMENT_ID.to_string(), THREAD_ID.to_string());
        let ok = wait_for(|| {
            settle_poll(&mut self.visual, self.window);
            let loaded = FileStateStore::new(self.dir.path())
                .load_state()
                .thread_texts
                .unsent_text(&key)
                .map(str::to_string);
            loaded.as_deref() == expected
        });
        assert!(ok, "expected saved text {expected:?}");
    }

    fn queue_ids(&mut self) -> Vec<String> {
        with_main_view(&mut self.visual, self.window, |view, _window, _cx| {
            view.queued_messages()
                .iter()
                .map(|row| row.run_id.clone())
                .collect()
        })
    }

    fn text(&mut self) -> Option<String> {
        composer_text(&mut self.visual, self.window)
    }

    fn set_text(&mut self, text: &str) {
        set_composer_text(&mut self.visual, self.window, text);
    }

    fn focused(&mut self) -> bool {
        composer_focused(&mut self.visual, self.window)
    }

    fn tree(&mut self) -> String {
        support::a11y_tree(&mut self.visual)
    }

    fn bounds(&mut self, selector: &str) -> Option<Bounds<Pixels>> {
        support::bounds_of(&mut self.visual, selector)
    }

    fn q_bounds(&mut self, prefix: &str, id: &str) -> Option<Bounds<Pixels>> {
        self.bounds(&qid(prefix, id))
    }

    fn expect_bounds(&mut self, selector: &str) -> Bounds<Pixels> {
        self.bounds(selector)
            .unwrap_or_else(|| panic!("missing selector {selector}"))
    }

    fn click(&mut self, selector: &str) {
        let target = self.expect_bounds(selector);
        self.visual
            .simulate_click(target.center(), Modifiers::none());
        draw_settled(&mut self.visual);
    }

    fn click_q(&mut self, prefix: &str, id: &str) {
        self.click(&qid(prefix, id));
    }

    fn press(&mut self, key: &'static str) {
        support::press(&mut self.visual, key);
        draw_settled(&mut self.visual);
    }

    fn submit_enter(&mut self) {
        focus_composer(&mut self.visual, self.window);
        self.press("enter");
    }
}

fn live_environment() -> EnvironmentViewData {
    let record = json!({
        "provider_id": "local", "status": "ready", "found": true,
        "version": null, "sign_in_status": "unknown", "message": null,
        "checked_at": TIMESTAMP,
        "models": [{"id": "m1", "name": "Model 1", "default_flag": true}],
        "permission_modes": LOCAL_MODES
    });
    let settings = LocalAgentSettings {
        provider_id: "local".to_string(),
        enabled: true,
        display_name: Some("Local agent".to_string()),
        executable: String::new(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    };
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({})),
        server_settings: Arc::new(json!({})),
        keyboard_bindings: Arc::new(Default::default()),
        provider_records: Arc::new(Value::Array(vec![record])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(None),
    }))
}

fn run_json(
    run_id: &str,
    ordinal: u64,
    msg_id: &str,
    status: &str,
    started: bool,
    on_hold: bool,
    queued_text: Option<&str>,
) -> Value {
    let started_at = started.then_some(TIMESTAMP);
    let mut run = json!({
        "run_id": run_id, "thread_id": THREAD_ID, "ordinal": ordinal,
        "user_message_id": msg_id, "status": status, "provider": "local",
        "model": "m1", "requested_at": TIMESTAMP, "started_at": started_at,
        "completed_at": null, "on_hold": on_hold
    });
    if let Some(text) = queued_text {
        run["queued_message"] = json!({
            "message_id": msg_id, "maker": "user", "text": text, "created_at": TIMESTAMP
        });
    }
    run
}

fn active_run() -> Value {
    run_json(ACTIVE_RUN, 1, "u1", "running", false, false, None)
}

fn queued_run(id: &str, ordinal: u64, msg_id: &str, text: &str, on_hold: bool) -> Value {
    run_json(id, ordinal, msg_id, "queued", false, on_hold, Some(text))
}

fn started_run(id: &str, ordinal: u64, msg_id: &str) -> Value {
    run_json(id, ordinal, msg_id, "running", true, false, None)
}

fn promoted_item(run_id: &str, item_id: &str, ordinal: u64, text: &str) -> Value {
    json!({
        "item_id": item_id, "thread_id": THREAD_ID, "run_id": run_id,
        "ordinal": ordinal, "type": "message", "status": "completed",
        "body": { "role": "user", "maker": "user", "text": text, "created_at": TIMESTAMP },
        "updated_at": TIMESTAMP
    })
}

fn pending_entry(request_id: &str) -> Value {
    json!({
        "request_id": request_id, "kind": "command", "state": "pending",
        "answer_state": "live", "created_at": TIMESTAMP
    })
}

fn approval_item(request_id: &str, ordinal: u64) -> Value {
    json!({
        "item_id": format!("request:{request_id}"), "thread_id": THREAD_ID,
        "run_id": ACTIVE_RUN, "ordinal": ordinal, "type": "approval_request",
        "status": "waiting",
        "body": {
            "request_id": request_id, "kind": "command", "detail": "echo wait",
            "reason": "Need permission.", "paths_unknown": false, "started_at": TIMESTAMP
        },
        "updated_at": TIMESTAMP
    })
}

fn proj(runs: Vec<Value>) -> Value {
    proj_with(runs, Vec::new(), Vec::new())
}

fn proj_with(runs: Vec<Value>, pending: Vec<Value>, items: Vec<Value>) -> Value {
    json!({
        "thread": {
            "thread_id": THREAD_ID, "title": "Release plan", "provider": "local",
            "model": "m1", "permission_mode": "ask_first", "status": "running"
        },
        "runs": runs, "pending_requests": pending, "items": items
    })
}

fn two_queued(first: &str, second: &str) -> Value {
    proj(vec![
        active_run(),
        queued_run(Q2, 3, M2, second, false),
        queued_run(Q1, 2, M1, first, false),
    ])
}

fn with_approval(runs: Vec<Value>) -> Value {
    proj_with(
        runs,
        vec![pending_entry("req-1")],
        vec![approval_item("req-1", 1)],
    )
}

fn qid(prefix: &str, run_id: &str) -> String {
    format!("{prefix}{run_id}")
}

fn server_error(tag: ErrorTag, message: &str) -> ClientError {
    ClientError::server(ErrorPayload::new(tag, message))
}

fn focused_label(tree: &str) -> Option<String> {
    let root = serde_json::from_str::<Value>(tree).ok()?;
    let focus = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(focus)?
        .get("aria")?
        .get("label")?
        .as_str()
        .map(str::to_string)
}

fn focus_nth_label(h: &mut QueueHarness, label: &str, target: usize) {
    h.visual.update(|window, cx| window.blur(cx));
    support::draw(&mut h.visual);
    let mut seen = 0usize;
    for _ in 0..FOCUS_TAB_LIMIT {
        h.visual.update(|window, cx| window.focus_next(cx));
        support::draw(&mut h.visual);
        if focused_label(&h.tree()).as_deref() == Some(label) {
            if seen == target {
                return;
            }
            seen = seen.saturating_add(1);
        }
    }
    panic!("did not focus label {label} at index {target}");
}

fn assert_above(upper: Bounds<Pixels>, lower: Bounds<Pixels>, context: &str) {
    let upper_bottom = upper.origin.y.as_f32() + upper.size.height.as_f32();
    let lower_top = lower.origin.y.as_f32();
    assert!(
        upper_bottom <= lower_top + PLACE_TOLERANCE,
        "{context}: upper_bottom={upper_bottom} lower_top={lower_top}"
    );
}

fn assert_inside_x(inner: Bounds<Pixels>, left: f32, right: f32, context: &str) {
    let inner_left = inner.origin.x.as_f32();
    let inner_right = inner_left + inner.size.width.as_f32();
    assert!(
        inner_left >= left - PLACE_TOLERANCE && inner_right <= right + PLACE_TOLERANCE,
        "{context}: inner=[{inner_left}, {inner_right}] outer=[{left}, {right}]"
    );
}

#[gpui::test]
fn a16_order_count_stop_line_and_timeline_tail_placement(cx: &mut TestAppContext) {
    let runs = vec![
        active_run(),
        queued_run(Q2, 3, M2, T2, false),
        queued_run(Q1, 2, M1, T1, false),
    ];
    let mut h = QueueHarness::open(cx, "queue-order", proj_with(runs, Vec::new(), long_items()));
    let tree = h.tree();
    assert!(tree.contains(&queue_texts::queue_header_label(2)));
    assert!(tree.contains(T1) && tree.contains(T2));
    assert_eq!(h.queue_ids(), vec![Q1, Q2]);
    let last = h.expect_bounds(LAST_LONG_ROW_ID);
    let header = h.expect_bounds(queue_texts::QUEUE_HEADER_ID);
    let r1 = h.expect_bounds(&qid(queue_texts::QUEUE_ROW_PREFIX, Q1));
    let r2 = h.expect_bounds(&qid(queue_texts::QUEUE_ROW_PREFIX, Q2));
    assert_above(last, header, "last row above header");
    assert_above(header, r1, "header above q1");
    assert_above(r1, r2, "ordinal order places q1 above q2");
    click_selector(&mut h.visual, "composer-stop");
    assert_eq!(h.stops.stops().len(), 1);
    let stop_line = h.expect_bounds(stop_texts::STOP_LINE_ID);
    assert_above(
        h.expect_bounds(LAST_LONG_ROW_ID),
        stop_line,
        "row above stop",
    );
    assert_above(
        stop_line,
        h.expect_bounds(queue_texts::QUEUE_HEADER_ID),
        "stop above queue",
    );
}

#[gpui::test]
fn a16_edit_and_send_shortcut_update_only_queued_message(cx: &mut TestAppContext) {
    let runs = vec![
        active_run(),
        queued_run(Q1, 2, M1, T1, false),
        queued_run(Q2, 3, M2, T2, false),
    ];
    let mut h = QueueHarness::open(cx, "queue-edit-save", with_approval(runs));
    h.set_text(PRIOR_TEXT);
    h.wait_saved_text(Some(PRIOR_TEXT));
    h.click(chooser_texts::MODE_CONTROL_ID);
    h.click(MODE_ROW_ACCEPT_EDITS);
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    assert_eq!(h.text().as_deref(), Some(T1));
    assert!(h.focused());
    assert!(
        h.q_bounds(queue_texts::QUEUE_EDITING_LABEL_PREFIX, Q1)
            .is_some()
    );
    assert!(h.q_bounds(queue_texts::QUEUE_CANCEL_PREFIX, Q1).is_some());
    assert!(h.q_bounds(queue_texts::QUEUE_EDIT_PREFIX, Q1).is_none());
    assert!(h.q_bounds(queue_texts::QUEUE_REMOVE_PREFIX, Q1).is_none());
    h.set_text("first updated");
    h.wait_saved_text(Some(PRIOR_TEXT));
    h.submit_enter();
    let edits = h.queue.edits();
    assert_eq!(
        (
            edits.len(),
            edits[0].1.run_id.as_str(),
            edits[0].1.text.as_str()
        ),
        (1, Q1, "first updated")
    );
    assert!(
        h.send.requests().is_empty() && h.mode.calls().is_empty() && h.answers.borrow().is_empty()
    );
    h.reply_edit(edits[0].0.clone(), Ok(EditQueuedMessageReply { cursor: 1 }));
    h.apply_proj(two_queued("first updated", T2));
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
    assert!(h.tree().contains("first updated"));
}

#[gpui::test]
fn a16_cancel_by_mouse_and_keyboard_restores_prior_text(cx: &mut TestAppContext) {
    let mut h = QueueHarness::open(cx, "queue-cancel", two_queued(T1, T2));
    h.set_text(PRIOR_TEXT);
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q2);
    h.set_text("discarded mouse");
    h.click_q(queue_texts::QUEUE_CANCEL_PREFIX, Q2);
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
    assert!(h.tree().contains(T2));
    focus_nth_label(&mut h, queue_texts::EDIT_ARIA_LABEL, 1);
    h.press("enter");
    assert_eq!(h.text().as_deref(), Some(T2));
    assert!(h.focused());
    h.set_text("discarded key");
    focus_nth_label(&mut h, queue_texts::CANCEL_ARIA_LABEL, 0);
    h.press("space");
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
    assert!(h.tree().contains(T2));
    assert!(h.queue.edits().is_empty());
}

#[gpui::test]
fn a16_e19_refused_update_shows_notice_under_top_bar_until_closed(cx: &mut TestAppContext) {
    let mut h = QueueHarness::open(cx, "queue-e19", two_queued(T1, T2));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q2);
    h.set_text("changed text");
    h.submit_enter();
    let first_id = h.queue.edits()[0].0.clone();
    h.reply_edit(
        first_id,
        Err(server_error(ErrorTag::InvalidRequest, "edit refused")),
    );
    let notice = h.expect_bounds(queue_texts::EDIT_NOTICE_ID);
    let offset = (notice.origin.y.as_f32() - TOP_BAR_HEIGHT).abs();
    assert!(
        offset <= PLACE_TOLERANCE,
        "notice_y={} top_bar={TOP_BAR_HEIGHT}",
        notice.origin.y.as_f32()
    );
    assert!(
        h.tree()
            .contains(&queue_texts::edit_refused_text("edit refused"))
    );
    assert_eq!(h.text().as_deref(), Some("changed text"));
    h.click(queue_texts::EDIT_NOTICE_CLOSE_ID);
    assert!(h.bounds(queue_texts::EDIT_NOTICE_ID).is_none());
    h.submit_enter();
    let second_id = h.queue.edits()[1].0.clone();
    h.reply_edit(
        second_id,
        Err(server_error(ErrorTag::InvalidRequest, "refused again")),
    );
    assert!(h.bounds(queue_texts::EDIT_NOTICE_ID).is_some());
    focus_nth_label(&mut h, queue_texts::EDIT_NOTICE_CLOSE_ARIA_LABEL, 0);
    h.press("enter");
    assert!(h.bounds(queue_texts::EDIT_NOTICE_ID).is_none());
}

#[gpui::test]
fn a16_b50_remove_while_editing_drops_or_moves_changed_text(cx: &mut TestAppContext) {
    let mut h = QueueHarness::open(cx, "queue-b50", two_queued(T1, T2));
    h.set_text(PRIOR_TEXT);
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q2);
    h.set_text("dropped change");
    h.submit_enter();
    let edit_id = h.queue.edits()[0].0.clone();
    h.reply_edit(
        edit_id,
        Err(server_error(ErrorTag::InvalidRequest, "conflict")),
    );
    assert!(h.bounds(queue_texts::EDIT_NOTICE_ID).is_some());
    h.apply_proj(proj(vec![active_run(), queued_run(Q1, 2, M1, T1, false)]));
    assert!(h.bounds(queue_texts::EDIT_NOTICE_ID).is_none());
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
    assert!(h.tree().contains(queue_texts::B50_DROPPED_NOTICE_TEXT));
    h.set_text("");
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("moved change");
    h.apply_proj(proj(vec![active_run()]));
    assert_eq!(h.text().as_deref(), Some("moved change"));
    h.wait_saved_text(Some("moved change"));
    assert!(h.tree().contains(queue_texts::B50_MOVED_NOTICE_TEXT));
}

#[gpui::test]
fn a7_b48_remove_held_run_refusal_and_scope_denied(cx: &mut TestAppContext) {
    let mut h = QueueHarness::open(
        cx,
        "queue-remove",
        proj(vec![active_run(), queued_run(Q1, 2, M1, T1, true)]),
    );
    let lower = h.tree().to_ascii_lowercase();
    assert!(!lower.contains("on hold") && !lower.contains("on_hold") && !lower.contains("held"));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.click_q(queue_texts::QUEUE_CANCEL_PREFIX, Q1);
    h.click_q(queue_texts::QUEUE_REMOVE_PREFIX, Q1);
    assert_eq!(h.queue.removes().len(), 1);
    assert_eq!(h.queue.removes()[0].1.run_id, Q1);
    assert!(h.tree().contains(queue_texts::REMOVING_LABEL));
    let refused_id = h.queue.removes()[0].0.clone();
    h.reply_remove(
        refused_id,
        Err(server_error(ErrorTag::Conflict, "cannot remove")),
    );
    assert!(
        h.tree()
            .contains(&queue_texts::remove_failed_text("cannot remove"))
    );
    h.click_q(queue_texts::QUEUE_REMOVE_PREFIX, Q1);
    let denied_id = h.queue.removes()[1].0.clone();
    h.reply_remove(
        denied_id,
        Err(server_error(ErrorTag::ScopeDenied, "denied")),
    );
    assert!(
        !h.tree()
            .contains(&queue_texts::remove_failed_text("denied"))
    );
    h.click_q(queue_texts::QUEUE_REMOVE_PREFIX, Q1);
    let ok_id = h.queue.removes()[2].0.clone();
    h.reply_remove(ok_id, Ok(RemoveQueuedMessageReply { cursor: 1 }));
    h.apply_proj(proj(vec![active_run()]));
    assert!(h.q_bounds(TIMELINE_ROW_PREFIX, Q1).is_none());
    assert!(h.q_bounds(TIMELINE_ROW_PREFIX, M1).is_none());
}

#[gpui::test]
fn b48_keyboard_remove_moves_focus_next_previous_and_composer(cx: &mut TestAppContext) {
    let initial = with_approval(vec![
        active_run(),
        queued_run(Q1, 2, M1, T1, false),
        queued_run(Q2, 3, M2, T2, false),
        queued_run(Q3, 4, M3, T3, false),
    ]);
    let mut h = QueueHarness::open(cx, "queue-focus-remove", initial);
    focus_nth_label(&mut h, queue_texts::REMOVE_ARIA_LABEL, 1);
    h.press("enter");
    h.apply_proj(with_approval(vec![
        active_run(),
        queued_run(Q1, 2, M1, T1, false),
        queued_run(Q3, 4, M3, T3, false),
    ]));
    assert_eq!(
        focused_label(&h.tree()).as_deref(),
        Some(queue_texts::EDIT_ARIA_LABEL)
    );
    h.press("enter");
    assert_eq!(h.text().as_deref(), Some(T3));
    h.click_q(queue_texts::QUEUE_CANCEL_PREFIX, Q3);
    focus_nth_label(&mut h, queue_texts::REMOVE_ARIA_LABEL, 1);
    h.press("space");
    h.apply_proj(with_approval(vec![
        active_run(),
        queued_run(Q1, 2, M1, T1, false),
    ]));
    assert_eq!(
        focused_label(&h.tree()).as_deref(),
        Some(queue_texts::EDIT_ARIA_LABEL)
    );
    h.press("enter");
    assert_eq!(h.text().as_deref(), Some(T1));
    h.click_q(queue_texts::QUEUE_CANCEL_PREFIX, Q1);
    focus_nth_label(&mut h, queue_texts::REMOVE_ARIA_LABEL, 0);
    h.press("enter");
    h.apply_proj(with_approval(vec![active_run()]));
    assert!(h.focused());
}

#[gpui::test]
fn narrow_window_keeps_queue_controls_inside_bounds(cx: &mut TestAppContext) {
    let mut h = QueueHarness::open(cx, "queue-narrow", two_queued(T1, T2));
    h.visual
        .simulate_resize(size(px(NARROW_WIDTH), px(NARROW_HEIGHT)));
    draw_settled(&mut h.visual);
    let header = h.expect_bounds(queue_texts::QUEUE_HEADER_ID);
    let row = h.expect_bounds(&qid(queue_texts::QUEUE_ROW_PREFIX, Q1));
    let edit = h.expect_bounds(&qid(queue_texts::QUEUE_EDIT_PREFIX, Q1));
    let remove = h.expect_bounds(&qid(queue_texts::QUEUE_REMOVE_PREFIX, Q1));
    let row_left = row.origin.x.as_f32();
    let row_right = row_left + row.size.width.as_f32();
    assert_inside_x(header, 0.0, NARROW_WIDTH, "header inside narrow window");
    assert_inside_x(row, 0.0, NARROW_WIDTH, "row inside narrow window");
    assert_inside_x(edit, row_left, row_right, "edit inside row");
    assert_inside_x(remove, row_left, row_right, "remove inside row");
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    let cancel = h.expect_bounds(&qid(queue_texts::QUEUE_CANCEL_PREFIX, Q1));
    assert_inside_x(cancel, row_left, row_right, "cancel inside row");
    assert_inside_x(
        h.expect_bounds(COMPOSER_SEND_ID),
        0.0,
        NARROW_WIDTH,
        "save inside window",
    );
}

#[gpui::test]
fn long_timeline_scroll_and_atomic_queue_promotion(cx: &mut TestAppContext) {
    let mut items = long_items();
    let runs = vec![
        active_run(),
        queued_run(Q1, 2, M1, T1, false),
        queued_run(Q2, 3, M2, T2, false),
    ];
    let mut h = QueueHarness::open(
        cx,
        "queue-scroll",
        proj_with(runs, Vec::new(), items.clone()),
    );
    let r1 = h.expect_bounds(&qid(queue_texts::QUEUE_ROW_PREFIX, Q1));
    assert_above(h.expect_bounds(LAST_LONG_ROW_ID), r1, "last row above q1");
    scroll_to_middle(&mut h.visual);
    assert!(h.q_bounds(queue_texts::QUEUE_ROW_PREFIX, Q1).is_none());
    let (selector, before) = first_visible_row(&mut h.visual);
    items.push(promoted_item(Q1, M1, 21, T1));
    let mid_runs = vec![
        active_run(),
        started_run(Q1, 2, M1),
        queued_run(Q2, 3, M2, T2, false),
    ];
    h.apply_proj(proj_with(mid_runs, Vec::new(), items.clone()));
    assert_eq!(h.queue_ids(), vec![Q2]);
    let kept = h.expect_bounds(selector);
    let drift = (kept.origin.y.as_f32() - before.origin.y.as_f32()).abs();
    assert!(
        drift <= PLACE_TOLERANCE,
        "drift={drift} before={before:?} kept={kept:?}"
    );
    h.click(SCROLL_TO_END_ID);
    assert!(h.q_bounds(queue_texts::QUEUE_ROW_PREFIX, Q2).is_some());
    items.push(promoted_item(Q2, M2, 22, T2));
    let end_runs = vec![active_run(), started_run(Q1, 2, M1), started_run(Q2, 3, M2)];
    h.apply_proj(proj_with(end_runs, Vec::new(), items));
    assert!(h.queue_ids().is_empty());
    assert!(h.q_bounds(queue_texts::QUEUE_ROW_PREFIX, Q2).is_none());
    assert!(h.q_bounds(TIMELINE_ROW_PREFIX, M2).is_some());
    assert!(h.bounds(SCROLL_TO_END_ID).is_none());
}

#[gpui::test]
fn b57_e17_and_text_limit_block_queue_updates(cx: &mut TestAppContext) {
    let mut h = QueueHarness::open(cx, "queue-guards", two_queued(T1, T2));
    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        view.set_queue_can_operate(false, cx);
    });
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    assert!(h.tree().contains(composer_texts::SEND_DISABLED_SCOPE));
    h.submit_enter();
    assert!(h.queue.edits().is_empty());
    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        view.set_queue_can_operate(true, cx);
    });
    h.set_text(&"a".repeat(BIG_CHARS));
    assert!(h.bounds(composer_texts::COMPOSER_LIMIT_NOTICE_ID).is_some());
    h.submit_enter();
    assert!(h.queue.edits().is_empty());
    h.set_text("offline update");
    h.apply_event(reconnecting_snapshot());
    assert!(h.tree().contains(queue_texts::REMOVE_DISABLED_CONNECTION));
    h.click_q(queue_texts::QUEUE_REMOVE_PREFIX, Q2);
    h.click(COMPOSER_SEND_ID);
    assert!(h.queue.removes().is_empty() && h.queue.edits().is_empty());
    assert!(h.bounds(COMPOSER_FIELD_ID).is_some());
}
