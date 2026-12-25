//! Timeline scroll bar target backed by row-based geometry and locked drag state.

use std::cell::RefCell;

use gpui::{App, Context, ListOffset, ListState, WeakEntity, Window, px};

use super::TimelineView;
use crate::scroll_bar_model::ScrollThumb;
use crate::scroll_bar_view::{ScrollMetrics, ScrollTarget};
use crate::timeline_go_to_start::GoToStartCancelReason;
use crate::timeline_history::HISTORY_AUTO_LOAD_BAND;
use crate::timeline_scroll_model::{
    ROW_END_PIXEL_EPSILON, RowScrollGeometry, RowScrollSnapshot, TIMELINE_DRAG_END_EPSILON,
    TimelineDragModel, TimelineDragTarget, drag_target_scroll_kind, row_scroll_geometry,
};

/// Element id and debug selector for the timeline scroll bar.
pub const TIMELINE_SCROLL_BAR_ID: &str = "scroll-bar-timeline";

const MIN_OFFSET: f32 = 0.0;

pub(super) fn list_row_scroll_geometry(list: &ListState) -> RowScrollGeometry {
    let viewport = list.viewport_bounds();
    let vp_top = viewport.top().as_f32();
    let vp_bottom = viewport.bottom().as_f32();
    let part_height = viewport.size.height.as_f32();
    let row_count = list.item_count();
    let top = list.logical_scroll_top();
    let top_offset_px = top.offset_in_item.as_f32().max(MIN_OFFSET);
    let mut top_row_height_px = MIN_OFFSET;
    let mut visible_rows = MIN_OFFSET;
    let mut last_row_bottom = None;
    for ix in top.item_ix..row_count {
        let Some(bounds) = list.bounds_for_item(ix) else {
            break;
        };
        let row_top = bounds.top().as_f32();
        let row_bottom = bounds.bottom().as_f32();
        let row_height = bounds.size.height.as_f32();
        if row_top >= vp_bottom {
            break;
        }
        if ix == top.item_ix {
            top_row_height_px = row_height;
        }
        if row_height > MIN_OFFSET {
            let overlap = (row_bottom.min(vp_bottom) - row_top.max(vp_top)).max(MIN_OFFSET);
            visible_rows += (overlap / row_height).clamp(MIN_OFFSET, 1.0);
        }
        if ix + 1 == row_count {
            last_row_bottom = Some(row_bottom);
        }
    }
    let at_end = top.item_ix >= row_count
        || last_row_bottom.is_some_and(|bottom| bottom <= vp_bottom + ROW_END_PIXEL_EPSILON);
    let all_rows_visible = row_count == 0
        || (top.item_ix == 0
            && top_offset_px <= ROW_END_PIXEL_EPSILON
            && last_row_bottom.is_some_and(|bottom| bottom <= vp_bottom + ROW_END_PIXEL_EPSILON));
    row_scroll_geometry(RowScrollSnapshot {
        part_height,
        row_count,
        top_index: top.item_ix,
        top_offset_px,
        top_row_height_px,
        visible_rows,
        at_end,
        all_rows_visible,
    })
}

pub(super) fn list_scroll_metrics(list: &ListState) -> ScrollMetrics {
    let geometry = list_row_scroll_geometry(list);
    ScrollMetrics {
        part_height: geometry.part_height,
        content_height: geometry.content_height,
        offset: geometry.offset,
    }
}

pub(super) fn visible_measured_rows(list: &ListState) -> Vec<(usize, f32)> {
    let vp_bottom = list.viewport_bounds().bottom().as_f32();
    let row_count = list.item_count();
    let top = list.logical_scroll_top();
    let mut rows = Vec::new();
    for ix in top.item_ix..row_count {
        let Some(bounds) = list.bounds_for_item(ix) else {
            break;
        };
        if bounds.top().as_f32() >= vp_bottom {
            break;
        }
        let height = bounds.size.height.as_f32();
        if height > MIN_OFFSET {
            rows.push((ix, height));
        }
    }
    rows
}

pub(super) struct TimelineScrollTarget {
    list: ListState,
    weak: WeakEntity<TimelineView>,
    drag: RefCell<Option<TimelineDragModel>>,
    start_anchor: RefCell<Option<ListOffset>>,
}

impl TimelineScrollTarget {
    pub(super) fn new(list: ListState, weak: WeakEntity<TimelineView>) -> Self {
        Self {
            list,
            weak,
            drag: RefCell::new(None),
            start_anchor: RefCell::new(None),
        }
    }

    pub(super) fn note_prepended(&self, added_entries: usize) {
        if let Some(drag) = self.drag.borrow_mut().as_mut() {
            drag.note_prepended(added_entries);
            if added_entries > 0 && drag.current_offset() <= TIMELINE_DRAG_END_EPSILON {
                *self.start_anchor.borrow_mut() = Some(self.list.logical_scroll_top());
            }
        }
    }

    pub(super) fn capture_drag_start_anchor(&self) {
        if let Some(drag) = *self.drag.borrow()
            && drag.prepended_entries() > 0
            && drag.current_offset() <= TIMELINE_DRAG_END_EPSILON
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

    pub(super) fn cancel(&self) {
        *self.drag.borrow_mut() = None;
        *self.start_anchor.borrow_mut() = None;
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
        let geometry = list_row_scroll_geometry(&self.list);
        let drag = TimelineDragModel::begin_thumb_grab(geometry, pointer_y)?;
        let thumb = drag.thumb();
        *self.drag.borrow_mut() = Some(drag);
        *self.start_anchor.borrow_mut() = None;
        Some(thumb)
    }

    fn start_track_press(
        &self,
        pointer_y: f32,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<ScrollThumb> {
        let geometry = list_row_scroll_geometry(&self.list);
        let (drag, target) = TimelineDragModel::begin_track_press(geometry, pointer_y)?;
        let moved_down = drag.current_offset() >= geometry.offset;
        let thumb = drag.thumb();
        *self.drag.borrow_mut() = Some(drag);
        *self.start_anchor.borrow_mut() = None;
        let _ = self.weak.update(cx, |view, cx| {
            view.cancel_go_to_start(GoToStartCancelReason::Track);
            view.apply_bar_drag_target(target, moved_down, cx)
        });
        Some(thumb)
    }

    fn drag_move(&self, pointer_y: f32, _window: &mut Window, cx: &mut App) -> Option<ScrollThumb> {
        // Release the drag borrow before updating the timeline view.
        let (target, moved_down, thumb) = {
            let mut guard = self.drag.borrow_mut();
            let drag = guard.as_mut()?;
            let (target, moved_down) = drag.move_pointer(pointer_y)?;
            (target, moved_down, drag.thumb())
        };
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
        let geometry = list_row_scroll_geometry(&self.list);
        (geometry.rows_above, geometry.scrollable_rows)
    }

    pub(super) fn should_follow_end(&self) -> bool {
        self.model.follow().is_following() && !self.is_scrollbar_dragging()
    }

    pub(super) fn should_hold_end(&self) -> bool {
        (self.model.follow().is_following() || self.pinned_to_end) && !self.is_scrollbar_dragging()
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
                    let offset_in_item = self
                        .list
                        .bounds_for_item(clamped_ix)
                        .map_or(MIN_OFFSET, |bounds| {
                            (row_fraction * bounds.size.height.as_f32()).max(MIN_OFFSET)
                        });
                    self.list.scroll_to(ListOffset {
                        item_ix: clamped_ix,
                        offset_in_item: px(offset_in_item),
                    });
                }
            }
        }
        let kind = drag_target_scroll_kind(target, moved_down);
        self.cancel_go_to_start(GoToStartCancelReason::Thumb);
        self.record_person_scroll(kind, false, cx);
    }
}
