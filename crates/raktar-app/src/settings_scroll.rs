//! Scroll bar and scroll key wiring of the settings screen.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, IntoElement, KeyDownEvent, Role, ScrollHandle, Styled,
    Window, canvas, div, point, px, rgb,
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

#[derive(Default)]
struct PendingScrollState {
    next_generation: u64,
    active: Option<(u64, ScrollRowKey)>,
}

/// Holds one pending scroll request until the target row paints or its first layout ends.
#[derive(Clone, Default)]
pub(crate) struct PendingRowScroll {
    state: Rc<RefCell<PendingScrollState>>,
}

impl PendingRowScroll {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn request(&self, page: SettingsPageId, row_id: &'static str) {
        self.request_key(ScrollRowKey::Page(page, row_id));
    }

    pub(crate) fn request_key(&self, key: ScrollRowKey) {
        let mut state = self.state.borrow_mut();
        state.next_generation = state.next_generation.wrapping_add(1);
        let generation = state.next_generation;
        state.active = Some((generation, key));
    }

    pub(crate) fn clear(&self) {
        self.state.borrow_mut().active = None;
    }

    pub(crate) fn take_if_key(&self, key: ScrollRowKey) -> bool {
        let mut state = self.state.borrow_mut();
        if state.active.is_some_and(|(_, current)| current == key) {
            state.active = None;
            true
        } else {
            false
        }
    }

    pub(crate) fn clear_if_generation(&self, generation: u64) {
        let mut state = self.state.borrow_mut();
        if state
            .active
            .is_some_and(|(active_gen, _)| active_gen == generation)
        {
            state.active = None;
        }
    }

    pub(crate) fn expire_after_layout_of(
        &self,
        page: SettingsPageId,
        window: &mut Window,
        cx: &mut App,
    ) {
        let generation = match self.state.borrow().active {
            Some((generation, ScrollRowKey::Page(target, _))) if target == page => generation,
            _ => return,
        };
        let pending = self.clone();
        window.defer(cx, move |_, _| pending.clear_if_generation(generation));
    }

    pub(crate) fn expire_after_nav_layout(&self, window: &mut Window, cx: &mut App) {
        let generation = match self.state.borrow().active {
            Some((generation, ScrollRowKey::NavResult(_) | ScrollRowKey::NavPage(_))) => generation,
            _ => return,
        };
        let pending = self.clone();
        window.defer(cx, move |_, _| pending.clear_if_generation(generation));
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
            if bar.read(cx).is_dragging() {
                pending.clear();
                return;
            }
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

pub(crate) fn bind_bar_pending_clear(
    bar: &Entity<ScrollBarView>,
    pending: &PendingRowScroll,
    cx: &mut App,
) {
    let pending = pending.clone();
    bar.update(cx, |bar, _| {
        bar.set_on_drag_start(Rc::new(move |_, _| pending.clear()));
    });
}

pub(crate) fn scroll_parts(
    cx: &mut Context<SettingsScreen>,
    page_pending: &PendingRowScroll,
    nav_pending: &PendingRowScroll,
) -> SettingsScroll {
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
    bind_bar_pending_clear(&page_bar, page_pending, cx);
    bind_bar_pending_clear(&nav_bar, nav_pending, cx);
    (page_scroll, nav_scroll, page_bar, nav_bar)
}

pub(crate) fn page_wrapper(
    body: AnyElement,
    source: ScrollSource,
    bar: Entity<ScrollBarView>,
    pending: PendingRowScroll,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let key_bar = bar.clone();
    let key_pending = pending.clone();
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .on_scroll(move |_, _, _| pending.clear())
        .on_key_down(cx.listener(
            move |_this: &mut SettingsScreen, event: &KeyDownEvent, window, cx| {
                if handle_scroll_key(&source, &key_bar, event, window, cx) {
                    key_pending.clear();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_row_scroll_expires_by_generation_without_clearing_newer_request() {
        let pending = PendingRowScroll::new();
        pending.request(SettingsPageId::Providers, "row-a");
        let first_gen = pending.state.borrow().next_generation;
        pending.clear_if_generation(first_gen);
        assert!(!pending.take_if_key(ScrollRowKey::Page(SettingsPageId::Providers, "row-a")));

        pending.request(SettingsPageId::Providers, "row-a");
        let old_gen = pending.state.borrow().next_generation;
        pending.request(SettingsPageId::Providers, "row-b");
        pending.clear_if_generation(old_gen);
        assert!(pending.take_if_key(ScrollRowKey::Page(SettingsPageId::Providers, "row-b")));
    }

    struct BarHarness {
        scroll: ScrollHandle,
        bar: Entity<ScrollBarView>,
    }

    impl gpui::Render for BarHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .relative()
                .w(px(200.0))
                .h(px(120.0))
                .child(
                    div()
                        .id("bar-harness-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .child(div().w_full().h(px(600.0))),
                )
                .child(self.bar.clone())
        }
    }

    #[gpui::test]
    fn track_press_clears_pending_scroll_through_bound_bar(cx: &mut gpui::TestAppContext) {
        let pending = PendingRowScroll::new();
        let bound = pending.clone();
        let (_view, visual) = cx.add_window_view(move |_window, cx| {
            let scroll = ScrollHandle::new();
            let bar = ScrollBarView::spawn(
                ScrollSource::Handle(scroll.clone()),
                "bar-harness-bar",
                cx.entity_id(),
                cx,
            );
            bind_bar_pending_clear(&bar, &bound, cx);
            BarHarness { scroll, bar }
        });
        visual.update(|window, _| window.activate_window());
        for _ in 0..3 {
            visual.update(|window, cx| window.draw(cx).clear(cx));
            visual.run_until_parked();
        }
        let bar_bounds = visual
            .debug_bounds("bar-harness-bar")
            .expect("scroll bar bounds");
        pending.request(SettingsPageId::Providers, "row-a");
        let track_bottom = point(bar_bounds.center().x, bar_bounds.bottom() - px(6.0));
        visual.simulate_click(track_bottom, gpui::Modifiers::none());
        assert!(!pending.take_if_key(ScrollRowKey::Page(SettingsPageId::Providers, "row-a")));
    }

    #[gpui::test]
    fn wheel_and_scroll_key_clear_pending_scroll_on_settings_page(cx: &mut gpui::TestAppContext) {
        let open_parts = cx.new(|_| crate::open_parts_state::OpenPartsState::new());
        let (screen, visual) = cx.add_window_view(move |_window, cx| {
            let fallback = cx.focus_handle();
            SettingsScreen::new(cx, open_parts, fallback)
        });
        visual.simulate_resize(gpui::size(px(900.0), px(260.0)));
        visual.update(|window, cx| {
            window.activate_window();
            screen.update(cx, |s, cx| s.open(None, window, cx));
        });
        for _ in 0..3 {
            visual.update(|window, cx| window.draw(cx).clear(cx));
            visual.run_until_parked();
        }
        let page_bounds = visual
            .debug_bounds("settings-page-basic")
            .expect("basic page bounds");

        // Request a Providers row while on Basic so layout expiration does not clear it.
        screen.update(visual, |s, _| {
            s.pending_scroll.request(SettingsPageId::Providers, "row-w");
        });
        visual.simulate_event(gpui::ScrollEvent {
            position: page_bounds.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-60.0))),
            ..Default::default()
        });
        let wheel_left = screen.read_with(visual, |s, _| {
            s.pending_scroll
                .take_if_key(ScrollRowKey::Page(SettingsPageId::Providers, "row-w"))
        });
        assert!(!wheel_left, "wheel scroll must clear pending row jump");

        let control_focus = screen.read_with(visual, |s, _| s.language_focus[0].clone());
        visual.update(|window, cx| window.focus(&control_focus, cx));
        screen.update(visual, |s, _| {
            s.pending_scroll.request(SettingsPageId::Providers, "row-k");
        });
        visual.simulate_event(KeyDownEvent {
            keystroke: gpui::Keystroke::parse("pagedown").expect("pagedown"),
            is_held: false,
            prefer_character_input: false,
        });
        let key_left = screen.read_with(visual, |s, _| {
            s.pending_scroll
                .take_if_key(ScrollRowKey::Page(SettingsPageId::Providers, "row-k"))
        });
        assert!(!key_left, "scroll key must clear pending row jump");
    }
}
