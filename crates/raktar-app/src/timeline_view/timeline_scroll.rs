//! Timeline scroll keys triggered from the composer of spec 11 B75.

use gpui::{Context, ListAlignment, ListOffset, ListState, px};

use super::TimelineView;
use crate::composer_model::ScrollAction;
use crate::theme::{TIMELINE_END_BAND, TIMELINE_ROW_HEIGHT_HINT};

const PAGE_SCROLL_FRACTION: f32 = 0.9;

impl TimelineView {
    pub(super) fn new_scroll_list(cx: &mut Context<Self>) -> ListState {
        let list = ListState::new(0, ListAlignment::Top, px(TIMELINE_END_BAND))
            .with_uniform_item_height(px(TIMELINE_ROW_HEIGHT_HINT));
        let weak = cx.weak_entity();
        let state = list.clone();
        list.set_scroll_handler(move |_event, window, cx| {
            let state = state.clone();
            let weak = weak.clone();
            window.defer(cx, move |_window, cx| {
                let _ = weak.update(cx, |view, cx| view.on_list_scrolled(&state, cx));
            });
        });
        list
    }
    pub(crate) fn has_text_selection(&self, cx: &gpui::App) -> bool {
        self.model.has_selection()
            || self
                .text_sources
                .values()
                .any(|source| source.source.read_with(cx, |view, _| view.has_selection()))
    }

    pub(crate) fn early_message_id(&self) -> Option<String> {
        self.model.early().map(|early| early.message_id.clone())
    }

    pub(crate) fn on_viewport_changed(&mut self, cx: &mut Context<Self>) {
        self.clear_pending_anchor_gap();
        if (self.model.follow().is_following() || self.pinned_to_end) && self.list_item_count() > 0
        {
            self.list.scroll_to_end();
        }
        cx.notify();
    }

    pub(crate) fn adjust_for_notice(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.clear_pending_anchor_gap();
        if self.model.follow().is_following() || self.pinned_to_end {
            if self.list_item_count() > 0 {
                self.list.scroll_to_end();
            }
        } else if delta.abs() > f32::EPSILON {
            self.list.scroll_by(px(delta));
        }
        cx.notify();
    }

    pub(crate) fn apply_composer_scroll(&mut self, action: ScrollAction, cx: &mut Context<Self>) {
        match action {
            ScrollAction::PageUp => self.scroll_page(false, cx),
            ScrollAction::PageDown => self.scroll_page(true, cx),
            ScrollAction::Home => self.scroll_home(cx),
            ScrollAction::End => self.jump_to_end(cx),
            ScrollAction::Leave => return,
        }
        cx.notify();
    }

    fn scroll_page(&mut self, down: bool, cx: &mut Context<Self>) {
        let page = self.list.viewport_bounds().size.height.as_f32() * PAGE_SCROLL_FRACTION;
        self.pending_place = None;
        self.pinned_to_end = false;
        self.clear_pending_anchor_gap();
        if !down {
            self.model.person_scrolled(f32::INFINITY);
        }
        self.list.scroll_by(px(if down { page } else { -page }));
        if down {
            let distance =
                crate::timeline_view_parts::distance_from_end(&self.list, self.list_item_count());
            self.model.person_scrolled(distance);
        } else {
            self.maybe_auto_load_older_current(cx);
        }
    }

    fn scroll_home(&mut self, cx: &mut Context<Self>) {
        self.pending_place = None;
        self.pinned_to_end = false;
        self.clear_pending_anchor_gap();
        self.model.person_scrolled(f32::INFINITY);
        if self.list_item_count() > 0 {
            self.list.scroll_to(ListOffset {
                item_ix: 0,
                offset_in_item: px(0.0),
            });
            self.maybe_auto_load_older_current(cx);
        }
    }
}
