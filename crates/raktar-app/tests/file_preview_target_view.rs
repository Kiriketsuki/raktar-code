mod support;

use gpui::TestAppContext;
use raktar_app::file_preview_view::{
    FILE_PREVIEW_LAST_LINE_ID, FILE_PREVIEW_LINES_ID, FILE_PREVIEW_MARKED_LINE_ID,
};
use support::file_preview::*;

#[gpui::test]
fn p2_b19_b22_four_hundred_lines_scroll_and_line_target(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "long-file", "/work");
    let read = open_preview(&mut visual, window, "src/long.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/long.txt", &numbered_file(400, 16), false)),
    );
    wheel_preview_to_end(&mut visual);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let last = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("last line");
    assert_inside(last, view);
    let next = open_preview(&mut visual, window, "src/long.txt", Some(250));
    apply_result(
        &mut visual,
        window,
        next,
        Ok(text_result("src/long.txt", &numbered_file(400, 16), false)),
    );
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 250");
    assert_inside(marked, view);
    assert!(support::a11y_tree(&mut visual).contains("line 250"));
}

#[gpui::test]
fn q2_b19_wrapped_line_target_stands_in_view(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel_sized(
        cx,
        "q2-target",
        "/work",
        PANEL_WINDOW_WIDTH,
        CENTER_TEST_WINDOW_HEIGHT,
    );
    let read = open_preview(&mut visual, window, "docs/target.txt", Some(250));
    let contents = numbered_file(400, 2_000);
    apply_result_undrawn(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/target.txt", &contents, false)),
    );
    support::draw_requested_frames(&mut visual, REQUESTED_FRAME_LIMIT);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 250");
    let marked_middle = marked.origin.y.as_f32() + marked.size.height.as_f32() / 2.0;
    let view_middle = view.origin.y.as_f32() + view.size.height.as_f32() / 2.0;
    assert!(
        (marked_middle - view_middle).abs() <= PREVIEW_LINE_HEIGHT + 0.5,
        "marked={marked:?} view={view:?}"
    );
}

#[gpui::test]
fn p2_b19_line_higher_than_view_starts_at_its_top(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "p2-tall-line", "/work");
    let read = open_preview(&mut visual, window, "docs/tall.txt", Some(20));
    let mut lines: Vec<String> = (1..=19)
        .map(|index| format!("line {index} {}", "a".repeat(2_000)))
        .collect();
    lines.push(format!("line 20 {}", "b".repeat(20_000)));
    let contents = lines.join("\n");
    apply_result_undrawn(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/tall.txt", &contents, false)),
    );
    support::draw_requested_frames(&mut visual, REQUESTED_FRAME_LIMIT);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 20");
    assert!(marked.size.height.as_f32() > view.size.height.as_f32());
    assert!((marked.origin.y.as_f32() - view.origin.y.as_f32()).abs() <= 1.0);
}

#[gpui::test]
fn p1_b19_wrapped_line_target_shows_with_requested_frames(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "p1-frames", "/work");
    let read = open_preview(&mut visual, window, "docs/frames.txt", Some(250));
    let contents = numbered_file(400, 2_000);
    apply_result_undrawn(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/frames.txt", &contents, false)),
    );
    support::draw_requested_frames(&mut visual, REQUESTED_FRAME_LIMIT);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 250");
    assert!(marked.origin.y.as_f32() + marked.size.height.as_f32() > view.origin.y.as_f32());
    assert!(marked.origin.y.as_f32() < view.origin.y.as_f32() + view.size.height.as_f32());
}

#[gpui::test]
fn b1_b19_short_lines_target_centers_in_normal_window(cx: &mut TestAppContext) {
    let (_dir, mut visual) = open_short_line_target(cx, "b1-short-center", 250);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 250");
    let marked_middle = marked.origin.y.as_f32() + marked.size.height.as_f32() / 2.0;
    let view_middle = view.origin.y.as_f32() + view.size.height.as_f32() / 2.0;
    assert!(
        (marked_middle - view_middle).abs() <= PREVIEW_LINE_HEIGHT,
        "marked={marked:?} view={view:?}"
    );
    assert_no_frame_request(&mut visual);
}

#[gpui::test]
fn b1_b19_short_lines_near_start_settles_without_extra_frames(cx: &mut TestAppContext) {
    let (_dir, mut visual) = open_short_line_target(cx, "b1-short-start", 3);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 3");
    assert_inside(marked, view);
    assert_no_frame_request(&mut visual);
}

#[gpui::test]
fn b1_b19_short_lines_near_end_settles_without_extra_frames(cx: &mut TestAppContext) {
    let (_dir, mut visual) = open_short_line_target(cx, "b1-short-end", 399);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("marked line 399");
    assert_inside(marked, view);
    assert_no_frame_request(&mut visual);
}
