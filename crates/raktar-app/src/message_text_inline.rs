//! Inline link, path reference and target hint rendering for the message text view.

use std::ops::Range;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, Div, FocusHandle, FontStyle, FontWeight, HighlightStyle, Role,
    SharedString, Stateful, StrikethroughStyle, StyledText, div, px, rgb,
};

use crate::control_look::{ControlLook, apply_control_look};
use crate::message_text_prepared::{
    PreparedLeaf, PreparedLinkTarget, PreparedPart, PreparedRun, RunStyle,
};
use crate::message_text_view::{MessageTextView, RenderState};
use crate::theme::{self, Palette};

pub(crate) fn render_inline_leaf(
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let Some(leaf) = state.prepared.leaf(block_id) else {
        return div().into_any_element();
    };
    if !leaf.has_links {
        return crate::message_text_view::render_selectable_inline(block_id, state, cx);
    }
    let children: Vec<AnyElement> = leaf
        .parts
        .iter()
        .enumerate()
        .map(|(part_index, part)| render_part(block_id, part_index, part, state, cx))
        .collect();
    div()
        .id(("message-text-inline-flow", block_id))
        .flex()
        .flex_wrap()
        .items_center()
        .w_full()
        .children(children)
        .into_any_element()
}

pub(crate) fn render_link_hint(hint: &str, palette: Palette) -> Stateful<Div> {
    let text: SharedString = hint.to_string().into();
    div()
        .id("message-text-link-hint")
        .debug_selector(|| "message-text-link-hint".to_string())
        .role(Role::Tooltip)
        .aria_label(text.clone())
        .max_w(px(theme::LINK_HINT_MAX_WIDTH))
        .px(px(theme::CONTROL_PADDING_X))
        .py(px(theme::CONTROL_PADDING_Y))
        .bg(rgb(palette.panel))
        .border_1()
        .border_color(rgb(palette.border))
        .rounded_sm()
        .text_size(px(theme::TEXT_SIZE_BODY))
        .text_color(rgb(palette.foreground))
        .truncate()
        .child(text)
}

fn render_part(
    block_id: usize,
    part_index: usize,
    part: &PreparedPart,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    match part {
        PreparedPart::Text { text, runs } => {
            render_text_piece(block_id, part_index, text, runs, state.palette)
        }
        PreparedPart::Link {
            link_id,
            text,
            style,
            target,
        } => render_link_piece(*link_id, text, *style, target, state, cx),
    }
}

fn render_text_piece(
    block_id: usize,
    part_index: usize,
    text: &Arc<str>,
    runs: &[PreparedRun],
    palette: Palette,
) -> AnyElement {
    let mut highlights = Vec::new();
    for run in runs {
        push_styled_range(
            &mut highlights,
            run.range.clone(),
            run_highlight(run.style, palette),
            None,
            palette,
        );
    }
    let label = SharedString::from(text.clone());
    let styled = StyledText::new(label.clone()).with_highlights(highlights);
    div()
        .id(format!("message-text-part-{block_id}-{part_index}"))
        .role(Role::Label)
        .aria_value(label)
        .max_w_full()
        .child(styled)
        .into_any_element()
}

fn render_link_piece(
    link_id: usize,
    text: &Arc<str>,
    style: RunStyle,
    target: &PreparedLinkTarget,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let hint = SharedString::from(target.hint().clone());
    let label = SharedString::from(text.clone());
    let focus: Option<&FocusHandle> = state.link_focuses.get(&link_id);
    let mut element = div()
        .id(("message-text-link", link_id))
        .debug_selector(move || format!("message-text-link-{link_id}"))
        .role(Role::Link)
        .aria_label(label.clone())
        .aria_description(hint)
        .text_color(rgb(state.palette.accent))
        .underline()
        .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
            this.set_hovered_link(link_id, *hovered, cx);
        }));
    if style.code || matches!(target, PreparedLinkTarget::Path { .. }) {
        element = element
            .px(px(theme::LINK_PILL_PADDING_X))
            .rounded(px(theme::LINK_PILL_RADIUS))
            .bg(rgb(state.palette.code_background));
    }
    if style.code {
        element = element.font(theme::code_font());
    }
    let click_target = target.clone();
    element = element
        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
            this.activate_link_target(&click_target, cx);
        }))
        .child(label);
    apply_control_look(
        element,
        focus,
        ControlLook::link(state.palette, state.focus_origin, true),
    )
    .into_any_element()
}

pub(crate) fn leaf_highlights(
    leaf: &PreparedLeaf,
    selection: Option<Range<usize>>,
    palette: Palette,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut runs = Vec::new();
    for run in &leaf.runs {
        push_styled_range(
            &mut runs,
            run.range.clone(),
            run_highlight(run.style, palette),
            selection.as_ref(),
            palette,
        );
    }
    runs
}

pub(crate) fn run_highlight(style: RunStyle, palette: Palette) -> HighlightStyle {
    let mut highlight = HighlightStyle::default();
    if let Some(kind) = style.token {
        highlight.color = Some(rgb(theme::code_color(palette, kind)).into());
    }
    if style.code {
        highlight.background_color = Some(rgb(palette.code_background).into());
    }
    if style.bold {
        highlight.font_weight = Some(FontWeight::BOLD);
    }
    if style.italic {
        highlight.font_style = Some(FontStyle::Italic);
    }
    if style.strikethrough {
        highlight.strikethrough = Some(StrikethroughStyle {
            thickness: px(theme::STRIKETHROUGH_THICKNESS),
            color: None,
        });
    }
    highlight
}

pub(crate) fn push_styled_range(
    runs: &mut Vec<(Range<usize>, HighlightStyle)>,
    range: Range<usize>,
    highlight: HighlightStyle,
    selection: Option<&Range<usize>>,
    palette: Palette,
) {
    let Some(selection) = selection else {
        push_plain_range(runs, range, highlight);
        return;
    };
    if range.end <= selection.start || range.start >= selection.end {
        push_plain_range(runs, range, highlight);
        return;
    }
    let selected_start = range.start.max(selection.start);
    let selected_end = range.end.min(selection.end);
    if range.start < selected_start {
        push_plain_range(runs, range.start..selected_start, highlight);
    }
    let mut selected = highlight;
    selected.background_color = Some(rgb(palette.selection_background).into());
    if selected_start < selected_end {
        runs.push((selected_start..selected_end, selected));
    }
    if selected_end < range.end {
        push_plain_range(runs, selected_end..range.end, highlight);
    }
}

fn push_plain_range(
    runs: &mut Vec<(Range<usize>, HighlightStyle)>,
    range: Range<usize>,
    highlight: HighlightStyle,
) {
    if range.start < range.end && highlight != HighlightStyle::default() {
        runs.push((range, highlight));
    }
}
