//! Timeline scroll bar target backed by ViewPlace and bracketed closed-loop drag.

use std::cell::{Cell, RefCell};

use gpui::{App, Context, ListOffset, ListState, WeakEntity, Window, px};

use super::TimelineView;
use crate::scroll_bar_model::{self, ScrollThumb};
use crate::scroll_bar_view::{ScrollMetrics, ScrollTarget};
use crate::theme::{SCROLL_KEY_LINE_HEIGHT, TIMELINE_ROW_HEIGHT_HINT};
use crate::timeline_go_to_start::GoToStartCancelReason;
use crate::timeline_history::HISTORY_AUTO_LOAD_BAND;
use crate::timeline_scroll_model::{
    TIMELINE_DRAG_MIN_VIEW_MOVE_PX, TimelineDragModel, TimelineDragTarget, ViewPlace,
    drag_target_scroll_kind, view_place_from_bounds,
};

/// Element id and debug selector for the timeline scroll bar.
pub const TIMELINE_SCROLL_BAR_ID: &str = "scroll-bar-timeline";

const MIN_OFFSET: f32 = 0.0;

pub(super) fn list_view_place(list: &ListState) -> ViewPlace {
    let viewport = list.viewport_bounds();
    let vp_top = viewport.top().as_f32();
    let vp_bottom = viewport.bottom().as_f32();
    let part_height = viewport.size.height.as_f32();
    let row_count = list.item_count();
    let top_index = list.logical_scroll_top().item_ix;
    view_place_from_bounds(part_height, vp_top, vp_bottom, row_count, top_index, |ix| {
        list.bounds_for_item(ix)
            .map(|bounds| (bounds.top().as_f32(), bounds.bottom().as_f32()))
    })
}

pub(super) fn list_scroll_metrics(list: &ListState) -> ScrollMetrics {
    let place = list_view_place(list);
    ScrollMetrics {
        part_height: place.part_height,
        content_height: place.content_height,
        offset: place.offset,
    }
}

fn nearest_known_row_height(list: &ListState, target_ix: usize, count: usize) -> f32 {
    if let Some(bounds) = list.bounds_for_item(target_ix) {
        let height = bounds.size.height.as_f32();
        if height > MIN_OFFSET {
            return height;
        }
    }
    let top_ix = list.logical_scroll_top().item_ix;
    let mut best: Option<(usize, f32)> = None;
    for ix in top_ix..count {
        let Some(bounds) = list.bounds_for_item(ix) else {
            break;
        };
        let height = bounds.size.height.as_f32();
        if height <= MIN_OFFSET {
            continue;
        }
        let dist = ix.abs_diff(target_ix);
        if best.is_none_or(|(best_dist, _)| dist < best_dist) {
            best = Some((dist, height));
        }
    }
    best.map_or(TIMELINE_ROW_HEIGHT_HINT, |(_, height)| height)
}

pub(super) struct TimelineScrollTarget {
    list: ListState,
    weak: WeakEntity<TimelineView>,
    drag: RefCell<Option<TimelineDragModel>>,
    start_anchor: RefCell<Option<ListOffset>>,
    last_step_origin: RefCell<Option<(ListOffset, f32)>>,
    settle_scheduled: Cell<bool>,
}

impl TimelineScrollTarget {
    pub(super) fn new(list: ListState, weak: WeakEntity<TimelineView>) -> Self {
        Self {
            list,
            weak,
            drag: RefCell::new(None),
            start_anchor: RefCell::new(None),
            last_step_origin: RefCell::new(None),
            settle_scheduled: Cell::new(false),
        }
    }

    pub(super) fn note_prepended(&self, added_entries: usize) {
        if let Some(drag) = self.drag.borrow_mut().as_mut() {
            drag.note_prepended(added_entries);
            if added_entries > 0 && drag.is_at_start() {
                *self.start_anchor.borrow_mut() = Some(self.list.logical_scroll_top());
            }
        }
    }

    pub(super) fn capture_drag_start_anchor(&self) {
        if let Some(drag) = *self.drag.borrow()
            && drag.prepended_entries() > 0
            && drag.is_at_start()
        {
            *self.start_anchor.borrow_mut() = Some(self.list.logical_scroll_top());
        }
    }

    pub(super) fn drag_start_offset(&self, prepended_entries: usize, count: usize) -> ListOffset {
        let fallback = ListOffset {
            item_ix: prepended_entries.min(count.saturating_sub(1)),
            offset_in_item: px(MIN_OFFSET),
        };
        if prepended_entries == 0 {
            return fallback;
        }
        self.start_anchor
            .borrow()
            .filter(|anchor| anchor.item_ix < count)
            .unwrap_or(fallback)
    }

    pub(super) fn take_settle_schedule(&self) -> bool {
        let settling = self
            .drag
            .borrow()
            .is_some_and(TimelineDragModel::is_settling);
        if !settling || self.settle_scheduled.get() {
            return false;
        }
        self.settle_scheduled.set(true);
        true
    }

    pub(super) fn step_after_layout(&self) -> Option<(TimelineDragTarget, bool)> {
        self.settle_scheduled.set(false);
        let place = list_view_place(&self.list);
        let now_offset = self.list.logical_scroll_top();
        let moved_less_than_one_px =
            self.last_step_origin
                .borrow()
                .is_some_and(|(prev_off, prev_top)| {
                    let same_row_small = now_offset.item_ix == prev_off.item_ix
                        && (now_offset.offset_in_item - prev_off.offset_in_item)
                            .as_f32()
                            .abs()
                            < TIMELINE_DRAG_MIN_VIEW_MOVE_PX;
                    let row_h =
                        nearest_known_row_height(&self.list, now_offset.item_ix, place.row_count);
                    let top_small =
                        (place.top - prev_top).abs() * row_h < TIMELINE_DRAG_MIN_VIEW_MOVE_PX;
                    same_row_small || top_small
                });
        let step = {
            let mut guard = self.drag.borrow_mut();
            let drag = guard.as_mut()?;
            drag.step_after_layout(place, moved_less_than_one_px)
        };
        if step.is_some() {
            *self.last_step_origin.borrow_mut() = Some((now_offset, place.top));
        }
        step
    }

    pub(super) fn cancel(&self) {
        *self.drag.borrow_mut() = None;
        *self.start_anchor.borrow_mut() = None;
        *self.last_step_origin.borrow_mut() = None;
        self.settle_scheduled.set(false);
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
        list_scroll_metrics(&self.list)
    }

    fn start_thumb_grab(
        &self,
        pointer_y: f32,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<ScrollThumb> {
        let place = list_view_place(&self.list);
        let drag = TimelineDragModel::begin_thumb_grab(place, pointer_y)?;
        let thumb = drag.thumb();
        *self.drag.borrow_mut() = Some(drag);
        *self.start_anchor.borrow_mut() = None;
        *self.last_step_origin.borrow_mut() = None;
        self.settle_scheduled.set(false);
        Some(thumb)
    }

    fn start_track_press(
        &self,
        pointer_y: f32,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<ScrollThumb> {
        let place = list_view_place(&self.list);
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
        let place = list_view_place(&self.list);
        let now_offset = self.list.logical_scroll_top();
        let (target, moved_down, thumb) = {
            let mut guard = self.drag.borrow_mut();
            let drag = guard.as_mut()?;
            let (target, moved_down) = drag.move_pointer(pointer_y, place)?;
            (target, moved_down, drag.thumb())
        };
        *self.last_step_origin.borrow_mut() = Some((now_offset, place.top));
        let _ = self.weak.update(cx, |view, cx| {
            view.apply_bar_drag_target(target, moved_down, cx)
        });
        Some(thumb)
    }

    fn drag_thumb(&self) -> Option<ScrollThumb> {
        self.drag.borrow().map(TimelineDragModel::thumb)
    }

    fn drag_part_height(&self) -> Option<f32> {
        self.drag.borrow().map(TimelineDragModel::part_height)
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
        let place = list_view_place(&self.list);
        (place.top, place.scrollable_rows())
    }

    pub(super) fn should_follow_end(&self) -> bool {
        self.model.follow().is_following() && !self.is_scrollbar_dragging()
    }

    pub(super) fn should_hold_end(&self) -> bool {
        (self.model.follow().is_following() || self.pinned_to_end) && !self.is_scrollbar_dragging()
    }

    pub(super) fn step_drag_settle(&mut self, cx: &mut Context<Self>) {
        if !self.is_scrollbar_dragging() {
            return;
        }
        if let Some((target, moved_down)) = self.bar_target.step_after_layout() {
            self.apply_bar_drag_target(target, moved_down, cx);
        }
    }

    pub(super) fn apply_bar_drag_target(
        &mut self,
        target: TimelineDragTarget,
        moved_down: bool,
        cx: &mut Context<Self>,
    ) {
        let count = self.list_item_count();
        match target {
            TimelineDragTarget::StartOfDrag { prepended_entries } => {
                if count > 0 {
                    let offset = self.bar_target.drag_start_offset(prepended_entries, count);
                    self.list.scroll_to(offset);
                }
            }
            TimelineDragTarget::End => {
                if count > 0 {
                    self.list.scroll_to_end();
                }
            }
            TimelineDragTarget::Row {
                item_ix,
                row_fraction,
            } => {
                if count > 0 {
                    let clamped_ix = item_ix.min(count.saturating_sub(1));
                    let row_height = nearest_known_row_height(&self.list, clamped_ix, count);
                    self.list.scroll_to(ListOffset {
                        item_ix: clamped_ix,
                        offset_in_item: px((row_fraction * row_height).max(MIN_OFFSET)),
                    });
                }
            }
        }
        let kind = drag_target_scroll_kind(target, moved_down);
        self.cancel_go_to_start(GoToStartCancelReason::Thumb);
        self.record_person_scroll(kind, false, cx);
    }
}
