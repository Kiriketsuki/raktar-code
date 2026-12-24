//! Shared box shell of approval scroll boxes.

use gpui::prelude::*;
use gpui::{Div, Role, SharedString, Stateful, div, px, rgb};

use crate::approval_card_view::CachedApprovalText;
use crate::theme::{TEXT_SIZE_BODY, code_font};
use crate::timeline_row_view::RenderContext;

pub(crate) fn box_shell(
    selector: String,
    cached: &CachedApprovalText,
    context: &RenderContext,
    code: bool,
) -> Stateful<Div> {
    let aria = SharedString::from(cached.display.text.as_str());
    let debug = selector.clone();
    let shell = div()
        .id(selector)
        .debug_selector(move || debug.clone())
        .role(Role::Label)
        .aria_label(aria)
        .relative()
        .w_full()
        .border_1()
        .border_color(rgb(context.theme.palette.border))
        .bg(rgb(context.theme.palette.code_background))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(context.theme.palette.foreground));
    if code { shell.font(code_font()) } else { shell }
}
