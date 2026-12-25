//! Reading place capture and restore across timeline row changes.

use gpui::{ListOffset, px};

use super::TimelineView;
use crate::timeline_view_parts::{entry_identity, entry_position, row_id};

impl TimelineView {
    pub(super) fn scroll_identity(&self) -> Option<(String, Option<usize>, gpui::Pixels)> {
        let top = self.list.logical_scroll_top();
        let offset = self.header_offset();
        let (entry_ix, offset_in_item) = if top.item_ix < offset {
            (0, px(0.0))
        } else {
            (top.item_ix - offset, top.offset_in_item)
        };
        let entries = self.entries.borrow();
        let rows = self.rows.borrow();
        entry_identity(&entries, &rows, entry_ix, offset_in_item)
    }

    pub(super) fn previous_visible_rows(&self) -> Vec<String> {
        let top = self.list.logical_scroll_top();
        let start = top.item_ix.saturating_sub(self.header_offset());
        let entries = self.entries.borrow();
        let rows = self.rows.borrow();
        let mut ids = Vec::new();
        for entry in entries.iter().skip(start) {
            let Some(row) = rows.get(entry.row_index) else {
                continue;
            };
            let id = row_id(row);
            if ids.last() != Some(&id) {
                ids.push(id);
            }
        }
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
    }

    pub(super) fn scroll_to_row(
        &mut self,
        row: &str,
        block: Option<usize>,
        offset: gpui::Pixels,
    ) -> bool {
        let index = {
            let entries = self.entries.borrow();
            let rows = self.rows.borrow();
            entry_position(&entries, &rows, row, block)
        };
        let Some(index) = index else {
            return false;
        };
        self.list.scroll_to(ListOffset {
            item_ix: index.saturating_add(self.header_offset()),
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
