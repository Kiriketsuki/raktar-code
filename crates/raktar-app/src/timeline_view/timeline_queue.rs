//! Timeline tail integration for the queued message list and stop line.

use gpui::{Context, FocusHandle, Window, px};

use super::TimelineView;
use super::timeline_place::CapturedPlace;
use crate::queue_view::TimelineTailUpdate;
use crate::route_view::ThreadData;
use crate::theme::TIMELINE_ROW_HEIGHT_HINT;
use crate::timeline_go_to_start::GoToStartCancelReason;
use crate::timeline_layout::column_layout;

impl TimelineView {
    pub(crate) fn apply_thread_data_and_tail(
        &mut self,
        data: Option<ThreadData>,
        tail: TimelineTailUpdate,
        cx: &mut Context<Self>,
    ) {
        let previous = self.capture_place();
        let old_tail = self.queue_tail.entry_count();
        let old_runs = self.queue_tail.row_ids();
        let tail_grew = tail
            .rows
            .iter()
            .any(|row| !old_runs.contains(row.run_id.as_str()));
        self.sync_clock(cx);
        let next_note = data.as_ref().and_then(|value| value.note);
        let note_visibility_changed = self.chrome.note.is_some() != next_note.is_some();
        let note_changed = self.chrome.note != next_note;
        self.chrome.note = next_note;
        let before_history = self.model.history_phase().clone();
        let change = self.model.apply_thread_data_change(data.as_ref());
        let history_changed = *self.model.history_phase() != before_history;
        if history_changed {
            self.scroll
                .go_to_start
                .cancel(GoToStartCancelReason::SnapshotReset);
        }
        if tail_grew && !change.first_load {
            self.model.note_tail_grew();
        }
        let (tail_changed, live_changed) = if change.rows_reset {
            let tail_changed = self.queue_tail.apply_update(tail);
            self.sync_rows_with_policy_and_place(false, previous, cx);
            (tail_changed, false)
        } else {
            self.apply_incremental_tail_and_history(
                history_changed,
                change.changed_row,
                old_tail,
                tail,
                previous,
                cx,
            )
        };
        self.hold_end_for_note_change(note_visibility_changed);
        self.ensure_run_status_timer(cx);
        if change.rows_changed() || live_changed || note_changed || tail_changed || history_changed
        {
            cx.notify();
        }
    }

    pub(super) fn hold_end_for_note_change(&mut self, visibility_changed: bool) {
        if visibility_changed && self.should_hold_end() && self.list_item_count() > 0 {
            self.list.scroll_to_end();
        }
    }

    fn apply_incremental_tail_and_history(
        &mut self,
        history_changed: bool,
        changed_row: Option<usize>,
        old_tail: usize,
        tail: TimelineTailUpdate,
        previous: CapturedPlace,
        cx: &mut Context<Self>,
    ) -> (bool, bool) {
        if history_changed {
            self.sync_history_header_slot();
        }
        if let Some(index) = changed_row {
            self.update_changed_row(index, cx);
        }
        let selection_changed = self.sync_selection_snapshot_after_model_change(cx);
        let tail_changed = self.queue_tail.apply_update(tail);
        let new_tail = self.queue_tail.entry_count();
        if tail_changed || old_tail != new_tail {
            self.apply_tail_count_change(old_tail, new_tail, previous);
        }
        (
            tail_changed,
            self.sync_live_run_labels(cx) || selection_changed,
        )
    }

    pub(crate) fn set_queue_tail(&mut self, tail: TimelineTailUpdate, cx: &mut Context<Self>) {
        let previous = self.capture_place();
        let old_tail = self.queue_tail.entry_count();
        let old_runs = self.queue_tail.row_ids();
        let tail_grew = tail
            .rows
            .iter()
            .any(|row| !old_runs.contains(row.run_id.as_str()));
        let changed = self.queue_tail.apply_update(tail);
        let new_tail = self.queue_tail.entry_count();
        if !changed && old_tail == new_tail {
            return;
        }
        self.clear_pending_follow();
        if tail_grew {
            self.model.note_tail_grew();
        }
        self.apply_tail_count_change(old_tail, new_tail, previous);
        cx.notify();
    }

    pub(crate) fn queue_row_focus_handle(
        &self,
        run_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<FocusHandle> {
        let exists = self
            .queue_tail
            .data
            .borrow()
            .rows
            .iter()
            .any(|row| row.run_id == run_id);
        exists.then(|| {
            self.queue_tail
                .row_focus_handle(run_id, || crate::control_look::control_focus_handle(cx))
        })
    }

    fn apply_tail_count_change(
        &mut self,
        old_tail: usize,
        new_tail: usize,
        previous: CapturedPlace,
    ) {
        if old_tail == 0 && new_tail == 0 {
            return;
        }
        self.clear_pending_follow();
        let base_count = self.entries.borrow().len();
        let new_entries = base_count.saturating_add(new_tail);
        let new_total = new_entries.saturating_add(self.header_offset());
        match new_total {
            0 => self.list.reset(0),
            new_total if old_tail != new_tail => {
                // Keep uniform height hints on unrendered tail rows so scroll math stays stable.
                self.list
                    .reset_with_uniform_height(new_total, px(TIMELINE_ROW_HEIGHT_HINT));
            }
            _ if new_tail > 0 => {
                self.remeasure_entries(base_count..new_entries);
            }
            _ => {}
        }
        self.entry_count = new_entries;
        if self.has_pending_anchor_gap() {
            self.reanchor_pending_gap();
        } else {
            self.restore_or_follow(previous);
        }
        self.sync_bar_row_ids();
    }

    pub(super) fn sync_column_width(&mut self, window: &Window) -> f32 {
        let window_width = window.viewport_size().width.as_f32();
        let area_width = if self.area_width > 0.0 {
            self.area_width
        } else {
            window_width
        };
        let column = column_layout(window_width, area_width);
        if (column.width - self.last_column_width).abs() > f32::EPSILON {
            self.last_column_width = column.width;
            if self.history.header {
                self.remeasure_header();
            }
            if self.entry_count > 0 {
                self.remeasure_entries(0..self.entry_count);
            }
            if self.pinned_to_end && !self.is_scrollbar_dragging() && self.list_item_count() > 0 {
                self.list.scroll_to_end();
            }
        }
        column.width
    }
}
