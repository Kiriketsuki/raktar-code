//! Area 16 file preview integration tests for issue #476.

mod support;

use std::collections::BTreeSet;

use gpui::{
    AnyWindowHandle, Background, Bounds, Pixels, Quad, TestAppContext, VisualTestContext, rgb,
};
use raktar_app::code_tokenizer::{CodeLanguage, TokenKind};
use raktar_app::file_preview_model::{
    REASON_UNREADABLE_AS_TEXT, effective_marked_line, language_for_path, visible_text_lines,
};
use raktar_app::file_preview_texts;
use raktar_app::file_preview_view::{
    FILE_PREVIEW_COPY_ID, FILE_PREVIEW_ERROR_ID, FILE_PREVIEW_LAST_LINE_ID, FILE_PREVIEW_LIMIT_ID,
    FILE_PREVIEW_LINE_NUMBER_ID, FILE_PREVIEW_LINE_TEXT_ID, FILE_PREVIEW_LINES_ID,
    FILE_PREVIEW_LOADING_ID, FILE_PREVIEW_MARKED_LINE_ID, FILE_PREVIEW_REASON_ID,
};
use raktar_app::theme::{self, Theme};
use raktar_app::work_panel_view::work_panel_tab_id;
use serde_json::Value;
use support::file_preview::*;

const WORK_FOLDER: &str = "/work";
const FIRST_TAB_ID: &str = "work-panel-tab-0";
const LONG_LINE_COUNT: usize = 120;
const TRUNCATED_LINE_COUNT: usize = 80;
const SHORT_TEXT_WIDTH: usize = 16;
const RELOAD_LINE_WIDTH: usize = 20;
const MIDDLE_SCROLL_DELTA_Y: f32 = -720.0;
const TAB_TITLE_CLICK_OFFSET_X: f32 = 16.0;
const BOUNDS_TOLERANCE: f32 = 1.0;
const RUST_SNIPPET: &str = "fn main() {\n    let count = 42;\n    // note\n}\n";
const OLD_TARGET_TEXT: &str = "line-1-old\nline-2-old\nline-3-old\n";
const NEW_TARGET_TEXT: &str = "new-1\nnew-2\nnew-3\nnew-4-target\nnew-5\n";
const NEW_TARGET_LINE_COUNT: usize = 5;

fn open_panel_with_worker(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, visual) = open_panel(cx, name, WORK_FOLDER);
    let worker = support::spawn_unstarted_worker(dir.path());
    support::install_shell_runtime(
        cx,
        dir.path(),
        PANEL_WINDOW_WIDTH,
        PANEL_WINDOW_HEIGHT,
        worker,
    );
    (dir, window, visual)
}

fn numbered_prefixed_file(prefix: &str, lines: usize, line_len: usize) -> String {
    (1..=lines)
        .map(|index| {
            let head = format!("{prefix} {index} ");
            let pad = line_len.saturating_sub(head.len());
            format!("{head}{}", "x".repeat(pad))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn first_visible_line_number(tree: &str, prefix: &str) -> Option<usize> {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree json");
    let nodes = root.get("nodes")?.as_object()?;
    let needle = format!("{prefix} ");
    nodes
        .values()
        .filter_map(|node| node.pointer("/aria/label")?.as_str())
        .filter_map(|label| label.strip_prefix(&needle))
        .filter_map(|rest| rest.split_whitespace().next())
        .filter_map(|digits| digits.parse::<usize>().ok())
        .min()
}

fn click_tab_title(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("tab bounds");
    let x = bounds.origin.x.as_f32() + TAB_TITLE_CLICK_OFFSET_X;
    let y = bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0;
    visual.simulate_click(
        gpui::point(gpui::px(x), gpui::px(y)),
        gpui::Modifiers::none(),
    );
    support::draw(visual);
}

fn quad_matches_bounds(quad: &Quad, scale: f32, bounds: Bounds<Pixels>) -> bool {
    let left = quad.bounds.origin.x.as_f32() / scale;
    let top = quad.bounds.origin.y.as_f32() / scale;
    let width = quad.bounds.size.width.as_f32() / scale;
    let height = quad.bounds.size.height.as_f32() / scale;
    (left - bounds.origin.x.as_f32()).abs() <= BOUNDS_TOLERANCE
        && (top - bounds.origin.y.as_f32()).abs() <= BOUNDS_TOLERANCE
        && (width - bounds.size.width.as_f32()).abs() <= BOUNDS_TOLERANCE
        && (height - bounds.size.height.as_f32()).abs() <= BOUNDS_TOLERANCE
}

fn preview_contents(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    index: usize,
) -> Option<String> {
    let state = with_main_view(visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    state
        .tabs()
        .get(index)
        .and_then(|tab| tab.file_preview())
        .and_then(|preview| preview.text.as_ref())
        .map(|text| text.contents.to_string())
}

// Spec 16 A3, recount row 16-A3-04.
#[gpui::test]
fn task_476_16_a3_04_open_preview_sends_read_and_shows_loading(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "a3-04-loading");
    let read = open_preview(&mut visual, window, "src/loading.rs", None);
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    let preview = state.tabs()[0].file_preview().expect("preview tab");
    assert!(read > 0);
    assert!(preview.is_loading());
    assert_eq!(preview.read_folder.as_deref(), Some(WORK_FOLDER));
    assert!(visual.debug_bounds(FILE_PREVIEW_LOADING_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_none());
    assert!(support::a11y_tree(&mut visual).contains(file_preview_texts::LOADING_TEXT));

    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/loading.rs", "fn loaded() {}\n", false)),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_LOADING_ID).is_none());
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_some());
    assert!(support::a11y_tree(&mut visual).contains("fn loaded"));
}

// Spec 16 A3, recount row 16-A3-05.
#[gpui::test]
fn task_476_16_a3_05_preview_shows_text_line_numbers_highlight_and_readonly(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "a3-05-highlight");
    let read = open_preview(&mut visual, window, "src/main.rs", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/main.rs", RUST_SNIPPET, false)),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_LINE_NUMBER_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_LINE_TEXT_ID).is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("fn main() {"));
    assert!(tree.contains("let count = 42;"));
    assert!(tree.contains("// note"));

    assert_highlight_colors(&mut visual, window);
    click_selector(&mut visual, FILE_PREVIEW_LINES_ID);
    visual.simulate_input("ab");
    support::press(&mut visual, "backspace");
    support::draw(&mut visual);
    assert_eq!(
        preview_contents(&mut visual, window, 0).as_deref(),
        Some(RUST_SNIPPET)
    );
}

fn assert_highlight_colors(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let state = with_main_view(visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    let text = state.tabs()[0]
        .file_preview()
        .and_then(|preview| preview.text.as_ref())
        .expect("loaded preview text");
    let palette = visual.update(|_window, cx| {
        cx.try_global::<Theme>()
            .copied()
            .unwrap_or_else(Theme::light)
            .palette
    });
    let lang = language_for_path("src/main.rs");
    assert_eq!(lang, CodeLanguage::Rust);
    let lines = visible_text_lines(lang, text, 0, text.line_count(), None);
    let numbers: Vec<u32> = lines.iter().map(|line| line.number).collect();
    assert_eq!(numbers, vec![1, 2, 3, 4]);
    let colors: BTreeSet<u32> = lines
        .iter()
        .flat_map(|line| line.tokens.iter())
        .filter(|token| token.kind != TokenKind::Plain)
        .map(|token| theme::code_color(palette, token.kind))
        .collect();
    assert!(colors.len() >= 2, "expected multiple highlight colors");
    assert!(colors.contains(&theme::code_color(palette, TokenKind::Keyword)));
    assert!(colors.contains(&theme::code_color(palette, TokenKind::Number)));
    assert!(colors.contains(&theme::code_color(palette, TokenKind::Comment)));
}

// Spec 16 A3, recount row 16-A3-08.
#[gpui::test]
fn task_476_16_a3_08_no_target_starts_at_top_and_past_end_clamps(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "a3-08-top-clamp");
    let contents = numbered_file(LONG_LINE_COUNT, SHORT_TEXT_WIDTH);
    let first = open_preview(&mut visual, window, "src/long.txt", None);
    apply_result(
        &mut visual,
        window,
        first,
        Ok(text_result("src/long.txt", &contents, false)),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_MARKED_LINE_ID).is_none());
    assert!(visual.debug_bounds(FILE_PREVIEW_LAST_LINE_ID).is_none());
    let tree_top = support::a11y_tree(&mut visual);
    assert!(tree_top.contains("line 1 "));
    assert!(!tree_top.contains("line 120 "));
    assert_eq!(effective_marked_line(None, LONG_LINE_COUNT), None);

    let second = open_preview(&mut visual, window, "src/long.txt", Some(999));
    apply_result_undrawn(
        &mut visual,
        window,
        second,
        Ok(text_result("src/long.txt", &contents, false)),
    );
    support::draw_requested_frames(&mut visual, REQUESTED_FRAME_LIMIT);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("clamped last line");
    assert_inside(marked, view);
    let tree_end = support::a11y_tree(&mut visual);
    assert!(tree_end.contains("line 120 "));
    assert!(!tree_end.contains("line 1 "));
    assert_eq!(
        effective_marked_line(Some(999), LONG_LINE_COUNT),
        Some(LONG_LINE_COUNT as u32)
    );
}

// Spec 16 A4, recount row 16-A4-03.
#[gpui::test]
fn task_476_16_a4_03_truncated_preview_shows_text_and_limit_hides_copy(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "a4-03-truncated");
    let contents = numbered_file(TRUNCATED_LINE_COUNT, SHORT_TEXT_WIDTH);
    let read = open_preview(&mut visual, window, "docs/big.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/big.txt", &contents, true)),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_LIMIT_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_COPY_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_preview_texts::LIMIT_NOTICE_TEXT));
    assert!(tree.contains("line 1 "));

    wheel_preview_to_end(&mut visual);
    assert!(visual.debug_bounds(FILE_PREVIEW_LIMIT_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_COPY_ID).is_none());
    assert!(support::a11y_tree(&mut visual).contains("line 80 "));
}

// Spec 16 A5, recount row 16-A5-11.
#[gpui::test]
fn task_476_16_a5_11_unreadable_as_text_shows_error_reason_and_path(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "a5-11-binary");
    let read = open_preview(&mut visual, window, "assets/logo.bin", None);
    apply_result(
        &mut visual,
        window,
        read,
        Err(server_error(REASON_UNREADABLE_AS_TEXT, None)),
    );
    assert!(visual.debug_bounds(FILE_PREVIEW_ERROR_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_REASON_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_none());
    assert!(visual.debug_bounds(FILE_PREVIEW_COPY_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(file_preview_texts::REASON_UNREADABLE_AS_TEXT_TEXT));
    assert!(tree.contains(&file_preview_texts::attempted_path_text("assets/logo.bin")));
    assert!(tree.contains(&file_preview_texts::folder_path_text(WORK_FOLDER)));
}

// Spec 16 A29, recount row 16-A29-01.
#[gpui::test]
fn task_476_16_a29_01_reopen_same_tab_reloads_text_and_keeps_scroll(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "a29-01-reload-scroll");
    let old_text = numbered_prefixed_file("old", LONG_LINE_COUNT, RELOAD_LINE_WIDTH);
    let new_text = numbered_prefixed_file("new", LONG_LINE_COUNT, RELOAD_LINE_WIDTH);
    let first = open_preview(&mut visual, window, "docs/reload.txt", None);
    apply_result(
        &mut visual,
        window,
        first,
        Ok(text_result("docs/reload.txt", &old_text, false)),
    );
    wheel_preview(&mut visual, 0.0, MIDDLE_SCROLL_DELTA_Y);
    let tree_before = support::a11y_tree(&mut visual);
    let top_before = first_visible_line_number(&tree_before, "old").expect("scrolled line");
    assert!(top_before > 1 && top_before < LONG_LINE_COUNT);
    assert!(!tree_before.contains("old 1 "));

    let second = open_preview(&mut visual, window, "docs/reload.txt", None);
    assert!(second > first);
    apply_result(
        &mut visual,
        window,
        second,
        Ok(text_result("docs/reload.txt", &new_text, false)),
    );
    let tree_after = support::a11y_tree(&mut visual);
    let top_after = first_visible_line_number(&tree_after, "new").expect("new scrolled line");
    assert_eq!(top_after, top_before);
    assert!(tree_after.contains(&format!("new {top_before} ")));
    assert!(!tree_after.contains(&format!("old {top_before} ")));
    assert!(!tree_after.contains("new 1 "));
}

// Spec 16 A29, recount row 16-A29-02.
#[gpui::test]
fn task_476_16_a29_02_switch_back_keeps_last_text_until_reply_arrives(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "a29-02-keep-text");
    let read_a1 = open_preview(&mut visual, window, "a.txt", None);
    apply_result(
        &mut visual,
        window,
        read_a1,
        Ok(text_result("a.txt", "alpha-old-text", false)),
    );
    assert!(support::a11y_tree(&mut visual).contains("alpha-old-text"));

    let read_b = open_preview(&mut visual, window, "b.txt", None);
    apply_result(
        &mut visual,
        window,
        read_b,
        Ok(text_result("b.txt", "beta-text", false)),
    );
    let tree_b = support::a11y_tree(&mut visual);
    assert!(tree_b.contains("beta-text"));
    assert!(!tree_b.contains("alpha-old-text"));

    assert_eq!(work_panel_tab_id(0), FIRST_TAB_ID);
    click_tab_title(&mut visual, FIRST_TAB_ID);
    let read_a2 = preview_read_number(&mut visual, window, "a.txt");
    assert!(read_a2 > read_b);
    assert!(visual.debug_bounds(FILE_PREVIEW_LINES_ID).is_some());
    assert!(visual.debug_bounds(FILE_PREVIEW_LOADING_ID).is_none());
    assert!(visual.debug_bounds(FILE_PREVIEW_ERROR_ID).is_none());
    assert!(support::a11y_tree(&mut visual).contains("alpha-old-text"));

    apply_result(
        &mut visual,
        window,
        read_a2,
        Ok(text_result("a.txt", "alpha-new-text", false)),
    );
    let tree_new = support::a11y_tree(&mut visual);
    assert!(tree_new.contains("alpha-new-text"));
    assert!(!tree_new.contains("alpha-old-text"));
}

// Spec 16 A29, recount row 16-A29-03.
#[gpui::test]
fn task_476_16_a29_03_line_reference_marks_line_of_new_changed_text(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_with_worker(cx, "a29-03-new-target");
    let first = open_preview(&mut visual, window, "src/lib.rs", Some(2));
    apply_result_undrawn(
        &mut visual,
        window,
        first,
        Ok(text_result("src/lib.rs", OLD_TARGET_TEXT, false)),
    );
    support::draw_requested_frames(&mut visual, REQUESTED_FRAME_LIMIT);
    assert!(support::a11y_tree(&mut visual).contains("line-2-old"));

    let second = open_preview(&mut visual, window, "src/lib.rs", Some(4));
    assert!(second > first);
    apply_result_undrawn(
        &mut visual,
        window,
        second,
        Ok(text_result("src/lib.rs", NEW_TARGET_TEXT, false)),
    );
    support::draw_requested_frames(&mut visual, REQUESTED_FRAME_LIMIT);
    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    assert_eq!(state.tabs()[0].preview_line_target(), Some(4));
    assert_eq!(
        effective_marked_line(Some(4), NEW_TARGET_LINE_COUNT),
        Some(4)
    );
    assert_marked_line_four(&mut visual);
}

fn assert_marked_line_four(visual: &mut VisualTestContext) {
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 4");
    let last = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("line 5");
    assert!(marked.origin.y.as_f32() > view.origin.y.as_f32() + 2.0 * PREVIEW_LINE_HEIGHT);
    assert!((last.origin.y.as_f32() - marked.bottom().as_f32()).abs() <= BOUNDS_TOLERANCE);
    let (quads, scale, palette) = visual.update(|window, cx| {
        let theme = cx
            .try_global::<Theme>()
            .copied()
            .unwrap_or_else(Theme::light);
        (window.painted_quads(), window.scale_factor(), theme.palette)
    });
    let expected_bg = Background::from(rgb(palette.selection_background));
    assert!(
        quads
            .iter()
            .any(|quad| quad.background == expected_bg && quad_matches_bounds(quad, scale, marked))
    );
    let tree = support::a11y_tree(visual);
    assert!(tree.contains("new-4-target"));
    assert!(!tree.contains("line-2-old"));
}
