//! Timeline tail integration for the queued message list and stop line.

use gpui::{Context, FocusHandle, IntoElement, Styled, Window, div, list, px};

use super::TimelineView;
use crate::queue_view::TimelineTailUpdate;
use crate::route_view::ThreadData;
use crate::theme::TIMELINE_ROW_HEIGHT_HINT;
use crate::timeline_layout::column_layout;
use crate::timeline_row_view::{RenderContext, render_row};
use crate::timeline_view_parts::{FocusMap, ensure_focus_in};

impl TimelineView {
    pub(crate) fn apply_thread_data_and_tail(
        &mut self,
        data: Option<ThreadData>,
        tail: TimelineTailUpdate,
        cx: &mut Context<Self>,
    ) {
        let previous_entry = self.scroll_identity();
        let previous_visible = self.previous_visible_rows();
        let old_tail = self.queue_tail.entry_count();
        let old_runs = self.queue_tail.row_ids();
        let tail_grew = tail
            .rows
            .iter()
            .any(|row| !old_runs.contains(row.run_id.as_str()));
        let tail_changed = self.queue_tail.apply_update(tail);
        let new_tail = self.queue_tail.entry_count();
        self.sync_clock(cx);
        let next_note = data.as_ref().and_then(|value| value.note);
        let note_changed = self.note != next_note;
        self.note = next_note;
        let change = self.model.apply_thread_data_change(data.as_ref());
        if tail_grew && !change.first_load {
            self.model.note_tail_grew();
        }
        let live_changed = if change.rows_reset {
            self.sync_rows_full_with_place(previous_entry, previous_visible, cx);
            false
        } else {
            if let Some(index) = change.changed_row {
                self.update_changed_row(index, cx);
            }
            if tail_changed || old_tail != new_tail {
                self.apply_tail_count_change(old_tail, new_tail, previous_entry, previous_visible);
            }
            self.sync_live_run_labels()
        };
        self.ensure_run_status_timer(cx);
        if change.rows_changed() || live_changed || note_changed || tail_changed {
            cx.notify();
        }
    }

    pub(crate) fn set_queue_tail(&mut self, tail: TimelineTailUpdate, cx: &mut Context<Self>) {
        let previous_entry = self.scroll_identity();
        let previous_visible = self.previous_visible_rows();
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
        if tail_grew {
            self.model.note_tail_grew();
        }
        self.apply_tail_count_change(old_tail, new_tail, previous_entry, previous_visible);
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
        previous_entry: Option<(String, Option<usize>, gpui::Pixels)>,
        previous_visible: Vec<String>,
    ) {
        let base_count = self.entries.borrow().len();
        let old_total = base_count.saturating_add(old_tail);
        let new_total = base_count.saturating_add(new_tail);
        match (old_total, new_total) {
            (_, 0) => self.list.reset(0),
            (0, new_total) => {
                self.list
                    .reset_with_uniform_height(new_total, px(TIMELINE_ROW_HEIGHT_HINT));
            }
            (old_total, new_total) if old_tail != new_tail => {
                self.list.splice(base_count..old_total, new_tail);
                if new_tail > 0 {
                    self.remeasure_entries(base_count..new_total);
                }
            }
            (_, new_total) if new_tail > 0 => {
                self.remeasure_entries(base_count..new_total);
            }
            _ => {}
        }
        self.entry_count = new_total;
        self.restore_or_follow(previous_entry, previous_visible);
    }

    pub(super) fn list_element(&self, context: RenderContext) -> gpui::List {
        let (rows, entries) = (self.rows.clone(), self.entries.clone());
        let tail = self.queue_tail.data.clone();
        let tail_focus = self.queue_tail.focus.clone();
        list(self.list.clone(), move |index, window, cx| {
            let base_len = entries.borrow().len();
            if index >= base_len {
                return crate::queue_view::render_tail_entry(
                    index.saturating_sub(base_len),
                    &tail,
                    &tail_focus,
                    &context,
                    cx,
                );
            }
            let Some(entry) = entries.borrow().get(index).cloned() else {
                return div().into_any_element();
            };
            render_row(&entry, rows.borrow().as_slice(), &context, window, cx)
        })
        .flex_1()
        .w_full()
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
            if self.entry_count > 0 {
                self.remeasure_entries(0..self.entry_count);
            }
        }
        column.width
    }

    pub(super) fn ensure_controls(
        &self,
        focus: &FocusMap,
        cx: &mut Context<Self>,
        notice: bool,
        scroll: bool,
    ) {
        if scroll {
            let _ = ensure_focus_in(focus, "scroll-end", cx);
        } else {
            focus.borrow_mut().remove("scroll-end");
        }
        if notice {
            let _ = ensure_focus_in(focus, "notice-close", cx);
        } else {
            focus.borrow_mut().remove("notice-close");
        }
    }
}
