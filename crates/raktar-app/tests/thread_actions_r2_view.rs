//! Round 2 GPUI window tests for thread menu, inline rename, delete and saved text rules.

mod support;

use gpui::{MouseButton, MouseMoveEvent, TestAppContext, point, px, size};
use raktar_app::control_look::window_focus_origin;
use raktar_app::control_look_rule::FocusOrigin;
use raktar_app::draft_rows_view::draft_row_id;
use raktar_app::local_state::Draft;
use raktar_app::sidebar_discard_host::{thread_discard_id, thread_draft_mark_id};
use raktar_app::storage::LocalStateStore;
use raktar_app::thread_actions_texts::{
    DELETE_FAILED_NOTICE_PREFIX, DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX,
};
use raktar_app::thread_list_view::thread_row_id;
use raktar_app::thread_rename_host::TOP_BAR_RENAME_FIELD_ID;
use raktar_app::thread_rename_model::RenameTarget;
use raktar_app::work_panel_view::{WORK_PANEL_TOGGLE_ID, work_panel_tab_id};
use raktar_client::{ClientError, FailureReason};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::{Map, Value, json};
use support::thread_actions_fix::*;

#[gpui::test]
fn d1_environment_identity_change_closes_menu_rename_and_dialog_and_blocks_cross_env_delete(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fix(cx, "r2-d1", base_rows());
    fix.click_row(T1, MouseButton::Right);
    assert!(fix.flags().0);
    fix.switch_env("env-2");
    assert!(!fix.flags().0);

    fix.start_ren(T1, RenameTarget::SidebarRow);
    fix.vis.simulate_input("Stale");
    fix.switch_env("env-3");
    assert!(!fix.flags().1 && fix.renames().is_empty());

    fix.req_del(T1, true);
    assert!(fix.flags().2);
    fix.switch_env("env-3");
    assert!(fix.flags().2);
    fix.switch_env("env-4");
    assert!(!fix.flags().2);

    fix.req_del(T1, false);
    let old_cmd = fix.deletes()[0].0.clone();
    fix.switch_env("env-5");
    fix.del_reply(old_cmd, 7);
    assert_eq!(fix.deletes().len(), 1);
    assert!(fix.with(|v, _, _| v.route_view().catalog().thread(T1).is_some()));
}

fn unknown_thread_err() -> ClientError {
    let mut details = Map::new();
    details.insert("reason".to_string(), json!("unknown-thread"));
    ClientError::server(ErrorPayload::new(ErrorTag::NotFound, "missing").with_details(details))
}

#[gpui::test]
fn d2_lost_connection_delete_resolves_on_reconnect_catalog_and_allows_retry(
    cx: &mut TestAppContext,
) {
    let seeded = seed_texts(ENV_ONE, &[T1, T2]);
    let mut fix = open_fix_with(cx, "r2-d2", base_rows(), move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    let has_prefix = |f: &mut Fix, prefix: &str| {
        f.with(|v, _, cx| v.notice_ids(cx))
            .iter()
            .any(|id| id.starts_with(prefix))
    };
    fix.open_thread(ENV_ONE, T1, TITLE1, None);
    fix.req_del(T1, false);
    let c1 = fix.deletes()[0].0.clone();
    fix.del_res(
        c1,
        Err(ClientError::transport(FailureReason::TimeLimit, "timeout")),
    );
    assert!(has_prefix(&mut fix, DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX));
    assert!(!has_prefix(&mut fix, DELETE_FAILED_NOTICE_PREFIX));
    fix.req_del(T1, false);
    assert_eq!(fix.deletes().len(), 2);
    let c1_retry = fix.deletes()[1].0.clone();
    fix.del_res(c1_retry, Err(unknown_thread_err()));
    fix.wait_writes();
    assert!(!has_prefix(&mut fix, DELETE_FAILED_NOTICE_PREFIX));
    assert_eq!(fix.saved(ENV_ONE, T1), None);
    assert_eq!(fix.with(|v, _, _| v.route().clone()), route(ENV_ONE, TH_C));

    fix.req_del(T2, false);
    let c2 = fix.deletes()[2].0.clone();
    fix.del_reply(c2, 9);
    fix.switch_env(ENV_ONE);
    assert!(!has_prefix(&mut fix, DELETE_FAILED_NOTICE_PREFIX));
}

#[gpui::test]
fn d3_delete_focus_preserves_moved_user_focus_and_mouse_delete_has_no_keyboard_mark(
    cx: &mut TestAppContext,
) {
    let seeded = seed_texts(ENV_ONE, &[T2, TH_C]);
    let mut fix = open_fix_with(cx, "r2-d3", base_rows(), move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    fix.open_thread(ENV_ONE, T2, TITLE2, None);
    fix.req_del(T1, false);
    fix.with(|v, w, cx| {
        let h = v
            .composer_view()
            .expect("comp")
            .read_with(cx, |c, cx| c.focus_handle(cx));
        w.focus(&h, cx);
    });
    fix.cat(base_rows()[1..].to_vec());
    assert!(fix.with(|v, w, cx| {
        v.composer_view()
            .is_some_and(|c| c.read_with(cx, |c, cx| c.focus_handle(cx).is_focused(w)))
    }));

    fix.with(|v, _, _| v.set_confirm_before_delete(true));
    fix.click_row(T2, MouseButton::Right);
    fix.click_id(MENU_DEL, MouseButton::Left);
    fix.click_id(DIALOG_OK, MouseButton::Left);
    let extra = row("t0", P1, "Zero", Some("2027-01-04T00:00:00Z"));
    fix.cat(vec![extra, base_rows()[2].clone()]);
    assert_ne!(
        fix.vis.update(|w, cx| window_focus_origin(w, cx)),
        FocusOrigin::Keyboard
    );
    assert!(fix.bounds(&thread_discard_id(TH_C)).is_none());
    assert!(fix.row_focused(TH_C));
}

#[gpui::test]
fn d5_top_bar_title_and_rename_field_sit_outside_free_drag_and_narrow_keeps_drag_width(
    cx: &mut TestAppContext,
) {
    let long_title = "Very long thread title ".repeat(12);
    let mut fix = open_fix(cx, "r2-d5", vec![row(T1, P1, &long_title, Some(T_BASE))]);
    fix.open_thread(ENV_ONE, T1, &long_title, None);
    fix.assert_drag_clear(BAR_TITLE);
    fix.dbl_title();
    fix.assert_drag_clear(TOP_BAR_RENAME_FIELD_ID);
    fix.press("escape");

    fix.vis
        .simulate_resize(size(px(NARROW_W), px(WIN_H as f32)));
    fix.draw();
    fix.assert_drag_clear(BAR_TITLE);
    fix.dbl_title();
    fix.assert_drag_clear(TOP_BAR_RENAME_FIELD_ID);
}

fn fold_and_tool_projection() -> Value {
    let mut items = vec![json!({
        "item_id": "u1", "thread_id": T1, "run_id": "r1", "ordinal": 1,
        "type": "message", "status": "completed",
        "body": {"role": "user", "maker": "user", "text": "Run", "created_at": T_BASE},
        "updated_at": T_BASE
    })];
    for idx in 1..=6u64 {
        items.push(json!({
            "item_id": format!("tool-{idx}"), "thread_id": T1, "run_id": "r1",
            "ordinal": idx + 1, "type": "command", "status": "running",
            "body": {"title": format!("Check {idx}"), "output": "ok", "created_at": T_BASE},
            "updated_at": T_BASE
        }));
    }
    json!({
        "thread": {"thread_id": T1, "title": TITLE1, "status": "running"},
        "runs": [{
            "run_id": "r1", "thread_id": T1, "ordinal": 1, "user_message_id": "u1",
            "status": "running", "provider": "local", "model": "m1",
            "requested_at": T_BASE, "started_at": T_BASE, "completed_at": null, "on_hold": false
        }],
        "pending_requests": [],
        "items": items
    })
}

#[gpui::test]
fn d6_top_bar_rename_blur_to_any_button_cancels_by_mouse_and_tab(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d6", base_rows());
    fix.open_thread(ENV_ONE, T1, TITLE1, Some(fold_and_tool_projection()));
    fix.with(|v, w, cx| v.open_work_panel_preview("src/lib.rs", None, w, cx));
    fix.draw();

    fix.dbl_title();
    fix.vis.simulate_input("Fold Cancel");
    fix.click_id("timeline-fold-row-fold:group:r1:tool-1", MouseButton::Left);
    assert!(!fix.flags().1 && fix.renames().is_empty());

    fix.dbl_title();
    fix.vis.simulate_input("Tool Cancel");
    fix.click_id("timeline-tool-disclosure-tool-1", MouseButton::Left);
    assert!(!fix.flags().1 && fix.renames().is_empty());

    fix.dbl_title();
    fix.vis.simulate_input("Tab Click Cancel");
    let tb = fix.bounds(&work_panel_tab_id(0)).expect("tab bounds");
    fix.click_pos(
        point(tb.origin.x + px(12.0), tb.center().y),
        MouseButton::Left,
    );
    assert!(!fix.flags().1 && fix.renames().is_empty());
    let tab_focus = fix.vis.update(|w, cx| w.focused(cx)).expect("tab focus");

    fix.dbl_title();
    fix.vis.simulate_input("Row Key Cancel");
    fix.vis.update(|w, cx| w.focus(&tab_focus, cx));
    fix.draw();
    assert!(!fix.flags().1 && fix.renames().is_empty());

    fix.dbl_title();
    fix.vis.simulate_input("Shift Tab Cancel");
    fix.press("shift-tab");
    assert!(!fix.flags().1 && fix.renames().is_empty());
    let focused_el = fix.focused_element_id();
    assert!(!matches!(
        focused_el.as_deref(),
        Some("window-minimize" | "window-maximize" | "window-close")
    ));
}

#[gpui::test]
fn d7_retiring_thread_closes_menu_row_rename_and_dialog_and_keeps_saved_text(
    cx: &mut TestAppContext,
) {
    let seeded = seed_texts(ENV_ONE, &[T1]);
    let mut fix = open_fix_with(cx, "r2-d7", base_rows(), move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    let mut retired = base_rows();
    retired[0].retired = true;

    fix.click_row(T1, MouseButton::Right);
    assert!(fix.flags().0);
    fix.cat(retired.clone());
    assert!(!fix.flags().0);

    fix.cat(base_rows());
    fix.start_ren(T1, RenameTarget::SidebarRow);
    assert!(fix.flags().1);
    fix.cat(retired.clone());
    assert!(!fix.flags().1);

    fix.cat(base_rows());
    fix.req_del(T1, true);
    assert!(fix.flags().2);
    fix.cat(retired);
    assert!(!fix.flags().2);
    fix.wait_writes();
    assert_eq!(fix.saved(ENV_ONE, T1).as_deref(), Some("unsent-t1"));
}

#[gpui::test]
fn d8_scrolled_out_rename_commits_on_focus_change_and_route_change(cx: &mut TestAppContext) {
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
    let mut fix = open_fix(cx, "r2-d8", rows);
    fix.start_ren("t-00", RenameTarget::SidebarRow);
    fix.vis.simulate_input("Scroll Focus");
    fix.scroll(SCROLL_DN);
    assert!(fix.bounds(&thread_row_id("t-00")).is_none());
    fix.with(|v, w, cx| {
        let h = v.new_thread_button_focus().clone();
        w.focus(&h, cx);
    });
    fix.draw();
    assert!(!fix.flags().1 && fix.renames().len() == 1);
    assert_eq!(fix.renames()[0].1.title, "Scroll Focus");

    fix.scroll(SCROLL_UP);
    fix.start_ren("t-01", RenameTarget::SidebarRow);
    fix.vis.simulate_input("Scroll Route");
    fix.scroll(SCROLL_DN);
    fix.open_thread(ENV_ONE, "t-02", "Thread 02", None);
    assert!(!fix.flags().1 && fix.renames().len() == 2);
    assert_eq!(fix.renames()[1].1.title, "Scroll Route");
}

#[gpui::test]
fn d9_second_rename_commits_first_open_rename(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d9", base_rows());
    fix.start_ren(T1, RenameTarget::SidebarRow);
    fix.vis.simulate_input("First Rename");
    fix.start_ren(T2, RenameTarget::SidebarRow);
    assert_eq!(fix.renames().len(), 1);
    assert_eq!(fix.renames()[0].1.thread_id, T1);
    assert_eq!(fix.renames()[0].1.title, "First Rename");
    let val = fix.with(|v, _, cx| v.thread_rename_field().expect("field").read(cx).value());
    assert!(fix.flags().1 && val == TITLE2);
}

#[gpui::test]
fn d11_double_click_delete_below_pointer_and_held_key_never_confirm_dialog(
    cx: &mut TestAppContext,
) {
    let rows: Vec<_> = (0..10)
        .map(|i| {
            row(
                &format!("t-{i:02}"),
                P1,
                &format!("Row {i:02}"),
                Some(T_BASE),
            )
        })
        .collect();
    let mut fix = open_fix(cx, "r2-d11", rows);
    fix.vis.simulate_resize(size(px(560.0), px(400.0)));
    fix.draw();
    fix.req_del("t-00", true);
    let ok_bounds = fix.bounds(DIALOG_OK).expect("ok bounds");
    fix.press("escape");
    fix.with(|v, w, cx| v.toggle_sidebar(w, cx));
    fix.draw();
    let shared = find_overlapping_menu_delete(&mut fix, 10, ok_bounds);
    send_click(&mut fix.vis, shared, MouseButton::Left, 1);
    fix.draw();
    assert!(fix.flags().2 && fix.bounds(DIALOG_OK).expect("ok").contains(&shared));
    send_click(&mut fix.vis, shared, MouseButton::Left, 2);
    fix.draw();
    assert!(fix.flags().2 && fix.deletes().is_empty());
    fix.press("tab");
    support::key_down(&mut fix.vis, "enter", true);
    support::key_up(&mut fix.vis, "enter");
    fix.draw();
    assert!(fix.flags().2 && fix.deletes().is_empty());
    fix.click_pos(shared, MouseButton::Left);
    assert_eq!(fix.deletes().len(), 1);
}

#[gpui::test]
fn d12_menu_closed_by_missing_row_focuses_nearest_visible_row(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d12", base_rows());
    fix.click_row(T2, MouseButton::Right);
    assert!(fix.flags().0);
    fix.cat(vec![base_rows()[0].clone(), base_rows()[2].clone()]);
    assert!(!fix.flags().0);
    let on_root = fix.with(|v, w, _| v.root_focus().is_focused(w));
    assert!(!on_root && (fix.row_focused(T1) || fix.row_focused(TH_C)));
}

#[gpui::test]
fn d13_narrow_window_open_thread_delete_closes_sidebar_overlay(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d13", base_rows());
    fix.vis
        .simulate_resize(size(px(NARROW_W), px(WIN_H as f32)));
    fix.draw();
    fix.open_thread(ENV_ONE, T1, TITLE1, None);
    fix.with(|v, w, cx| {
        v.toggle_sidebar(w, cx);
        assert!(v.sidebar_frame().overlay_open());
    });
    fix.req_del(T1, false);
    let cmd = fix.deletes()[0].0.clone();
    fix.cat(base_rows()[1..].to_vec());
    fix.del_reply(cmd, 2);
    assert!(!fix.with(|v, _, _| v.sidebar_frame().overlay_open()));
    assert_eq!(fix.with(|v, _, _| v.route().clone()), route(ENV_ONE, TH_C));
}

#[gpui::test]
fn d14_no_menu_and_no_f2_on_draft_row(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d14-draft", base_rows());
    let draft = Draft {
        draft_id: "d1".into(),
        environment_id: ENV_ONE.into(),
        project_id: P1.into(),
        created_at_ms: 1000,
        text: "Draft body".into(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    };
    fix.with(|v, _, cx| v.seed_picture_drafts(vec![draft], cx));
    fix.draw();
    fix.click_id(&draft_row_id("d1"), MouseButton::Right);
    assert!(!fix.flags().0);
    fix.with(|v, w, cx| {
        let h = v.draft_row_focus_handle("d1").expect("draft focus");
        w.focus(&h, cx);
    });
    fix.press("f2");
    assert!(!fix.flags().1);
    fix.press("shift-f10");
    assert!(!fix.flags().0);
}

#[gpui::test]
fn d14_sidebar_rename_blur_to_button_commits(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d14-btn", base_rows());
    fix.open_thread(ENV_ONE, T1, TITLE1, None);
    fix.start_ren(T1, RenameTarget::SidebarRow);
    fix.vis.simulate_input("Button Commit");
    fix.click_id(WORK_PANEL_TOGGLE_ID, MouseButton::Left);
    assert!(!fix.flags().1 && fix.renames().len() == 1);
    assert_eq!(fix.renames()[0].1.title, "Button Commit");
}

#[gpui::test]
fn d14_delete_thread_with_running_work_and_waiting_approval(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d14-run", base_rows());
    let body = json!({"request_id": "req-1", "kind": "command", "detail": "run", "reason": null, "paths_unknown": false, "started_at": T_BASE});
    let req = json!({"item_id": "request:req-1", "thread_id": T1, "run_id": "r1", "ordinal": 1, "type": "approval_request", "status": "pending", "body": body, "updated_at": T_BASE});
    let proj = json!({"thread": {"thread_id": T1, "title": TITLE1}, "runs": [{"run_id": "r1", "user_message_id": "m1", "status": "running"}], "pending_requests": [req], "items": []});
    fix.open_thread(ENV_ONE, T1, TITLE1, Some(proj));
    fix.click_row(T1, MouseButton::Right);
    fix.click_id(MENU_DEL, MouseButton::Left);
    fix.click_id(DIALOG_OK, MouseButton::Left);
    assert_eq!(fix.deletes().len(), 1);
    fix.cat(base_rows()[1..].to_vec());
    assert_eq!(fix.with(|v, _, _| v.route().clone()), route(ENV_ONE, TH_C));
}

#[gpui::test]
fn d15_scope_loss_closes_menu_and_closed_menu_never_traps_tab(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d15", base_rows());
    fix.click_row(T1, MouseButton::Right);
    assert!(fix.flags().0);
    fix.with(|v, w, cx| {
        v.set_state_operate(false, w, cx);
        let h = v.thread_row_focus_handle(T1).expect("row handle");
        w.focus(&h, cx);
    });
    fix.draw();
    assert!(!fix.flags().0);
    fix.press("tab");
    assert!(!fix.row_focused(T1));

    fix.with(|v, w, cx| v.set_state_operate(true, w, cx));
    fix.click_row(T1, MouseButton::Right);
    fix.with(|v, w, cx| {
        v.row_menu_view()
            .update(cx, |m, cx| m.close_without_restore(w, cx));
        let h = v.thread_row_focus_handle(T1).expect("row handle");
        w.focus(&h, cx);
    });
    fix.draw();
    assert!(fix.flags().0);
    fix.press("tab");
    assert!(!fix.row_focused(T1));
}

#[gpui::test]
fn d16_right_click_sets_pointer_focus_without_keyboard_discard_mark(cx: &mut TestAppContext) {
    let seeded = seed_texts(ENV_ONE, &[T1]);
    let mut fix = open_fix_with(cx, "r2-d16", base_rows(), move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    fix.click_row(T1, MouseButton::Right);
    assert!(fix.flags().0);
    assert_eq!(
        fix.vis.update(|w, cx| window_focus_origin(w, cx)),
        FocusOrigin::Pointer
    );
    fix.press("escape");
    fix.vis.simulate_event(MouseMoveEvent {
        position: point(px(600.0), px(300.0)),
        ..Default::default()
    });
    fix.draw();
    assert!(!fix.flags().0 && fix.row_focused(T1));
    assert!(fix.bounds(&thread_discard_id(T1)).is_none());
}

#[gpui::test]
fn d17_d19_open_thread_delete_empties_composer_and_clears_sidebar_draft_mark(
    cx: &mut TestAppContext,
) {
    let seeded = seed_texts(ENV_ONE, &[T2]);
    let mut fix = open_fix_with(cx, "r2-d17-d19", base_rows(), move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    fix.open_thread(ENV_ONE, T1, TITLE1, None);
    assert!(fix.bounds(&thread_draft_mark_id(T2)).is_some());
    fix.req_del(T2, false);
    let c2 = fix.deletes()[0].0.clone();
    fix.del_reply(c2, 3);
    fix.wait_writes();
    assert!(fix.bounds(&thread_draft_mark_id(T2)).is_none());

    support::composer::set_composer_text(&mut fix.vis, fix.win, "Composer Draft");
    fix.wait_writes();
    assert_eq!(fix.saved(ENV_ONE, T1).as_deref(), Some("Composer Draft"));
    fix.with(|v, _, _| v.set_next_delete_navigation_error(Some("stay".into())));
    fix.req_del(T1, false);
    let c1 = fix.deletes()[1].0.clone();
    fix.del_reply(c1, 4);
    fix.wait_writes();
    assert_eq!(
        support::composer::composer_text(&mut fix.vis, fix.win).as_deref(),
        Some("")
    );
    assert_eq!(fix.saved(ENV_ONE, T1), None);
}
