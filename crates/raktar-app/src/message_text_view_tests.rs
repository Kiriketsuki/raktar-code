use gpui::{Modifiers, TestAppContext, VisualTestContext, point, px};

use crate::code_tokenizer::{reset_tokenize_calls, tokenize_call_count};
use crate::message_text_view::{MessageTextBlockView, MessageTextView};

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn activate(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
}

#[gpui::test]
fn m3_mouse_move_without_button_does_not_render(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        MessageTextView::new("```rust\nlet x = 1;\n```\n\nbody", false, cx)
    });
    activate(cx);
    draw(cx);
    let before = view.read_with(cx, |view, _| view.render_count());
    cx.simulate_mouse_move(point(px(10.0), px(10.0)), None, Modifiers::none());
    cx.run_until_parked();
    let after = view.read_with(cx, |view, _| view.render_count());
    assert_eq!(before, after);
}

#[gpui::test]
fn m3_render_causes_no_tokenize_call(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        MessageTextView::new("```rust\nlet x = 1;\n```\n\nbody", false, cx)
    });
    activate(cx);
    draw(cx);
    assert!(!view.read_with(cx, |view, _| view.model().blocks().is_empty()));
    reset_tokenize_calls();
    draw(cx);
    assert_eq!(tokenize_call_count(), 0);
}

#[gpui::test]
fn m4_block_view_shows_only_one_top_level_block(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| MessageTextView::new("first\n\nsecond", false, cx));
    activate(cx);
    draw(cx);
    assert_eq!(
        view.read_with(cx, |view, _| view.top_level_block_count()),
        2
    );
    let (_block, cx) = cx.add_window_view(|_, cx| MessageTextBlockView::new(view.clone(), 1, cx));
    activate(cx);
    cx.simulate_accessibility_activation();
    draw(cx);
    let tree = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default();
    assert!(tree.contains("second"));
    assert!(!tree.contains("first"));
}
