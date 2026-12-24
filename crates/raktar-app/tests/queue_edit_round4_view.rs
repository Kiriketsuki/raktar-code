//! Window tests for Round 4 fixes U1 to U4 on queued message editing and removal.

mod support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, point, px,
};
use raktar_app::catalog_data::CatalogData;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_state::{Draft, LocalState, ThreadTextKey};
use raktar_app::queue_texts;
use raktar_app::route_view::{Route, ThreadData};
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::stop_texts;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::timeline_rows::EarlyMessage;
use raktar_client::{ClientError, ConnectionState, ConnectionUpdate, FailureReason, ThreadPhase};
use serde_json::Value;
use support::composer::*;
use support::queue::*;
use support::stop::{
    RecordingStopCall, apply_catalog, catalog, click_selector, draw_settled, long_items,
};

const PRIOR_TEXT: &str = "prior composer text";
const SCROLL_TO_END_ID: &str = "timeline-scroll-to-end";
const FOCUS_TAB_LIMIT: usize = 64;
const REVISION_START: u64 = 2;
const Q4: &str = "q4";
const M4: &str = "qm4";
const TEXT_4: &str = "fourth queued note";

struct Round4Harness {
    dir: TempDir,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    revision: u64,
}

impl Round4Harness {
    fn open(cx: &mut TestAppContext, name: &str, projection: Value) -> Self {
        Self::open_with_state(cx, name, projection, |_| {})
    }

    fn open_with_state(
        cx: &mut TestAppContext,
        name: &str,
        projection: Value,
        prepare: impl FnOnce(&TempDir),
    ) -> Self {
        let (dir, window, mut visual) = open_window(cx, name, prepare);
        setup_thread(&mut visual, window, projection);
        let queue = Arc::new(RecordingQueueCall::default());
        let send = Arc::new(RecordingSendCall::new(dir.path()));
        let stops = Arc::new(RecordingStopCall::default());
        let answers = Rc::new(RefCell::new(Vec::new()));
        let port = RecordingAnswerPort { calls: answers };
        with_main_view(&mut visual, window, |view, _window, cx| {
            view.apply_environment_data(live_environment(), cx);
            view.set_queue_call(queue);
            view.set_send_call(send);
            view.set_stop_call(stops);
            view.set_timeline_answer_port(Box::new(port), cx);
        });
        apply_catalog(&mut visual, window, catalog(ACTIVE_RUN, "running"));
        draw_settled(&mut visual);
        Self {
            dir,
            window,
            visual,
            revision: REVISION_START,
        }
    }

    fn next_revision(&mut self) -> u64 {
        let rev = self.revision;
        self.revision = self.revision.saturating_add(1);
        rev
    }

    fn apply_proj(&mut self, projection: Value) {
        let mut data = thread_data(THREAD_ID, projection);
        data.revision = self.next_revision();
        self.apply_raw_thread(Some(data));
    }

    fn apply_raw_thread(&mut self, data: Option<ThreadData>) {
        with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            view.apply_thread_data(data, cx);
        });
        draw_settled(&mut self.visual);
    }

    fn apply_cat(&mut self, data: CatalogData) {
        apply_catalog(&mut self.visual, self.window, data);
        draw_settled(&mut self.visual);
    }

    fn apply_event(&mut self, event: ShellEvent) {
        with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            view.apply_shell_event(event, Duration::ZERO, cx);
        });
        draw_settled(&mut self.visual);
    }

    fn open_thread_route(&mut self, thread_id: &str) {
        self.open_route(thread_route(thread_id));
    }

    fn open_route(&mut self, route: Route) {
        with_main_view(&mut self.visual, self.window, |view, window, cx| {
            view.open_route(route, window, cx);
        });
        draw_settled(&mut self.visual);
    }

    fn replace_route(&mut self, route: Route) {
        with_main_view(&mut self.visual, self.window, |view, window, cx| {
            view.replace_route(route, window, cx);
        });
        draw_settled(&mut self.visual);
    }

    fn set_early(&mut self, early: Option<EarlyMessage>) {
        with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            view.set_early_message(early, cx);
        });
        draw_settled(&mut self.visual);
    }

    fn wait_saved_text(&mut self, expected: Option<&str>) {
        let key = ThreadTextKey::new(ENVIRONMENT_ID.to_string(), THREAD_ID.to_string());
        let drained = wait_for(|| {
            settle_poll(&mut self.visual, self.window);
            !with_main_view(&mut self.visual, self.window, |view, _window, cx| {
                view.state_writes_pending(cx)
            })
        });
        assert!(drained, "state writer did not finish pending writes");
        let loaded = FileStateStore::new(self.dir.path())
            .load_state()
            .thread_texts
            .unsent_text(&key)
            .map(str::to_string);
        assert_eq!(loaded.as_deref(), expected, "saved text on disk mismatch");
    }

    fn is_editing(&mut self) -> bool {
        with_main_view(&mut self.visual, self.window, |view, _window, _cx| {
            view.is_editing_queued_message()
        })
    }

    fn text(&mut self) -> Option<String> {
        composer_text(&mut self.visual, self.window)
    }

    fn set_text(&mut self, text: &str) {
        set_composer_text(&mut self.visual, self.window, text);
    }

    fn tree(&mut self) -> String {
        support::a11y_tree(&mut self.visual)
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

    fn press(&mut self, key: &'static str) {
        support::press(&mut self.visual, key);
        draw_settled(&mut self.visual);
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
        assert!(self.bounds("timeline-row-m1").is_none());
        assert!(self.bounds(SCROLL_TO_END_ID).is_some());
    }

    fn focus_nth_label(&mut self, label: &str, target: usize) {
        with_main_view(&mut self.visual, self.window, |view, window, cx| {
            let root = view.root_focus().clone();
            window.focus(&root, cx);
        });
        draw_settled(&mut self.visual);
        let mut seen = 0usize;
        for _ in 0..FOCUS_TAB_LIMIT {
            self.press("tab");
            if focused_label(&self.tree()).as_deref() == Some(label) {
                if seen == target {
                    return;
                }
                seen = seen.saturating_add(1);
            }
        }
        panic!("did not focus label {label} at index {target}");
    }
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

fn loading_thread(revision: u64) -> ThreadData {
    ThreadData {
        thread_id: THREAD_ID.to_string(),
        revision,
        phase: ThreadPhase::Synchronizing,
        has_projection: false,
        failure: None,
        absent: false,
        title: Some("Release plan".to_string()),
        note: None,
        projection: None,
        item_overrides: None,
    }
}

fn early_msg() -> EarlyMessage {
    EarlyMessage {
        message_id: "early-1".to_string(),
        text: "early sent text".to_string(),
        created_at: Some(TIMESTAMP.to_string()),
    }
}

fn check_stop_line_first(cx: &mut TestAppContext, name: &str, selector: &str) {
    let items = long_items();
    let full = proj_with(many_queued_runs(25), Vec::new(), items);
    let mut h = Round4Harness::open(cx, name, full.clone());
    click_selector(&mut h.visual, "composer-stop");
    draw_settled(&mut h.visual);
    h.scroll_row_to_top(selector);

    h.open_thread_route(OTHER_THREAD_ID);
    h.open_thread_route(THREAD_ID);
    let rev = h.next_revision();
    h.apply_raw_thread(Some(loading_thread(rev)));
    assert!(h.bounds(stop_texts::STOP_LINE_ID).is_some());

    h.apply_proj(full);
    assert!(h.bounds("timeline-row-m1").is_none());
    assert!(h.bounds(selector).is_some());
}

fn check_early_message_first(cx: &mut TestAppContext, name: &str, selector: &str) {
    let items = long_items();
    let full = proj_with(many_queued_runs(25), Vec::new(), items);
    let mut h = Round4Harness::open(cx, name, full.clone());
    h.scroll_row_to_top(selector);

    h.open_thread_route(OTHER_THREAD_ID);
    h.open_thread_route(THREAD_ID);
    h.set_early(Some(early_msg()));
    assert!(h.bounds("timeline-row-early-1").is_some());

    h.apply_proj(full);
    assert!(h.bounds("timeline-row-m1").is_none());
    assert!(h.bounds(selector).is_some());
}

#[gpui::test]
fn u2_stop_line_first_keeps_queue_row(cx: &mut TestAppContext) {
    let q10 = qid(queue_texts::QUEUE_ROW_PREFIX, "q10");
    check_stop_line_first(cx, "u2-stop-q10", &q10);
}

#[gpui::test]
fn u2_stop_line_first_keeps_header(cx: &mut TestAppContext) {
    check_stop_line_first(cx, "u2-stop-header", queue_texts::QUEUE_HEADER_ID);
}

#[gpui::test]
fn u2_stop_line_first_keeps_normal_row(cx: &mut TestAppContext) {
    check_stop_line_first(cx, "u2-stop-normal", "timeline-row-m10");
}

#[gpui::test]
fn u2_early_message_first_keeps_queue_row(cx: &mut TestAppContext) {
    let q10 = qid(queue_texts::QUEUE_ROW_PREFIX, "q10");
    check_early_message_first(cx, "u2-early-q10", &q10);
}

#[gpui::test]
fn u2_early_message_first_keeps_header(cx: &mut TestAppContext) {
    check_early_message_first(cx, "u2-early-header", queue_texts::QUEUE_HEADER_ID);
}

#[gpui::test]
fn u2_early_message_first_keeps_normal_row(cx: &mut TestAppContext) {
    check_early_message_first(cx, "u2-early-normal", "timeline-row-m10");
}

#[gpui::test]
fn u3_missing_draft_route_ends_edit_and_restores_prior_on_return(cx: &mut TestAppContext) {
    let mut h =
        Round4Harness::open_with_state(cx, "u3-missing-draft", two_queued(TEXT_1, TEXT_2), |dir| {
            let mut state = LocalState::default();
            state.drafts.insert(
                "d-filled".to_string(),
                Draft {
                    draft_id: "d-filled".to_string(),
                    environment_id: ENVIRONMENT_ID.to_string(),
                    project_id: PROJECT_ID.to_string(),
                    created_at_ms: 1,
                    text: "existing draft text".to_string(),
                    configured_provider: None,
                    model: None,
                    promoting: None,
                },
            );
            let _ = FileStateStore::new(dir.path()).save_state(&state);
        });
    h.set_text(PRIOR_TEXT);
    h.wait_saved_text(Some(PRIOR_TEXT));

    // Missing draft via open_route ends the edit and keeps prior saved text on return.
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("edited secret open");
    h.open_route(Route::Draft {
        draft_id: "gone-draft".to_string(),
    });
    assert!(!h.is_editing());
    assert_ne!(h.text().as_deref(), Some("edited secret open"));
    h.open_thread_route(THREAD_ID);
    h.apply_proj(two_queued(TEXT_1, TEXT_2));
    assert!(!h.is_editing());
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
    h.wait_saved_text(Some(PRIOR_TEXT));

    // Missing draft via replace_route also ends the edit cleanly.
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("edited secret replace");
    h.replace_route(Route::Draft {
        draft_id: "gone-draft-2".to_string(),
    });
    assert!(!h.is_editing());
    h.open_thread_route(THREAD_ID);
    h.apply_proj(two_queued(TEXT_1, TEXT_2));
    assert!(!h.is_editing());
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));

    // Opening a filled draft during edit keeps that draft text intact.
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("edited before draft");
    h.open_route(Route::Draft {
        draft_id: "d-filled".to_string(),
    });
    assert!(!h.is_editing());
    assert_eq!(h.text().as_deref(), Some("existing draft text"));
}

#[gpui::test]
fn u4_two_keyboard_removes_in_one_update_follow_pending_return(cx: &mut TestAppContext) {
    let four = proj(vec![
        active_run(),
        queued_run(Q1, 2, M1, TEXT_1, false),
        queued_run(Q2, 3, M2, TEXT_2, false),
        queued_run(Q3, 4, M3, TEXT_3, false),
        queued_run(Q4, 5, M4, TEXT_4, false),
    ]);
    let remaining = proj(vec![
        active_run(),
        queued_run(Q2, 3, M2, TEXT_2, false),
        queued_run(Q4, 5, M4, TEXT_4, false),
    ]);
    let mut h = Round4Harness::open(cx, "u4-two-removes", four);

    // Start remove on Q3 by key, then on Q1 by key so the pending return belongs to Q1.
    h.focus_nth_label(queue_texts::REMOVE_ARIA_LABEL, 2);
    h.press("enter");
    h.focus_nth_label(queue_texts::REMOVE_ARIA_LABEL, 0);
    h.press("enter");

    // Both Q1 and Q3 vanish in one update. Focus follows the Q1 plan to Q2 Edit.
    h.apply_proj(remaining);
    assert_eq!(
        focused_label(&h.tree()).as_deref(),
        Some(queue_texts::EDIT_ARIA_LABEL)
    );
    h.press("enter");
    assert_eq!(h.text().as_deref(), Some(TEXT_2));
}

#[gpui::test]
fn u4_stop_line_gone_with_no_tail_rows_left_lands_at_timeline_end(cx: &mut TestAppContext) {
    let items = long_items();
    let full = proj_with(many_queued_runs(25), Vec::new(), items.clone());
    let no_tail_stopped = proj_with(
        vec![run_json(ACTIVE_RUN, 1, "u1", "stopped", true, false, None)],
        Vec::new(),
        items,
    );
    let mut h = Round4Harness::open(cx, "u4-stop-no-tail", full.clone());
    click_selector(&mut h.visual, "composer-stop");
    draw_settled(&mut h.visual);
    h.scroll_row_to_top(stop_texts::STOP_LINE_ID);

    h.open_thread_route(OTHER_THREAD_ID);
    h.apply_cat(catalog(ACTIVE_RUN, "stopped"));
    h.open_thread_route(THREAD_ID);
    h.apply_proj(no_tail_stopped.clone());
    assert!(h.bounds("timeline-row-m1").is_none());
    assert!(h.bounds(stop_texts::STOP_LINE_ID).is_none());
    assert!(h.bounds(queue_texts::QUEUE_HEADER_ID).is_none());
    assert!(h.bounds("timeline-row-m20").is_some());

    // Same-thread update where stop line and all queue rows vanish together.
    h.apply_cat(catalog(ACTIVE_RUN, "running"));
    h.apply_proj(full);
    click_selector(&mut h.visual, "composer-stop");
    draw_settled(&mut h.visual);
    h.scroll_row_to_top(stop_texts::STOP_LINE_ID);
    h.apply_cat(catalog(ACTIVE_RUN, "stopped"));
    h.apply_proj(no_tail_stopped);
    assert!(h.bounds("timeline-row-m1").is_none());
    assert!(h.bounds(stop_texts::STOP_LINE_ID).is_none());
    assert!(h.bounds(queue_texts::QUEUE_HEADER_ID).is_none());
    assert!(h.bounds("timeline-row-m20").is_some());
}

fn snapshot_without_identity() -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Reconnecting,
        failure: Some(ClientError::transport(
            FailureReason::ConnectionBreak,
            "connection break",
        )),
        retry_delay: None,
        identity: None,
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
}

#[gpui::test]
fn env_identity_change_across_empty_identity_ends_edit_without_saving(cx: &mut TestAppContext) {
    let mut h = Round4Harness::open(cx, "env-change-via-none", two_queued(TEXT_1, TEXT_2));
    h.set_text(PRIOR_TEXT);
    h.wait_saved_text(Some(PRIOR_TEXT));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("secret across reconnect");

    h.apply_event(snapshot_without_identity());
    assert!(h.is_editing());
    assert_eq!(h.text().as_deref(), Some("secret across reconnect"));

    h.apply_event(support::connected_snapshot("env-2"));
    assert!(!h.is_editing());
    assert_eq!(h.text().as_deref(), Some(""));
    h.wait_saved_text(None);
    let saved = FileStateStore::new(h.dir.path()).load_state().thread_texts;
    assert!(
        saved.environments.is_empty(),
        "old environment texts must be gone and edit must not be saved: {saved:?}"
    );
}

#[gpui::test]
fn same_env_identity_after_new_connection_keeps_open_edit(cx: &mut TestAppContext) {
    let mut h = Round4Harness::open(cx, "same-env-reconnect", two_queued(TEXT_1, TEXT_2));
    h.set_text(PRIOR_TEXT);
    h.wait_saved_text(Some(PRIOR_TEXT));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("keep across same env");

    h.apply_event(snapshot_without_identity());
    h.apply_event(support::connected_snapshot(ENVIRONMENT_ID));
    assert!(h.is_editing());
    assert_eq!(h.text().as_deref(), Some("keep across same env"));

    h.click_q(queue_texts::QUEUE_CANCEL_PREFIX, Q1);
    assert!(!h.is_editing());
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
}
