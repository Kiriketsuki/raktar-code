//! Timeline scroll bar target backed by remembered row heights and single-step drag.

use std::cell::{Cell, RefCell};

use gpui::{App, Context, ListOffset, ListState, WeakEntity, Window, px};

use super::TimelineView;
use crate::scroll_bar_model::{self, ScrollThumb};
use crate::scroll_bar_view::{ScrollMetrics, ScrollTarget};
use crate::theme::SCROLL_KEY_LINE_HEIGHT;
use crate::timeline_go_to_start::GoToStartCancelReason;
use crate::timeline_history::HISTORY_AUTO_LOAD_BAND;
use crate::timeline_scroll_model::{
    BarPlace, ROW_END_PIXEL_EPSILON, RowHeightTable, TimelineDragModel, TimelineDragTarget,
    drag_target_scroll_kind,
};

/// Element id and debug selector for the timeline scroll bar.
pub const TIMELINE_SCROLL_BAR_ID: &str = "scroll-bar-timeline";

const MIN_OFFSET: f32 = 0.0;

pub(super) struct TimelineScrollTarget {
    list: ListState,
    weak: WeakEntity<TimelineView>,
    heights: RefCell<RowHeightTable>,
    drag: RefCell<Option<TimelineDragModel>>,
    pending_correction: Cell<Option<(usize, f32)>>,
    bounds_fresh: Cell<bool>,
    reanchor_after_layout: Cell<bool>,
}

impl TimelineScrollTarget {
    pub(super) fn new(list: ListState, weak: WeakEntity<TimelineView>) -> Self {
        Self {
            list,
            weak,
            heights: RefCell::new(RowHeightTable::new()),
            drag: RefCell::new(None),
            pending_correction: Cell::new(None),
            bounds_fresh: Cell::new(false),
            reanchor_after_layout: Cell::new(false),
        }
    }

    pub(super) fn clear_heights(&self) {
        self.heights.borrow_mut().clear();
        self.pending_correction.set(None);
        self.bounds_fresh.set(false);
        self.reanchor_after_layout.set(false);
    }

    pub(super) fn mark_layout_stale(&self) {
        self.bounds_fresh.set(false);
    }

    pub(super) fn sync_row_ids(&self, ids: Vec<String>) {
        self.heights.borrow_mut().sync_ids(ids);
        self.reanchor_drag();
    }

    pub(super) fn reanchor_drag(&self) {
        self.pending_correction.set(None);
        if self.is_dragging() {
            self.reanchor_after_layout.set(true);
        }
        self.reanchor_drag_now();
    }

    pub(super) fn finish_pending_reanchor(&self) {
        if self.reanchor_after_layout.replace(false) && self.is_dragging() {
            self.reanchor_drag_now();
        }
    }

    fn reanchor_drag_now(&self) {
        let place = self.bar_place();
        let table = self.heights.borrow();
        if let Some(drag) = self.drag.borrow_mut().as_mut() {
            drag.reanchor(&table, place);
        }
    }

    pub(super) fn record_visible_heights(&self) -> bool {
        self.bounds_fresh.set(true);
        let count = self.list.item_count();
        if count == 0 {
            return false;
        }
        let viewport = self.list.viewport_bounds();
        let vp_top = viewport.top().as_f32();
        let vp_bottom = viewport.bottom().as_f32();
        let top_ix = self.list.logical_scroll_top().item_ix;
        let mut table = self.heights.borrow_mut();
        if table.len() != count {
            return false;
        }
        let mut changed = false;
        if top_ix >= count {
            for ix in (0..count).rev() {
                let Some(bounds) = self.list.bounds_for_item(ix) else {
                    break;
                };
                let height = bounds.size.height.as_f32();
                changed |= table.record_height(ix, height);
                if bounds.bottom().as_f32() <= vp_top && height > MIN_OFFSET {
                    break;
                }
            }
        } else {
            for ix in top_ix..count {
                let Some(bounds) = self.list.bounds_for_item(ix) else {
                    break;
                };
                let height = bounds.size.height.as_f32();
                changed |= table.record_height(ix, height);
                if bounds.top().as_f32() >= vp_bottom && height > MIN_OFFSET {
                    break;
                }
            }
        }
        changed
    }

    pub(super) fn apply_one_time_correction(&self) -> bool {
        if !self.is_dragging() {
            self.pending_correction.set(None);
            return false;
        }
        let Some((row, part)) = self.pending_correction.take() else {
            return false;
        };
        let count = self.list.item_count();
        let Some(real_h) = self.heights.borrow().known_height(row) else {
            return false;
        };
        if row >= count {
            return false;
        }
        let top = self.list.logical_scroll_top();
        let wanted = (part * real_h).max(MIN_OFFSET);
        if top.item_ix == row
            && (wanted - top.offset_in_item.as_f32()).abs() > ROW_END_PIXEL_EPSILON
        {
            self.bounds_fresh.set(false);
            self.list.scroll_to(ListOffset {
                item_ix: row,
                offset_in_item: px(wanted),
            });
            return true;
        }
        false
    }

    pub(super) fn clear_pending_correction(&self) {
        self.pending_correction.set(None);
        if let Some(drag) = self.drag.borrow_mut().as_mut() {
            drag.clear_pending_correction();
        }
    }

    pub(super) fn bar_place(&self) -> BarPlace {
        let viewport = self.list.viewport_bounds();
        let part_height = viewport.size.height.as_f32();
        let vp_bottom = viewport.bottom().as_f32();
        let count = self.list.item_count();
        let top = self.list.logical_scroll_top();
        let fresh = self.bounds_fresh.get();
        let top_measured = (fresh && top.item_ix < count)
            .then(|| self.list.bounds_for_item(top.item_ix))
            .flatten()
            .map(|bounds| bounds.size.height.as_f32());
        let last_ends_in_view = fresh
            && count
                .checked_sub(1)
                .and_then(|last| self.list.bounds_for_item(last))
                .is_some_and(|bounds| {
                    bounds.bottom().as_f32() <= vp_bottom + ROW_END_PIXEL_EPSILON
                });
        self.heights.borrow().bar_place(
            part_height,
            top.item_ix,
            top.offset_in_item.as_f32(),
            top_measured,
            last_ends_in_view,
        )
    }

    pub(super) fn cancel(&self) {
        *self.drag.borrow_mut() = None;
        self.pending_correction.set(None);
        self.reanchor_after_layout.set(false);
    }

    pub(super) fn observe_top_distance(&self, distance_from_top: f32) {
        if let Some(drag) = self.drag.borrow_mut().as_mut() {
            drag.observe_top_distance(distance_from_top, HISTORY_AUTO_LOAD_BAND);
        }
    }

    pub(super) fn should_auto_load_at(&self, distance_from_top: f32) -> bool {
        let mut guard = self.drag.borrow_mut();
        match guard.as_mut() {
            Some(drag) => drag.should_auto_load_at(distance_from_top, HISTORY_AUTO_LOAD_BAND),
            None => true,
        }
    }
}

impl ScrollTarget for TimelineScrollTarget {
    fn metrics(&self) -> ScrollMetrics {
        let place = self.bar_place();
        ScrollMetrics {
            part_height: place.part_height,
            content_height: place.content_height,
            offset: place.offset,
        }
    }

    fn start_thumb_grab(
        &self,
        pointer_y: f32,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<ScrollThumb> {
        let place = self.bar_place();
        let table = self.heights.borrow();
        let drag = TimelineDragModel::begin_thumb_grab(&table, place, pointer_y)?;
        let thumb = drag.thumb();
        *self.drag.borrow_mut() = Some(drag);
        Some(thumb)
    }

    fn start_track_press(
        &self,
        pointer_y: f32,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<ScrollThumb> {
        let place = self.bar_place();
        let thumb = scroll_bar_model::thumb(place.part_height, place.content_height, place.offset)?;
        let page = (place.part_height - SCROLL_KEY_LINE_HEIGHT).max(MIN_OFFSET);
        if page <= MIN_OFFSET {
            return None;
        }
        let delta = if pointer_y < thumb.top { -page } else { page };
        let _ = self
            .weak
            .update(cx, |view, cx| view.apply_track_page_scroll(delta, cx));
        Some(thumb)
    }

    fn drag_move(&self, pointer_y: f32, _window: &mut Window, cx: &mut App) -> Option<ScrollThumb> {
        let (target, moved_down, thumb, pending) = {
            let table = self.heights.borrow();
            let mut guard = self.drag.borrow_mut();
            let drag = guard.as_mut()?;
            let (target, moved_down) = drag.move_pointer(pointer_y, &table)?;
            (
                target,
                moved_down,
                drag.thumb(),
                drag.take_pending_correction(),
            )
        };
        self.pending_correction.set(pending);
        self.reanchor_after_layout.set(false);
        let _ = self.weak.update(cx, |view, cx| {
            view.apply_bar_drag_target(target, moved_down, cx)
        });
        Some(thumb)
    }

    fn drag_thumb(&self) -> Option<ScrollThumb> {
        self.drag.borrow().as_ref().map(TimelineDragModel::thumb)
    }

    fn drag_part_height(&self) -> Option<f32> {
        self.drag
            .borrow()
            .as_ref()
            .map(TimelineDragModel::part_height)
    }

    fn end_drag(&self, _window: Option<&mut Window>, _cx: Option<&mut App>) {
        self.cancel();
    }

    fn is_dragging(&self) -> bool {
        self.drag.borrow().is_some()
    }
}

impl TimelineView {
    pub(super) fn is_scrollbar_dragging(&self) -> bool {
        self.bar_target.is_dragging()
    }

    pub fn is_scrollbar_dragging_now(&self) -> bool {
        self.is_scrollbar_dragging()
    }

    pub fn row_scroll_position(&self) -> (f32, f32) {
        let place = self.bar_target.bar_place();
        (place.y, place.total)
    }

    pub(super) fn should_follow_end(&self) -> bool {
        (self.model.follow().is_following() && !self.is_scrollbar_dragging())
            || self.pending_end_target()
    }

    pub(super) fn should_hold_end(&self) -> bool {
        ((self.model.follow().is_following() || self.pinned_to_end)
            && !self.is_scrollbar_dragging())
            || self.pending_end_target()
    }

    pub(super) fn sync_bar_row_ids(&self) {
        let rows = self.rows.borrow();
        let entries = self.entries.borrow();
        let tail_count = self.queue_tail.entry_count();
        let mut ids = Vec::with_capacity(
            self.header_offset()
                .saturating_add(entries.len())
                .saturating_add(tail_count),
        );
        if self.history.header {
            ids.push("history-header".to_string());
        }
        for entry in entries.iter() {
            let id = rows
                .get(entry.row_index)
                .map(crate::timeline_view_parts::row_id)
                .unwrap_or_default();
            match entry.block_index {
                Some(block) => ids.push(format!("row:{id}:{block}")),
                None => ids.push(format!("row:{id}")),
            }
        }
        for tail_ix in 0..tail_count {
            let tail_id = self
                .queue_tail
                .entry_id(tail_ix)
                .unwrap_or_else(|| tail_ix.to_string());
            ids.push(format!("tail:{tail_id}"));
        }
        self.bar_target.sync_row_ids(ids);
    }

    pub(super) fn apply_bar_drag_target(
        &mut self,
        target: TimelineDragTarget,
        moved_down: bool,
        cx: &mut Context<Self>,
    ) {
        let count = self.list_item_count();
        match target {
            TimelineDragTarget::Start => {
                if count > 0 {
                    self.list.scroll_to(ListOffset {
                        item_ix: 0,
                        offset_in_item: px(MIN_OFFSET),
                    });
                }
            }
            TimelineDragTarget::End => {
                if count > 0 {
                    self.list.scroll_to_end();
                }
            }
            TimelineDragTarget::Offset {
                item_ix,
                offset_in_item,
            } => {
                if count > 0 {
                    self.list.scroll_to(ListOffset {
                        item_ix: item_ix.min(count.saturating_sub(1)),
                        offset_in_item: px(offset_in_item.max(MIN_OFFSET)),
                    });
                }
            }
        }
        let kind = drag_target_scroll_kind(target, moved_down);
        self.cancel_go_to_start(GoToStartCancelReason::Thumb);
        self.record_person_scroll(kind, false, cx);
    }
}
