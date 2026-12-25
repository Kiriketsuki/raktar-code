//! Inline link, path reference and target hint rendering for the message text view.

use std::ops::Range;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, Div, FocusHandle, FontStyle, FontWeight, HighlightStyle,
    MouseButton, MouseDownEvent, MouseMoveEvent, Role, SharedString, Stateful, StrikethroughStyle,
    StyledText, div, px, rgb,
};

use crate::a11y_label::as_accessible_label;
use crate::control_look::{ControlLook, apply_control_look, apply_selectable_text_cursor};
use crate::message_text_prepared::{
    PreparedLeaf, PreparedLinkTarget, PreparedPart, PreparedRun, RunStyle,
};
use crate::message_text_view::{MessageTextView, RenderState};
use crate::theme::{self, Palette};
use crate::timeline_view::MessageSelectionHost;

pub(crate) fn render_inline_leaf(
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let Some(leaf) = state.prepared.leaf(block_id) else {
        return div().into_any_element();
    };
    if !leaf.has_links {
        return render_selectable_inline(block_id, state, cx);
    }
    let children: Vec<AnyElement> = leaf
        .parts
        .iter()
        .enumerate()
        .map(|(part_index, part)| render_part(block_id, part_index, &leaf.text, part, state, cx))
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
    leaf_text: &Arc<str>,
    part: &PreparedPart,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    match part {
        PreparedPart::Text {
            byte_offset,
            text,
            runs,
        } => {
            let piece = TextPieceRef {
                block_id,
                part_index,
                byte_offset: *byte_offset,
                leaf_text,
                text,
                runs,
            };
            render_text_piece(piece, state, cx)
        }
        PreparedPart::Link {
            link_id,
            byte_offset,
            text,
            style,
            target,
        } => render_link_piece(
            LinkPieceRef {
                block_id,
                link_id: *link_id,
                byte_offset: *byte_offset,
                leaf_text,
                text,
                style: *style,
                target,
            },
            state,
            cx,
        ),
    }
}

struct TextPieceRef<'a> {
    block_id: usize,
    part_index: usize,
    byte_offset: usize,
    leaf_text: &'a Arc<str>,
    text: &'a Arc<str>,
    runs: &'a [PreparedRun],
}

fn render_text_piece(
    piece: TextPieceRef<'_>,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let selection = shifted_selection(
        state.selection_range(piece.block_id, piece.leaf_text),
        piece.byte_offset,
        piece.text.len(),
    );
    let highlights = piece_highlights(piece.runs, selection.as_ref(), state.palette);
    let label = SharedString::from(piece.text.clone());
    let styled = StyledText::new(label.clone()).with_highlights(highlights);
    let layout = styled.layout().clone();
    let block_id = piece.block_id;
    let part_index = piece.part_index;
    let mut base = div()
        .id(format!("message-text-part-{block_id}-{part_index}"))
        .debug_selector(move || format!("message-text-part-{block_id}-{part_index}"))
        .max_w_full()
        .child(styled);
    if !label.is_empty() {
        base = as_accessible_label(base, label);
    }
    if let Some(host) = state.selection_host.cloned() {
        let prepaint_layout = layout.clone();
        let prepaint_text = piece.leaf_text.clone();
        let piece_offset = piece.byte_offset;
        let piece_len = piece.text.len();
        base = base.on_children_prepainted(move |bounds, _window, _cx| {
            if let Some(child_bounds) = bounds.first().copied() {
                host.record_piece(
                    block_id,
                    piece_offset,
                    piece_len,
                    &prepaint_text,
                    child_bounds,
                    prepaint_layout.clone(),
                );
            }
        });
    }
    let interactive = attach_piece_selection(
        base,
        layout,
        block_id,
        piece.byte_offset,
        piece.leaf_text.clone(),
        cx,
    );
    apply_selectable_text_cursor(interactive).into_any_element()
}

fn piece_highlights(
    runs: &[PreparedRun],
    selection: Option<&Range<usize>>,
    palette: Palette,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut highlights = Vec::new();
    for run in runs {
        push_styled_range(
            &mut highlights,
            run.range.clone(),
            run_highlight(run.style, palette),
            selection,
            palette,
        );
    }
    highlights
}

fn attach_piece_selection(
    element: Stateful<Div>,
    layout: gpui::TextLayout,
    block_id: usize,
    byte_offset: usize,
    leaf_text: Arc<str>,
    cx: &mut Context<MessageTextView>,
) -> Stateful<Div> {
    let down_layout = layout.clone();
    let down_text = leaf_text.clone();
    element
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                let index = match down_layout.index_for_position(event.position) {
                    Ok(index) | Err(index) => index,
                };
                this.begin_text_selection(
                    block_id,
                    byte_offset.saturating_add(index),
                    &down_text,
                    event,
                    window,
                    cx,
                );
            }),
        )
        .on_mouse_move(
            cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    return;
                }
                let index = match layout.index_for_position(event.position) {
                    Ok(index) | Err(index) => index,
                };
                this.extend_text_selection(
                    block_id,
                    byte_offset.saturating_add(index),
                    &leaf_text,
                    cx,
                );
            }),
        )
}

fn shifted_selection(
    selection: Option<Range<usize>>,
    byte_offset: usize,
    len: usize,
) -> Option<Range<usize>> {
    let range = selection?;
    let end = byte_offset.saturating_add(len);
    let start = range.start.max(byte_offset);
    let clamped_end = range.end.min(end);
    (start < clamped_end).then(|| (start - byte_offset)..(clamped_end - byte_offset))
}

struct LinkPieceRef<'a> {
    block_id: usize,
    link_id: usize,
    byte_offset: usize,
    leaf_text: &'a Arc<str>,
    text: &'a Arc<str>,
    style: RunStyle,
    target: &'a PreparedLinkTarget,
}

fn render_link_piece(
    piece: LinkPieceRef<'_>,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let link_id = piece.link_id;
    let hint = SharedString::from(piece.target.hint().clone());
    let label = SharedString::from(piece.text.clone());
    let focus: Option<&FocusHandle> = state.link_focuses.get(&link_id);
    let highlights = link_selection_highlights(&piece, state);
    let styled = StyledText::new(label.clone()).with_highlights(highlights);
    let layout = styled.layout().clone();
    let mut element = div()
        .id(("message-text-link", link_id))
        .debug_selector(move || format!("message-text-link-{link_id}"))
        .role(Role::Link)
        .aria_label(label)
        .aria_description(hint)
        .text_color(rgb(state.palette.accent))
        .underline()
        .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
            this.set_hovered_link(link_id, *hovered, cx);
        }));
    element = attach_piece_prepaint(
        element,
        state.selection_host,
        piece.block_id,
        piece.byte_offset,
        piece.text.len(),
        piece.leaf_text,
        layout,
    );
    if piece.style.code || matches!(piece.target, PreparedLinkTarget::Path { .. }) {
        element = element
            .px(px(theme::LINK_PILL_PADDING_X))
            .rounded(px(theme::LINK_PILL_RADIUS))
            .bg(rgb(state.palette.code_background));
    }
    if piece.style.code {
        element = element.font(theme::code_font());
    }
    let click_target = piece.target.clone();
    element = element
        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
            this.activate_link_target(&click_target, cx);
        }))
        .child(styled);
    apply_control_look(
        element,
        focus,
        ControlLook::link(state.palette, state.focus_origin, true),
    )
    .into_any_element()
}

fn link_selection_highlights(
    piece: &LinkPieceRef<'_>,
    state: &RenderState,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let selection = shifted_selection(
        state.selection_range(piece.block_id, piece.leaf_text),
        piece.byte_offset,
        piece.text.len(),
    );
    let mut highlights = Vec::new();
    if let Some(range) = selection {
        push_styled_range(
            &mut highlights,
            0..piece.text.len(),
            HighlightStyle::default(),
            Some(&range),
            state.palette,
        );
    }
    highlights
}

fn attach_piece_prepaint(
    element: Stateful<Div>,
    host: Option<&MessageSelectionHost>,
    block_id: usize,
    piece_offset: usize,
    piece_len: usize,
    leaf_text: &Arc<str>,
    layout: gpui::TextLayout,
) -> Stateful<Div> {
    let Some(host) = host.cloned() else {
        return element;
    };
    let prepaint_text = leaf_text.clone();
    element.on_children_prepainted(move |bounds, _window, _cx| {
        if let Some(child_bounds) = bounds.first().copied() {
            host.record_piece(
                block_id,
                piece_offset,
                piece_len,
                &prepaint_text,
                child_bounds,
                layout.clone(),
            );
        }
    })
}

pub(crate) fn render_selectable_inline(
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let Some(leaf) = state.prepared.leaf(block_id) else {
        return div().into_any_element();
    };
    let highlights = leaf_highlights(
        leaf,
        state.selection_range(block_id, &leaf.text),
        state.palette,
    );
    let styled = StyledText::new(SharedString::from(leaf.text.clone())).with_highlights(highlights);
    selectable_text(
        styled,
        leaf.text.clone(),
        block_id,
        state.selection_host,
        cx,
    )
    .into_any_element()
}

pub(crate) fn selectable_text(
    styled: StyledText,
    full_text: Arc<str>,
    block_id: usize,
    host: Option<&MessageSelectionHost>,
    cx: &mut Context<MessageTextView>,
) -> Stateful<Div> {
    let down_layout = styled.layout().clone();
    let move_layout = styled.layout().clone();
    let prepaint_layout = styled.layout().clone();
    let down_text = full_text.clone();
    let move_text = full_text.clone();
    let label = SharedString::from(full_text.clone());
    let mut element = div()
        .id(("message-text-selectable", block_id))
        .debug_selector(move || format!("message-text-selectable-{block_id}"));
    if !label.is_empty() {
        element = as_accessible_label(element, label);
    }
    element = attach_piece_prepaint(
        element,
        host,
        block_id,
        0,
        full_text.len(),
        &full_text,
        prepaint_layout,
    );
    let element = element
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                let index = match down_layout.index_for_position(event.position) {
                    Ok(index) | Err(index) => index,
                };
                this.begin_text_selection(block_id, index, &down_text, event, window, cx);
            }),
        )
        .on_mouse_move(
            cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    return;
                }
                let index = match move_layout.index_for_position(event.position) {
                    Ok(index) | Err(index) => index,
                };
                this.extend_text_selection(block_id, index, &move_text, cx);
            }),
        )
        .child(styled);
    apply_selectable_text_cursor(element)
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
