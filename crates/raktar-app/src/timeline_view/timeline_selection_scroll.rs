//! Edge auto-scroll and start/end drag extension for timeline text selection.

use gpui::{Context, Pixels, Point, px};

use super::TimelineView;
use crate::timeline_go_to_start::GoToStartCancelReason;
use crate::timeline_selection::{EDGE_SCROLL_INTERVAL, edge_scroll_delta};
use crate::timeline_view_parts::{distance_from_end, distance_from_top, row_id};

const EDGE_STOP_EPSILON: f32 = 0.5;

impl TimelineView {
    pub(super) fn ensure_edge_scroll_task(&mut self, cx: &mut Context<Self>) {
        if self.selection.edge_scroll_task.is_some() {
            return;
        }
        self.selection.edge_scroll_generation =
            self.selection.edge_scroll_generation.wrapping_add(1);
        let generation = self.selection.edge_scroll_generation;
        self.selection.edge_scroll_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(EDGE_SCROLL_INTERVAL).await;
                let keep = this.update(cx, |view, cx| view.step_edge_scroll(generation, cx));
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        }));
    }

    fn step_edge_scroll(&mut self, generation: u64, cx: &mut Context<Self>) -> bool {
        if self.selection.edge_scroll_generation != generation || !self.model.is_selecting() {
            return false;
        }
        let Some(position) = self.selection.drag_pointer else {
            self.selection.stop_edge_scroll();
            return false;
        };
        let viewport = self.list.viewport_bounds();
        let delta = edge_scroll_delta(
            position.y.as_f32(),
            viewport.top().as_f32(),
            viewport.bottom().as_f32(),
        );
        if delta == 0.0 {
            self.selection.stop_edge_scroll();
            return false;
        }
        if delta < 0.0 {
            self.step_edge_scroll_up(delta, position, cx)
        } else {
            self.step_edge_scroll_down(delta, position, cx)
        }
    }

    pub(super) fn resume_edge_scroll_if_outside(&mut self, cx: &mut Context<Self>) {
        if !self.model.is_selecting() {
            return;
        }
        let Some(position) = self.selection.drag_pointer else {
            return;
        };
        let viewport = self.list.viewport_bounds();
        let delta = edge_scroll_delta(
            position.y.as_f32(),
            viewport.top().as_f32(),
            viewport.bottom().as_f32(),
        );
        if delta < 0.0 {
            self.ensure_edge_scroll_task(cx);
        }
    }

    fn step_edge_scroll_up(
        &mut self,
        delta: f32,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let count = self.list_item_count();
        let top = self.list.logical_scroll_top();
        let at_top = distance_from_top(&self.list, count) <= EDGE_STOP_EPSILON
            && top.item_ix == 0
            && top.offset_in_item.as_f32() <= EDGE_STOP_EPSILON;
        self.cancel_go_to_start(GoToStartCancelReason::Wheel);
        self.clear_pending_person_scroll();
        self.bar_target.clear_pending_correction();
        self.clear_held_place();
        self.model.person_scrolled(f32::INFINITY);
        if at_top {
            self.maybe_auto_load_older_current(cx);
            self.extend_to_timeline_start(cx);
            self.selection.stop_edge_scroll();
            return false;
        }
        self.list.scroll_by(px(delta));
        self.maybe_auto_load_older_current(cx);
        let _ = self.extend_selection_to_point(position, cx);
        self.selection.pending_drag_extend = true;
        self.notify_scroll_bar(cx);
        cx.notify();
        true
    }

    fn step_edge_scroll_down(
        &mut self,
        delta: f32,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let count = self.list_item_count();
        let before = distance_from_end(&self.list, count);
        self.cancel_go_to_start(GoToStartCancelReason::Wheel);
        self.clear_pending_person_scroll();
        self.bar_target.clear_pending_correction();
        self.clear_held_place();
        self.list.scroll_by(px(delta));
        let after = distance_from_end(&self.list, count);
        self.model.person_scrolled(after);
        let _ = self.extend_selection_to_point(position, cx);
        self.selection.pending_drag_extend = true;
        self.notify_scroll_bar(cx);
        cx.notify();
        if before <= EDGE_STOP_EPSILON && after <= EDGE_STOP_EPSILON {
            self.extend_to_timeline_end(cx);
            self.selection.stop_edge_scroll();
            return false;
        }
        true
    }

    fn extend_to_timeline_start(&mut self, cx: &mut Context<Self>) {
        let target = self.model.rows().iter().find_map(|row| {
            let blocks = self.model.row_selectable_blocks(row);
            let (block_index, text) = blocks.into_iter().next()?;
            Some((row_id(row), block_index, text))
        });
        let Some((id, block_index, text)) = target else {
            return;
        };
        let old_span = self.model.selection_row_span();
        if self.model.extend_selection(&id, block_index, 0, &text) {
            self.sync_selection_snapshot_only();
            self.notify_selection_span(old_span, self.model.selection_row_span(), cx);
        }
    }

    fn extend_to_timeline_end(&mut self, cx: &mut Context<Self>) {
        let target = self.model.rows().iter().rev().find_map(|row| {
            let blocks = self.model.row_selectable_blocks(row);
            let (block_index, text) = blocks.into_iter().last()?;
            Some((row_id(row), block_index, text))
        });
        let Some((id, block_index, text)) = target else {
            return;
        };
        let old_span = self.model.selection_row_span();
        if self
            .model
            .extend_selection(&id, block_index, text.len(), &text)
        {
            self.sync_selection_snapshot_only();
            self.notify_selection_span(old_span, self.model.selection_row_span(), cx);
        }
    }
}
