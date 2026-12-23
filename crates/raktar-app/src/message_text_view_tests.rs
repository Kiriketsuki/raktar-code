use gpui::{Hsla, Modifiers, TestAppContext, VisualTestContext, point, px, rgb};

use crate::code_tokenizer::{TokenKind, reset_tokenize_calls, tokenize_call_count};
use crate::message_text_model::PARSE_MIN_INTERVAL;
use crate::message_text_view::{MessageTextBlockView, MessageTextView, leaf_highlights};
use crate::theme::{self, Theme};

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

#[gpui::test]
fn p1_render_takes_current_palette_without_new_parse(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(Theme::light()));
    let (view, cx) = cx.add_window_view(|_, cx| {
        MessageTextView::new("`inline`\n\n```rust\nlet x = 1;\n```", false, cx)
    });
    activate(cx);
    draw(cx);
    assert!(!view.read_with(cx, |view, _| view.model().blocks().is_empty()));
    let generation = view.read_with(cx, |view, _| {
        (view.model().generation(), view.model().applied_generation())
    });
    cx.update(|_window, cx| cx.set_global(Theme::dark()));
    draw(cx);
    let after = view.read_with(cx, |view, _| {
        (view.model().generation(), view.model().applied_generation())
    });
    assert_eq!(after, generation);
    let dark = cx.update(|_window, cx| theme::palette_for(cx));
    let (inline, code) = view.read_with(cx, |view, _| {
        (
            view.model().prepared().leaf(0).cloned(),
            view.model().prepared().leaf(1).cloned(),
        )
    });
    let inline = inline.expect("inline leaf");
    let code = code.expect("code leaf");
    let plain = leaf_highlights(&inline, None, dark);
    assert!(plain.iter().any(|(range, style)| {
        range.start == 0 && style.background_color == Some(rgb(dark.code_background).into())
    }));
    let selected = leaf_highlights(&inline, Some(0..6), dark);
    assert!(selected.iter().any(|(range, style)| {
        range.start == 0 && style.background_color == Some(rgb(dark.selection_background).into())
    }));
    let keyword: Hsla = rgb(theme::code_color(dark, TokenKind::Keyword)).into();
    let code_runs = leaf_highlights(&code, None, dark);
    assert!(
        code_runs
            .iter()
            .any(|(_, style)| style.color == Some(keyword))
    );
}

#[gpui::test]
fn f3_handles_walk_once_per_parse(cx: &mut TestAppContext) {
    let text = "```rust\nlet a = 1;\n```\n\n```rust\nlet b = 2;\n```";
    let (view, cx) = cx.add_window_view(|_, cx| MessageTextView::new(text, false, cx));
    activate(cx);
    draw(cx);
    let walks = view.read_with(cx, |view, _| view.handle_walk_count());
    assert_eq!(walks, 1);
    draw(cx);
    draw(cx);
    let (_block, block_cx) =
        cx.add_window_view(|_, cx| MessageTextBlockView::new(view.clone(), 0, cx));
    activate(block_cx);
    draw(block_cx);
    draw(block_cx);
    assert_eq!(
        view.read_with(cx, |view, _| view.handle_walk_count()),
        walks
    );
    view.update(cx, |view, cx| {
        view.set_text("```rust\nlet c = 3;\n```", cx);
    });
    cx.executor().advance_clock(PARSE_MIN_INTERVAL);
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        view.read_with(cx, |view, _| view.handle_walk_count()),
        walks + 1
    );
}
