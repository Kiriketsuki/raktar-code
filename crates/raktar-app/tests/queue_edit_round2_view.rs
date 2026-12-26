//! Window tests for Round 2 fixes Q1 to Q11 on queued message editing and removal.

mod support;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, point, px,
};
use raktar_app::chooser_texts;
use raktar_app::control_look::window_focus_origin;
use raktar_app::control_look_rule::FocusOrigin;
use raktar_app::local_state::{SavedThreadTexts, ThreadTextEntry, ThreadTextKey};
use raktar_app::queue_texts;
use raktar_app::route_view::{ThreadData, ThreadFailure};
use raktar_app::settings_model::SettingsPageId;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::sidebar_discard_host::{SIDEBAR_DISCARD_UNDO_ID, thread_discard_id};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::thread_list_view::thread_row_id;
use raktar_client::{ClientError, EditQueuedMessageReply, RemoveQueuedMessageReply, ThreadPhase};
use raktar_wire::ErrorTag;
use serde_json::Value;
use support::composer::*;
use support::queue::*;
use support::stop::{
    RecordingStopCall, apply_catalog, catalog, click_selector, draw_settled, focus_composer,
    long_items,
};

const PLACE_TOLERANCE: f32 = 1.0;
const FOCUS_TAB_LIMIT: usize = 64;
const PRIOR_TEXT: &str = "prior composer text";
const MODE_ROW_ACCEPT_EDITS: &str = "permission-mode-row-1";
const COMPOSER_SEND_ID: &str = "composer-send";
const SCROLL_TO_END_ID: &str = "timeline-scroll-to-end";
const REVISION_START: u64 = 2;

struct Round2Harness {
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

impl Round2Harness {
    fn open(cx: &mut TestAppContext, name: &str, projection: Value) -> Self {
        Self::open_with_setup(cx, name, projection, true, |_| {})
    }

    fn open_with_setup(
        cx: &mut TestAppContext,
        name: &str,
        projection: Value,
        with_live_catalog: bool,
        seed: impl FnOnce(&TempDir),
    ) -> Self {
        let (dir, window, mut visual) = open_window(cx, name, seed);
        if with_live_catalog {
            setup_thread(&mut visual, window, projection);
        } else {
            with_main_view(&mut visual, window, |view, window, cx| {
                view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
                view.open_route(thread_route(THREAD_ID), window, cx);
                view.apply_thread_data(Some(thread_data(THREAD_ID, projection)), cx);
            });
            draw_settled(&mut visual);
        }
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
        if with_live_catalog {
            apply_catalog(&mut visual, window, catalog(ACTIVE_RUN, "running"));
        }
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

    fn apply_raw_thread(&mut self, data: Option<ThreadData>) {
        with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            view.apply_thread_data(data, cx);
        });
        draw_settled(&mut self.visual);
    }

    fn reply_edit(
        &mut self,
        id: String,
        attempt_id: u64,
        result: Result<EditQueuedMessageReply, ClientError>,
    ) {
        self.apply_event(ShellEvent::EditQueuedMessage {
            command_id: id,
            attempt_id,
            result,
        });
    }

    fn reply_remove(&mut self, id: String, result: Result<RemoveQueuedMessageReply, ClientError>) {
        self.apply_event(ShellEvent::RemoveQueuedMessage {
            command_id: id,
            result,
        });
    }

    fn apply_event(&mut self, event: ShellEvent) {
        with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            view.apply_shell_event(event, Duration::ZERO, cx);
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

    fn type_text(&mut self, text: &str) {
        self.visual.simulate_input(text);
        draw_settled(&mut self.visual);
    }

    fn submit_enter(&mut self) {
        focus_composer(&mut self.visual, self.window);
        self.press("enter");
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

fn seed_recovered_copy(dir: &TempDir, text: &str) {
    let mut threads = BTreeMap::new();
    threads.insert(
        THREAD_ID.to_string(),
        vec![ThreadTextEntry {
            text: text.to_string(),
            message_id: Some("sent-old".to_string()),
            notice_offered: false,
            sent_this_run: false,
        }],
    );
    let mut environments = BTreeMap::new();
    environments.insert(ENVIRONMENT_ID.to_string(), threads);
    let store = FileStateStore::new(dir.path());
    store
        .save_thread_texts(&SavedThreadTexts { environments })
        .expect("save recovered copy");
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

#[gpui::test]
fn q1_recovered_copy_during_edit_goes_to_earlier_text_and_restores_on_cancel(
    cx: &mut TestAppContext,
) {
    let mut h = Round2Harness::open_with_setup(
        cx,
        "q1-recovered-copy",
        two_queued(TEXT_1, TEXT_2),
        false,
        |dir| seed_recovered_copy(dir, "recovered after restart"),
    );
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("active edit text");
    apply_catalog(&mut h.visual, h.window, catalog(ACTIVE_RUN, "running"));
    draw_settled(&mut h.visual);
    assert_eq!(h.text().as_deref(), Some("active edit text"));
    h.click_q(queue_texts::QUEUE_CANCEL_PREFIX, Q1);
    assert_eq!(h.text().as_deref(), Some("recovered after restart"));
}

#[gpui::test]
fn q2_typing_while_updating_keeps_new_text_and_sends_new_command_id(cx: &mut TestAppContext) {
    let mut h = Round2Harness::open(cx, "q2-type-updating", two_queued(TEXT_1, TEXT_2));
    h.set_text(PRIOR_TEXT);
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("first edit");
    h.submit_enter();
    let first = h.queue.edits()[0].clone();
    assert!(h.focused());
    h.type_text(" plus");
    assert_eq!(h.text().as_deref(), Some("first edit plus"));
    h.reply_edit(
        first.0.clone(),
        first.1,
        Ok(EditQueuedMessageReply { cursor: 1 }),
    );
    assert_eq!(h.text().as_deref(), Some("first edit plus"));
    assert!(
        h.q_bounds(queue_texts::QUEUE_CANCEL_PREFIX, Q1).is_some(),
        "edit must stay open with newer typed text"
    );
    h.submit_enter();
    let edits = h.queue.edits();
    assert_eq!(edits.len(), 2);
    assert_ne!(edits[0].0, edits[1].0);
    assert_eq!(edits[1].2.text, "first edit plus");
    h.reply_edit(
        edits[1].0.clone(),
        edits[1].1,
        Ok(EditQueuedMessageReply { cursor: 2 }),
    );
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
}

#[gpui::test]
fn q3_send_waiting_for_decline_disables_edit(cx: &mut TestAppContext) {
    let runs = vec![
        active_run(),
        queued_run(Q1, 2, M1, TEXT_1, false),
        queued_run(Q2, 3, M2, TEXT_2, false),
    ];
    let mut h = Round2Harness::open(cx, "q3-decline-blocks-edit", with_approval(runs));
    h.set_text("message waiting for decline");
    h.submit_enter();
    assert_eq!(h.answers.borrow().len(), 1);
    assert!(h.tree().contains(queue_texts::EDIT_DISABLED_SENDING));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    assert_eq!(h.text().as_deref(), Some("message waiting for decline"));
    assert!(h.q_bounds(queue_texts::QUEUE_CANCEL_PREFIX, Q1).is_none());
}

#[gpui::test]
fn q3_send_waiting_for_mode_change_disables_edit(cx: &mut TestAppContext) {
    let mut h = Round2Harness::open(cx, "q3-mode-blocks-edit", two_queued(TEXT_1, TEXT_2));
    h.set_text("message waiting for mode");
    h.click(chooser_texts::MODE_CONTROL_ID);
    h.click(MODE_ROW_ACCEPT_EDITS);
    h.submit_enter();
    assert_eq!(h.mode.calls().len(), 1);
    assert!(h.tree().contains(queue_texts::EDIT_DISABLED_SENDING));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    assert_eq!(h.text().as_deref(), Some("message waiting for mode"));
    assert!(h.q_bounds(queue_texts::QUEUE_CANCEL_PREFIX, Q1).is_none());
}

#[gpui::test]
fn q4_deleted_thread_clears_composer_without_saving(cx: &mut TestAppContext) {
    let mut h = Round2Harness::open(cx, "q4-delete-clears", two_queued(TEXT_1, TEXT_2));
    h.set_text(PRIOR_TEXT);
    h.wait_saved_text(Some(PRIOR_TEXT));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("edited secret");
    let deleted = ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: 99,
        phase: ThreadPhase::Deleted,
        has_projection: false,
        failure: None,
        absent: false,
        title: None,
        note: None,
        projection: None,
        item_overrides: None,
    };
    h.apply_raw_thread(Some(deleted));
    assert_eq!(h.text().as_deref(), Some(""));
    h.wait_saved_text(None);
    let saved = FileStateStore::new(h.dir.path()).load_state().thread_texts;
    assert!(
        saved.environments.is_empty(),
        "expected deleted thread text cleared and edit not saved: {saved:?}"
    );
    h.submit_enter();
    assert!(h.send.requests().is_empty() && h.queue.edits().is_empty());
}

#[gpui::test]
fn q4_new_env_identity_clears_composer_without_saving(cx: &mut TestAppContext) {
    let mut h = Round2Harness::open(cx, "q4-env-clears", two_queued(TEXT_1, TEXT_2));
    h.set_text(PRIOR_TEXT);
    h.wait_saved_text(Some(PRIOR_TEXT));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("env edited secret");
    h.apply_event(support::connected_snapshot("env-2"));
    assert_eq!(h.text().as_deref(), Some(""));
    h.wait_saved_text(None);
    let saved = FileStateStore::new(h.dir.path()).load_state().thread_texts;
    assert!(
        saved.environments.is_empty(),
        "expected old environment texts deleted and edit not saved: {saved:?}"
    );
}

#[gpui::test]
fn q5_loading_and_failed_thread_reload_keep_queue_and_open_edit(cx: &mut TestAppContext) {
    let mut h = Round2Harness::open(cx, "q5-no-content", two_queued(TEXT_1, TEXT_2));
    h.set_text(PRIOR_TEXT);
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("keep open during reload");
    let loading = ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: 10,
        phase: ThreadPhase::Synchronizing,
        has_projection: false,
        failure: None,
        absent: false,
        title: None,
        note: None,
        projection: None,
        item_overrides: None,
    };
    h.apply_raw_thread(Some(loading));
    assert!(h.is_editing());
    assert_eq!(h.text().as_deref(), Some("keep open during reload"));
    assert!(!h.tree().contains(queue_texts::B50_DROPPED_NOTICE_TEXT));
    let failed = ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: 11,
        phase: ThreadPhase::Synchronizing,
        has_projection: false,
        failure: Some(ThreadFailure {
            cause: "temporary error".to_string(),
        }),
        absent: false,
        title: None,
        note: None,
        projection: None,
        item_overrides: None,
    };
    h.apply_raw_thread(Some(failed));
    assert!(h.is_editing());
    assert_eq!(h.text().as_deref(), Some("keep open during reload"));
    assert!(!h.tree().contains(queue_texts::B50_DROPPED_NOTICE_TEXT));
    h.apply_proj(two_queued(TEXT_1, TEXT_2));
    assert!(h.q_bounds(queue_texts::QUEUE_CANCEL_PREFIX, Q1).is_some());
    assert_eq!(h.text().as_deref(), Some("keep open during reload"));
}

#[gpui::test]
fn r1_absent_thread_keeps_edit_until_thread_returns(cx: &mut TestAppContext) {
    let mut h = Round2Harness::open(cx, "r1-absent-keeps-edit", two_queued(TEXT_1, TEXT_2));
    h.set_text(PRIOR_TEXT);
    h.wait_saved_text(Some(PRIOR_TEXT));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("keep open while absent");
    let absent = ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: 12,
        phase: ThreadPhase::Synchronizing,
        has_projection: false,
        failure: None,
        absent: true,
        title: None,
        note: None,
        projection: None,
        item_overrides: None,
    };
    h.apply_raw_thread(Some(absent));
    assert!(h.is_editing());
    assert_eq!(h.text().as_deref(), Some("keep open while absent"));
    h.apply_proj(two_queued(TEXT_1, TEXT_2));
    assert!(h.q_bounds(queue_texts::QUEUE_CANCEL_PREFIX, Q1).is_some());
    assert_eq!(h.text().as_deref(), Some("keep open while absent"));
    h.wait_saved_text(Some(PRIOR_TEXT));
    h.click_q(queue_texts::QUEUE_CANCEL_PREFIX, Q1);
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
}

#[gpui::test]
fn q6_real_typing_switch_edit_blank_save_click_copy_and_no_hold_mark(cx: &mut TestAppContext) {
    let runs = vec![
        active_run(),
        queued_run(Q1, 2, M1, TEXT_1, true),
        queued_run(Q2, 3, M2, TEXT_2, false),
    ];
    let mut h = Round2Harness::open(cx, "q6-controls", proj(runs));
    let tree = h.tree().to_ascii_lowercase();
    assert!(!tree.contains("hold") && !tree.contains("held"));
    h.set_text(PRIOR_TEXT);
    h.wait_saved_text(Some(PRIOR_TEXT));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    assert!(h.focused());
    h.type_text(" typed");
    assert_eq!(h.text().as_deref(), Some("first queued note typed"));
    h.wait_saved_text(Some(PRIOR_TEXT));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q2);
    assert_eq!(h.text().as_deref(), Some(TEXT_2));
    h.set_text("   ");
    assert!(h.bounds("composer-stop").is_none());
    h.click(COMPOSER_SEND_ID);
    h.submit_enter();
    assert!(h.stops.stops().is_empty() && h.queue.edits().is_empty());
    h.set_text("clicked update");
    h.click(COMPOSER_SEND_ID);
    assert_eq!(h.queue.edits().len(), 1);
    assert_eq!(h.queue.edits()[0].2.run_id, Q2);
    let edit = h.queue.edits()[0].clone();
    h.reply_edit(
        edit.0,
        edit.1,
        Err(server_error(ErrorTag::InvalidRequest, "copy me")),
    );
    h.click(queue_texts::EDIT_NOTICE_COPY_ID);
    let copied = h.visual.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("copy me"));
    h.click_q(queue_texts::QUEUE_CANCEL_PREFIX, Q2);
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
}

#[gpui::test]
fn q6_b50_unchanged_and_blank_changed_cases_in_window(cx: &mut TestAppContext) {
    let mut h = Round2Harness::open(cx, "q6-b50-window", two_queued(TEXT_1, TEXT_2));
    h.set_text(PRIOR_TEXT);
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q2);
    h.apply_proj(proj(vec![
        active_run(),
        queued_run(Q1, 2, M1, TEXT_1, false),
    ]));
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
    let tree = h.tree();
    assert!(!tree.contains(queue_texts::B50_DROPPED_NOTICE_TEXT));
    assert!(!tree.contains(queue_texts::B50_MOVED_NOTICE_TEXT));

    h.set_text("");
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("   ");
    h.apply_proj(proj(vec![active_run()]));
    assert_eq!(h.text().as_deref(), Some(""));
    assert!(h.tree().contains(queue_texts::B50_DROPPED_NOTICE_TEXT));
}

#[gpui::test]
fn q7_remove_focus_return_on_refusal_skip_disabled_and_settings_guard(cx: &mut TestAppContext) {
    let initial = proj(vec![
        active_run(),
        queued_run(Q1, 2, M1, TEXT_1, false),
        queued_run(Q2, 3, M2, TEXT_2, false),
        queued_run(Q3, 4, M3, TEXT_3, false),
    ]);
    let mut h = Round2Harness::open(cx, "q7-focus", initial);
    h.focus_nth_label(queue_texts::REMOVE_ARIA_LABEL, 1);
    h.press("enter");
    let refused_id = h.queue.removes()[0].0.clone();
    h.reply_remove(
        refused_id,
        Err(server_error(ErrorTag::Conflict, "cannot remove")),
    );
    assert_eq!(
        focused_label(&h.tree()).as_deref(),
        Some(queue_texts::REMOVE_ARIA_LABEL)
    );
    assert_eq!(
        h.visual
            .update(|window, app| window_focus_origin(window, app)),
        FocusOrigin::Keyboard
    );
    h.click_q(queue_texts::QUEUE_REMOVE_PREFIX, Q3);
    h.focus_nth_label(queue_texts::REMOVE_ARIA_LABEL, 1);
    h.press("enter");
    h.apply_proj(proj(vec![
        active_run(),
        queued_run(Q1, 2, M1, TEXT_1, false),
        queued_run(Q3, 4, M3, TEXT_3, false),
    ]));
    assert_eq!(
        focused_label(&h.tree()).as_deref(),
        Some(queue_texts::EDIT_ARIA_LABEL)
    );
    h.press("enter");
    assert_eq!(h.text().as_deref(), Some(TEXT_1));
    with_main_view(&mut h.visual, h.window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::BasicPreferences), window, cx);
    });
    draw_settled(&mut h.visual);
    h.apply_proj(proj(vec![active_run()]));
    assert!(!h.focused());
}

#[gpui::test]
fn q8_long_queue_keeps_place_on_tail_change_and_shows_scroll_to_end(cx: &mut TestAppContext) {
    let items = long_items();
    let runs = many_queued_runs(25);
    let mut h = Round2Harness::open(
        cx,
        "q8-tail-scroll",
        proj_with(runs, Vec::new(), items.clone()),
    );
    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        view.leave_follow_at_end(cx);
    });
    draw_settled(&mut h.visual);
    assert!(h.bounds(SCROLL_TO_END_ID).is_none());
    h.apply_proj(proj_with(many_queued_runs(26), Vec::new(), items.clone()));
    assert!(
        h.bounds(SCROLL_TO_END_ID).is_some(),
        "growing only the queue with follow off at the end must show scroll-to-end"
    );

    let at = point(px(600.0), px(300.0));
    h.visual
        .simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
    support::draw(&mut h.visual);
    h.visual.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0.0, 12.0)),
        ..Default::default()
    });
    draw_settled(&mut h.visual);
    assert!(h.bounds("timeline-row-m20").is_none());
    assert!(h.q_bounds(queue_texts::QUEUE_ROW_PREFIX, "q26").is_none());
    let (top_sel, before) = (1..=26usize)
        .filter_map(|idx| {
            let sel = format!("{}q{idx}", queue_texts::QUEUE_ROW_PREFIX);
            h.bounds(&sel).map(|b| (sel, b))
        })
        .min_by(|a, b| a.1.origin.y.as_f32().total_cmp(&b.1.origin.y.as_f32()))
        .expect("visible queued row after scroll up");
    click_selector(&mut h.visual, "composer-stop");
    let after_stop = h.expect_bounds(&top_sel);
    let stop_drift = (after_stop.origin.y.as_f32() - before.origin.y.as_f32()).abs();
    assert!(
        stop_drift <= PLACE_TOLERANCE,
        "stop line moved tail reader: top={top_sel} before={before:?} after={after_stop:?}"
    );
    h.apply_proj(proj_with(many_queued_runs(27), Vec::new(), items));
    let after_grow = h.expect_bounds(&top_sel);
    let grow_drift = (after_grow.origin.y.as_f32() - before.origin.y.as_f32()).abs();
    assert!(
        grow_drift <= PLACE_TOLERANCE,
        "new queue entry moved tail reader: top={top_sel} before={before:?} after={after_grow:?}"
    );
    assert!(h.bounds(SCROLL_TO_END_ID).is_some());
}

#[gpui::test]
fn q9_typing_in_edit_refreshes_approval_hold(cx: &mut TestAppContext) {
    let runs = vec![active_run(), queued_run(Q1, 2, M1, TEXT_1, false)];
    let mut h = Round2Harness::open(cx, "q9-hold", with_approval(runs.clone()));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    assert!(h.focused());
    h.type_text("a");
    h.visual
        .executor()
        .advance_clock(Duration::from_millis(1000));
    h.visual.run_until_parked();
    draw_settled(&mut h.visual);
    h.type_text("b");
    let with_second = proj_with(
        runs,
        vec![pending_entry("req-1"), pending_entry("req-2")],
        vec![approval_item("req-1", 1), approval_item("req-2", 2)],
    );
    h.apply_proj(with_second);
    assert!(h.bounds("timeline-approval-approve-req-2").is_none());
    h.visual
        .executor()
        .advance_clock(Duration::from_millis(1000));
    h.visual.run_until_parked();
    draw_settled(&mut h.visual);
    assert!(
        h.bounds("timeline-approval-approve-req-2").is_none(),
        "second edit keystroke must refresh the 1.5s approval hold"
    );
    h.visual
        .executor()
        .advance_clock(Duration::from_millis(500));
    h.visual.run_until_parked();
    draw_settled(&mut h.visual);
    assert!(
        h.bounds("timeline-approval-approve-req-2").is_some(),
        "approval card must appear once 1.5s test clock elapses"
    );
}

#[gpui::test]
fn q10_late_accepted_disconnect_remove_notice_and_left_queue_focus(cx: &mut TestAppContext) {
    let mut h = Round2Harness::open(cx, "q10-edge", two_queued(TEXT_1, TEXT_2));
    h.set_text(PRIOR_TEXT);
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("late accepted text");
    h.submit_enter();
    let edit = h.queue.edits()[0].clone();
    h.apply_event(reconnecting_snapshot());
    h.reply_edit(edit.0, edit.1, Ok(EditQueuedMessageReply { cursor: 1 }));
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
    assert!(h.q_bounds(queue_texts::QUEUE_CANCEL_PREFIX, Q1).is_none());

    h.apply_event(connected_snapshot());
    h.click_q(queue_texts::QUEUE_REMOVE_PREFIX, Q1);
    h.apply_event(reconnecting_snapshot());
    assert!(h.tree().contains("Could not remove the queued message"));

    h.apply_event(connected_snapshot());
    h.focus_nth_label(queue_texts::REMOVE_ARIA_LABEL, 0);
    h.press("enter");
    let rem_id = h.queue.removes()[1].0.clone();
    h.reply_remove(
        rem_id,
        Err(server_error(ErrorTag::NotFound, "already gone")),
    );
    h.apply_proj(proj(vec![
        active_run(),
        queued_run(Q2, 3, M2, TEXT_2, false),
    ]));
    assert_eq!(
        focused_label(&h.tree()).as_deref(),
        Some(queue_texts::EDIT_ARIA_LABEL)
    );
}

#[gpui::test]
fn undo_sidebar_discard_during_edit_keeps_edit_and_restores_on_cancel(cx: &mut TestAppContext) {
    let mut h = Round2Harness::open(cx, "undo-discard-edit", two_queued(TEXT_1, TEXT_2));
    apply_catalog(
        &mut h.visual,
        h.window,
        live_catalog(&[THREAD_ID, OTHER_THREAD_ID]),
    );
    h.set_text("discarded earlier text");
    with_main_view(&mut h.visual, h.window, |view, window, cx| {
        view.open_route(thread_route(OTHER_THREAD_ID), window, cx);
    });
    draw_settled(&mut h.visual);
    let row_bounds = h.expect_bounds(&thread_row_id(THREAD_ID));
    h.visual
        .simulate_mouse_move(row_bounds.center(), None::<MouseButton>, Modifiers::none());
    draw_settled(&mut h.visual);
    h.click(&thread_discard_id(THREAD_ID));
    with_main_view(&mut h.visual, h.window, |view, window, cx| {
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    draw_settled(&mut h.visual);
    h.apply_proj(two_queued(TEXT_1, TEXT_2));
    assert_eq!(h.text().as_deref(), Some(""));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    assert!(h.focused());
    h.type_text(" still");
    assert_eq!(h.text().as_deref(), Some("first queued note still"));
    h.click(SIDEBAR_DISCARD_UNDO_ID);
    assert!(h.is_editing());
    assert!(h.q_bounds(queue_texts::QUEUE_CANCEL_PREFIX, Q1).is_some());
    assert_eq!(h.text().as_deref(), Some("first queued note still"));
    h.click_q(queue_texts::QUEUE_CANCEL_PREFIX, Q1);
    assert_eq!(h.text().as_deref(), Some("discarded earlier text"));
}
