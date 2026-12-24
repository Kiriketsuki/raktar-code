//! Scroll bar and scroll key wiring of the settings screen.

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, IntoElement, KeyDownEvent, Role, Styled, div, px, rgb};

use crate::scroll_bar_view::{ScrollBarView, ScrollSource, handle_scroll_key};
use crate::scroll_keys_model::ScrollFocus;
use crate::settings_screen::SettingsScreen;
use crate::settings_texts as texts;
use crate::theme::Theme;
use gpui::ScrollHandle;

pub(crate) const SETTINGS_NAV_ID: &str = "settings-nav";

pub(crate) type SettingsScroll = (
    ScrollHandle,
    ScrollHandle,
    Entity<ScrollBarView>,
    Entity<ScrollBarView>,
);

pub(crate) fn scroll_parts(cx: &mut Context<SettingsScreen>) -> SettingsScroll {
    let owner = cx.entity_id();
    let page_scroll = ScrollHandle::new();
    let nav_scroll = ScrollHandle::new();
    let page_bar = ScrollBarView::spawn(
        ScrollSource::Handle(page_scroll.clone()),
        "scroll-bar-settings-page",
        owner,
        cx,
    );
    let nav_bar = ScrollBarView::spawn(
        ScrollSource::Handle(nav_scroll.clone()),
        "scroll-bar-settings-nav",
        owner,
        cx,
    );
    (page_scroll, nav_scroll, page_bar, nav_bar)
}

pub(crate) fn page_wrapper(
    body: AnyElement,
    source: ScrollSource,
    bar: Entity<ScrollBarView>,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let key_bar = bar.clone();
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .on_key_down(cx.listener(
            move |_this: &mut SettingsScreen, event: &KeyDownEvent, window, cx| {
                if handle_scroll_key(&source, &key_bar, event, ScrollFocus::Part, window, cx) {
                    cx.stop_propagation();
                }
            },
        ))
        .child(body)
        .child(bar)
        .into_any_element()
}

pub(crate) fn nav_wrapper(
    theme: &Theme,
    width: f32,
    column: impl IntoElement,
    source: ScrollSource,
    bar: Entity<ScrollBarView>,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let key_bar = bar.clone();
    div()
        .id(SETTINGS_NAV_ID)
        .debug_selector(|| SETTINGS_NAV_ID.to_string())
        .role(Role::Navigation)
        .aria_label(texts::SCREEN_TITLE)
        .relative()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .min_h(px(0.0))
        .border_r_1()
        .border_color(rgb(theme.palette.border))
        .on_key_down(cx.listener(
            move |_this: &mut SettingsScreen, event: &KeyDownEvent, window, cx| {
                if handle_scroll_key(&source, &key_bar, event, ScrollFocus::Part, window, cx) {
                    cx.stop_propagation();
                }
            },
        ))
        .child(column)
        .child(bar)
        .into_any_element()
}
