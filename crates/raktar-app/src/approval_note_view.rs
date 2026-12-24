//! GPUI render helper for the composer approval note of spec 12 B23.

use gpui::prelude::*;
use gpui::{Div, Role, Stateful, div, px, rgb};

use crate::approval_decline_texts;
use crate::theme::{TEXT_SIZE_BODY, Theme};

pub(crate) fn render_approval_note(theme: &Theme, text: String) -> Stateful<Div> {
    div()
        .id(approval_decline_texts::COMPOSER_APPROVAL_NOTE_ID)
        .debug_selector(|| approval_decline_texts::COMPOSER_APPROVAL_NOTE_ID.to_string())
        .role(Role::Label)
        .aria_label(text.clone())
        .w_full()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.muted_foreground))
        .child(text)
}
