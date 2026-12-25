//! Shared box shell of approval scroll boxes.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, AppContext, Div, Entity, FocusHandle, Font, ScrollHandle, SharedString, Stateful, Window,
    div, px, rgb,
};

use crate::a11y_label::as_accessible_label;
use crate::approval_card_view::CachedApprovalText;
use crate::scroll_bar_view::{ScrollBarCallback, ScrollBarView, ScrollSource};
use crate::theme::{
    CONTROL_PADDING_Y, TEXT_SIZE_BODY, TIMELINE_APPROVAL_TEXT_MAX_HEIGHT,
    TIMELINE_TEXT_LINE_HEIGHT, code_font,
};
use crate::timeline_row_view::{RenderContext, measured_text_height_in_font};
use crate::timeline_view_parts::ensure_focus_in;

pub(crate) const REASON_INNER_MAX_HEIGHT: f32 =
    TIMELINE_APPROVAL_TEXT_MAX_HEIGHT - CONTROL_PADDING_Y * 2.0 - 2.0;
const OVERFLOW_SAMPLE_BYTES: usize = 4_096;

#[derive(Clone, Copy)]
pub(crate) enum TextBoxSlot {
    Detail,
    Reason,
    DoneDetail,
}

impl TextBoxSlot {
    const fn key(self) -> &'static str {
        match self {
            Self::Detail => "detail",
            Self::Reason => "reason",
            Self::DoneDetail => "done-detail",
        }
    }
}

pub(crate) fn box_shell(
    selector: String,
    cached: &CachedApprovalText,
    context: &RenderContext,
    code: bool,
) -> Stateful<Div> {
    let aria = SharedString::from(cached.display.text.as_str());
    let debug = selector.clone();
    let background = if code {
        context.theme.palette.code_background
    } else {
        context.theme.palette.background
    };
    let shell = as_accessible_label(
        div().id(selector).debug_selector(move || debug.clone()),
        aria,
    )
    .relative()
    .w_full()
    .border_1()
    .border_color(rgb(context.theme.palette.border))
    .bg(rgb(background))
    .rounded_sm()
    .text_size(px(TEXT_SIZE_BODY))
    .text_color(rgb(context.theme.palette.foreground));
    if code { shell.font(code_font()) } else { shell }
}

pub(crate) fn approval_text_overflows(
    window: &Window,
    text: &str,
    width: f32,
    font: &Font,
    max_height: f32,
) -> bool {
    if text.is_empty() || width <= 0.0 {
        return false;
    }
    let overflow_newlines = (max_height / TIMELINE_TEXT_LINE_HEIGHT).floor() as usize;
    let newlines = text
        .bytes()
        .filter(|&byte| byte == b'\n')
        .take(overflow_newlines)
        .count();
    if newlines >= overflow_newlines {
        return true;
    }
    if text.len() > OVERFLOW_SAMPLE_BYTES {
        let end = text.floor_char_boundary(OVERFLOW_SAMPLE_BYTES);
        if let Some(sample) = text.get(..end)
            && measured_text_height_in_font(window, sample, width, font) > max_height
        {
            return true;
        }
    }
    measured_text_height_in_font(window, text, width, font) > max_height
}

pub(crate) fn box_focus(
    context: &RenderContext,
    item_id: &str,
    slot: TextBoxSlot,
    cx: &mut App,
) -> FocusHandle {
    let key = format!("scroll-{}:{item_id}", slot.key());
    ensure_focus_in(&context.focus, &key, cx)
}

pub(crate) fn remove_box_stop(context: &RenderContext, item_id: &str, slot: TextBoxSlot) {
    let key = format!("scroll-{}:{item_id}", slot.key());
    context.focus.borrow_mut().remove(&key);
}

pub(crate) fn clear_card_bars(context: &RenderContext, item_id: &str) {
    context.approval.texts.borrow_mut().clear_reason(item_id);
    let mut map = context.approval.scroll.borrow_mut();
    if let Some(handles) = map.get_mut(item_id) {
        handles.detail_bar = None;
        handles.reason = None;
        handles.reason_bar = None;
    }
}

pub(crate) fn clear_reason_box(context: &RenderContext, item_id: &str, cx: &mut App) {
    remove_box_stop(context, item_id, TextBoxSlot::Reason);
    context.approval.texts.borrow_mut().clear_reason(item_id);
    let bar = context
        .approval
        .scroll
        .borrow_mut()
        .get_mut(item_id)
        .and_then(|handles| {
            handles.reason = None;
            handles.reason_bar.take()
        });
    if let Some(bar) = bar {
        bar.update(cx, |bar, cx| bar.cancel_drag(cx));
    }
}

pub(crate) fn existing_bar(
    context: &RenderContext,
    item_id: &str,
    slot: TextBoxSlot,
) -> Option<Entity<ScrollBarView>> {
    let map = context.approval.scroll.borrow();
    let handles = map.get(item_id)?;
    match slot {
        TextBoxSlot::Detail => handles.detail_bar.clone(),
        TextBoxSlot::Reason => handles.reason_bar.clone(),
        TextBoxSlot::DoneDetail => handles.done_bar.clone(),
    }
}

pub(crate) fn ensure_box_bar(
    context: &RenderContext,
    item_id: &str,
    slot: TextBoxSlot,
    handle: &ScrollHandle,
    cx: &mut App,
) -> Entity<ScrollBarView> {
    if let Some(bar) = existing_bar(context, item_id, slot) {
        return bar;
    }
    if matches!(slot, TextBoxSlot::DoneDetail) {
        clear_card_bars(context, item_id);
    }
    let weak = context.weak.clone();
    let callback: ScrollBarCallback = Rc::new(move |_, cx| {
        let _ = weak.update(cx, |_view, cx| cx.notify());
    });
    let id = format!("scroll-bar-approval-{}-{item_id}", slot.key());
    let source = ScrollSource::Handle(handle.clone());
    let bar = cx.new(|_| ScrollBarView::new(source, id, Some(callback)));
    let mut map = context.approval.scroll.borrow_mut();
    let handles = map.entry(item_id.to_string()).or_default();
    match slot {
        TextBoxSlot::Detail => handles.detail_bar = Some(bar.clone()),
        TextBoxSlot::Reason => handles.reason_bar = Some(bar.clone()),
        TextBoxSlot::DoneDetail => handles.done_bar = Some(bar.clone()),
    }
    bar
}

pub(crate) fn detail_scroll_handle(context: &RenderContext, item_id: &str) -> ScrollHandle {
    context
        .approval
        .scroll
        .borrow_mut()
        .entry(item_id.to_string())
        .or_default()
        .detail
        .clone()
}

pub(crate) fn reason_scroll_handle(context: &RenderContext, item_id: &str) -> ScrollHandle {
    let mut map = context.approval.scroll.borrow_mut();
    let handles = map.entry(item_id.to_string()).or_default();
    handles.reason.get_or_insert_with(ScrollHandle::new).clone()
}
