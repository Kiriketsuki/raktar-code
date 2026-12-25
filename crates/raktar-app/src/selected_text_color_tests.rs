//! Compares selected text colours across conversation, notice, file preview and text field.

use std::ops::Range;

use gpui::{
    AppContext, Entity, EntityInputHandler, HighlightStyle, Hsla, TestAppContext,
    VisualTestContext, rgb,
};

use crate::code_tokenizer::TokenKind;
use crate::file_preview_geometry::build_line_highlights;
use crate::file_preview_model::PreviewToken;
use crate::message_text_inline::push_styled_range;
use crate::notice_copy::selection_highlights;
use crate::open_parts_state::OpenPartsState;
use crate::text_field::{TextConfig, TextFieldProps, TextFieldView, TextModel};
use crate::theme::{self, DARK_PALETTE, LIGHT_PALETTE, Palette, Theme};
use crate::timeline_view::merge_selection_highlights;

const SAMPLE_TEXT: &str = "Selected text";
const SAMPLE_SELECTION: Range<usize> = 0..8;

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

fn message_selection_color(palette: Palette) -> Option<Hsla> {
    let mut runs = Vec::new();
    push_styled_range(
        &mut runs,
        0..SAMPLE_TEXT.len(),
        HighlightStyle::default(),
        Some(&SAMPLE_SELECTION),
        palette,
    );
    runs.into_iter()
        .find(|(range, _)| *range == SAMPLE_SELECTION)
        .and_then(|(_, style)| style.background_color)
}

fn timeline_block_selection_color(palette: Palette) -> Option<Hsla> {
    let highlights = merge_selection_highlights(
        SAMPLE_TEXT.len(),
        Vec::new(),
        Some(SAMPLE_SELECTION),
        palette,
    );
    highlights
        .into_iter()
        .find(|(range, _)| *range == SAMPLE_SELECTION)
        .and_then(|(_, style)| style.background_color)
}

fn notice_selection_color(palette: Palette) -> Option<Hsla> {
    selection_highlights(SAMPLE_TEXT, Some(SAMPLE_SELECTION), palette)
        .into_iter()
        .find(|(range, _)| *range == SAMPLE_SELECTION)
        .and_then(|(_, style)| style.background_color)
}

fn file_preview_selection_color(palette: Palette) -> Option<Hsla> {
    let tokens = [PreviewToken {
        text: SAMPLE_TEXT.to_string(),
        kind: TokenKind::Plain,
    }];
    let (_, highlights) = build_line_highlights(&tokens, Some(SAMPLE_SELECTION), palette);
    highlights
        .into_iter()
        .find(|(range, _)| *range == SAMPLE_SELECTION)
        .and_then(|(_, style)| style.background_color)
}

fn text_field_selection_color(cx: &mut TestAppContext, active_theme: Theme) -> Option<Hsla> {
    cx.update(|cx| cx.set_global(active_theme));
    let parts = cx.update(|cx| cx.new(|_| OpenPartsState::new()));
    let model = TextModel::new(TextConfig::single_line()).set_value(SAMPLE_TEXT, 0);
    let props = TextFieldProps::new("Sample");
    let (field, window): (Entity<TextFieldView>, &mut VisualTestContext) =
        cx.add_window_view(move |window, cx| TextFieldView::new(window, cx, parts, model, props));
    activate(window);
    draw(window);
    field.update_in(window, |view, window, cx| {
        view.set_selected_text_range(SAMPLE_SELECTION, window, cx);
    });
    draw(window);
    field.read_with(window, |view, _| view.paint_marks().selection_color)
}

#[gpui::test]
fn selected_text_colour_matches_in_all_four_places_for_both_palettes(cx: &mut TestAppContext) {
    for active_theme in [Theme::light(), Theme::dark()] {
        let palette = active_theme.palette;
        let expected = theme::selected_text_background(palette);
        let row_background = Hsla::from(rgb(palette.selection_background));
        assert_ne!(expected, row_background);
        assert_eq!(message_selection_color(palette), Some(expected));
        assert_eq!(timeline_block_selection_color(palette), Some(expected));
        assert_eq!(notice_selection_color(palette), Some(expected));
        assert_eq!(file_preview_selection_color(palette), Some(expected));
        assert_eq!(text_field_selection_color(cx, active_theme), Some(expected));
    }
    assert_ne!(
        theme::selected_text_background(LIGHT_PALETTE),
        theme::selected_text_background(DARK_PALETTE)
    );
}
