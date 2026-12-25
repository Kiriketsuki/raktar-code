//! Scroll bar and scroll key wiring of the settings screen.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, Entity, IntoElement, KeyDownEvent, Role, ScrollHandle, Styled, canvas,
    div, point, px, rgb,
};

use crate::scroll_bar_view::{ScrollBarView, ScrollSource, handle_scroll_key};
use crate::settings_model::SettingsPageId;
use crate::settings_screen::SettingsScreen;
use crate::settings_search_model::scroll_offset_for_row;
use crate::settings_texts as texts;
use crate::theme::{SETTINGS_CONTENT_PADDING, Theme};

pub(crate) const SETTINGS_NAV_ID: &str = "settings-nav";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScrollRowKey {
    Page(SettingsPageId, &'static str),
    NavResult(&'static str),
    NavPage(SettingsPageId),
}

/// Holds one pending scroll request until the target row paints.
#[derive(Clone, Default)]
pub(crate) struct PendingRowScroll {
    target: Rc<RefCell<Option<ScrollRowKey>>>,
}

impl PendingRowScroll {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn request(&self, page: SettingsPageId, row_id: &'static str) {
        self.request_key(ScrollRowKey::Page(page, row_id));
    }

    pub(crate) fn request_key(&self, key: ScrollRowKey) {
        *self.target.borrow_mut() = Some(key);
    }

    pub(crate) fn clear(&self) {
        *self.target.borrow_mut() = None;
    }

    pub(crate) fn take_if_key(&self, key: ScrollRowKey) -> bool {
        let mut target = self.target.borrow_mut();
        if *target == Some(key) {
            *target = None;
            true
        } else {
            false
        }
    }
}

pub(crate) fn row_scroll_probe(
    page: SettingsPageId,
    row_id: &'static str,
    scroll: ScrollHandle,
    bar: Entity<ScrollBarView>,
    pending: PendingRowScroll,
) -> AnyElement {
    row_scroll_probe_key(
        ScrollRowKey::Page(page, row_id),
        scroll,
        bar,
        pending,
        SETTINGS_CONTENT_PADDING,
    )
}

pub(crate) fn row_scroll_probe_key(
    key: ScrollRowKey,
    scroll: ScrollHandle,
    bar: Entity<ScrollBarView>,
    pending: PendingRowScroll,
    top_inset: f32,
) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            if !pending.take_if_key(key) {
                return;
            }
            let viewport = scroll.bounds();
            let current = -scroll.offset().y.as_f32();
            let max = scroll.max_offset().y.as_f32();
            let target = scroll_offset_for_row(
                viewport.origin.y.as_f32(),
                viewport.size.height.as_f32(),
                current,
                max,
                bounds.origin.y.as_f32(),
                bounds.size.height.as_f32(),
                top_inset,
            );
            if let Some(target) = target {
                let x = scroll.offset().x;
                scroll.set_offset(point(x, px(-target)));
                let bar = bar.clone();
                window.defer(cx, move |window, cx| {
                    bar.update(cx, |bar, cx| bar.notify_change(window, cx));
                });
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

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
                if handle_scroll_key(&source, &key_bar, event, window, cx) {
                    cx.stop_propagation();
                }
            },
        ))
        .child(body)
        .child(bar)
        .into_any_element()
}

pub(crate) fn nav_wrapper(theme: &Theme, width: f32, column: impl IntoElement) -> AnyElement {
    div()
        .id(SETTINGS_NAV_ID)
        .debug_selector(|| SETTINGS_NAV_ID.to_string())
        .role(Role::Navigation)
        .aria_label(texts::SCREEN_TITLE)
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .min_h(px(0.0))
        .border_r_1()
        .border_color(rgb(theme.palette.border))
        .child(column)
        .into_any_element()
}
