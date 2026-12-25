//! Round 3 GPUI window tests for J4, J5, J6, J9 (L3) and J10 (L4).

mod support;

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gpui::{MouseButton, TestAppContext, point, px, size};
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ThreadData};
use raktar_app::composer_host::CreateThreadCall;
use raktar_app::control_look::{record_keyboard_focus_step, window_focus_origin};
use raktar_app::control_look_rule::FocusOrigin;
use raktar_app::local_state::{Draft, ThreadTextKey};
use raktar_app::queue_texts::QUEUE_REMOVE_PREFIX;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::sidebar_discard_host::thread_discard_id;
use raktar_app::storage::LocalStateStore;
use raktar_app::stream_controller::StreamController;
use raktar_app::thread_actions_texts::{
    DELETE_FAILED_NOTICE_PREFIX, DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX,
};
use raktar_app::thread_list_view::thread_row_id;
use raktar_app::thread_rename_model::RenameTarget;
use raktar_app::work_panel_view::work_panel_tab_id;
use raktar_client::{
    CatalogPhase, CatalogStreamEvent, ClientError, CreateThreadInput, CreateThreadReply,
    FailureReason, ThreadPhase,
};
use raktar_wire::{
    CATALOG_CHANGE_THREAD_REMOVED, CatalogChange, CatalogLocation, CatalogSnapshot, CatalogUpdate,
    ErrorPayload, ErrorTag,
};
use serde_json::{Value, json};
use support::composer::{composer_text, set_composer_text};
use support::queue::{
    M1, M2, Q1, Q2, RecordingQueueCall, TEXT_1, TEXT_2, TIMESTAMP, live_environment, qid,
    server_error,
};
use support::thread_actions_fix::*;

#[gpui::test]
fn j4_scrolled_out_rename_refocuses_on_return_closes_on_escape_and_commits_on_implicit_route(
    cx: &mut TestAppContext,
) {
    let rows: Vec<_> = (0..LONG_COUNT)
        .map(|i| {
            row(
                &format!("t-{i:02}"),
                P1,
                &format!("Thread {i:02}"),
                Some(T_BASE),
            )
        })
        .collect();
    let mut fix = open_fix(cx, "r3-j4", rows.clone());
    fix.start_ren("t-00", RenameTarget::SidebarRow);
    fix.vis.simulate_input("Back Draft");
    fix.scroll(SCROLL_DN);
    assert!(fix.bounds(&thread_row_id("t-00")).is_none() && fix.flags().1);
    fix.scroll(SCROLL_UP);
    assert!(fix.with(|v, w, cx| {
        v.thread_rename_field()
            .is_some_and(|f| f.read(cx).focus_handle().is_focused(w))
    }));
    fix.with(|v, w, cx| {
        let h = v.new_thread_button_focus().clone();
        w.focus(&h, cx);
    });
    fix.draw();
    assert!(!fix.flags().1 && fix.renames().len() == 1);
    assert_eq!(fix.renames()[0].1.title, "Back Draft");

    fix.start_ren("t-01", RenameTarget::SidebarRow);
    fix.vis.simulate_input("Escape Out");
    fix.scroll(SCROLL_DN);
    assert!(fix.bounds(&thread_row_id("t-01")).is_none() && fix.flags().1);
    fix.press("escape");
    assert!(!fix.flags().1 && fix.renames().len() == 1);

    fix.scroll(SCROLL_UP);
    fix.open_thread(ENV_ONE, "t-02", "Thread 02", None);
    fix.start_ren("t-01", RenameTarget::SidebarRow);
    fix.vis.simulate_input("Implicit Route");
    fix.scroll(SCROLL_DN);
    fix.req_del("t-02", false);
    let without_02: Vec<_> = rows.into_iter().filter(|r| r.thread_id != "t-02").collect();
    fix.cat(without_02);
    assert!(!fix.flags().1 && fix.renames().len() == 2);
    assert_eq!(fix.renames()[1].1.title, "Implicit Route");
}

#[gpui::test]
fn j5_post_delete_focus_narrow_overlay_and_other_row_menu(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r3-j5ab", base_rows());
    fix.vis
        .simulate_resize(size(px(NARROW_W), px(WIN_H as f32)));
    fix.draw();
    fix.open_thread(ENV_ONE, T1, TITLE1, None);
    fix.with(|v, w, cx| v.toggle_sidebar(w, cx));
    fix.draw();
    fix.req_del(T1, false);
    let c1 = fix.deletes()[0].0.clone();
    fix.cat(base_rows()[1..].to_vec());
    fix.del_reply(c1, 1);
    assert!(!fix.with(|v, _, _| v.sidebar_frame().overlay_open()));
    assert_eq!(fix.with(|v, _, _| v.route().clone()), route(ENV_ONE, TH_C));
    assert!(fix.with(|v, w, cx| {
        v.composer_view()
            .is_some_and(|c| c.read_with(cx, |c, cx| c.focus_handle(cx).is_focused(w)))
    }));

    fix.vis
        .simulate_resize(size(px(WIN_W as f32), px(WIN_H as f32)));
    fix.cat(base_rows());
    fix.req_del(T1, false);
    fix.click_row(T2, MouseButton::Right);
    assert!(fix.flags().0);
    fix.cat(base_rows()[1..].to_vec());
    assert!(fix.flags().0 && !fix.row_focused(T2) && !fix.row_focused(TH_C));
    assert_eq!(
        fix.focused_element_id().as_deref(),
        Some("shared-list-panel")
    );
}

#[gpui::test]
fn j5_post_delete_focus_mouse_plus_key_and_concurrent_deletes(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r3-j5cd", base_rows());
    fix.with(|v, _, _| v.set_confirm_before_delete(true));
    fix.click_row(T1, MouseButton::Right);
    fix.click_id(MENU_DEL, MouseButton::Left);
    fix.click_id(DIALOG_OK, MouseButton::Left);
    fix.press("a");
    let c0 = fix.deletes()[0].0.clone();
    fix.del_reply(c0, 1);
    fix.cat(base_rows()[1..].to_vec());
    assert_ne!(
        fix.vis.update(|w, cx| window_focus_origin(w, cx)),
        FocusOrigin::Keyboard
    );
    assert!(fix.row_focused(T2) || fix.row_focused(TH_C));

    fix.cat(base_rows());
    fix.with(|v, w, cx| {
        let h = v.thread_row_focus_handle(T1).expect("row handle");
        w.focus(&h, cx);
    });
    fix.req_del(T1, false);
    fix.req_del(T2, false);
    let c2 = fix.deletes()[2].0.clone();
    fix.del_res(c2, Err(ClientError::runtime("refused")));
    fix.cat(base_rows()[1..].to_vec());
    assert!(fix.row_focused(T2) || fix.row_focused(TH_C));
}

#[gpui::test]
fn j6_sidebar_overlay_open_title_press_closes_overlay_and_blocks_rename(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r3-j6", base_rows());
    fix.vis
        .simulate_resize(size(px(NARROW_W), px(WIN_H as f32)));
    fix.draw();
    fix.open_thread(ENV_ONE, T1, TITLE1, None);

    fix.with(|v, w, cx| v.toggle_sidebar(w, cx));
    fix.draw();
    assert!(fix.with(|v, _, _| v.sidebar_frame().overlay_open()));
    let title_pos = fix.bounds(BAR_TITLE).expect("bar title").center();
    fix.click_pos(title_pos, MouseButton::Left);
    assert!(!fix.with(|v, _, _| v.sidebar_frame().overlay_open()) && !fix.flags().1);

    fix.with(|v, w, cx| v.toggle_sidebar(w, cx));
    fix.draw();
    send_click(&mut fix.vis, title_pos, MouseButton::Left, 1);
    fix.draw();
    assert!(!fix.with(|v, _, _| v.sidebar_frame().overlay_open()));
    send_click(&mut fix.vis, title_pos, MouseButton::Left, 2);
    fix.draw();
    assert!(!fix.flags().1);

    fix.with(|v, w, cx| v.toggle_sidebar(w, cx));
    fix.draw();
    send_click(&mut fix.vis, title_pos, MouseButton::Left, 1);
    send_click(&mut fix.vis, title_pos, MouseButton::Left, 2);
    fix.draw();
    assert!(!fix.with(|v, _, _| v.sidebar_frame().overlay_open()) && !fix.flags().1);
}

#[gpui::test]
fn j9_l3_delete_in_other_environment_preserves_discard_undo(cx: &mut TestAppContext) {
    let seeded = seed_texts(ENV_ONE, &[T1]);
    let mut fix = open_fix_with(cx, "r3-j9-l3", base_rows(), move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    fix.with(|v, w, cx| {
        let h = v.thread_row_focus_handle(T1).expect("row handle");
        w.focus(&h, cx);
    });
    fix.draw();
    fix.click_id(&thread_discard_id(T1), MouseButton::Left);
    assert_eq!(fix.with(|v, _, _| v.discard_undo_count()), 1);

    let other_env = ThreadTextKey::new("env-2", T1);
    fix.with(|v, _, cx| v.prune_discard_undo_for_deleted_thread(&other_env, cx));
    assert_eq!(fix.with(|v, _, _| v.discard_undo_count()), 1);

    let same_env = ThreadTextKey::new(ENV_ONE, T1);
    fix.with(|v, _, cx| v.prune_discard_undo_for_deleted_thread(&same_env, cx));
    assert_eq!(fix.with(|v, _, _| v.discard_undo_count()), 0);
}

#[gpui::test]
fn j10_every_window_with_controls_installs_focus_watcher_and_prunes_unmounted_buttons(
    cx: &mut TestAppContext,
) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut windows_found = 0usize;
    for entry in fs::read_dir(&src_dir).expect("read src dir") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let body = fs::read_to_string(&path).expect("read source");
        if body.contains(".open_window(") {
            windows_found += 1;
            assert!(
                body.contains("with_window_focus_watcher("),
                "{} opens a window without with_window_focus_watcher",
                path.display()
            );
        }
    }
    assert!(windows_found >= 2, "expected main and error windows");

    let mut fix = open_fix(cx, "r3-j10", base_rows());
    fix.open_thread(ENV_ONE, T1, TITLE1, None);
    fix.with(|v, w, cx| v.open_work_panel_preview("src/lib.rs", None, w, cx));
    fix.draw();
    let tb = fix.bounds(&work_panel_tab_id(0)).expect("tab bounds");
    fix.click_pos(
        point(tb.origin.x + px(12.0), tb.center().y),
        MouseButton::Left,
    );
    let tab_focus = fix.vis.update(|w, cx| w.focused(cx)).expect("tab focus");
    fix.with(|v, w, cx| v.close_work_panel_tab(0, w, cx));
    fix.draw();
    fix.dbl_title();
    fix.vis.simulate_input("Unmounted Commit");
    fix.vis.update(|w, cx| w.focus(&tab_focus, cx));
    fix.draw();
    assert!(!fix.flags().1 && fix.renames().len() == 1);
    assert_eq!(fix.renames()[0].1.title, "Unmounted Commit");
}

fn t1_queue_projection() -> Value {
    let run = |id: &str, ord: u64, msg: &str, status: &str, text: Option<&str>| {
        let mut r = json!({
            "run_id": id, "thread_id": T1, "ordinal": ord, "user_message_id": msg,
            "status": status, "provider": "local", "model": "m1",
            "requested_at": TIMESTAMP, "started_at": null, "completed_at": null, "on_hold": false
        });
        if let Some(t) = text {
            r["queued_message"] =
                json!({"message_id": msg, "maker": "user", "text": t, "created_at": TIMESTAMP});
        }
        r
    };
    json!({
        "thread": {"thread_id": T1, "title": TITLE1, "provider": "local", "model": "m1", "status": "running"},
        "runs": [
            run("r1", 1, "u1", "running", None),
            run(Q1, 2, M1, "queued", Some(TEXT_1)),
            run(Q2, 3, M2, "queued", Some(TEXT_2)),
        ],
        "pending_requests": [],
        "items": []
    })
}

fn start_t1_queue_edit_notice_and_remove(fix: &mut Fix) {
    let queue_call = Arc::new(RecordingQueueCall::default());
    fix.with(|v, _, _| v.set_queue_call(queue_call.clone()));
    fix.open_thread(ENV_ONE, T1, TITLE1, Some(t1_queue_projection()));
    fix.click_id(&qid(QUEUE_REMOVE_PREFIX, Q2), MouseButton::Left);
    assert!(fix.with(|v, _, _| v.is_queue_removing(Q2)));
    fix.with(|v, w, cx| v.start_editing_queued_message(Q1, w, cx));
    fix.draw();
    set_composer_text(&mut fix.vis, fix.win, "Edited in t1");
    fix.with(|v, _, cx| v.submit_queue_edit_for_picture(cx));
    let (edit_cmd, attempt_id, _) = queue_call.edits()[0].clone();
    let refused = ShellEvent::EditQueuedMessage {
        command_id: edit_cmd,
        attempt_id,
        result: Err(server_error(ErrorTag::InvalidRequest, "edit refused")),
    };
    fix.with(|v, _, cx| v.apply_shell_event(refused, ZERO, cx));
    fix.draw();
    assert!(fix.with(|v, _, _| v.is_editing_queued_message() && v.queue_edit_notice().is_some()));
}

#[gpui::test]
fn b50_delete_thread_ends_own_queue_edit_removes_and_notice_while_other_thread_delete_keeps_it(
    cx: &mut TestAppContext,
) {
    let seeded = seed_texts(ENV_ONE, &[T1, T2, TH_C]);
    let mut fix = open_fix_with(cx, "r3-b50-queue", base_rows(), move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    start_t1_queue_edit_notice_and_remove(&mut fix);

    fix.req_del(T2, false);
    let c2 = fix.deletes()[0].0.clone();
    fix.del_reply(c2, 10);
    fix.cat(vec![base_rows()[0].clone(), base_rows()[2].clone()]);
    fix.wait_writes();
    assert_eq!(fix.saved(ENV_ONE, T2), None);
    assert!(fix.with(|v, _, _| {
        v.is_editing_queued_message() && v.queue_edit_notice().is_some() && v.is_queue_removing(Q2)
    }));
    assert_eq!(
        composer_text(&mut fix.vis, fix.win).as_deref(),
        Some("Edited in t1")
    );
    assert_eq!(fix.saved(ENV_ONE, T1).as_deref(), Some("unsent-t1"));

    fix.with(|v, _, _| v.set_next_delete_navigation_error(Some("stay".into())));
    fix.req_del(T1, false);
    let c1 = fix.deletes()[1].0.clone();
    fix.del_reply(c1, 11);
    fix.wait_writes();
    assert!(fix.with(|v, _, _| {
        !v.is_editing_queued_message()
            && v.queue_edit_notice().is_none()
            && !v.is_queue_removing(Q2)
    }));
    assert_eq!(composer_text(&mut fix.vis, fix.win).as_deref(), Some(""));
    assert_eq!(fix.saved(ENV_ONE, T1), None);
    assert_eq!(fix.saved(ENV_ONE, TH_C).as_deref(), Some("unsent-th-c"));
}

#[derive(Default)]
struct RecordingCreate {
    calls: Mutex<Vec<(String, CreateThreadInput)>>,
}

impl CreateThreadCall for RecordingCreate {
    fn start_create_thread(&self, command_id: String, input: CreateThreadInput) {
        self.calls.lock().expect("create").push((command_id, input));
    }
}

fn deleted_td(id: &str) -> ThreadData {
    ThreadData {
        environment_id: Some(ENV_ONE.into()),
        thread_id: id.into(),
        revision: 9,
        phase: ThreadPhase::Deleted,
        has_projection: false,
        failure: None,
        absent: false,
        title: None,
        note: None,
        projection: None,
        item_overrides: None,
    }
}

fn absent_td(id: &str) -> ThreadData {
    ThreadData {
        environment_id: Some(ENV_ONE.into()),
        thread_id: id.into(),
        revision: 8,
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

#[gpui::test]
fn k2_implicit_route_remote_delete_and_home_to_draft_commit_rename(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r4-k2-a", base_rows());
    fix.open_thread(ENV_ONE, T1, TITLE1, None);
    // Remove T1 from live catalog first so Deleted detail leaves Route::Thread(T1) (Q3).
    fix.cat(vec![base_rows()[1].clone(), base_rows()[2].clone()]);
    assert_eq!(fix.with(|v, _, _| v.route().clone()), route(ENV_ONE, T1));
    fix.start_ren(T2, RenameTarget::SidebarRow);
    fix.vis.simulate_input("Remote Commit");
    fix.with(|v, _, cx| v.apply_thread_data(Some(deleted_td(T1)), cx));
    assert!(!fix.flags().1 && fix.renames().len() == 1);
    assert_eq!(fix.renames()[0].1.title, "Remote Commit");

    let no_proj = CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: base_rows().into(),
    };
    fix.with(|v, w, cx| {
        v.apply_catalog_data(no_proj, cx);
        v.open_route(Route::Home, w, cx);
    });
    fix.draw();
    assert_eq!(fix.with(|v, _, _| v.route().clone()), Route::Home);
    fix.start_ren(T1, RenameTarget::SidebarRow);
    fix.with(|v, w, cx| {
        v.thread_rename_field()
            .expect("rename field")
            .update(cx, |f, cx| {
                gpui::EntityInputHandler::replace_text_in_range(
                    f,
                    None,
                    "Home Draft Commit",
                    w,
                    cx,
                );
            });
    });
    // Check commit BEFORE draw gives focus to the draft composer (Q3).
    fix.with(|v, _, cx| v.apply_catalog_data(catalog(base_rows()), cx));
    assert!(matches!(
        fix.with(|v, _, _| v.route().clone()),
        Route::Draft { .. }
    ));
    assert!(!fix.flags().1 && fix.renames().len() == 2);
    assert_eq!(fix.renames()[1].1.title, "Home Draft Commit");
}

#[gpui::test]
fn k2_implicit_route_first_send_commits_rename(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r4-k2-b", base_rows());
    let create = Arc::new(RecordingCreate::default());
    let draft = Draft {
        draft_id: "d-k2".into(),
        environment_id: ENV_ONE.into(),
        project_id: P1.into(),
        created_at_ms: 1000,
        text: "hello draft".into(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    };
    fix.with(|v, w, cx| {
        v.apply_environment_data(live_environment(), cx);
        v.set_create_thread_call(create.clone());
        v.seed_picture_drafts(vec![draft], cx);
        v.open_route(
            Route::Draft {
                draft_id: "d-k2".into(),
            },
            w,
            cx,
        );
    });
    fix.draw();
    fix.press("enter");
    fix.wait_writes();
    fix.with(|v, _, cx| v.poll_at(ZERO, cx));
    let (cmd_id, input) = create.calls.lock().expect("create")[0].clone();
    let new_tid = input.thread_id.expect("thread id");
    fix.start_ren(T1, RenameTarget::SidebarRow);
    fix.vis.simulate_input("First Send Commit");
    let created = ShellEvent::CreateThread {
        command_id: cmd_id,
        result: Ok(CreateThreadReply {
            cursor: 5,
            thread_id: new_tid,
            projection: json!({"thread": {"thread_id": "new", "title": "hello"}, "runs": [], "pending_requests": [], "items": []}),
            repeat: false,
        }),
    };
    fix.with(|v, _, cx| v.apply_shell_event(created, ZERO, cx));
    fix.draw();
    assert!(!fix.flags().1 && fix.renames().len() == 1);
    assert_eq!(fix.renames()[0].1.title, "First Send Commit");
}

#[gpui::test]
fn k3_deleting_last_thread_after_absent_cleans_shell_queue_and_notices(cx: &mut TestAppContext) {
    let mut only = row(T1, P1, TITLE1, Some(T_BASE));
    only.presented_run = Some(PresentedRunRow {
        run_id: "r-fail".into(),
        status: "failed".into(),
        ..PresentedRunRow::default()
    });
    let mut fix = open_fix(cx, "r4-k3", vec![only]);
    start_t1_queue_edit_notice_and_remove(&mut fix);
    assert_eq!(
        fix.with(|v, _, cx| v.timeline_thread_id(cx)).as_deref(),
        Some(T1)
    );
    assert!(fix.with(|v, _, _| v.run_failure_notice().is_some()));

    fix.req_del(T1, false);
    fix.with(|v, _, cx| v.apply_thread_data(Some(absent_td(T1)), cx));
    fix.draw();
    let empty = CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: Vec::new().into(),
    };
    fix.with(|v, _, cx| v.apply_catalog_data(empty, cx));
    fix.draw();
    assert_eq!(fix.with(|v, _, cx| v.timeline_thread_id(cx)), None);
    assert!(fix.with(|v, _, _| {
        v.queued_messages().is_empty()
            && !v.is_editing_queued_message()
            && v.queue_edit_notice().is_none()
            && v.run_failure_notice().is_none()
    }));
}

fn has_notice_prefix(fix: &mut Fix, prefix: &str) -> bool {
    fix.with(|v, _, cx| v.notice_ids(cx))
        .iter()
        .any(|id| id.starts_with(prefix))
}

fn drop_err() -> ClientError {
    ClientError::transport(FailureReason::ConnectionBreak, "connection lost")
}

#[gpui::test]
fn q5_window_archive_keeps_text_during_delete_and_after_unknown(cx: &mut TestAppContext) {
    let seeded = seed_texts(ENV_ONE, &[T1, T2]);
    let mut fix = open_fix_with(cx, "r5-q5", base_rows(), move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    fix.open_thread(ENV_ONE, T1, TITLE1, None);
    fix.req_del(T1, false);
    let c1 = fix.deletes()[0].0.clone();
    fix.cat(base_rows()[1..].to_vec());
    fix.wait_writes();
    assert_eq!(fix.with(|v, _, _| v.route().clone()), route(ENV_ONE, TH_C));
    assert!(fix.saved(ENV_ONE, T1).is_some());
    fix.del_res(
        c1,
        Err(ClientError::server(ErrorPayload::new(
            ErrorTag::Conflict,
            "archived",
        ))),
    );
    assert!(!has_notice_prefix(&mut fix, DELETE_FAILED_NOTICE_PREFIX));
    assert!(fix.saved(ENV_ONE, T1).is_some());

    fix.open_thread(ENV_ONE, T2, TITLE2, None);
    fix.req_del(T2, false);
    let c2 = fix.deletes()[1].0.clone();
    fix.del_res(c2, Err(drop_err()));
    fix.cat(vec![base_rows()[2].clone()]);
    fix.wait_writes();
    assert_eq!(fix.with(|v, _, _| v.route().clone()), route(ENV_ONE, TH_C));
    assert!(fix.saved(ENV_ONE, T2).is_some());
}

fn send_same_tick_pair(fix: &mut Fix, cmd: String, id: &str, unknown_first: bool) {
    let unknown = ShellEvent::DeleteThread {
        command_id: cmd,
        result: Err(drop_err()),
    };
    let deleted = ShellEvent::ThreadsDeleted {
        environment_id: Some(ENV_ONE.into()),
        thread_ids: vec![id.to_string()],
    };
    fix.with(|v, _, cx| {
        if unknown_first {
            let _ = v.apply_shell_event(unknown, ZERO, cx);
            let _ = v.apply_shell_event(deleted, ZERO, cx);
        } else {
            let _ = v.apply_shell_event(deleted, ZERO, cx);
            let _ = v.apply_shell_event(unknown, ZERO, cx);
        }
    });
}

#[gpui::test]
fn q6_unknown_notice_dismissed_in_both_same_tick_orders_and_later(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r5-q6", base_rows());
    // Same tick order A: OutcomeUnknown first, then ThreadsDeleted before draw.
    fix.req_del(T1, false);
    let c1 = fix.deletes()[0].0.clone();
    send_same_tick_pair(&mut fix, c1, T1, true);
    fix.draw();
    assert!(!has_notice_prefix(
        &mut fix,
        DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX
    ));

    // Same tick order B: ThreadsDeleted first, then OutcomeUnknown before draw.
    fix.req_del(T2, false);
    let c2 = fix.deletes()[1].0.clone();
    send_same_tick_pair(&mut fix, c2, T2, false);
    fix.draw();
    assert!(!has_notice_prefix(
        &mut fix,
        DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX
    ));

    // Sequential ticks: warning appears, then dismisses when thread is known gone.
    fix.req_del(TH_C, false);
    let c3 = fix.deletes()[2].0.clone();
    fix.del_res(c3, Err(drop_err()));
    assert!(has_notice_prefix(
        &mut fix,
        DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX
    ));
    let ids = vec![TH_C.to_string()];
    fix.with(|v, _, cx| {
        let _ = v.apply_shell_event(
            ShellEvent::ThreadsDeleted {
                environment_id: Some(ENV_ONE.into()),
                thread_ids: ids,
            },
            ZERO,
            cx,
        );
    });
    fix.draw();
    assert!(!has_notice_prefix(
        &mut fix,
        DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX
    ));
}

#[gpui::test]
fn q8_q10_s1_s6_s7_focus_plan_dropped_on_unknown_close_and_dialog_replace(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r6-s1-s6-s7", base_rows());
    let focus_root = |f: &mut Fix| {
        f.with(|v, w, cx| {
            let h = v.root_focus().clone();
            w.focus(&h, cx);
            record_keyboard_focus_step(w, cx);
        });
        f.draw();
    };
    // S1 + S6 part 1: unknown answer drops focus plan so later removal keeps root focus.
    focus_root(&mut fix);
    fix.req_del(T1, false);
    let c1 = fix.deletes()[0].0.clone();
    fix.del_res(c1, Err(drop_err()));
    fix.cat(base_rows()[1..].to_vec());
    assert!(!fix.row_focused(T2));
    assert!(fix.with(|v, w, _| v.root_focus().is_focused(w)));

    // S6 part 2: focus on root before dialog opens so B73 lost-control rule does not hide Q8.
    fix.cat(base_rows());
    focus_root(&mut fix);
    fix.req_del(T2, true);
    assert!(fix.flags().2);
    fix.cat(vec![base_rows()[0].clone(), base_rows()[2].clone()]);
    assert!(!fix.flags().2 && !fix.row_focused(TH_C) && !fix.row_focused(T1));

    // S7: replacing an open confirm dialog with another thread drops the first thread plan.
    fix.cat(base_rows());
    focus_root(&mut fix);
    fix.req_del(T1, true);
    fix.req_del(T2, true);
    fix.press("escape");
    assert!(!fix.flags().2);
    fix.cat(base_rows()[1..].to_vec());
    assert!(!fix.row_focused(T2));
    assert!(fix.with(|v, w, _| v.root_focus().is_focused(w)));
}

#[gpui::test]
fn s2_deleted_phase_after_catalog_clears_text_and_unknown_notice_on_other_route(
    cx: &mut TestAppContext,
) {
    let seeded = seed_texts(ENV_ONE, &[T1]);
    let mut fix = open_fix_with(cx, "r6-s2", base_rows(), move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    fix.open_thread(ENV_ONE, T1, TITLE1, None);
    fix.req_del(T1, false);
    let c1 = fix.deletes()[0].0.clone();
    fix.del_res(c1, Err(drop_err()));
    assert!(has_notice_prefix(
        &mut fix,
        DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX
    ));
    assert!(fix.saved(ENV_ONE, T1).is_some());

    // Live catalog without T1 routes to TH_C while keeping saved text and unknown notice.
    fix.cat(base_rows()[1..].to_vec());
    fix.wait_writes();
    assert_eq!(fix.with(|v, _, _| v.route().clone()), route(ENV_ONE, TH_C));
    assert!(fix.saved(ENV_ONE, T1).is_some());
    assert!(has_notice_prefix(
        &mut fix,
        DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX
    ));

    // Phase Deleted arrives after route already moved to TH_C: text and notice both clear.
    fix.with(|v, _, cx| v.apply_thread_data(Some(deleted_td(T1)), cx));
    fix.draw();
    fix.wait_writes();
    assert_eq!(fix.with(|v, _, _| v.route().clone()), route(ENV_ONE, TH_C));
    assert_eq!(fix.saved(ENV_ONE, T1), None);
    assert!(!has_notice_prefix(
        &mut fix,
        DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX
    ));
}

#[gpui::test]
fn q10_apply_thread_data_path_for_last_thread(cx: &mut TestAppContext) {
    let seeded = seed_texts(ENV_ONE, &[T1]);
    let only = row(T1, P1, TITLE1, Some(T_BASE));
    let mut fix = open_fix_with(cx, "r5-q10-last", vec![only], move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    start_t1_queue_edit_notice_and_remove(&mut fix);
    fix.req_del(T1, false);
    fix.with(|v, _, cx| v.apply_thread_data(Some(absent_td(T1)), cx));
    fix.draw();
    assert_eq!(fix.with(|v, _, _| v.route().clone()), route(ENV_ONE, T1));
    assert!(fix.saved(ENV_ONE, T1).is_some());

    fix.with(|v, _, cx| v.apply_thread_data(Some(deleted_td(T1)), cx));
    fix.draw();
    fix.wait_writes();
    assert_eq!(fix.with(|v, _, cx| v.timeline_thread_id(cx)), None);
    assert_eq!(fix.saved(ENV_ONE, T1), None);
    assert!(fix.with(|v, _, _| {
        v.queued_messages().is_empty()
            && !v.is_editing_queued_message()
            && v.queue_edit_notice().is_none()
    }));
}

#[gpui::test]
fn q10_stream_threads_deleted_reaches_main_window(cx: &mut TestAppContext) {
    let seeded = seed_texts(ENV_ONE, &[T1, T2]);
    let mut fix = open_fix_with(cx, "r5-q10-stream", base_rows(), move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    let mut stream = StreamController::new();
    let now = Instant::now();
    let _ = stream.start(now);
    let _ = stream.catalog_event(
        CatalogStreamEvent::Snapshot(CatalogSnapshot {
            cursor: 1,
            projects: vec![json!({"id": P1, "title": "Project 1"})],
            threads: vec![
                json!({"id": T1, "project_id": P1, "title": TITLE1}),
                json!({"id": T2, "project_id": P1, "title": TITLE2}),
            ],
            retired_threads: Vec::new(),
        }),
        now,
    );
    let _ = stream.catalog_event(
        CatalogStreamEvent::Update(CatalogUpdate {
            cursor: 2,
            change: Some(CatalogChange {
                change_type: CATALOG_CHANGE_THREAD_REMOVED.to_string(),
                location: Some(CatalogLocation::Active),
                record: None,
                id: Some(T1.to_string()),
            }),
        }),
        now,
    );
    let deleted = stream.take_deleted_threads();
    assert_eq!(deleted, vec![T1.to_string()]);
    fix.with(|v, _, cx| {
        let _ = v.apply_shell_event(
            ShellEvent::ThreadsDeleted {
                environment_id: Some(ENV_ONE.into()),
                thread_ids: deleted,
            },
            ZERO,
            cx,
        );
    });
    fix.draw();
    fix.wait_writes();
    assert_eq!(fix.saved(ENV_ONE, T1), None);
    assert!(fix.saved(ENV_ONE, T2).is_some());
}
