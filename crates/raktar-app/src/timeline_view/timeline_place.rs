//! Reading place capture and restore across timeline row changes.

use gpui::{ListOffset, px};

use super::TimelineView;
use crate::queue_view::is_tail_id;
use crate::timeline_follow::KeptPlace;
use crate::timeline_view_parts::{entry_identity, entry_position, row_id};

impl TimelineView {
    pub(super) fn scroll_identity(&self) -> Option<(String, Option<usize>, gpui::Pixels)> {
        let top = self.list.logical_scroll_top();
        let entries = self.entries.borrow();
        let tail_count = self.queue_tail.entry_count();
        if top.item_ix >= entries.len() && tail_count > 0 {
            let tail_index = top.item_ix.saturating_sub(entries.len());
            let (clamped, offset) = if tail_index >= tail_count {
                (tail_count - 1, px(0.0))
            } else {
                (tail_index, top.offset_in_item)
            };
            return self
                .queue_tail
                .entry_id(clamped)
                .map(|id| (id, None, offset));
        }
        let rows = self.rows.borrow();
        let offset = if top.item_ix >= entries.len() {
            px(0.0)
        } else {
            top.offset_in_item
        };
        entry_identity(&entries, &rows, top.item_ix, offset)
    }

    pub(super) fn previous_visible_rows(&self) -> Vec<String> {
        let top = self.list.logical_scroll_top();
        let entries = self.entries.borrow();
        let rows = self.rows.borrow();
        let mut ids = Vec::new();
        for entry in entries.iter().skip(top.item_ix) {
            let Some(row) = rows.get(entry.row_index) else {
                continue;
            };
            let id = row_id(row);
            if ids.last() != Some(&id) {
                ids.push(id);
            }
        }
        let tail_start = top.item_ix.saturating_sub(entries.len());
        ids.extend(self.queue_tail.entry_ids_from(tail_start));
        ids
    }

    pub(super) fn restore_previous_place(
        &mut self,
        previous_entry: Option<(String, Option<usize>, gpui::Pixels)>,
        previous_visible: Vec<String>,
    ) {
        let Some((row, block, offset)) = previous_entry else {
            return;
        };
        if self.scroll_to_row(&row, block, offset) {
            return;
        }
        if let Some(owner) = self.model.fold_anchor(&row).map(str::to_string)
            && self.scroll_to_row(&owner, None, px(0.0))
        {
            return;
        }
        for candidate in previous_visible {
            if candidate == row {
                continue;
            }
            if let Some(owner) = self.model.fold_anchor(&candidate).map(str::to_string)
                && self.scroll_to_row(&owner, None, px(0.0))
            {
                return;
            }
            if self.scroll_to_row(&candidate, None, px(0.0)) {
                return;
            }
        }
        if is_tail_id(&row) {
            self.scroll_to_tail_fallback();
        }
    }

    pub(super) fn try_restore_tail_place(&mut self, place: &KeptPlace) -> Option<bool> {
        if !is_tail_id(&place.first_row) {
            return None;
        }
        let base_len = self.entries.borrow().len();
        if let Some(tail_ix) = self.queue_tail.entry_index(&place.first_row) {
            self.list.scroll_to(ListOffset {
                item_ix: base_len + tail_ix,
                offset_in_item: px(place.offset.max(0) as f32),
            });
            return Some(true);
        }
        if !self.model.has_loaded_thread() {
            return Some(false);
        }
        self.scroll_to_tail_fallback();
        Some(true)
    }

    pub(super) fn scroll_to_tail_fallback(&mut self) {
        if self.queue_tail.entry_count() > 0 {
            let base_len = self.entries.borrow().len();
            self.list.scroll_to(ListOffset {
                item_ix: base_len,
                offset_in_item: px(0.0),
            });
        } else if self.entry_count > 0 {
            self.pinned_to_end = true;
            self.list.scroll_to_end();
        }
    }

    fn scroll_to_row(&mut self, row: &str, block: Option<usize>, offset: gpui::Pixels) -> bool {
        let index = {
            let entries = self.entries.borrow();
            let rows = self.rows.borrow();
            entry_position(&entries, &rows, row, block).or_else(|| {
                self.queue_tail
                    .entry_index(row)
                    .map(|ix| entries.len() + ix)
            })
        };
        let Some(index) = index else {
            return false;
        };
        self.list.scroll_to(ListOffset {
            item_ix: index,
            offset_in_item: offset,
        });
        true
    }

    #[cfg(test)]
    pub(crate) fn test_scroll_to_row(&mut self, row: &str, offset: i32) -> bool {
        self.scroll_to_row(row, None, px(offset as f32))
    }

    #[cfg(test)]
    pub(crate) fn test_top_row(&self) -> Option<String> {
        self.scroll_identity().map(|(row, _, _)| row)
    }
}
