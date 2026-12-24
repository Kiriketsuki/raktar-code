mod support;

use std::time::Duration;

use gpui::TestAppContext;
use raktar_app::file_preview_texts;
use raktar_app::file_preview_view::{
    FILE_PREVIEW_COPY_ID, FILE_PREVIEW_EMPTY_ID, FILE_PREVIEW_ERROR_ID, FILE_PREVIEW_LIMIT_ID,
    FILE_PREVIEW_LINES_ID, FILE_PREVIEW_WRAP_ID,
};
use support::file_preview::*;

#[gpui::test]
fn b17_b18_b19_b20_b21_b22_a4_preview_shows_text_wrap_copy_and_limit(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "loaded", "/work");
    let read = open_preview(&mut visual, window, "src/main.rs", Some(2));
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result(
            "src/main.rs",
            "fn main() {\n    let x = 1;\n}\n",
            false,
        )),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_COPY_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_WRAP_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_LIMIT_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("fn main"));
    click_selector(&mut visual, FILE_PREVIEW_WRAP_ID);
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    let preview = state.tabs()[0].file_preview().expect("preview");
    assert!(!preview.wrap_on);
    click_selector(&mut visual, FILE_PREVIEW_COPY_ID);
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("fn main() {\n    let x = 1;\n}\n".to_string())
    );
    assert!(support::a11y_tree(&mut visual).contains(file_preview_texts::COPIED_LABEL));
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    support::draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains(file_preview_texts::COPY_CONTENTS_LABEL));
}

#[gpui::test]
fn b20_b21_e4_e5_e18_truncated_and_empty_hide_copy(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "limit", "/work");
    let read = open_preview(&mut visual, window, "big.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("big.txt", "large", true)),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_LIMIT_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_COPY_ID).is_none());
    assert!(support::a11y_tree(&mut visual).contains(file_preview_texts::LIMIT_NOTICE_TEXT));
    let next = preview_read_number(&mut visual, window, "big.txt");
    apply_result(
        &mut visual,
        window,
        next,
        Ok(text_result("big.txt", "", false)),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_EMPTY_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_COPY_ID).is_none());
    assert!(support::a11y_tree(&mut visual).contains(file_preview_texts::EMPTY_FILE_TEXT));
}

#[gpui::test]
fn b14_b15_b16_b19_b72_a29_repeat_reference_updates_target_and_drops_late_reply(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_panel(cx, "repeat", "/work");
    let first = open_preview(&mut visual, window, "src/a.txt", Some(1));
    apply_result(
        &mut visual,
        window,
        first,
        Ok(text_result("src/a.txt", "one\ntwo\nthree\n", false)),
    );
    let second = open_preview(&mut visual, window, "src/a.txt", None);
    assert!(second > first);
    assert_eq!(
        with_main_view(&mut visual, window, |view, _window, _cx| {
            view.current_work_panel_state().tabs().len()
        }),
        1
    );
    apply_result(
        &mut visual,
        window,
        first,
        Ok(text_result("src/a.txt", "stale", false)),
    );
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    let preview = state.tabs()[0].file_preview().expect("preview");
    assert!(preview.text.is_none());
    assert!(preview.error.is_some());
    apply_result(
        &mut visual,
        window,
        second,
        Ok(text_result("src/a.txt", "one\ntwo\nthree\nfour\n", false)),
    );
    let third = open_preview(&mut visual, window, "src/a.txt", Some(99));
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    assert_eq!(state.tabs()[0].preview_line_target(), Some(99));
    apply_result(
        &mut visual,
        window,
        third,
        Ok(text_result("src/a.txt", "new\n", false)),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_some());
}

#[gpui::test]
fn b23_e1_e2_e3_e6_e7_error_view_shows_reason_paths_and_no_old_text(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "error", "/work");
    let read = open_preview(&mut visual, window, "src/missing.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/missing.txt", "secret-old-text", false)),
    );
    assert!(support::a11y_tree(&mut visual).contains("secret-old-text"));
    let read = open_preview(&mut visual, window, "src/missing.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Err(server_error("not-a-file", None)),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_ERROR_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_preview_texts::REASON_NOT_A_FILE_TEXT));
    assert!(tree.contains("src/missing.txt"));
    assert!(tree.contains("/work"));
    assert!(!tree.contains("secret-old-text"));
    let read = open_preview(&mut visual, window, "src/link.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Err(server_error(
            "path-resolves-outside-folder",
            Some("/other/link.txt"),
        )),
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_preview_texts::REASON_PATH_RESOLVES_OUTSIDE_FOLDER_TEXT));
    assert!(tree.contains("/other/link.txt"));
    let read = open_preview(&mut visual, window, "outside.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Err(server_error("path-outside-folder", None)),
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_preview_texts::REASON_PATH_OUTSIDE_FOLDER_TEXT));
    assert!(!tree.contains(&file_preview_texts::attempted_path_text("outside.txt")));
}

#[gpui::test]
fn b72_a29_late_reply_is_dropped_after_close_thread_and_folder_change(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "stale", "/work");
    let read = open_preview(&mut visual, window, "src/close.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/close.txt", "closed-first", false)),
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        view.close_work_panel_tab(0, window, cx);
    });
    support::draw(&mut visual);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/close.txt", "closed-late", false)),
    );
    assert_eq!(
        with_main_view(&mut visual, window, |view, _window, _cx| {
            view.current_work_panel_state().tabs().len()
        }),
        0
    );
    let read = open_preview(&mut visual, window, "src/thread.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/thread.txt", "thread-old", false)),
    );
    let pending = open_preview(&mut visual, window, "src/thread.txt", None);
    switch_thread(&mut visual, window, "t2", "/work");
    apply_result(
        &mut visual,
        window,
        pending,
        Ok(text_result("src/thread.txt", "thread-inactive", false)),
    );
    switch_thread(&mut visual, window, "t1", "/work");
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    let refreshed = state.tabs()[0].file_preview().expect("preview").read_number;
    assert!(refreshed > pending);
    assert!(
        state.tabs()[0]
            .file_preview()
            .expect("preview")
            .text
            .is_none()
    );
    apply_result(
        &mut visual,
        window,
        pending,
        Ok(text_result("src/thread.txt", "thread-stale", false)),
    );
    apply_result(
        &mut visual,
        window,
        refreshed,
        Ok(text_result("src/thread.txt", "thread-new", false)),
    );
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    assert_eq!(
        state.tabs()[0]
            .file_preview()
            .and_then(|preview| preview.text.as_ref())
            .map(|text| text.contents.as_ref()),
        Some("thread-new")
    );
    let before_folder = state.tabs()[0].file_preview().expect("preview").read_number;
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog("/other"), cx);
    });
    support::draw(&mut visual);
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    let after_folder = state.tabs()[0].file_preview().expect("preview").read_number;
    assert!(after_folder > before_folder);
    apply_result(
        &mut visual,
        window,
        before_folder,
        Ok(text_result("src/thread.txt", "folder-stale", false)),
    );
    apply_result(
        &mut visual,
        window,
        after_folder,
        Ok(text_result("src/thread.txt", "folder-new", false)),
    );
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    assert_eq!(
        state.tabs()[0]
            .file_preview()
            .and_then(|preview| preview.text.as_ref())
            .map(|text| text.contents.as_ref()),
        Some("folder-new")
    );
}

#[gpui::test]
fn b17_b23_e1_no_shell_preview_shows_the_error_state(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "no-shell", "/work");
    let _read = open_preview(&mut visual, window, "src/a.txt", None);
    assert!(visual.debug_bounds(FILE_PREVIEW_ERROR_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_none());
    assert!(visual.debug_bounds(FILE_PREVIEW_COPY_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_preview_texts::REASON_FILE_ACCESS_FAILED_TEXT));
    assert!(tree.contains("src/a.txt"));
    assert!(tree.contains("/work"));
}
