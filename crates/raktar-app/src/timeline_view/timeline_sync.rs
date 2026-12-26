//! Row synchronization, remeasure helpers and reading-place restore for TimelineView.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use gpui::Context;

use super::TimelineView;
use super::timeline_place::{CapturedPlace, ScrollAnchor};
use crate::timeline_follow::KeptPlace;
use crate::timeline_row_view::TimelineEntry;
use crate::timeline_view_parts::{
    build_entries_and_ranges, prune_focus, restore_parsed_place, restore_place, row_id,
};

impl TimelineView {
    pub(crate) fn sync_rows_full(&mut self, cx: &mut Context<Self>) {
        self.sync_rows_with_policy(false, cx);
    }

    pub(super) fn sync_rows_with_policy(&mut self, preserve_anchor: bool, cx: &mut Context<Self>) {
        let previous = self.capture_place();
        self.sync_rows_with_policy_and_place(preserve_anchor, previous, cx);
    }

    pub(super) fn sync_rows_with_policy_and_place(
        &mut self,
        preserve_anchor: bool,
        previous: CapturedPlace,
        cx: &mut Context<Self>,
    ) {
        self.clear_pending_follow();
        #[cfg(test)]
        {
            self.full_sync_count = self.full_sync_count.saturating_add(1);
        }
        let header_gap = preserve_anchor.then(|| self.capture_header_gap()).flatten();
        let (next_entries, next_ranges) = self.rebuild_row_entries(cx);
        self.rows_generation = self.rows_generation.wrapping_add(1);
        self.apply_rebuilt_entries(next_entries, next_ranges, cx);
        self.restore_place_after_sync(preserve_anchor, previous, header_gap);
        self.sync_bar_row_ids();
    }

    fn apply_rebuilt_entries(
        &mut self,
        next_entries: Vec<TimelineEntry>,
        next_ranges: Vec<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        let new = next_entries
            .len()
            .saturating_add(self.queue_tail.entry_count());
        if new == 0 || self.model.shows_empty_note() {
            self.scroll_bar.update(cx, |bar, cx| bar.cancel_drag(cx));
            self.bar_target.cancel();
        }
        self.reset_list_for_entries(new);
        *self.entries.borrow_mut() = next_entries;
        self.entry_ranges = next_ranges;
        self.expanded = Rc::new(self.model.expanded_rows().clone());
        self.entry_count = new;
        prune_focus(&self.focus, &self.row_positions);
        let keep_ids: HashSet<String> = self.row_positions.keys().cloned().collect();
        self.approval.retain_ids(&keep_ids);
        self.text_heights.borrow_mut().retain_ids(&keep_ids);
        self.sync_selection_snapshot_full(cx);
    }

    fn restore_place_after_sync(
        &mut self,
        preserve_anchor: bool,
        previous: CapturedPlace,
        header_gap: Option<(String, f32)>,
    ) {
        if preserve_anchor {
            self.pending_place = None;
            self.pinned_to_end = false;
            let anchor = previous.anchor.and_then(ScrollAnchor::into_item_anchor);
            self.restore_previous_place(CapturedPlace {
                anchor,
                visible: previous.visible,
            });
            self.apply_header_gap(header_gap);
        } else {
            self.restore_place_or_reanchor_gap(previous);
        }
    }

    pub(super) fn restore_place_or_reanchor_gap(&mut self, previous: CapturedPlace) {
        if !self.should_follow_end()
            && self.pending_place.is_none()
            && self.has_pending_anchor_gap()
            && self.reanchor_pending_gap()
        {
            self.pinned_to_end = false;
            return;
        }
        self.clear_pending_anchor_gap();
        self.restore_or_follow(previous);
    }

    fn rebuild_row_entries(
        &mut self,
        cx: &mut Context<Self>,
    ) -> (Vec<TimelineEntry>, Vec<Range<usize>>) {
        let next_rows = self.model.rows().to_vec();
        let mut positions = HashMap::with_capacity(next_rows.len());
        for (index, row) in next_rows.iter().enumerate() {
            positions.insert(row_id(row), index);
        }
        self.row_positions = Rc::new(positions);
        *self.rows.borrow_mut() = next_rows;
        self.sync_text_sources_full(cx);
        let block_counts: HashMap<String, usize> = self
            .text_sources
            .iter()
            .map(|(id, state)| (id.clone(), state.block_count))
            .collect();
        let rows = self.rows.borrow();
        build_entries_and_ranges(&rows, &block_counts)
    }

    pub(super) fn resolve_parsed_place(&mut self, id: &str) {
        let Some(place) = self.pending_place.clone() else {
            return;
        };
        if place.first_row != id {
            return;
        }
        let entries = self.entries.borrow();
        let rows = self.rows.borrow();
        restore_parsed_place(&self.list, &entries, &rows, self.header_offset(), &place);
        drop(rows);
        drop(entries);
        self.pending_place = None;
    }

    pub(super) fn restore_or_follow(&mut self, previous: CapturedPlace) {
        self.pinned_to_end = false;
        if self.should_follow_end() {
            self.pending_place = None;
            if self.list_item_count() > 0 {
                self.list.scroll_to_end();
            }
        } else if let Some(place) = self.pending_place.clone() {
            if self.try_restore_place(&place) {
                self.pending_place = None;
            }
        } else {
            self.restore_previous_place(previous);
        }
    }

    pub(super) fn update_changed_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(next_row) = self.model.rows().get(index).cloned() else {
            return;
        };
        self.clear_pending_follow();
        {
            let mut rows = self.rows.borrow_mut();
            if let Some(slot) = rows.get_mut(index) {
                *slot = next_row.clone();
            }
        }
        self.rows_generation = self.rows_generation.wrapping_add(1);
        self.ensure_row_source(index, &next_row, cx);
        let _ = self.sync_selection_snapshot_after_model_change(cx);
        self.remeasure_row(index);
        if self.should_follow_end() && self.list_item_count() > 0 {
            self.list.scroll_to_end();
        }
        if let Some(place) = self.pending_place.clone()
            && self.try_restore_place(&place)
        {
            self.pending_place = None;
        }
    }

    pub(super) fn sync_row_at(&mut self, index: usize) {
        let Some(next_row) = self.model.rows().get(index).cloned() else {
            return;
        };
        {
            let mut rows = self.rows.borrow_mut();
            if let Some(slot) = rows.get_mut(index) {
                *slot = next_row;
            }
        }
        self.rows_generation = self.rows_generation.wrapping_add(1);
        self.remeasure_row(index);
    }

    pub(super) fn remeasure_row(&self, index: usize) {
        let Some(range) = self.entry_ranges.get(index).cloned() else {
            return;
        };
        if range.start < range.end {
            self.remeasure_entries(range);
        }
    }

    pub(super) fn remeasure_header(&self) {
        self.bar_target.clear_pending_correction();
        self.list.remeasure_items(0..1);
    }

    pub(super) fn remeasure_entries(&self, range: Range<usize>) {
        self.bar_target.clear_pending_correction();
        #[cfg(test)]
        {
            self.remeasure_log
                .borrow_mut()
                .push((range.start, range.end));
        }
        let header = self.header_offset();
        self.list
            .remeasure_items(range.start.saturating_add(header)..range.end.saturating_add(header));
    }

    pub(super) fn try_restore_place(&mut self, place: &KeptPlace) -> bool {
        if let Some(done) = self.try_restore_tail_place(place) {
            return done;
        }
        let thread_loaded = self.model.has_loaded_thread();
        let header = self.header_offset();
        let (restored, pin_end) = {
            let entries = self.entries.borrow();
            let rows = self.rows.borrow();
            if restore_place(&self.list, &entries, &rows, thread_loaded, header, place) {
                let missing = !rows.iter().any(|row| row_id(row) == place.first_row);
                (true, place.at_end && missing)
            } else if !thread_loaded || self.text_sources.contains_key(&place.first_row) {
                (false, false)
            } else {
                (
                    restore_parsed_place(&self.list, &entries, &rows, header, place),
                    false,
                )
            }
        };
        if pin_end {
            self.pinned_to_end = true;
            self.clear_pending_anchor_gap();
        }
        restored
    }
}
