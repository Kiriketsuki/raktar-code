use super::*;
use crate::file_diff_model::FileDiffOutcome;
use raktar_client::{FileChange, FileChangeKind, FileDiffResult};

fn key(thread_id: &str) -> WorkPanelThreadKey {
    WorkPanelThreadKey::new("env-1", thread_id)
}

#[test]
fn b4_b5_e15_a1_toggle_needs_a_project_and_follows_the_open_state() {
    let model = WorkPanelModel::new();
    let closed = model.clone().toggle(&key("t1"), false);
    assert_eq!(closed, model);
    let opened = model.toggle(&key("t1"), true);
    assert!(opened.thread(&key("t1")).is_open());
    let hidden = opened.clone().toggle(&key("t1"), true);
    assert!(!hidden.thread(&key("t1")).is_open());
    let closed_again = hidden.toggle(&key("t1"), false);
    assert!(!closed_again.thread(&key("t1")).is_open());
}

#[test]
fn b6_b7_b8_b10_a2_threads_keep_state_tabs_active_and_titles() {
    let model = WorkPanelModel::new()
        .open_preview(&key("t1"), "/work/src/main.rs", None)
        .open_preview(&key("t1"), "docs/readme.md", Some(4))
        .open_diff(&key("t1"));
    let state = model.thread(&key("t1"));
    assert!(state.is_open());
    assert_eq!(state.active_index(), Some(2));
    assert_eq!(state.tabs()[0].title(), "main.rs");
    assert_eq!(state.tabs()[1].title(), "readme.md");
    assert_eq!(state.tabs()[1].preview_line_target(), Some(4));
    assert_eq!(state.tabs()[2].title(), "File diff");
    let hidden = model.clone().set_open(&key("t1"), false);
    assert_eq!(hidden.thread(&key("t1")).tabs().len(), 3);
    assert_eq!(hidden.thread(&key("t1")).active_index(), Some(2));
    let second = hidden.thread(&key("t2"));
    assert!(!second.is_open());
    assert!(second.tabs().is_empty());
    let shown = hidden.set_open(&key("t1"), true);
    assert_eq!(shown.thread(&key("t1")).active_index(), Some(2));
}

#[test]
fn b15_b16_b65_a2_repeat_preview_and_diff_keep_one_tab() {
    let model = WorkPanelModel::new()
        .open_preview(&key("t1"), "src/main.rs", None)
        .open_diff(&key("t1"))
        .open_preview(&key("t1"), "src/main.rs", Some(9))
        .open_diff(&key("t1"));
    let state = model.thread(&key("t1"));
    assert_eq!(state.tabs().len(), 2);
    assert_eq!(state.tabs()[0].preview_line_target(), Some(9));
    assert_eq!(state.active_index(), Some(1));
}

#[test]
fn b65_b66_b36_diff_tab_reuses_one_tab_and_tracks_reads() {
    let model = WorkPanelModel::new().open_diff_file(&key("t1"), "src/a.rs", "/repo");
    let first = model.active_diff_read(&key("t1")).expect("first read");
    assert_eq!(first.request_path, "/repo/src/a.rs");
    assert!(first.ignore_white_space);
    let model = model.open_diff_file(&key("t1"), "src/b.rs", "/repo");
    let state = model.thread(&key("t1"));
    assert_eq!(state.tabs().len(), 1);
    let second = model.active_diff_read(&key("t1")).expect("second read");
    assert_eq!(second.request_path, "/repo/src/b.rs");
    assert!(second.read_number > first.read_number);
    let (model, stale) = model.apply_diff_reply(
        first.read_number,
        FileDiffOutcome::Result(FileDiffResult {
            file_change: None,
            patch: String::new(),
            is_truncated: false,
        }),
    );
    assert!(stale.is_none());
    let (model, applied) = model.apply_diff_reply(
        second.read_number,
        FileDiffOutcome::Result(FileDiffResult {
            file_change: Some(FileChange {
                path: "src/b.rs".into(),
                previous_path: None,
                change_kind: FileChangeKind::Changed,
                added_lines: 1,
                removed_lines: 0,
            }),
            patch: "@@ -1 +1,2 @@\n a\n+b\n".into(),
            is_truncated: false,
        }),
    );
    assert!(applied.is_some());
    let (model, third) = model.toggle_active_diff_whitespace(&key("t1"));
    let third = third.expect("whitespace read");
    assert!(!third.ignore_white_space);
    assert!(third.read_number > second.read_number);
    assert_eq!(model.thread(&key("t1")).tabs().len(), 1);
}

#[test]
fn b11_b12_e17_a2_close_selects_neighbor_and_last_close_hides() {
    let model = WorkPanelModel::new()
        .open_preview(&key("t1"), "a.rs", None)
        .open_preview(&key("t1"), "b.rs", None)
        .open_preview(&key("t1"), "c.rs", None);
    let middle = model.clone().close(&key("t1"), 1);
    let state = middle.thread(&key("t1"));
    assert_eq!(state.tabs().len(), 2);
    assert_eq!(state.tabs()[0].title(), "a.rs");
    assert_eq!(state.tabs()[1].title(), "c.rs");
    assert_eq!(state.active_index(), Some(1));
    let last = model.clone().activate(&key("t1"), 2).close(&key("t1"), 2);
    assert_eq!(last.thread(&key("t1")).active_index(), Some(1));
    let first = model.activate(&key("t1"), 0).close(&key("t1"), 0);
    assert_eq!(first.thread(&key("t1")).tabs().len(), 2);
    assert_eq!(first.thread(&key("t1")).active_index(), Some(0));
    let mut single = WorkPanelModel::new().open_preview(&key("t1"), "a.rs", None);
    single = single.close(&key("t1"), 0);
    let empty = single.thread(&key("t1"));
    assert!(!empty.is_open());
    assert!(empty.tabs().is_empty());
    assert_eq!(empty.active_index(), None);
}

#[test]
fn b52_a15_docked_width_gives_way_for_the_chat() {
    let wide = WorkPanelFrameView::for_window(true, 1600, true);
    assert_eq!(wide.placement, WorkPanelPlacement::Docked);
    assert_eq!(wide.width, 540);
    let narrow = WorkPanelFrameView::for_window(true, 1000, true);
    assert_eq!(narrow.placement, WorkPanelPlacement::Docked);
    assert_eq!(narrow.width, 384);
    let no_sidebar = WorkPanelFrameView::for_window(true, 1000, false);
    assert_eq!(no_sidebar.width, 540);
    let hidden = WorkPanelFrameView::for_window(false, 1600, true);
    assert_eq!(hidden.placement, WorkPanelPlacement::Hidden);
    assert!(!hidden.is_visible());
}

#[test]
fn b53_a16_overlay_width_uses_the_window_width_ranges() {
    let at_950 = WorkPanelFrameView::for_window(true, 950, true);
    assert_eq!(at_950.placement, WorkPanelPlacement::Overlay);
    assert_eq!(at_950.width, 399);
    assert_eq!(at_950.overlay_left, -(SIDEBAR_WIDTH as i32));
    let at_759 = WorkPanelFrameView::for_window(true, 759, false);
    assert_eq!(at_759.placement, WorkPanelPlacement::Overlay);
    assert_eq!(at_759.width, 384);
    assert_eq!(at_759.overlay_left, 0);
    let at_980 = WorkPanelFrameView::for_window(true, 980, true);
    assert_eq!(at_980.placement, WorkPanelPlacement::Overlay);
    assert_eq!(at_980.width, 412);
    let at_400 = WorkPanelFrameView::for_window(true, 400, true);
    assert_eq!(at_400.placement, WorkPanelPlacement::Overlay);
    assert_eq!(at_400.width, 352);
    let at_981 = WorkPanelFrameView::for_window(true, 981, true);
    assert_eq!(at_981.placement, WorkPanelPlacement::Docked);
}
