//! Reading place capture and restore across timeline row changes.

use gpui::{ListOffset, px};

use super::TimelineView;
use crate::queue_view::is_tail_id;
use crate::timeline_follow::KeptPlace;
use crate::timeline_view_parts::{entry_identity, entry_position, row_id};

#[derive(Clone, Debug)]
pub(super) enum ScrollAnchor {
    Header {
        offset: gpui::Pixels,
        first_item: Option<(String, Option<usize>)>,
    },
    Item {
        row: String,
        block: Option<usize>,
        offset: gpui::Pixels,
    },
}

impl ScrollAnchor {
    pub(super) fn into_item_anchor(self) -> Option<Self> {
        match self {
            Self::Item { .. } => Some(self),
            Self::Header {
                first_item: Some((row, block)),
                ..
            } => Some(Self::Item {
                row,
                block,
                offset: px(0.0),
            }),
            Self::Header {
                first_item: None, ..
            } => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct CapturedPlace {
    pub(super) anchor: Option<ScrollAnchor>,
    pub(super) visible: Vec<String>,
}

impl TimelineView {
    pub(super) fn capture_place(&self) -> CapturedPlace {
        CapturedPlace {
            anchor: self.scroll_identity(),
            visible: self.previous_visible_rows(),
        }
    }

    pub(super) fn scroll_identity(&self) -> Option<ScrollAnchor> {
        let raw_top = self.list.logical_scroll_top();
        let count = self.list_item_count();
        let top = if self.is_scrollbar_dragging()
            && !self.should_follow_end()
            && raw_top.item_ix >= count
            && count > 0
        {
            self.visible_top_offset_from_end(count).unwrap_or(raw_top)
        } else {
            raw_top
        };
        let header = self.header_offset();
        if top.item_ix < header {
            return Some(ScrollAnchor::Header {
                offset: top.offset_in_item,
                first_item: self.first_entry_identity(),
            });
        }
        let entry_ix = top.item_ix - header;
        let entries = self.entries.borrow();
        let tail_count = self.queue_tail.entry_count();
        if entry_ix >= entries.len() && tail_count > 0 {
            let tail_index = entry_ix.saturating_sub(entries.len());
            let (clamped, offset) = if tail_index >= tail_count {
                (tail_count - 1, px(0.0))
            } else {
                (tail_index, top.offset_in_item)
            };
            return self
                .queue_tail
                .entry_id(clamped)
                .map(|row| ScrollAnchor::Item {
                    row,
                    block: None,
                    offset,
                });
        }
        let rows = self.rows.borrow();
        let offset = if entry_ix >= entries.len() {
            px(0.0)
        } else {
            top.offset_in_item
        };
        entry_identity(&entries, &rows, entry_ix, offset)
            .map(|(row, block, offset)| ScrollAnchor::Item { row, block, offset })
    }

    fn visible_top_offset_from_end(&self, count: usize) -> Option<ListOffset> {
        let vp_top = self.list.viewport_bounds().top().as_f32();
        let mut first_visible: Option<(usize, f32)> = None;
        for ix in (0..count).rev() {
            let Some(bounds) = self.list.bounds_for_item(ix) else {
                break;
            };
            if bounds.bottom().as_f32() <= vp_top {
                break;
            }
            first_visible = Some((ix, (vp_top - bounds.top().as_f32()).max(0.0)));
            if bounds.top().as_f32() <= vp_top {
                break;
            }
        }
        first_visible.map(|(item_ix, offset)| ListOffset {
            item_ix,
            offset_in_item: px(offset),
        })
    }

    fn first_entry_identity(&self) -> Option<(String, Option<usize>)> {
        let entries = self.entries.borrow();
        let rows = self.rows.borrow();
        if let Some((row, block, _)) = entry_identity(&entries, &rows, 0, px(0.0)) {
            return Some((row, block));
        }
        self.queue_tail.entry_id(0).map(|row| (row, None))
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
        let tail_start = start.saturating_sub(entries.len());
        ids.extend(self.queue_tail.entry_ids_from(tail_start));
        ids
    }

    pub(super) fn restore_scroll_anchor(&mut self, anchor: &ScrollAnchor) -> bool {
        match anchor {
            ScrollAnchor::Header { offset, first_item } => {
                if self.history.header {
                    self.bar_target.mark_layout_stale();
                    self.list.scroll_to(ListOffset {
                        item_ix: 0,
                        offset_in_item: *offset,
                    });
                    return true;
                }
                if let Some((row, block)) = first_item {
                    return self.scroll_to_row(row, *block, px(0.0));
                }
                false
            }
            ScrollAnchor::Item { row, block, offset } => self.scroll_to_row(row, *block, *offset),
        }
    }

    pub(super) fn restore_previous_place(&mut self, previous: CapturedPlace) {
        let Some(anchor) = previous.anchor else {
            return;
        };
        if self.restore_scroll_anchor(&anchor) {
            return;
        }
        let row = match &anchor {
            ScrollAnchor::Item { row, .. } => Some(row.as_str()),
            ScrollAnchor::Header { first_item, .. } => first_item.as_ref().map(|(r, _)| r.as_str()),
        };
        if let Some(row) = row
            && let Some(owner) = self.model.fold_anchor(row).map(str::to_string)
            && self.scroll_to_row(&owner, None, px(0.0))
        {
            return;
        }
        for candidate in previous.visible {
            if Some(candidate.as_str()) == row {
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
        if let Some(row) = row
            && is_tail_id(row)
        {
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
                item_ix: self
                    .header_offset()
                    .saturating_add(base_len)
                    .saturating_add(tail_ix),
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
            self.bar_target.mark_layout_stale();
            self.list.scroll_to(ListOffset {
                item_ix: self.header_offset().saturating_add(base_len),
                offset_in_item: px(0.0),
            });
        } else if self.list_item_count() > 0 {
            self.pinned_to_end = true;
            self.clear_pending_anchor_gap();
            self.bar_target.mark_layout_stale();
            self.list.scroll_to_end();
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
            entry_position(&entries, &rows, row, block).or_else(|| {
                self.queue_tail
                    .entry_index(row)
                    .map(|ix| entries.len() + ix)
            })
        };
        let Some(index) = index else {
            return false;
        };
        self.bar_target.mark_layout_stale();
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
        match self.scroll_identity()? {
            ScrollAnchor::Item { row, .. } => Some(row),
            ScrollAnchor::Header { first_item, .. } => first_item.map(|(row, _)| row),
        }
    }
}
