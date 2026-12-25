//! Round 3 GPUI window tests for J4, J5, J6, J9 (L3) and J10 (L4).

mod support;

use std::fs;
use std::path::Path;

use gpui::{MouseButton, TestAppContext, point, px, size};
use raktar_app::control_look::window_focus_origin;
use raktar_app::control_look_rule::FocusOrigin;
use raktar_app::local_state::ThreadTextKey;
use raktar_app::sidebar_discard_host::thread_discard_id;
use raktar_app::storage::LocalStateStore;
use raktar_app::thread_list_view::thread_row_id;
use raktar_app::thread_rename_model::RenameTarget;
use raktar_app::work_panel_view::work_panel_tab_id;
use raktar_client::ClientError;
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
