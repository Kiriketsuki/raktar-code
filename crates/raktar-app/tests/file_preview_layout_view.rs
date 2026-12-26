mod support;

use gpui::TestAppContext;
use raktar_app::file_preview_lines::column_width;
use raktar_app::file_preview_view::{
    FILE_PREVIEW_LAST_LINE_ID, FILE_PREVIEW_LINE_NUMBER_ID, FILE_PREVIEW_LINE_TEXT_ID,
    FILE_PREVIEW_LINES_ID, FILE_PREVIEW_MARKED_LINE_ID, FILE_PREVIEW_WRAP_ID, preview_line_font,
};
use raktar_app::theme;
use support::file_preview::*;

#[gpui::test]
fn p4_b22_wrapped_long_file_reaches_the_last_line(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "wrapped-long", "/work");
    let read = open_preview(&mut visual, window, "docs/long.txt", None);
    let contents = numbered_file(400, 2_000);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/long.txt", &contents, false)),
    );
    wheel_preview_to_end(&mut visual);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let last = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("last wrapped line");
    assert!(
        last.origin.y.as_f32() + last.size.height.as_f32()
            <= view.origin.y.as_f32() + view.size.height.as_f32() + 0.5
    );
    assert!(last.origin.y.as_f32() + last.size.height.as_f32() > view.origin.y.as_f32());
}

#[gpui::test]
fn p4_b22_wrap_off_long_line_scrolls_sideways(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "sideways", "/work");
    let read = open_preview(&mut visual, window, "docs/long.txt", None);
    let contents = format!("line one {}", "b".repeat(2_000));
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/long.txt", &contents, false)),
    );
    click_selector(&mut visual, FILE_PREVIEW_WRAP_ID);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let before = visual
        .debug_bounds(FILE_PREVIEW_LINE_TEXT_ID)
        .expect("line text");
    assert!(
        before.origin.x.as_f32() + before.size.width.as_f32()
            > view.origin.x.as_f32() + view.size.width.as_f32()
    );
    wheel_preview(&mut visual, -600.0, 0.0);
    let after = visual
        .debug_bounds(FILE_PREVIEW_LINE_TEXT_ID)
        .expect("line text after scroll");
    assert!(after.origin.x.as_f32() < before.origin.x.as_f32());
}

#[gpui::test]
fn q1_b22_wrap_off_long_line_after_short_first_line(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "q1-long-line", "/work");
    let mut lines: Vec<String> = (1..=49).map(|index| format!("line {index}")).collect();
    lines.push(format!("line 50 {}", "c".repeat(2_000)));
    let contents = lines.join("\n");
    let read = open_preview(&mut visual, window, "docs/lines.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/lines.txt", &contents, false)),
    );
    click_selector(&mut visual, FILE_PREVIEW_WRAP_ID);
    for _ in 0..10 {
        if visual.debug_bounds(FILE_PREVIEW_LAST_LINE_ID).is_some() {
            break;
        }
        wheel_preview(&mut visual, 0.0, -1_000.0);
    }
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let before = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("line 50");
    assert!(
        before.origin.x.as_f32() + before.size.width.as_f32()
            > view.origin.x.as_f32() + view.size.width.as_f32()
    );
    wheel_preview(&mut visual, -100_000.0, 0.0);
    let after = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("line 50 after scroll");
    assert!(
        after.origin.x.as_f32() + after.size.width.as_f32()
            <= view.origin.x.as_f32() + view.size.width.as_f32() + 0.5
    );
    assert!(after.origin.x.as_f32() + after.size.width.as_f32() > view.origin.x.as_f32());
}

#[gpui::test]
fn p3_b22_multibyte_line_does_not_block_the_wider_plain_line(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "p3-columns", "/work");
    let read = open_preview(&mut visual, window, "docs/columns.txt", None);
    let multibyte_line = "中".repeat(100);
    let wider_plain_line = "a".repeat(210);
    let contents = format!("{multibyte_line}\n{wider_plain_line}");
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/columns.txt", &contents, false)),
    );
    click_selector(&mut visual, FILE_PREVIEW_WRAP_ID);
    let view = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines");
    let before = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("line 2");
    assert!(
        before.origin.x.as_f32() + before.size.width.as_f32()
            > view.origin.x.as_f32() + view.size.width.as_f32()
    );
    wheel_preview(&mut visual, -100_000.0, 0.0);
    let after = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("line 2 after scroll");
    assert!(
        after.origin.x.as_f32() + after.size.width.as_f32()
            <= view.origin.x.as_f32() + view.size.width.as_f32() + 0.5
    );
    assert!(after.origin.x.as_f32() + after.size.width.as_f32() > view.origin.x.as_f32());
}

#[gpui::test]
fn p3b_preview_uses_the_code_font_and_counts_columns(cx: &mut TestAppContext) {
    let font = cx.update(|cx| preview_line_font(cx));
    cx.update(|cx| assert_eq!(font, theme::code_font(cx)));
    assert_eq!(font.family.as_ref(), theme::CODE_FONT_FAMILY);
    assert_eq!(column_width("中"), 2);
    assert_eq!(column_width("a\tb"), 5);
    let (_dir, window, mut visual) = open_panel(cx, "p3b-font", "/work");
    let read = open_preview(&mut visual, window, "docs/font.txt", Some(1));
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/font.txt", "iiiiiiii\nWWWWWWWW", false)),
    );
    let marked = visual
        .debug_bounds(FILE_PREVIEW_MARKED_LINE_ID)
        .expect("line 1");
    let last = visual
        .debug_bounds(FILE_PREVIEW_LAST_LINE_ID)
        .expect("line 2");
    assert!((marked.size.width.as_f32() - last.size.width.as_f32()).abs() <= 0.5);
    assert!(visual.debug_bounds(FILE_PREVIEW_LINE_NUMBER_ID).is_some());
}
