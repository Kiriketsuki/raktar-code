//! Code block rendering for the message text view.

use std::ops::Range;

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, FocusHandle, HighlightStyle, Role, Stateful,
    Toggled, Window, div, px, rgb,
};

use crate::code_tokenizer::{CodeState, TokenKind, language_from_info, tokenize_line};
use crate::message_text_parser::CodeBlock;
use crate::message_text_texts as texts;
use crate::message_text_view::{MessageTextView, RenderState, push_styled_range, selectable_text};
use crate::theme::{self, Palette};

pub(crate) fn render_code_block(
    code: &CodeBlock,
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let title = code.title.clone().unwrap_or_else(|| code.language.clone());
    let header = render_code_header(code, block_id, title.clone(), state, cx);
    let (text, highlights) =
        code_highlights(code, state.model.selection_range(block_id), state.palette);
    let styled = StyledText::new(text.clone()).with_highlights(highlights);
    let text_element = selectable_text(styled, text, block_id, cx);
    let wrap = state.model.wrap_enabled(block_id);
    let mut body = div()
        .id(("message-text-code-body", block_id))
        .flex()
        .flex_col()
        .w_full()
        .items_stretch()
        .px(px(theme::CONTROL_PADDING_X))
        .py(px(theme::CONTROL_PADDING_Y))
        .overflow_x_scroll()
        .child(text_element);
    if !wrap {
        body = body.items_start().whitespace_nowrap();
    }
    div()
        .id(("message-text-code", block_id))
        .role(Role::Code)
        .aria_label(title)
        .flex()
        .flex_col()
        .w_full()
        .border_1()
        .border_color(rgb(state.palette.border))
        .bg(rgb(state.palette.code_background))
        .child(header)
        .child(body)
        .into_any_element()
}

fn render_code_header(
    code: &CodeBlock,
    block_id: usize,
    title: String,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let palette = state.palette;
    let wrap = state.model.wrap_enabled(block_id);
    let copied = state.model.is_copied(block_id, state.now);
    let buttons = code_buttons(code, block_id, wrap, copied, state, cx);
    div()
        .flex()
        .items_center()
        .justify_between()
        .w_full()
        .px(px(theme::CONTROL_PADDING_X))
        .py(px(theme::CONTROL_PADDING_Y))
        .bg(rgb(palette.sidebar))
        .child(div().text_color(rgb(palette.muted_foreground)).child(title))
        .child(buttons)
        .into_any_element()
}

fn code_buttons(
    code: &CodeBlock,
    block_id: usize,
    wrap: bool,
    copied: bool,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> Div {
    let buttons = div().flex().items_center().gap(px(theme::CONTENT_GAP));
    let Some(controls) = state.controls.get(&block_id) else {
        return buttons;
    };
    let wrap_click =
        cx.listener(move |this, _: &ClickEvent, _window, cx| this.toggle_wrap(block_id, cx));
    let wrap_button = control_button(
        ("message-text-wrap", block_id),
        &controls.wrap,
        texts::WRAP_CONTROL_LABEL,
        texts::wrap_label(wrap).to_string(),
        Some(wrap),
        state.palette,
        wrap_click,
    );
    let copy_text = code.copy_text().to_string();
    let copy_click = cx.listener(move |this, _: &ClickEvent, _window, cx| {
        this.copy_code(block_id, copy_text.clone(), cx);
    });
    let copy_button = control_button(
        ("message-text-copy", block_id),
        &controls.copy,
        texts::copy_control_label(copied),
        texts::copy_label(copied).to_string(),
        None,
        state.palette,
        copy_click,
    );
    buttons.child(wrap_button).child(copy_button)
}

fn control_button(
    id: (&'static str, usize),
    focus: &FocusHandle,
    aria_label: &'static str,
    visible: String,
    toggled: Option<bool>,
    palette: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (prefix, block_id) = id;
    let mut button = div()
        .id(id)
        .debug_selector(move || format!("{prefix}-{block_id}"))
        .role(Role::Button)
        .aria_label(aria_label)
        .track_focus(focus)
        .tab_stop(true)
        .px(px(theme::CONTROL_PADDING_X))
        .py(px(theme::CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(palette.border))
        .on_click(on_click)
        .child(visible);
    if let Some(toggled) = toggled {
        button = button.aria_toggled(Toggled::from(toggled));
    }
    button
}

fn code_highlights(
    block: &CodeBlock,
    selection: Option<Range<usize>>,
    palette: Palette,
) -> (String, Vec<(Range<usize>, HighlightStyle)>) {
    let code = block.copy_text();
    let language = language_from_info(&block.language);
    let mut state = CodeState::default();
    let mut text = String::new();
    let mut runs = Vec::new();
    let mut first = true;
    for line in code.split('\n') {
        if !first {
            text.push('\n');
        }
        first = false;
        let line_start = text.len();
        let (tokens, next_state) = tokenize_line(language, line, state);
        state = next_state;
        let mut offset = 0usize;
        for token in &tokens {
            let start = line_start + offset;
            let end = start + token.text.len();
            offset = offset.saturating_add(token.text.len());
            if start < end {
                push_styled_range(
                    &mut runs,
                    start..end,
                    token_highlight(token.kind, palette),
                    selection.as_ref(),
                    palette,
                );
            }
        }
        text.push_str(line);
    }
    (text, runs)
}

fn token_highlight(kind: TokenKind, palette: Palette) -> HighlightStyle {
    HighlightStyle {
        color: Some(rgb(theme::code_color(palette, kind)).into()),
        ..HighlightStyle::default()
    }
}
