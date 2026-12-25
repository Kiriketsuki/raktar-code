//! Timeline scroll bar target backed by locked drag geometry.

use std::cell::RefCell;

use gpui::{App, Context, ListOffset, ListState, Point, WeakEntity, Window, px};

use super::TimelineView;
use crate::scroll_bar_model::ScrollThumb;
use crate::scroll_bar_view::{ScrollMetrics, ScrollTarget};
use crate::timeline_go_to_start::GoToStartCancelReason;
use crate::timeline_history::HISTORY_AUTO_LOAD_BAND;
use crate::timeline_scroll_model::{
    TimelineDragModel, TimelineDragTarget, drag_target_scroll_kind, resolve_drag_pixel_offset,
};

/// Element id and debug selector for the timeline scroll bar.
pub const TIMELINE_SCROLL_BAR_ID: &str = "scroll-bar-timeline";

const MIN_OFFSET: f32 = 0.0;

pub(super) fn list_scroll_metrics(list: &ListState) -> ScrollMetrics {
    let part = list.viewport_bounds().size.height.as_f32();
    let max = list.max_offset_for_scrollbar().y.as_f32();
    let offset = -list.scroll_px_offset_for_scrollbar().y.as_f32();
    if !part.is_finite() || !max.is_finite() || !offset.is_finite() {
        return ScrollMetrics {
            part_height: MIN_OFFSET,
            content_height: MIN_OFFSET,
            offset: MIN_OFFSET,
        };
    }
    let part = part.max(MIN_OFFSET);
    let max = max.max(MIN_OFFSET);
    ScrollMetrics {
        part_height: part,
        content_height: part + max,
        offset: offset.clamp(MIN_OFFSET, max),
    }
}

pub(super) struct TimelineScrollTarget {
    list: ListState,
    weak: WeakEntity<TimelineView>,
    drag: RefCell<Option<TimelineDragModel>>,
}

impl TimelineScrollTarget {
    pub(super) fn new(list: ListState, weak: WeakEntity<TimelineView>) -> Self {
        Self {
            list,
            weak,
            drag: RefCell::new(None),
        }
    }

    pub(super) fn note_prepended(&self, added_entries: usize, added_height: f32) {
        if let Some(drag) = self.drag.borrow_mut().as_mut() {
            drag.note_prepended(added_entries, added_height);
        }
    }

    pub(super) fn cancel(&self) {
        *self.drag.borrow_mut() = None;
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
        let metrics = self.metrics();
        let drag = TimelineDragModel::begin_thumb_grab(
            metrics.part_height,
            metrics.content_height,
            metrics.offset,
            pointer_y,
        )?;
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
        let metrics = self.metrics();
        let (drag, target) = TimelineDragModel::begin_track_press(
            metrics.part_height,
            metrics.content_height,
            pointer_y,
        )?;
        let moved_down = drag.current_offset() >= metrics.offset;
        let thumb = drag.thumb();
        *self.drag.borrow_mut() = Some(drag);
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
        *self.drag.borrow_mut() = None;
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
                    let item_ix = prepended_entries.min(count.saturating_sub(1));
                    self.list.scroll_to(ListOffset {
                        item_ix,
                        offset_in_item: px(MIN_OFFSET),
                    });
                }
            }
            TimelineDragTarget::End => {
                if count > 0 {
                    self.list.scroll_to_end();
                }
            }
            TimelineDragTarget::Fraction {
                fraction,
                prepended_height,
            } => {
                let live_max = self.list.max_offset_for_scrollbar().y.as_f32();
                let offset = resolve_drag_pixel_offset(fraction, prepended_height, live_max);
                self.list
                    .set_offset_from_scrollbar(Point::new(px(MIN_OFFSET), px(-offset)));
            }
        }
        let kind = drag_target_scroll_kind(target, moved_down);
        self.cancel_go_to_start(GoToStartCancelReason::Thumb);
        self.record_person_scroll(kind, false, cx);
    }
}
