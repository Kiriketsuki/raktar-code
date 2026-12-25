//! Window tests for file preview text selection of spec 16 B21, A4 and row 16-A4-06.

mod support;

use gpui::{
    AnyWindowHandle, Bounds, ClipboardItem, KeyDownEvent, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};
use raktar_app::file_preview_selection::{FilePreviewSelection, PreviewPoint};
use raktar_app::file_preview_view::{
    FILE_PREVIEW_COPY_ID, FILE_PREVIEW_LINE_NUMBER_ID, FILE_PREVIEW_LINES_ID, FILE_PREVIEW_WRAP_ID,
};
use support::file_preview::*;

const LONG_FILE_LINES: usize = 400;
const LONG_FILE_LINE_LEN: usize = 600;
const DRAG_SCROLL_FRAMES: usize = 100;
const EDGE_DRAG_OVERSHOOT: f32 = 140.0;
const LINE_INSET_X: f32 = 4.0;
const LINE_INSET_Y: f32 = 4.0;
const SENTINEL_CLIPBOARD: &str = "clipboard-sentinel-unchanged";

fn copy_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    }
}

fn preview_selection(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
) -> (FilePreviewSelection, Option<String>) {
    with_main_view(visual, window, |view, _window, _cx| {
        let state = view.current_work_panel_state();
        let preview = state
            .active_tab()
            .and_then(|tab| tab.file_preview())
            .expect("active file preview");
        (preview.selection, preview.selected_text())
    })
}

fn line_bounds(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    line_index: usize,
) -> Option<Bounds<Pixels>> {
    with_main_view(visual, window, |view, _window, _cx| {
        view.preview_visible_line_bounds(line_index)
    })
}

fn drag_between(visual: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    visual.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    support::draw(visual);
    visual.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    support::draw(visual);
    visual.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    support::draw(visual);
}

fn click_with_count(visual: &mut VisualTestContext, position: Point<Pixels>, count: usize) {
    visual.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::none(),
        click_count: count,
        first_mouse: false,
    });
    visual.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::none(),
        click_count: count,
    });
    support::draw(visual);
}

fn shift_click(visual: &mut VisualTestContext, position: Point<Pixels>) {
    let modifiers = Modifiers {
        shift: true,
        ..Modifiers::none()
    };
    visual.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers,
        click_count: 1,
        first_mouse: false,
    });
    visual.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers,
        click_count: 1,
    });
    support::draw(visual);
}

fn step_drag_frames(visual: &mut VisualTestContext, frames: usize) {
    for _ in 0..frames {
        let requested = visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
        if requested == 0 {
            break;
        }
    }
    support::draw(visual);
}

fn drain_in_flight_frame(visual: &mut VisualTestContext) {
    let requested = visual.update(|window, cx| window.simulate_next_frame(cx));
    assert!(
        requested <= 1,
        "at most one in-flight drag frame may remain, got {requested}"
    );
    visual.run_until_parked();
}

fn expected_slice(contents: &str, range: (PreviewPoint, PreviewPoint)) -> String {
    let text = raktar_app::file_preview_model::FilePreviewText::new(
        contents.to_string(),
        contents.len() as u64,
        false,
    );
    let mut selection = FilePreviewSelection::new();
    selection.set_range(range.0, range.1, &text);
    selection.selected_text(&text).expect("expected text slice")
}

#[gpui::test]
fn b21_a4_16_a4_06_drag_select_across_wrapped_rows_wrap_on_and_wrap_off(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "sel-wrap", "/work");
    support::activate(&mut visual);
    let line0 = format!("first_word {} tail_end", "segment ".repeat(40));
    let line1 = "你好🚀\tmiddle_word\tline_two";
    let line2 = "third_line_end";
    let contents = format!("{line0}\n{line1}\n{line2}");
    let read = open_preview(&mut visual, window, "src/wrap.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/wrap.txt", &contents, false)),
    );

    let b0 = line_bounds(&mut visual, window, 0).expect("line 0 bounds");
    let b1 = line_bounds(&mut visual, window, 1).expect("line 1 bounds");
    let b2 = line_bounds(&mut visual, window, 2).expect("line 2 bounds");
    let row_height = b2.size.height;
    assert!(
        b0.size.height.as_f32() > row_height.as_f32() * 2.0,
        "line 0 must wrap into multiple rows, got {:?} vs row {:?}",
        b0.size.height,
        row_height
    );

    // Measure wrapped row 0 end by dragging right of its last character.
    drag_between(
        &mut visual,
        point(
            b0.origin.x + px(LINE_INSET_X),
            b0.origin.y + px(LINE_INSET_Y),
        ),
        point(b0.right() + px(40.0), b0.origin.y + px(LINE_INSET_Y)),
    );
    let (sel_row0, _) = preview_selection(&mut visual, window);
    let row0_end_byte = sel_row0.ordered_range().expect("row 0 range").1.byte;
    assert!(row0_end_byte > 0 && row0_end_byte < line0.len());

    // Select across wrapped visual rows inside line 0: no wrap break in copied text.
    let wrap_start = point(
        b0.origin.x + px(LINE_INSET_X),
        b0.origin.y + px(LINE_INSET_Y),
    );
    let wrap_end = point(
        b0.origin.x + px(80.0),
        b0.origin.y + row_height * 2.0 + px(LINE_INSET_Y),
    );
    drag_between(&mut visual, wrap_start, wrap_end);
    let (sel_intra, text_intra) = preview_selection(&mut visual, window);
    let intra_range = sel_intra.ordered_range().expect("intra-line selection");
    assert_eq!(intra_range.0.line, 0);
    assert_eq!(intra_range.1.line, 0);
    assert!(
        intra_range.1.byte > row0_end_byte,
        "wrapped row 2 click must land past row 0 end ({row0_end_byte}), got {}",
        intra_range.1.byte
    );
    let intra_copied = text_intra.expect("intra-line text");
    assert!(!intra_copied.is_empty() && !intra_copied.contains('\n'));
    support::press(&mut visual, copy_key());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(intra_copied)
    );

    // Click right of the last char on short line 2 with wrap on: byte == line2.len().
    drag_between(
        &mut visual,
        point(b2.origin.x + px(LINE_INSET_X), b2.center().y),
        point(b2.origin.x + px(400.0), b2.center().y),
    );
    let (sel_eol_wrap, _) = preview_selection(&mut visual, window);
    assert_eq!(
        sel_eol_wrap.ordered_range().expect("wrap eol range").1,
        PreviewPoint::new(2, line2.len())
    );

    // Select from wrapped row 1 of line 0 across into line 1 with CJK, emoji and tabs.
    let multi_start = point(
        b0.origin.x + px(40.0),
        b0.origin.y + row_height + px(LINE_INSET_Y),
    );
    let multi_end = point(b1.origin.x + px(140.0), b1.origin.y + px(LINE_INSET_Y));
    drag_between(&mut visual, multi_start, multi_end);
    let (sel_wrapped, text_wrapped) = preview_selection(&mut visual, window);
    let range_wrapped = sel_wrapped.ordered_range().expect("multi-line selection");
    assert_eq!(range_wrapped.0.line, 0);
    assert!(
        range_wrapped.0.byte >= row0_end_byte,
        "wrapped row 1 click must land at or after row 0 end ({row0_end_byte}), got {}",
        range_wrapped.0.byte
    );
    assert_eq!(range_wrapped.1.line, 1);
    let expected_wrapped = expected_slice(&contents, range_wrapped);
    assert_eq!(text_wrapped.as_deref(), Some(expected_wrapped.as_str()));
    assert!(expected_wrapped.contains('\n'));
    assert!(expected_wrapped.contains("你好🚀\t"));
    support::press(&mut visual, copy_key());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(expected_wrapped.clone())
    );

    // Toggling word wrap off keeps the exact logical selection intact.
    click_selector(&mut visual, FILE_PREVIEW_WRAP_ID);
    let (sel_after_toggle, text_after_toggle) = preview_selection(&mut visual, window);
    assert_eq!(sel_after_toggle.ordered_range(), Some(range_wrapped));
    assert_eq!(text_after_toggle, Some(expected_wrapped));

    // With wrap off, line 0 collapses to a single unwrapped row and drag across lines 1 and 2 works.
    let b0_plain = line_bounds(&mut visual, window, 0).expect("line 0 plain");
    let b1_plain = line_bounds(&mut visual, window, 1).expect("line 1 plain");
    let b2_plain = line_bounds(&mut visual, window, 2).expect("line 2 plain");
    assert!(
        b0_plain.size.height < b0.size.height,
        "unwrapped line 0 must be shorter than wrapped line 0: plain={:?} wrapped={:?}",
        b0_plain.size.height,
        b0.size.height
    );
    assert!(
        (b0_plain.size.height.as_f32() - b2_plain.size.height.as_f32()).abs() <= 1.0,
        "unwrapped line 0 must match single-row line 2: line0={:?} line2={:?}",
        b0_plain.size.height,
        b2_plain.size.height
    );
    // Click right of the last char on short line 2 with wrap off: byte == line2.len().
    drag_between(
        &mut visual,
        point(b2_plain.origin.x + px(LINE_INSET_X), b2_plain.center().y),
        point(b2_plain.origin.x + px(400.0), b2_plain.center().y),
    );
    let (sel_eol_plain, _) = preview_selection(&mut visual, window);
    assert_eq!(
        sel_eol_plain.ordered_range().expect("plain eol range").1,
        PreviewPoint::new(2, line2.len())
    );

    drag_between(
        &mut visual,
        point(b1_plain.origin.x + px(LINE_INSET_X), b1_plain.center().y),
        point(b2_plain.origin.x + px(60.0), b2_plain.center().y),
    );
    let (sel_plain, text_plain) = preview_selection(&mut visual, window);
    let range_plain = sel_plain.ordered_range().expect("plain selection");
    assert_eq!(range_plain.0.line, 1);
    assert_eq!(range_plain.1.line, 2);
    let expected_plain = expected_slice(&contents, range_plain);
    assert_eq!(text_plain.as_deref(), Some(expected_plain.as_str()));
    assert!(expected_plain.contains("你好🚀\tmiddle_word\tline_two\n"));
    support::press(&mut visual, copy_key());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(expected_plain.clone())
    );

    // Toggling word wrap back on keeps the unwrapped selection intact.
    click_selector(&mut visual, FILE_PREVIEW_WRAP_ID);
    let (sel_restored, text_restored) = preview_selection(&mut visual, window);
    assert_eq!(sel_restored.ordered_range(), Some(range_plain));
    assert_eq!(text_restored, Some(expected_plain));
}

#[gpui::test]
fn b21_a4_16_a4_06_400_long_wrapped_lines_drag_past_bottom_and_top_edges(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "sel-400-wrapped", "/work");
    support::activate(&mut visual);
    let contents = numbered_file(LONG_FILE_LINES, LONG_FILE_LINE_LEN);
    let read = open_preview(&mut visual, window, "docs/long_400.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/long_400.txt", &contents, false)),
    );

    // Prove the 400-line wrapped file has far more content than the window shows.
    assert!(line_bounds(&mut visual, window, 40).is_none());
    let viewport = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview viewport");
    let top_line = line_bounds(&mut visual, window, 1).expect("line 1 visible");
    let start = point(
        top_line.origin.x + px(LINE_INSET_X),
        top_line.origin.y + px(LINE_INSET_Y),
    );
    let below_bottom = point(
        top_line.origin.x + px(24.0),
        viewport.bottom() + px(EDGE_DRAG_OVERSHOOT),
    );

    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    visual.simulate_mouse_move(below_bottom, Some(MouseButton::Left), Modifiers::none());
    step_drag_frames(&mut visual, DRAG_SCROLL_FRAMES);
    visual.simulate_mouse_up(below_bottom, MouseButton::Left, Modifiers::none());
    drain_in_flight_frame(&mut visual);
    support::draw(&mut visual);
    assert_no_frame_request(&mut visual);

    let (down_sel, down_text) = preview_selection(&mut visual, window);
    let down_range = down_sel
        .ordered_range()
        .expect("downward scrolled selection");
    assert_eq!(down_range.0.line, 1);
    assert!(
        down_range.1.line >= 15,
        "drag past bottom edge must scroll and reach new lines, got line {}",
        down_range.1.line
    );
    assert!(
        line_bounds(&mut visual, window, 0).is_none(),
        "list must have scrolled past line 0"
    );
    let expected_down = expected_slice(&contents, down_range);
    assert_eq!(down_text.as_deref(), Some(expected_down.as_str()));
    assert_eq!(
        expected_down.matches('\n').count(),
        down_range.1.line - down_range.0.line
    );
    assert!(expected_down.contains("line 2 "));
    assert!(expected_down.contains("line 10 "));
    support::press(&mut visual, copy_key());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(expected_down)
    );

    // Drag past the top edge from a visible line inside the viewport to scroll back up.
    let (anchor_line, anchor_bounds) = (0..LONG_FILE_LINES)
        .rev()
        .find_map(|index| {
            let bounds = line_bounds(&mut visual, window, index)?;
            let click_y = bounds.origin.y + px(LINE_INSET_Y);
            (bounds.origin.y >= viewport.origin.y && click_y < viewport.bottom())
                .then_some((index, bounds))
        })
        .expect("visible line inside scrolled viewport");
    let up_start = point(
        anchor_bounds.origin.x + px(24.0),
        anchor_bounds.origin.y + px(LINE_INSET_Y),
    );
    let above_top = point(
        anchor_bounds.origin.x + px(24.0),
        viewport.origin.y - px(EDGE_DRAG_OVERSHOOT),
    );
    visual.simulate_mouse_down(up_start, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    visual.simulate_mouse_move(above_top, Some(MouseButton::Left), Modifiers::none());
    step_drag_frames(&mut visual, DRAG_SCROLL_FRAMES);
    visual.simulate_mouse_up(above_top, MouseButton::Left, Modifiers::none());
    drain_in_flight_frame(&mut visual);
    support::draw(&mut visual);
    assert_no_frame_request(&mut visual);

    let (up_sel, up_text) = preview_selection(&mut visual, window);
    let up_range = up_sel.ordered_range().expect("upward scrolled selection");
    assert!(
        up_range.0.line + 5 < anchor_line,
        "drag past top edge must scroll up, got start {} from anchor {}",
        up_range.0.line,
        anchor_line
    );
    let expected_up = expected_slice(&contents, up_range);
    assert_eq!(up_text.as_deref(), Some(expected_up.as_str()));
    support::press(&mut visual, copy_key());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(expected_up)
    );
}

#[gpui::test]
fn b21_a4_16_a4_06_double_click_triple_click_shift_click_clear_and_gutter(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "sel-clicks", "/work");
    support::activate(&mut visual);
    let contents = "alpha beta_word gamma\nsecond_line value\nthird_line end";
    let read = open_preview(&mut visual, window, "src/clicks.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/clicks.txt", contents, false)),
    );

    let b0 = line_bounds(&mut visual, window, 0).expect("line 0");
    let b1 = line_bounds(&mut visual, window, 1).expect("line 1");
    let b2 = line_bounds(&mut visual, window, 2).expect("line 2");

    // Double click selects a word.
    click_with_count(&mut visual, point(b0.origin.x + px(14.0), b0.center().y), 2);
    let (_, word_text) = preview_selection(&mut visual, window);
    assert_eq!(word_text.as_deref(), Some("alpha"));
    support::press(&mut visual, copy_key());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("alpha".to_string())
    );

    // Triple click selects the full line without line number.
    click_with_count(&mut visual, point(b1.origin.x + px(14.0), b1.center().y), 3);
    let (_, line_text) = preview_selection(&mut visual, window);
    assert_eq!(line_text.as_deref(), Some("second_line value"));
    support::press(&mut visual, copy_key());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("second_line value".to_string())
    );

    // Shift and click extends selection across lines.
    shift_click(&mut visual, point(b2.origin.x + px(40.0), b2.center().y));
    let (shifted_sel, shifted_text) = preview_selection(&mut visual, window);
    let shifted_range = shifted_sel.ordered_range().expect("shift-extended range");
    assert_eq!(shifted_range.0.line, 1);
    assert_eq!(shifted_range.1.line, 2);
    let expected_shifted = expected_slice(contents, shifted_range);
    assert_eq!(shifted_text.as_deref(), Some(expected_shifted.as_str()));
    assert!(expected_shifted.starts_with("second_line value\n"));
    support::press(&mut visual, copy_key());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(expected_shifted)
    );

    // Plain click with no drag takes the selection away.
    click_with_count(&mut visual, point(b0.origin.x + px(12.0), b0.center().y), 1);
    let (cleared_sel, cleared_text) = preview_selection(&mut visual, window);
    assert!(!cleared_sel.has_selection());
    assert_eq!(cleared_text, None);

    // Clicking on the line number gutter never starts a selection.
    let gutter = visual
        .debug_bounds(FILE_PREVIEW_LINE_NUMBER_ID)
        .expect("line number gutter");
    drag_between(
        &mut visual,
        gutter.center(),
        point(gutter.center().x, b1.center().y),
    );
    let (gutter_sel, gutter_text) = preview_selection(&mut visual, window);
    assert!(!gutter_sel.has_selection());
    assert_eq!(gutter_text, None);
}

#[gpui::test]
fn b21_a4_16_a4_06_copy_shortcut_needs_focus_and_works_when_truncated(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "sel-focus", "/work");
    support::activate(&mut visual);
    let contents = "truncated_first_line\ntruncated_second_line";
    let read = open_preview(&mut visual, window, "src/big.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("src/big.txt", contents, true)),
    );
    // Copy contents button stays hidden on truncated files (B20/E4/E18).
    assert!(visual.debug_bounds(FILE_PREVIEW_COPY_ID).is_none());

    let b0 = line_bounds(&mut visual, window, 0).expect("line 0");
    triple_click_and_copy(&mut visual, b0, cx, "truncated_first_line");

    // Moving focus outside the preview stops the preview copy shortcut from firing.
    cx.write_to_clipboard(ClipboardItem::new_string(SENTINEL_CLIPBOARD.to_string()));
    with_main_view(&mut visual, window, |view, window, cx| {
        let outside = view.work_panel_toggle_focus().clone();
        window.focus(&outside, cx);
    });
    support::draw(&mut visual);
    support::press(&mut visual, copy_key());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(SENTINEL_CLIPBOARD.to_string())
    );

    // Refocusing the preview text rejects extra modifiers and copies on plain secondary+C.
    with_main_view(&mut visual, window, |view, window, cx| {
        let preview_focus = view
            .work_panel_preview_text_focus()
            .expect("preview text focus");
        window.focus(&preview_focus, cx);
    });
    support::draw(&mut visual);
    let extra_primary = Modifiers {
        control: true,
        platform: true,
        ..Modifiers::none()
    };
    visual.simulate_event(KeyDownEvent {
        keystroke: Keystroke {
            modifiers: extra_primary,
            key: "c".to_string(),
            key_char: None,
        },
        is_held: false,
        prefer_character_input: false,
    });
    let fn_copy = Modifiers {
        control: !cfg!(target_os = "macos"),
        platform: cfg!(target_os = "macos"),
        function: true,
        ..Modifiers::none()
    };
    visual.simulate_event(KeyDownEvent {
        keystroke: Keystroke {
            modifiers: fn_copy,
            key: "c".to_string(),
            key_char: None,
        },
        is_held: false,
        prefer_character_input: false,
    });
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(SENTINEL_CLIPBOARD.to_string())
    );
    support::press(&mut visual, copy_key());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("truncated_first_line".to_string())
    );
}

#[gpui::test]
fn b21_b7_b72_a4_16_a4_06_hide_reopen_and_deactivate_cancel_active_drag(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "sel-cancel-drag", "/work");
    support::activate(&mut visual);
    let contents = numbered_file(LONG_FILE_LINES, LONG_FILE_LINE_LEN);
    let read = open_preview(&mut visual, window, "docs/long_cancel.txt", None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result("docs/long_cancel.txt", &contents, false)),
    );
    support::draw_requested_frames(&mut visual, REQUESTED_FRAME_LIMIT);

    let viewport = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview viewport");
    let line1 = line_bounds(&mut visual, window, 1).expect("line 1");
    let start = point(
        line1.origin.x + px(LINE_INSET_X),
        line1.origin.y + px(LINE_INSET_Y),
    );
    let below_bottom = point(
        line1.origin.x + px(24.0),
        viewport.bottom() + px(EDGE_DRAG_OVERSHOOT),
    );

    // Start dragging past the bottom edge, then hide the panel before mouse-up.
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    visual.simulate_mouse_move(below_bottom, Some(MouseButton::Left), Modifiers::none());
    let (dragging_sel, _) = preview_selection(&mut visual, window);
    assert!(dragging_sel.is_dragging());

    support::press(&mut visual, toggle_key());
    support::draw(&mut visual);
    visual.simulate_mouse_up(below_bottom, MouseButton::Left, Modifiers::none());
    support::draw_requested_frames(&mut visual, REQUESTED_FRAME_LIMIT);

    // Reopening the panel keeps zero active drag and zero requested frames.
    support::press(&mut visual, toggle_key());
    support::draw(&mut visual);
    let reopened_read = preview_read_number(&mut visual, window, "docs/long_cancel.txt");
    apply_result(
        &mut visual,
        window,
        reopened_read,
        Ok(text_result("docs/long_cancel.txt", &contents, false)),
    );
    support::draw_requested_frames(&mut visual, REQUESTED_FRAME_LIMIT);
    let (after_reopen, _) = preview_selection(&mut visual, window);
    assert!(!after_reopen.is_dragging());
    assert_no_frame_request(&mut visual);
    assert!(line_bounds(&mut visual, window, 399).is_none());

    // Starting a drag past the bottom edge and deactivating the window also cancels drag.
    let visible_line = (0..LONG_FILE_LINES)
        .find_map(|index| {
            let bounds = line_bounds(&mut visual, window, index)?;
            let click_y = bounds.origin.y + px(LINE_INSET_Y);
            (bounds.origin.y >= viewport.origin.y && click_y < viewport.bottom()).then_some(bounds)
        })
        .expect("visible line before deactivate");
    let second_start = point(
        visible_line.origin.x + px(LINE_INSET_X),
        visible_line.origin.y + px(LINE_INSET_Y),
    );
    visual.simulate_mouse_down(second_start, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    visual.simulate_mouse_move(below_bottom, Some(MouseButton::Left), Modifiers::none());
    let (before_deactivate, _) = preview_selection(&mut visual, window);
    assert!(before_deactivate.is_dragging());

    visual.deactivate_window();
    support::draw(&mut visual);
    let (after_deactivate, _) = preview_selection(&mut visual, window);
    assert!(!after_deactivate.is_dragging());
    drain_in_flight_frame(&mut visual);
    let (after_tick, _) = preview_selection(&mut visual, window);
    assert_eq!(after_tick, after_deactivate);
    assert_no_frame_request(&mut visual);
    assert!(line_bounds(&mut visual, window, 399).is_none());
}

fn triple_click_and_copy(
    visual: &mut VisualTestContext,
    bounds: Bounds<Pixels>,
    cx: &mut TestAppContext,
    expected: &str,
) {
    click_with_count(
        visual,
        point(bounds.origin.x + px(14.0), bounds.center().y),
        3,
    );
    support::press(visual, copy_key());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(expected.to_string())
    );
}
