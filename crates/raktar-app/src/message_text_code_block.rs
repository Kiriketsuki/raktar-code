//! Code block rendering for the message text view.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, FocusHandle, MouseButton, Role, SharedString,
    Stateful, StyledText, Toggled, Window, div, px, rgb,
};

use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::message_text_inline::{leaf_highlights, selectable_text};
use crate::message_text_parser::CodeBlock;
use crate::message_text_texts as texts;
use crate::message_text_view::{MessageTextView, RenderState};
use crate::nested_wheel_view::apply_horizontal_wheel;
use crate::theme::{self, Palette};

pub(crate) fn render_code_block(
    code: &CodeBlock,
    block_id: usize,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let title = code.title.clone().unwrap_or_else(|| code.language.clone());
    let Some(leaf) = state.prepared.leaf(block_id) else {
        return div().into_any_element();
    };
    let header = render_code_header(block_id, title.clone(), leaf.text.clone(), state, cx);
    let body = render_code_body(block_id, leaf, state, cx);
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

fn render_code_body(
    block_id: usize,
    leaf: &crate::message_text_prepared::PreparedLeaf,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> Stateful<Div> {
    let highlights = leaf_highlights(
        leaf,
        state.selection_range(block_id, &leaf.text),
        state.palette,
    );
    let styled = StyledText::new(SharedString::from(leaf.text.clone())).with_highlights(highlights);
    let text_element = selectable_text(
        styled,
        leaf.text.clone(),
        block_id,
        state.selection_host,
        cx,
    );
    let wrap = state.model.wrap_enabled(block_id);
    let mut body = div()
        .id(("message-text-code-body", block_id))
        .debug_selector(move || format!("message-text-code-body-{block_id}"))
        .flex()
        .flex_col()
        .w_full()
        .items_stretch()
        .px(px(theme::CONTROL_PADDING_X))
        .py(px(theme::CONTROL_PADDING_Y))
        .font(theme::code_font(cx))
        .overflow_x_scroll()
        .child(text_element);
    if !wrap {
        body = body.items_start().whitespace_nowrap();
    }
    if let Some(controls) = state.controls.get(&block_id) {
        body = apply_horizontal_wheel(body, &controls.scroll);
    }
    body
}

fn render_code_header(
    block_id: usize,
    title: String,
    copy_text: Arc<str>,
    state: &RenderState,
    cx: &mut Context<MessageTextView>,
) -> AnyElement {
    let palette = state.palette;
    let wrap = state.model.wrap_enabled(block_id);
    let copied = state.model.is_copied(block_id, state.now);
    let buttons = code_buttons(block_id, copy_text, wrap, copied, state, cx);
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
    block_id: usize,
    copy_text: Arc<str>,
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
        state.focus_origin,
        wrap_click,
    );
    let copy_click = cx.listener(move |this, _: &ClickEvent, _window, cx| {
        this.copy_code(block_id, copy_text.as_ref().to_string(), cx);
    });
    let copy_button = control_button(
        ("message-text-copy", block_id),
        &controls.copy,
        texts::copy_control_label(copied),
        texts::copy_label(copied).to_string(),
        None,
        state.palette,
        state.focus_origin,
        copy_click,
    );
    buttons.child(wrap_button).child(copy_button)
}

#[allow(clippy::too_many_arguments)]
fn control_button(
    id: (&'static str, usize),
    focus: &FocusHandle,
    aria_label: &'static str,
    visible: String,
    toggled: Option<bool>,
    palette: Palette,
    focus_origin: FocusOrigin,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (prefix, block_id) = id;
    let mut button = div()
        .id(id)
        .debug_selector(move || format!("{prefix}-{block_id}"))
        .role(Role::Button)
        .aria_label(aria_label)
        .px(px(theme::CONTROL_PADDING_X))
        .py(px(theme::CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(palette.border))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(on_click)
        .child(visible);
    if let Some(toggled) = toggled {
        button = button.aria_toggled(Toggled::from(toggled));
    }
    apply_control_look(
        button,
        Some(focus),
        ControlLook::button(palette, focus_origin, true),
    )
}
