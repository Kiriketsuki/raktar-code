//! Window tests covering history header, timeline rows and queue tail together.

mod support;

#[path = "timeline_history_queue_view/anchor_gap_reset.rs"]
mod anchor_gap_reset;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, point, px,
};
use raktar_app::local_time::PresentTime;
use raktar_app::queue_texts;
use raktar_app::route_view::ThreadData;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::system_clock::AppClock;
use raktar_app::timeline_history::{
    HistoryLoadPort, HistoryLoadRequest, HistoryPageOutcome, HistoryPhase,
};
use raktar_app::timeline_history_texts as history_texts;
use raktar_client::ThreadPhase;
use serde_json::{Value, json};
use support::composer::*;
use support::queue::*;
use support::stop::{RecordingStopCall, apply_catalog, catalog, draw_settled, focus_composer};

const SCROLL_TO_END_ID: &str = "timeline-scroll-to-end";
const PIXEL_TOLERANCE: f32 = 1.5;
const REVISION_START: u64 = 2;
const TEST_CLOCK_UNIX_SECONDS: i64 = 1_798_113_610;

#[derive(Clone, Default)]
struct RecordingHistoryPort {
    requests: Arc<Mutex<Vec<HistoryLoadRequest>>>,
}

impl RecordingHistoryPort {
    fn last(&self) -> HistoryLoadRequest {
        self.requests
            .lock()
            .expect("history requests lock")
            .last()
            .cloned()
            .expect("recorded history load request")
    }
}

impl HistoryLoadPort for RecordingHistoryPort {
    fn start_history_load(&mut self, request: HistoryLoadRequest) -> Result<(), String> {
        self.requests
            .lock()
            .expect("history requests lock")
            .push(request);
        Ok(())
    }
}

struct HistoryQueueHarness {
    _dir: TempDir,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    queue: Arc<RecordingQueueCall>,
    history: RecordingHistoryPort,
    revision: u64,
}

impl HistoryQueueHarness {
    fn open(cx: &mut TestAppContext, name: &str, projection: Value) -> Self {
        let (dir, window, mut visual) = open_window(cx, name, |_| {});
        setup_thread(&mut visual, window, projection);
        let queue = Arc::new(RecordingQueueCall::default());
        let send = Arc::new(RecordingSendCall::new(dir.path()));
        let stops = Arc::new(RecordingStopCall::default());
        let answers = Rc::new(RefCell::new(Vec::new()));
        let port = RecordingAnswerPort { calls: answers };
        let history = RecordingHistoryPort::default();
        with_main_view(&mut visual, window, |view, _window, cx| {
            view.apply_environment_data(live_environment(), cx);
            view.set_queue_call(queue.clone());
            view.set_send_call(send);
            view.set_stop_call(stops);
            view.set_timeline_answer_port(Box::new(port), cx);
            view.set_timeline_history_port(Box::new(history.clone()), cx);
        });
        apply_catalog(&mut visual, window, catalog(ACTIVE_RUN, "running"));
        draw_settled(&mut visual);
        Self {
            _dir: dir,
            window,
            visual,
            queue,
            history,
            revision: REVISION_START,
        }
    }

    fn open_with_clock(
        cx: &mut TestAppContext,
        name: &str,
        projection: Value,
        seconds: i64,
    ) -> Self {
        cx.update(|cx| {
            cx.set_global(AppClock(PresentTime::from_unix_seconds(seconds)));
        });
        Self::open(cx, name, projection)
    }

    fn set_clock(&mut self, seconds: i64) {
        self.visual.update(|_window, cx| {
            cx.set_global(AppClock(PresentTime::from_unix_seconds(seconds)));
        });
    }

    fn next_revision(&mut self) -> u64 {
        let rev = self.revision;
        self.revision = self.revision.saturating_add(1);
        rev
    }

    fn apply_proj(&mut self, projection: Value) {
        let mut data: ThreadData = thread_data(THREAD_ID, projection);
        data.revision = self.next_revision();
        self.apply_raw_thread(Some(data));
    }

    fn apply_raw_thread(&mut self, data: Option<ThreadData>) {
        with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            view.apply_thread_data(data, cx);
        });
        draw_settled(&mut self.visual);
    }

    fn apply_event(&mut self, event: ShellEvent) {
        with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            view.apply_shell_event(event, Duration::ZERO, cx);
        });
        draw_settled(&mut self.visual);
    }

    fn scroll_to_very_top(&mut self) {
        for _ in 0..50 {
            self.scroll_pixels(360.0);
        }
    }

    fn open_thread_route(&mut self, thread_id: &str) {
        with_main_view(&mut self.visual, self.window, |view, window, cx| {
            view.open_route(thread_route(thread_id), window, cx);
        });
        draw_settled(&mut self.visual);
    }

    fn trigger_older_history(&mut self) -> HistoryLoadRequest {
        with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            view.press_timeline_load_older_history(cx);
        });
        draw_settled(&mut self.visual);
        self.history.last()
    }

    fn finish_older_history(
        &mut self,
        request: &HistoryLoadRequest,
        result: Result<HistoryPageOutcome, String>,
    ) {
        with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            let applied = view.finish_timeline_history_load(
                request.request_id,
                &request.thread_id,
                &request.token,
                result,
                cx,
            );
            assert!(applied, "expected history load result to apply");
        });
        draw_settled(&mut self.visual);
    }

    fn history_phase(&mut self) -> HistoryPhase {
        with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            view.timeline_history_phase(cx)
        })
    }

    fn text(&mut self) -> Option<String> {
        composer_text(&mut self.visual, self.window)
    }

    fn set_text(&mut self, text: &str) {
        set_composer_text(&mut self.visual, self.window, text);
    }

    fn submit_enter(&mut self) {
        focus_composer(&mut self.visual, self.window);
        support::press(&mut self.visual, "enter");
        draw_settled(&mut self.visual);
    }

    fn bounds(&mut self, selector: &str) -> Option<Bounds<Pixels>> {
        support::bounds_of(&mut self.visual, selector)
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

    fn scroll_pixels(&mut self, delta_y: f32) {
        let list = self.expect_bounds("timeline-list");
        let at = list.center();
        self.visual
            .simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
        support::draw(&mut self.visual);
        self.visual.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.0), px(delta_y))),
            ..Default::default()
        });
        draw_settled(&mut self.visual);
    }

    fn scroll_row_to_top(&mut self, selector: &str) {
        let top_y = self.expect_bounds("timeline-list").origin.y.as_f32();
        for _ in 0..40 {
            if self.bounds(selector).is_some() {
                break;
            }
            self.scroll_pixels(180.0);
        }
        for _ in 0..40 {
            if self.bounds(selector).is_some() {
                break;
            }
            self.scroll_pixels(-180.0);
        }
        let b = self.expect_bounds(selector);
        if b.origin.y.as_f32() > top_y {
            let shift = b.origin.y.as_f32() - top_y + 4.0;
            self.scroll_pixels(-shift);
        }
        let after = self.expect_bounds(selector);
        assert!(
            after.origin.y.as_f32() <= top_y + 1.0 && after.bottom().as_f32() > top_y,
            "failed to place {selector} at top {top_y}: got {after:?}"
        );
    }
}

fn page_items(start: usize, end: usize) -> Vec<Value> {
    (start..=end)
        .map(|ordinal| {
            json!({
                "item_id": format!("m{ordinal}"),
                "thread_id": THREAD_ID,
                "run_id": ACTIVE_RUN,
                "ordinal": ordinal as u64,
                "type": "message",
                "status": "completed",
                "body": {
                    "role": "user",
                    "maker": "user",
                    "text": format!("History message {ordinal} line one\nline two\nline three"),
                    "created_at": TIMESTAMP
                },
                "updated_at": TIMESTAMP
            })
        })
        .collect()
}

fn many_queued_runs(count: usize) -> Vec<Value> {
    let mut runs = vec![active_run()];
    for idx in 1..=count {
        runs.push(queued_run(
            &format!("q{idx}"),
            (idx + 1) as u64,
            &format!("qm{idx}"),
            &format!("queued entry number {idx} with enough words to fill a line"),
            false,
        ));
    }
    runs
}

fn history_proj(
    runs: Vec<Value>,
    items: Vec<Value>,
    has_older_items: bool,
    token: Option<&str>,
) -> Value {
    json!({
        "thread": {
            "thread_id": THREAD_ID, "title": "Release plan", "provider": "local",
            "model": "m1", "permission_mode": "ask_first", "status": "running"
        },
        "runs": runs,
        "pending_requests": [],
        "items": items,
        "has_older_items": has_older_items,
        "older_page_token": token
    })
}

#[gpui::test]
fn v3_1_older_rows_prepended_keep_place_in_rows_and_in_tail(cx: &mut TestAppContext) {
    let initial = history_proj(many_queued_runs(25), page_items(21, 40), true, Some("p1"));
    let mut h = HistoryQueueHarness::open(cx, "v3-1-prepend", initial);

    // Standing in the timeline rows keeps the same row at the same y offset.
    h.scroll_row_to_top("timeline-row-m28");
    let before_row = h.expect_bounds("timeline-row-m28").origin.y.as_f32();
    let req1 = h.trigger_older_history();
    h.finish_older_history(
        &req1,
        Ok(HistoryPageOutcome {
            items: page_items(11, 20),
            next_cursor: Some("p2".to_string()),
            has_older_items: true,
        }),
    );
    let after_row = h.expect_bounds("timeline-row-m28").origin.y.as_f32();
    assert!(
        (after_row - before_row).abs() <= PIXEL_TOLERANCE,
        "prepended rows moved row anchor: before={before_row} after={after_row}"
    );

    // Standing with the top item in the queue tail keeps the same tail row at the same y offset.
    let q10 = qid(queue_texts::QUEUE_ROW_PREFIX, "q10");
    h.scroll_row_to_top(&q10);
    let before_tail = h.expect_bounds(&q10).origin.y.as_f32();
    let req2 = h.trigger_older_history();
    h.finish_older_history(
        &req2,
        Ok(HistoryPageOutcome {
            items: page_items(1, 10),
            next_cursor: Some("p3".to_string()),
            has_older_items: true,
        }),
    );
    let after_tail = h.expect_bounds(&q10).origin.y.as_f32();
    assert!(
        (after_tail - before_tail).abs() <= PIXEL_TOLERANCE,
        "prepended rows moved tail anchor: before={before_tail} after={after_tail}"
    );
}

#[gpui::test]
fn v3_2_queue_add_and_remove_with_header_keep_place_and_follow_end(cx: &mut TestAppContext) {
    let items = page_items(21, 40);
    let initial = history_proj(many_queued_runs(25), items.clone(), true, Some("p1"));
    let mut h = HistoryQueueHarness::open(cx, "v3-2-queue-delta", initial.clone());

    // With follow on at the end, adding and removing a queued item stays at the end.
    let q25 = qid(queue_texts::QUEUE_ROW_PREFIX, "q25");
    let q26 = qid(queue_texts::QUEUE_ROW_PREFIX, "q26");
    assert!(h.bounds(&q25).is_some());
    let grown = history_proj(many_queued_runs(26), items.clone(), true, Some("p1"));
    h.apply_proj(grown.clone());
    assert!(h.bounds(&q26).is_some());
    h.apply_proj(initial.clone());
    assert!(h.bounds(&q25).is_some());
    assert!(h.bounds(&q26).is_none());

    // Scrolled up in the tail with the header active, add and remove keep the place.
    let q10 = qid(queue_texts::QUEUE_ROW_PREFIX, "q10");
    h.scroll_row_to_top(&q10);
    let before_q = h.expect_bounds(&q10).origin.y.as_f32();
    h.apply_proj(grown.clone());
    let after_add = h.expect_bounds(&q10).origin.y.as_f32();
    assert!((after_add - before_q).abs() <= PIXEL_TOLERANCE);
    h.apply_proj(initial.clone());
    let after_remove = h.expect_bounds(&q10).origin.y.as_f32();
    assert!((after_remove - before_q).abs() <= PIXEL_TOLERANCE);

    // Scrolled up in the rows while the header is active, add and remove keep the place.
    h.scroll_row_to_top("timeline-row-m28");
    let before_row = h.expect_bounds("timeline-row-m28").origin.y.as_f32();
    h.apply_proj(grown);
    assert!(
        (h.expect_bounds("timeline-row-m28").origin.y.as_f32() - before_row).abs()
            <= PIXEL_TOLERANCE
    );
    h.apply_proj(initial);
    assert!(
        (h.expect_bounds("timeline-row-m28").origin.y.as_f32() - before_row).abs()
            <= PIXEL_TOLERANCE
    );
}

#[gpui::test]
fn v3_3_header_disappears_and_returns_while_top_item_is_in_tail(cx: &mut TestAppContext) {
    let items = page_items(21, 40);
    let initial = history_proj(many_queued_runs(25), items.clone(), true, Some("p1"));
    let mut h = HistoryQueueHarness::open(cx, "v3-3-header-toggle", initial);

    let q10 = qid(queue_texts::QUEUE_ROW_PREFIX, "q10");
    h.scroll_row_to_top(&q10);
    let before_y = h.expect_bounds(&q10).origin.y.as_f32();

    // Header goes away on the last page while the top item is in the tail.
    let req1 = h.trigger_older_history();
    h.finish_older_history(
        &req1,
        Ok(HistoryPageOutcome {
            items: Vec::new(),
            next_cursor: None,
            has_older_items: false,
        }),
    );
    assert_eq!(h.history_phase(), HistoryPhase::Hidden);
    let after_hide = h.expect_bounds(&q10).origin.y.as_f32();
    assert!(
        (after_hide - before_y).abs() <= PIXEL_TOLERANCE,
        "hiding header shifted tail row: before={before_y} after={after_hide}"
    );

    // Header returns and enters Failed state while the top item stays in the tail.
    h.apply_proj(history_proj(many_queued_runs(25), items, true, Some("p2")));
    assert!(matches!(h.history_phase(), HistoryPhase::Ready { .. }));
    let after_return = h.expect_bounds(&q10).origin.y.as_f32();
    assert!(
        (after_return - before_y).abs() <= PIXEL_TOLERANCE,
        "returning header shifted tail row: before={before_y} after={after_return}"
    );
    let req2 = h.trigger_older_history();
    h.finish_older_history(&req2, Err("temporary failure".to_string()));
    assert!(matches!(h.history_phase(), HistoryPhase::Failed { .. }));
    let after_fail = h.expect_bounds(&q10).origin.y.as_f32();
    assert!(
        (after_fail - before_y).abs() <= PIXEL_TOLERANCE,
        "failed header shifted tail row: before={before_y} after={after_fail}"
    );
}

#[gpui::test]
fn v3_4_leave_and_return_with_top_item_in_tail_and_header(cx: &mut TestAppContext) {
    let initial = history_proj(many_queued_runs(25), page_items(21, 40), true, Some("p1"));
    let mut h = HistoryQueueHarness::open(cx, "v3-4-return-tail", initial.clone());

    let q10 = qid(queue_texts::QUEUE_ROW_PREFIX, "q10");
    h.scroll_row_to_top(&q10);
    let before_y = h.expect_bounds(&q10).origin.y.as_f32();

    h.open_thread_route(OTHER_THREAD_ID);
    h.open_thread_route(THREAD_ID);
    let rev = h.next_revision();
    h.apply_raw_thread(Some(ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: rev,
        phase: ThreadPhase::Synchronizing,
        has_projection: false,
        failure: None,
        absent: false,
        title: Some("Release plan".to_string()),
        note: None,
        projection: None,
        item_overrides: None,
    }));
    h.apply_proj(initial);

    assert!(h.bounds("timeline-row-m21").is_none());
    let after_y = h.expect_bounds(&q10).origin.y.as_f32();
    assert!(
        (after_y - before_y).abs() <= PIXEL_TOLERANCE,
        "return with header shifted tail row: before={before_y} after={after_y}"
    );
}

#[gpui::test]
fn v3_5_edit_and_remove_act_on_right_message_with_header(cx: &mut TestAppContext) {
    let runs = vec![
        active_run(),
        queued_run(Q1, 2, M1, TEXT_1, false),
        queued_run(Q2, 3, M2, TEXT_2, false),
        queued_run(Q3, 4, M3, TEXT_3, false),
    ];
    let initial = history_proj(runs, page_items(21, 40), true, Some("p1"));
    let mut h = HistoryQueueHarness::open(cx, "v3-5-edit-remove", initial);
    assert!(matches!(h.history_phase(), HistoryPhase::Ready { .. }));

    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q2);
    assert_eq!(h.text().as_deref(), Some(TEXT_2));
    h.set_text("edited q2 with header");
    h.submit_enter();
    let edits = h.queue.edits();
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].2.run_id, Q2);
    assert_eq!(edits[0].2.text, "edited q2 with header");

    h.click_q(queue_texts::QUEUE_REMOVE_PREFIX, Q3);
    let removes = h.queue.removes();
    assert_eq!(removes.len(), 1);
    assert_eq!(removes[0].1.run_id, Q3);
}

#[gpui::test]
fn v3_6_scroll_to_end_with_header_shows_last_tail_item(cx: &mut TestAppContext) {
    let initial = history_proj(many_queued_runs(25), page_items(21, 40), true, Some("p1"));
    let mut h = HistoryQueueHarness::open(cx, "v3-6-scroll-end", initial);

    let q25 = qid(queue_texts::QUEUE_ROW_PREFIX, "q25");
    h.scroll_row_to_top("timeline-row-m21");
    assert!(
        h.bounds(history_texts::HISTORY_LOAD_CONTROL_ID).is_some()
            || h.bounds("timeline-row-m21").is_some()
    );
    assert!(h.bounds(&q25).is_none());
    assert!(h.bounds(SCROLL_TO_END_ID).is_some());

    h.click(SCROLL_TO_END_ID);
    assert!(
        h.bounds(&q25).is_some(),
        "last tail item q25 must be visible after scroll to end"
    );
    assert!(h.bounds(SCROLL_TO_END_ID).is_none());
}

#[gpui::test]
fn w1_header_at_top_keeps_top_edge_across_queue_connection_and_row_updates(
    cx: &mut TestAppContext,
) {
    let items = page_items(21, 40);
    let initial = history_proj(many_queued_runs(25), items.clone(), true, Some("p1"));
    let mut h = HistoryQueueHarness::open(cx, "w1-header-top", initial.clone());

    h.scroll_to_very_top();
    let req = h.history.last();
    h.finish_older_history(&req, Err("temporary error".to_string()));
    let before_y = h
        .expect_bounds(history_texts::HISTORY_RETRY_CONTROL_ID)
        .origin
        .y
        .as_f32();

    // One queue item more keeps the header at the exact same top edge.
    h.apply_proj(history_proj(
        many_queued_runs(26),
        items.clone(),
        true,
        Some("p1"),
    ));
    let y_more = h
        .expect_bounds(history_texts::HISTORY_RETRY_CONTROL_ID)
        .origin
        .y
        .as_f32();
    assert!((y_more - before_y).abs() <= PIXEL_TOLERANCE);

    // One queue item less keeps the header at the exact same top edge.
    h.apply_proj(initial);
    let y_less = h
        .expect_bounds(history_texts::HISTORY_RETRY_CONTROL_ID)
        .origin
        .y
        .as_f32();
    assert!((y_less - before_y).abs() <= PIXEL_TOLERANCE);

    // Changed queued text with the same count keeps the header at the exact same top edge.
    let mut edited_runs = many_queued_runs(25);
    edited_runs[1] = queued_run(Q1, 2, M1, "changed queued entry text", false);
    h.apply_proj(history_proj(edited_runs, items.clone(), true, Some("p1")));
    let y_text = h
        .expect_bounds(history_texts::HISTORY_RETRY_CONTROL_ID)
        .origin
        .y
        .as_f32();
    assert!((y_text - before_y).abs() <= PIXEL_TOLERANCE);

    // A new row in the timeline keeps the header at the exact same top edge.
    let more_items = page_items(21, 41);
    h.apply_proj(history_proj(
        many_queued_runs(25),
        more_items.clone(),
        true,
        Some("p1"),
    ));
    let y_row = h
        .expect_bounds(history_texts::HISTORY_RETRY_CONTROL_ID)
        .origin
        .y
        .as_f32();
    assert!((y_row - before_y).abs() <= PIXEL_TOLERANCE);

    // Connected state changes with an empty queue keep the header at the exact same top edge.
    h.apply_proj(history_proj(
        vec![active_run()],
        more_items,
        true,
        Some("p1"),
    ));
    let y_empty = h
        .expect_bounds(history_texts::HISTORY_RETRY_CONTROL_ID)
        .origin
        .y
        .as_f32();
    assert!((y_empty - before_y).abs() <= PIXEL_TOLERANCE);
    h.apply_event(reconnecting_snapshot());
    let y_reconn = h
        .expect_bounds(history_texts::HISTORY_RETRY_CONTROL_ID)
        .origin
        .y
        .as_f32();
    assert!((y_reconn - before_y).abs() <= PIXEL_TOLERANCE);
    h.apply_event(connected_snapshot());
    let y_conn = h
        .expect_bounds(history_texts::HISTORY_RETRY_CONTROL_ID)
        .origin
        .y
        .as_f32();
    assert!((y_conn - before_y).abs() <= PIXEL_TOLERANCE);
}

#[gpui::test]
fn w1_header_disappears_while_in_view_puts_first_row_at_top(cx: &mut TestAppContext) {
    let initial = history_proj(many_queued_runs(25), page_items(21, 40), true, Some("p1"));
    let mut h = HistoryQueueHarness::open(cx, "w1-header-gone", initial);

    h.scroll_to_very_top();
    let req = h.history.last();
    assert!(h.bounds(history_texts::HISTORY_LOADING_ID).is_some());
    h.finish_older_history(
        &req,
        Ok(HistoryPageOutcome {
            items: Vec::new(),
            next_cursor: None,
            has_older_items: false,
        }),
    );
    assert_eq!(h.history_phase(), HistoryPhase::Hidden);
    assert!(h.bounds(history_texts::HISTORY_LOADING_ID).is_none());
    let list_top = h.expect_bounds("timeline-list").origin.y.as_f32();
    let m21 = h.expect_bounds("timeline-row-m21");
    assert!(
        m21.origin.y.as_f32() <= list_top + 12.0 && m21.bottom().as_f32() > list_top,
        "first row m21 must sit at the top after header disappears: list_top={list_top} m21={m21:?}"
    );
}

#[gpui::test]
fn w2_same_rows_new_header_and_tail_in_one_update(cx: &mut TestAppContext) {
    let items = page_items(21, 40);
    let initial = history_proj(many_queued_runs(25), items.clone(), false, None);
    let mut h = HistoryQueueHarness::open(cx, "w2-same-rows", initial);

    let q10 = qid(queue_texts::QUEUE_ROW_PREFIX, "q10");
    h.scroll_row_to_top(&q10);
    let before_y = h.expect_bounds(&q10).origin.y.as_f32();

    // Same rows with header appearing and tail growing in one update.
    h.apply_proj(history_proj(
        many_queued_runs(26),
        items.clone(),
        true,
        Some("p1"),
    ));
    assert!(matches!(h.history_phase(), HistoryPhase::Ready { .. }));
    let after_grow = h.expect_bounds(&q10).origin.y.as_f32();
    assert!((after_grow - before_y).abs() <= PIXEL_TOLERANCE);

    // Same rows with header disappearing and tail shrinking in one update.
    h.apply_proj(history_proj(many_queued_runs(24), items, false, None));
    assert_eq!(h.history_phase(), HistoryPhase::Hidden);
    let after_shrink = h.expect_bounds(&q10).origin.y.as_f32();
    assert!((after_shrink - before_y).abs() <= PIXEL_TOLERANCE);
}

#[gpui::test]
fn w2_empty_rows_empty_tail_gains_header_and_multiple_queue_items_in_one_update(
    cx: &mut TestAppContext,
) {
    let initial = history_proj(Vec::new(), Vec::new(), false, None);
    let mut h = HistoryQueueHarness::open(cx, "w2-empty-growth", initial);

    let runs = vec![
        queued_run(Q1, 2, M1, TEXT_1, false),
        queued_run(Q2, 3, M2, TEXT_2, false),
        queued_run(Q3, 4, M3, TEXT_3, false),
    ];
    h.apply_proj(history_proj(runs, Vec::new(), true, Some("p1")));
    assert!(matches!(h.history_phase(), HistoryPhase::Ready { .. }));
    assert!(h.bounds(history_texts::HISTORY_LOAD_CONTROL_ID).is_some());
    assert!(h.bounds(queue_texts::QUEUE_HEADER_ID).is_some());
    assert!(h.bounds(&qid(queue_texts::QUEUE_ROW_PREFIX, Q1)).is_some());
    assert!(h.bounds(&qid(queue_texts::QUEUE_ROW_PREFIX, Q2)).is_some());
    assert!(h.bounds(&qid(queue_texts::QUEUE_ROW_PREFIX, Q3)).is_some());
}

#[gpui::test]
fn w5f_queue_change_while_anchor_gap_still_settles_keeps_row_place(cx: &mut TestAppContext) {
    let items = page_items(21, 40);
    let initial = history_proj(many_queued_runs(25), items.clone(), true, Some("p1"));
    let mut h =
        HistoryQueueHarness::open_with_clock(cx, "w5f-gap-queue", initial, TEST_CLOCK_UNIX_SECONDS);

    h.scroll_to_very_top();
    let req = h.history.last();
    let before_m21 = h.expect_bounds("timeline-row-m21").origin.y.as_f32();

    let rev = h.next_revision();
    let mut grown_data = thread_data(
        THREAD_ID,
        history_proj(many_queued_runs(26), items, true, Some("p1")),
    );
    grown_data.revision = rev;
    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        let applied = view.finish_timeline_history_load(
            req.request_id,
            &req.thread_id,
            &req.token,
            Ok(HistoryPageOutcome {
                items: page_items(11, 20),
                next_cursor: Some("p2".to_string()),
                has_older_items: true,
            }),
            cx,
        );
        assert!(applied);
        view.apply_thread_data(Some(grown_data), cx);
    });
    for _ in 0..3 {
        draw_settled(&mut h.visual);
    }
    let after_m21 = h.expect_bounds("timeline-row-m21").origin.y.as_f32();
    assert!(
        (after_m21 - before_m21).abs() <= PIXEL_TOLERANCE,
        "queue update during anchor gap settle moved m21: before={before_m21} after={after_m21}"
    );
    let queue_len = with_main_view(&mut h.visual, h.window, |view, _window, _cx| {
        view.queued_messages().len()
    });
    assert_eq!(queue_len, 26);
}
