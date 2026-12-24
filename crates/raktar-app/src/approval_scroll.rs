//! Shared box shell of approval scroll boxes.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, AppContext, Div, Entity, FocusHandle, Role, ScrollHandle, SharedString, Stateful, div, px,
    rgb,
};

use crate::approval_card_view::CachedApprovalText;
use crate::scroll_bar_view::{ScrollBarCallback, ScrollBarView, ScrollSource};
use crate::theme::{TEXT_SIZE_BODY, code_font};
use crate::timeline_row_view::RenderContext;
use crate::timeline_view_parts::ensure_focus_in;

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
    let shell = div()
        .id(selector)
        .debug_selector(move || debug.clone())
        .role(Role::Label)
        .aria_label(aria.clone())
        .aria_value(aria)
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

pub(crate) fn box_focus(
    context: &RenderContext,
    item_id: &str,
    slot: TextBoxSlot,
    cx: &mut App,
) -> FocusHandle {
    let key = format!("scroll-{}:{item_id}", slot.key());
    let handle = ensure_focus_in(&context.focus, &key, || cx.focus_handle()).tab_stop(true);
    context.focus.borrow_mut().insert(key, handle.clone());
    handle
}

pub(crate) fn remove_box_stop(context: &RenderContext, item_id: &str, slot: TextBoxSlot) {
    let key = format!("scroll-{}:{item_id}", slot.key());
    context.focus.borrow_mut().remove(&key);
}

pub(crate) fn clear_card_bars(context: &RenderContext, item_id: &str) {
    let mut map = context.approval.scroll.borrow_mut();
    if let Some(handles) = map.get_mut(item_id) {
        handles.detail_bar = None;
        handles.reason_bar = None;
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
