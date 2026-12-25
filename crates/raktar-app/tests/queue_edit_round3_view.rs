//! Window tests for Round 3 fixes T1 to T6 on queued message editing and removal.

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
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadRow};
use raktar_app::local_state::{ThreadTextKey, make_empty_project_draft};
use raktar_app::queue_texts;
use raktar_app::route_view::{Route, ThreadData};
use raktar_app::settings_model::SettingsPageId;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::stop_texts;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_client::{
    CatalogPhase, ClientError, EditQueuedMessageReply, FailureReason, ThreadPhase,
};
use raktar_wire::ErrorTag;
use serde_json::Value;
use support::composer::*;
use support::queue::*;
use support::stop::{
    RecordingStopCall, apply_catalog, catalog, click_selector, draw_settled, focus_composer,
    long_items,
};

const PRIOR_TEXT: &str = "prior composer text";
const SCROLL_TO_END_ID: &str = "timeline-scroll-to-end";
const FOCUS_TAB_LIMIT: usize = 64;
const REVISION_START: u64 = 2;

struct Round3Harness {
    dir: TempDir,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    queue: Arc<RecordingQueueCall>,
    revision: u64,
}

impl Round3Harness {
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
            view.set_queue_call(queue.clone());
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
            queue,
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

    fn open_thread_route(&mut self, thread_id: &str) {
        with_main_view(&mut self.visual, self.window, |view, window, cx| {
            view.open_route(thread_route(thread_id), window, cx);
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

    fn is_updating(&mut self) -> bool {
        with_main_view(&mut self.visual, self.window, |view, _window, _cx| {
            view.is_queue_updating()
        })
    }

    fn is_removing(&mut self, run_id: &str) -> bool {
        with_main_view(&mut self.visual, self.window, |view, _window, _cx| {
            view.is_queue_removing(run_id)
        })
    }

    fn route(&mut self) -> Route {
        with_main_view(&mut self.visual, self.window, |view, _window, _cx| {
            view.route().clone()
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

fn catalog_without_thread(with_project: bool) -> CatalogData {
    let projects = if with_project {
        vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor Notes".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
    } else {
        Vec::new()
    };
    let threads = if with_project {
        vec![ThreadRow::plain(OTHER_THREAD_ID, PROJECT_ID, "Other")]
    } else {
        Vec::new()
    };
    CatalogData {
        phase: CatalogPhase::Live,
        projects: projects.into(),
        threads: threads.into(),
    }
}

fn absent_thread(revision: u64) -> ThreadData {
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision,
        phase: ThreadPhase::Synchronizing,
        has_projection: false,
        failure: None,
        absent: true,
        title: None,
        note: None,
        projection: None,
        item_overrides: None,
    }
}

const HOME_DRAFT_SPACES: &str = "   ";

fn seed_reusable_home_draft(dir: &TempDir) {
    let mut drafts = BTreeMap::new();
    let mut draft = make_empty_project_draft("d-home".to_string(), ENVIRONMENT_ID, PROJECT_ID, 1);
    draft.text = HOME_DRAFT_SPACES.to_string();
    drafts.insert(draft.draft_id.clone(), draft);
    FileStateStore::new(dir.path())
        .save_drafts(&drafts)
        .expect("save reusable home draft");
}

fn return_home_check(cx: &mut TestAppContext, name: &str, catalog_first: bool, with_project: bool) {
    let mut h = Round3Harness::open_with_state(cx, name, two_queued(TEXT_1, TEXT_2), |dir| {
        if with_project {
            seed_reusable_home_draft(dir);
        }
    });
    h.set_text(PRIOR_TEXT);
    h.wait_saved_text(Some(PRIOR_TEXT));
    h.click_q(queue_texts::QUEUE_REMOVE_PREFIX, Q2);
    assert!(h.is_removing(Q2));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("edited secret");
    let rev = h.next_revision();
    if catalog_first {
        h.apply_cat(catalog_without_thread(with_project));
        h.apply_raw_thread(Some(absent_thread(rev)));
    } else {
        h.apply_raw_thread(Some(absent_thread(rev)));
        h.apply_cat(catalog_without_thread(with_project));
    }
    assert!(!h.is_editing());
    assert!(!h.is_removing(Q2));
    if !with_project {
        assert_eq!(h.route(), Route::Home);
        assert_eq!(h.text().as_deref(), Some(""));
    } else {
        assert_eq!(
            h.route(),
            Route::Draft {
                draft_id: "d-home".to_string(),
            }
        );
        assert_eq!(h.text().as_deref(), Some(HOME_DRAFT_SPACES));
    }
    h.apply_cat(catalog(ACTIVE_RUN, "running"));
    h.open_thread_route(THREAD_ID);
    h.apply_proj(two_queued(TEXT_1, TEXT_2));
    assert!(!h.is_editing());
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
    h.wait_saved_text(Some(PRIOR_TEXT));
}

#[gpui::test]
fn t1_tail_kept_place_header_after_switch_gone_and_same_thread_load(cx: &mut TestAppContext) {
    let items = long_items();
    let full = proj_with(many_queued_runs(25), Vec::new(), items.clone());
    let mut h = Round3Harness::open(cx, "t1-header", full.clone());
    h.scroll_row_to_top(queue_texts::QUEUE_HEADER_ID);

    h.open_thread_route(OTHER_THREAD_ID);
    h.open_thread_route(THREAD_ID);
    h.apply_proj(full.clone());
    assert!(h.bounds("timeline-row-m1").is_none());
    assert!(h.bounds(queue_texts::QUEUE_HEADER_ID).is_some());

    h.open_thread_route(OTHER_THREAD_ID);
    h.open_thread_route(THREAD_ID);
    h.apply_proj(proj_with(vec![active_run()], Vec::new(), items.clone()));
    assert!(h.bounds("timeline-row-m1").is_none());
    assert!(h.bounds("timeline-row-m20").is_some());

    h.apply_proj(full);
    h.scroll_row_to_top(queue_texts::QUEUE_HEADER_ID);
    h.apply_proj(proj_with(vec![active_run()], Vec::new(), items));
    assert!(h.bounds("timeline-row-m1").is_none());
    assert!(h.bounds("timeline-row-m20").is_some());
}

#[gpui::test]
fn t1_tail_kept_place_queue_row_after_switch_gone_and_same_thread_load(cx: &mut TestAppContext) {
    let items = long_items();
    let full = proj_with(many_queued_runs(25), Vec::new(), items.clone());
    let mut h = Round3Harness::open(cx, "t1-queue-row", full.clone());
    let q10 = qid(queue_texts::QUEUE_ROW_PREFIX, "q10");
    h.scroll_row_to_top(&q10);

    h.open_thread_route(OTHER_THREAD_ID);
    h.open_thread_route(THREAD_ID);
    h.apply_proj(full.clone());
    assert!(h.bounds("timeline-row-m1").is_none());
    assert!(h.bounds(&q10).is_some());

    let fewer = proj_with(many_queued_runs(8), Vec::new(), items.clone());
    h.open_thread_route(OTHER_THREAD_ID);
    h.open_thread_route(THREAD_ID);
    h.apply_proj(fewer.clone());
    assert!(h.bounds("timeline-row-m1").is_none());
    assert!(h.bounds(queue_texts::QUEUE_HEADER_ID).is_some());

    h.apply_proj(full);
    h.scroll_row_to_top(&q10);
    h.apply_proj(fewer);
    assert!(h.bounds("timeline-row-m1").is_none());
    assert!(h.bounds(queue_texts::QUEUE_HEADER_ID).is_some());
}

#[gpui::test]
fn t1_tail_kept_place_stop_line_after_switch_gone_and_same_thread_load(cx: &mut TestAppContext) {
    let items = long_items();
    let full = proj_with(many_queued_runs(25), Vec::new(), items.clone());
    let mut h = Round3Harness::open(cx, "t1-stop-line", full.clone());
    click_selector(&mut h.visual, "composer-stop");
    draw_settled(&mut h.visual);
    h.scroll_row_to_top(stop_texts::STOP_LINE_ID);

    h.open_thread_route(OTHER_THREAD_ID);
    h.open_thread_route(THREAD_ID);
    h.apply_proj(full.clone());
    assert!(h.bounds("timeline-row-m1").is_none());
    assert!(h.bounds(stop_texts::STOP_LINE_ID).is_some());

    let mut stopped_runs = many_queued_runs(25);
    stopped_runs[0] = run_json(ACTIVE_RUN, 1, "u1", "stopped", true, false, None);
    let stopped_proj = proj_with(stopped_runs, Vec::new(), items.clone());
    h.open_thread_route(OTHER_THREAD_ID);
    h.apply_cat(catalog(ACTIVE_RUN, "stopped"));
    h.open_thread_route(THREAD_ID);
    h.apply_proj(stopped_proj.clone());
    assert!(h.bounds("timeline-row-m1").is_none());
    assert!(h.bounds(stop_texts::STOP_LINE_ID).is_none());
    assert!(h.bounds(queue_texts::QUEUE_HEADER_ID).is_some());

    h.apply_cat(catalog(ACTIVE_RUN, "running"));
    h.apply_proj(full);
    click_selector(&mut h.visual, "composer-stop");
    draw_settled(&mut h.visual);
    h.scroll_row_to_top(stop_texts::STOP_LINE_ID);
    h.apply_cat(catalog(ACTIVE_RUN, "stopped"));
    h.apply_proj(stopped_proj);
    assert!(h.bounds("timeline-row-m1").is_none());
    assert!(h.bounds(stop_texts::STOP_LINE_ID).is_none());
    assert!(h.bounds(queue_texts::QUEUE_HEADER_ID).is_some());
}

#[gpui::test]
fn t2_return_home_catalog_then_thread_no_project(cx: &mut TestAppContext) {
    return_home_check(cx, "t2-cat-thread-noproj", true, false);
}

#[gpui::test]
fn t2_return_home_thread_then_catalog_no_project(cx: &mut TestAppContext) {
    return_home_check(cx, "t2-thread-cat-noproj", false, false);
}

#[gpui::test]
fn t2_return_home_catalog_then_thread_with_project(cx: &mut TestAppContext) {
    return_home_check(cx, "t2-cat-thread-proj", true, true);
}

#[gpui::test]
fn t2_return_home_thread_then_catalog_with_project(cx: &mut TestAppContext) {
    return_home_check(cx, "t2-thread-cat-proj", false, true);
}

#[gpui::test]
fn t2_manual_route_switch_thread_home_and_settings_during_edit(cx: &mut TestAppContext) {
    let mut h = Round3Harness::open(cx, "t2-manual-nav", two_queued(TEXT_1, TEXT_2));
    h.set_text(PRIOR_TEXT);
    h.wait_saved_text(Some(PRIOR_TEXT));

    // Switch to another thread and back.
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("edited before switch");
    h.open_thread_route(OTHER_THREAD_ID);
    assert!(!h.is_editing());
    assert_eq!(h.text().as_deref(), Some(""));
    h.open_thread_route(THREAD_ID);
    h.apply_proj(two_queued(TEXT_1, TEXT_2));
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));

    // Go to Home (with no projects) and back.
    h.apply_cat(CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: vec![ThreadRow::plain(THREAD_ID, PROJECT_ID, "Release plan")].into(),
    });
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("edited before home");
    with_main_view(&mut h.visual, h.window, |view, window, cx| {
        view.replace_route(Route::Home, window, cx);
    });
    draw_settled(&mut h.visual);
    assert!(!h.is_editing());
    assert_eq!(h.text().as_deref(), Some(""));
    h.open_thread_route(THREAD_ID);
    h.apply_proj(two_queued(TEXT_1, TEXT_2));
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));

    // Open Settings during edit and close Settings: edit remains open and cancel restores prior.
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("edited before settings");
    with_main_view(&mut h.visual, h.window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::BasicPreferences), window, cx);
    });
    draw_settled(&mut h.visual);
    with_main_view(&mut h.visual, h.window, |view, window, cx| {
        view.settings_screen()
            .update(cx, |screen, cx| screen.close(window, cx));
    });
    draw_settled(&mut h.visual);
    assert!(h.is_editing());
    assert_eq!(h.text().as_deref(), Some("edited before settings"));
    h.click_q(queue_texts::QUEUE_CANCEL_PREFIX, Q1);
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
}

#[gpui::test]
fn t3_cancel_during_update_changes_nothing_in_window(cx: &mut TestAppContext) {
    let mut h = Round3Harness::open(cx, "r3-cancel-updating", two_queued(TEXT_1, TEXT_2));
    h.set_text(PRIOR_TEXT);
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("updating text");
    h.submit_enter();
    assert!(h.is_updating());
    with_main_view(&mut h.visual, h.window, |view, window, cx| {
        view.cancel_editing_queued_message(window, cx);
    });
    draw_settled(&mut h.visual);
    assert!(h.is_editing() && h.is_updating());
    assert_eq!(h.text().as_deref(), Some("updating text"));
    let edit = h.queue.edits()[0].clone();
    h.reply_edit(edit.0, edit.1, Ok(EditQueuedMessageReply { cursor: 1 }));
    assert!(!h.is_editing());
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
}

#[gpui::test]
fn t4_stale_failure_ignored_and_late_accepted_closes_retry(cx: &mut TestAppContext) {
    let mut h = Round3Harness::open(cx, "t4-attempt-id", two_queued(TEXT_1, TEXT_2));
    h.set_text(PRIOR_TEXT);
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("retry same text");
    h.submit_enter();
    let first = h.queue.edits()[0].clone();
    h.apply_event(reconnecting_snapshot());
    h.apply_event(connected_snapshot());
    h.submit_enter();
    let second = h.queue.edits()[1].clone();
    assert_eq!(first.0, second.0);
    assert_ne!(first.1, second.1);

    h.reply_edit(
        first.0.clone(),
        first.1,
        Err(server_error(ErrorTag::InvalidRequest, "stale error")),
    );
    assert!(h.is_updating());
    assert!(h.bounds(queue_texts::EDIT_NOTICE_ID).is_none());

    h.reply_edit(
        first.0.clone(),
        first.1,
        Err(ClientError::transport(
            FailureReason::ConnectionBreak,
            "stale lost",
        )),
    );
    assert!(h.is_updating());
    assert!(h.bounds(queue_texts::EDIT_NOTICE_ID).is_none());

    h.reply_edit(first.0, first.1, Ok(EditQueuedMessageReply { cursor: 1 }));
    assert!(!h.is_editing());
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
}

#[gpui::test]
fn t5_keyboard_remove_focus_respects_user_move_and_open_edit(cx: &mut TestAppContext) {
    let three = proj(vec![
        active_run(),
        queued_run(Q1, 2, M1, TEXT_1, false),
        queued_run(Q2, 3, M2, TEXT_2, false),
        queued_run(Q3, 4, M3, TEXT_3, false),
    ]);
    let without_q2 = proj(vec![
        active_run(),
        queued_run(Q1, 2, M1, TEXT_1, false),
        queued_run(Q3, 4, M3, TEXT_3, false),
    ]);
    let mut h = Round3Harness::open(cx, "t5-user-move-edit", three.clone());

    // User moves focus to Q1 Edit after pressing Remove on Q2 by key.
    h.focus_nth_label(queue_texts::REMOVE_ARIA_LABEL, 1);
    h.press("enter");
    h.focus_nth_label(queue_texts::EDIT_ARIA_LABEL, 0);
    assert_eq!(
        focused_label(&h.tree()).as_deref(),
        Some(queue_texts::EDIT_ARIA_LABEL)
    );
    h.apply_proj(without_q2.clone());
    assert_eq!(
        focused_label(&h.tree()).as_deref(),
        Some(queue_texts::EDIT_ARIA_LABEL)
    );
    h.press("enter");
    assert_eq!(h.text().as_deref(), Some(TEXT_1));
    h.click_q(queue_texts::QUEUE_CANCEL_PREFIX, Q1);

    // Edit opens while remove is in flight -> focus stays in composer for the open edit.
    h.apply_proj(three);
    h.focus_nth_label(queue_texts::REMOVE_ARIA_LABEL, 1);
    h.press("enter");
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    assert!(h.focused());
    h.apply_proj(without_q2);
    assert!(h.focused());
}

#[gpui::test]
fn t5_keyboard_remove_focus_checks_rows_after_draw(cx: &mut TestAppContext) {
    let three = proj(vec![
        active_run(),
        queued_run(Q1, 2, M1, TEXT_1, false),
        queued_run(Q2, 3, M2, TEXT_2, false),
        queued_run(Q3, 4, M3, TEXT_3, false),
    ]);
    let mut h = Round3Harness::open(cx, "t5-post-draw", three);
    h.click_q(queue_texts::QUEUE_REMOVE_PREFIX, Q3);
    let q3_cmd = h.queue.removes().last().expect("q3 remove").0.clone();
    h.focus_nth_label(queue_texts::REMOVE_ARIA_LABEL, 1);
    h.press("enter");
    let without_q2 = proj(vec![
        active_run(),
        queued_run(Q1, 2, M1, TEXT_1, false),
        queued_run(Q3, 4, M3, TEXT_3, false),
    ]);
    let rev = h.next_revision();
    let mut next_data = thread_data(THREAD_ID, without_q2);
    next_data.revision = rev;
    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::RemoveQueuedMessage {
                command_id: q3_cmd,
                result: Err(server_error(ErrorTag::Conflict, "retry")),
            },
            Duration::ZERO,
            cx,
        );
        view.apply_thread_data(Some(next_data), cx);
    });
    draw_settled(&mut h.visual);
    assert_eq!(
        focused_label(&h.tree()).as_deref(),
        Some(queue_texts::EDIT_ARIA_LABEL)
    );
    h.press("enter");
    assert_eq!(h.text().as_deref(), Some(TEXT_3));
}

#[gpui::test]
fn t6a_in_flight_leaves_queue_accepted_and_refused(cx: &mut TestAppContext) {
    let mut h = Round3Harness::open(cx, "t6a-accept-refuse", two_queued(TEXT_1, TEXT_2));

    // Accepted after leaving queue -> restores prior with no B50 notice.
    h.set_text(PRIOR_TEXT);
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("accepted change");
    h.submit_enter();
    let e1 = h.queue.edits()[0].clone();
    h.apply_proj(proj(vec![
        active_run(),
        queued_run(Q2, 3, M2, TEXT_2, false),
    ]));
    assert!(h.is_updating());
    h.reply_edit(e1.0, e1.1, Ok(EditQueuedMessageReply { cursor: 1 }));
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
    assert!(!h.tree().contains(queue_texts::B50_DROPPED_NOTICE_TEXT));
    assert!(!h.tree().contains(queue_texts::B50_MOVED_NOTICE_TEXT));

    // Refused after leaving queue with empty prior -> moves text to composer and saves it.
    h.set_text("");
    h.wait_saved_text(None);
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q2);
    h.set_text("refused moved text");
    h.submit_enter();
    let e2 = h.queue.edits()[1].clone();
    h.apply_proj(proj(vec![active_run()]));
    assert!(h.is_updating());
    h.reply_edit(
        e2.0,
        e2.1,
        Err(server_error(ErrorTag::InvalidRequest, "gone")),
    );
    assert!(h.bounds(queue_texts::EDIT_NOTICE_ID).is_none());
    assert_eq!(h.text().as_deref(), Some("refused moved text"));
    h.wait_saved_text(Some("refused moved text"));
    assert!(h.tree().contains(queue_texts::B50_MOVED_NOTICE_TEXT));
}

#[gpui::test]
fn t6a_in_flight_leaves_queue_lost_and_typed_more(cx: &mut TestAppContext) {
    let mut h = Round3Harness::open(cx, "t6a-lost-typed", two_queued(TEXT_1, TEXT_2));

    // Lost answer after leaving queue with filled prior -> restores prior and drops change.
    h.set_text(PRIOR_TEXT);
    h.wait_saved_text(Some(PRIOR_TEXT));
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q1);
    h.set_text("lost dropped text");
    h.submit_enter();
    let e1 = h.queue.edits()[0].clone();
    h.apply_proj(proj(vec![
        active_run(),
        queued_run(Q2, 3, M2, TEXT_2, false),
    ]));
    h.reply_edit(
        e1.0,
        e1.1,
        Err(ClientError::transport(
            FailureReason::ConnectionBreak,
            "lost",
        )),
    );
    assert!(!h.is_editing());
    assert_eq!(h.text().as_deref(), Some(PRIOR_TEXT));
    assert!(h.tree().contains(queue_texts::B50_DROPPED_NOTICE_TEXT));

    // Accepted after leaving queue with newer typed text -> B50 moves newer text to composer.
    h.set_text("");
    h.wait_saved_text(None);
    h.click_q(queue_texts::QUEUE_EDIT_PREFIX, Q2);
    h.set_text("part one");
    h.submit_enter();
    let e2 = h.queue.edits()[1].clone();
    h.type_text(" part two");
    h.apply_proj(proj(vec![active_run()]));
    assert!(h.is_updating());
    h.reply_edit(e2.0, e2.1, Ok(EditQueuedMessageReply { cursor: 2 }));
    assert!(!h.is_editing());
    assert_eq!(h.text().as_deref(), Some("part one part two"));
    h.wait_saved_text(Some("part one part two"));
    assert!(h.tree().contains(queue_texts::B50_MOVED_NOTICE_TEXT));
}
