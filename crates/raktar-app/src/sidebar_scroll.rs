//! Sidebar scroll bar, drag cancel and key stepping wiring.

use std::time::Instant;

use gpui::{App, Context, Entity, KeyDownEvent, UniformListScrollHandle, Window};

use crate::main_window::MainWindow;
use crate::scroll_bar_view::{ScrollBarView, ScrollSource, handle_part_scroll_key};
use crate::scroll_keys_model::ScrollHoldState;

pub const SIDEBAR_SCROLL_BAR_ID: &str = "scroll-bar-sidebar";

pub(crate) struct SidebarScrollState {
    pub(crate) bar: Entity<ScrollBarView>,
    pub(crate) hold: ScrollHoldState,
    clock_start: Instant,
}

impl SidebarScrollState {
    pub(crate) fn new(handle: UniformListScrollHandle, cx: &mut Context<MainWindow>) -> Self {
        let owner = cx.entity_id();
        let bar = ScrollBarView::spawn(
            ScrollSource::UniformList(handle),
            SIDEBAR_SCROLL_BAR_ID,
            owner,
            cx,
        );
        Self {
            bar,
            hold: ScrollHoldState::new(),
            clock_start: cx.background_executor().now(),
        }
    }
}

impl MainWindow {
    pub(crate) fn on_sidebar_scroll_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar_list_len() == 0 {
            self.thread_list.scroll.hold.reset();
            return;
        }
        let source = ScrollSource::UniformList(self.thread_list.scroll_handle.clone());
        // Use the executor clock so test clock steps match held key timing.
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.thread_list.scroll.clock_start);
        let now_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
        let bar = self.thread_list.scroll.bar.clone();
        let handled = handle_part_scroll_key(
            &source,
            &bar,
            &mut self.thread_list.scroll.hold,
            now_ms,
            event,
            window,
            cx,
        );
        if handled {
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(crate) fn cancel_sidebar_scroll_drag(&mut self, cx: &mut Context<Self>) {
        self.thread_list
            .scroll
            .bar
            .update(cx, |bar, cx| bar.cancel_drag(cx));
        self.thread_list.scroll.hold.reset();
    }

    pub fn sidebar_scroll_bar_dragging(&self, cx: &App) -> bool {
        self.thread_list.scroll.bar.read(cx).is_dragging()
    }

    pub fn timeline_scroll_bar_dragging(&self, cx: &App) -> bool {
        self.timeline.read(cx).is_scrollbar_dragging_now()
    }

    pub fn timeline_scroll_offset_px(&self, cx: &App) -> f32 {
        (-self
            .timeline
            .read(cx)
            .list
            .scroll_px_offset_for_scrollbar()
            .y
            .as_f32())
        .max(0.0)
    }
}
