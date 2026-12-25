//! Text source parsing, block syncing and dirty-source flushing for the timeline view.

use std::collections::BTreeSet;
use std::sync::Arc;

use gpui::{App, AppContext, Context, Entity, Subscription};

use super::TimelineView;
use crate::message_text_view::{MessageTextBlockView, MessageTextView};
use crate::timeline_row_view::TimelineEntry;
use crate::timeline_rows::{TimelineRow, TimelineRow::Assistant};
use crate::timeline_view_parts::{build_blocks, row_entries, row_id, text_message};

pub(super) struct TextSource {
    pub(super) source: Entity<MessageTextView>,
    pub(super) text: Arc<str>,
    pub(super) block_count: usize,
    pub(super) blocks: Vec<Entity<MessageTextBlockView>>,
    pub(super) _subscriptions: [Subscription; 2],
}

impl TimelineView {
    pub(super) fn sync_text_sources_full(&mut self, cx: &mut Context<Self>) {
        let messages: Vec<(String, Arc<str>, bool)> = {
            let rows = self.rows.borrow();
            rows.iter()
                .filter_map(|row| {
                    text_message(row).map(|(id, text, preserve)| (id.to_string(), text, preserve))
                })
                .collect()
        };
        let mut keep = BTreeSet::new();
        for (id, text, preserve) in messages {
            keep.insert(id.clone());
            self.ensure_source(&id, &text, preserve, cx);
        }
        let removed: Vec<String> = self
            .text_sources
            .keys()
            .filter(|id| !keep.contains(*id))
            .cloned()
            .collect();
        for id in removed {
            self.text_sources.remove(&id);
            self.text_blocks.borrow_mut().remove(&id);
            self.dirty_sources.remove(&id);
        }
    }

    pub(super) fn ensure_source(
        &mut self,
        id: &str,
        text: &Arc<str>,
        preserve: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.text_sources.get_mut(id) {
            if !Arc::ptr_eq(&state.text, text) && state.text.as_ref() != text.as_ref() {
                let next = text.to_string();
                crate::timeline_rows::note_text_copy(next.len());
                state.source.update(cx, |view, cx| view.set_text(next, cx));
                state.text = text.clone();
            }
            return;
        }
        let host = self.make_message_selection_host(id, 0, cx);
        let source = cx.new(|cx| {
            MessageTextView::new(text.to_string(), preserve, cx)
                .without_own_hint()
                .with_selection_host(host)
        });
        let key = id.to_string();
        let subscription = cx.observe(&source, move |view: &mut TimelineView, _source, cx| {
            view.on_text_source_changed(&key, cx);
        });
        let event_subscription = self.subscribe_message_text(&source, cx);
        self.text_sources.insert(
            id.to_string(),
            TextSource {
                source,
                text: text.clone(),
                block_count: 0,
                blocks: Vec::new(),
                _subscriptions: [subscription, event_subscription],
            },
        );
        self.text_blocks
            .borrow_mut()
            .insert(id.to_string(), Vec::new());
    }

    pub(crate) fn on_text_source_changed(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.text_sources.contains_key(id) {
            self.dirty_sources.insert(id.to_string());
        }
        cx.notify();
    }

    pub(super) fn ensure_row_source(
        &mut self,
        index: usize,
        row: &TimelineRow,
        cx: &mut Context<Self>,
    ) {
        if let Some((id, text, preserve)) = text_message(row) {
            let id = id.to_string();
            self.ensure_source(&id, &text, preserve, cx);
            return;
        }
        let id = row_id(row);
        if self.text_sources.remove(&id).is_some() {
            self.text_blocks.borrow_mut().remove(&id);
            self.dirty_sources.remove(&id);
            if self.resync_row_entries(index) {
                self.sync_bar_row_ids();
            }
        }
    }

    pub(super) fn flush_dirty_sources(&mut self, cx: &mut Context<Self>) {
        if self.dirty_sources.is_empty() {
            return;
        }
        let keep_anchor = !self.should_hold_end()
            && self.pending_place.is_none()
            && !self.has_pending_anchor_gap();
        let anchor = keep_anchor.then(|| self.scroll_identity()).flatten();
        #[cfg(test)]
        {
            self.flush_batches = self.flush_batches.saturating_add(1);
        }
        let ids: Vec<String> = std::mem::take(&mut self.dirty_sources)
            .into_iter()
            .collect();
        #[cfg(test)]
        {
            self.last_flush_batch = ids.len();
        }
        let mut updated = false;
        let mut any_spliced = false;
        let mut spliced_before_gap = false;
        for id in ids {
            let (changed, spliced) = self.flush_source(&id, cx);
            updated |= changed;
            any_spliced |= spliced;
            if spliced && self.is_at_or_before_anchor_gap(&id) {
                spliced_before_gap = true;
            }
        }
        if !updated {
            return;
        }
        self.clear_pending_follow();
        if self.on_sources_flushed_for_gap(spliced_before_gap) {
            if any_spliced {
                self.sync_bar_row_ids();
            }
            return;
        }
        if self.should_hold_end() {
            self.list.scroll_to_end();
        } else if let Some(place) = self.pending_place.clone() {
            if self.try_restore_place(&place) {
                self.pending_place = None;
            }
        } else if let Some(anchor) = anchor {
            let _ = self.restore_scroll_anchor(&anchor);
        }
        if any_spliced {
            self.sync_bar_row_ids();
        }
    }

    fn flush_source(&mut self, id: &str, cx: &mut Context<Self>) -> (bool, bool) {
        let Some((source, existing, old_count)) = self.text_sources.get(id).map(|state| {
            (
                state.source.clone(),
                state.blocks.clone(),
                state.block_count,
            )
        }) else {
            return (false, false);
        };
        let count = {
            let app: &App = cx;
            source.read_with(app, |view, _| view.top_level_block_count())
        };
        if count != old_count {
            let blocks = build_blocks(&source, &existing, count, cx);
            if let Some(state) = self.text_sources.get_mut(id) {
                state.block_count = count;
                state.blocks = blocks.clone();
            }
            self.text_blocks.borrow_mut().insert(id.to_string(), blocks);
            let spliced = self
                .row_positions
                .get(id)
                .copied()
                .is_some_and(|row_index| self.resync_row_entries(row_index));
            self.resolve_parsed_place(id);
            return (true, spliced);
        }
        if let Some(&row_index) = self.row_positions.get(id) {
            self.remeasure_row(row_index);
            self.resolve_parsed_place(id);
            return (true, false);
        }
        (false, false)
    }

    fn resync_row_entries(&mut self, index: usize) -> bool {
        let Some(row) = self.rows.borrow().get(index).cloned() else {
            return false;
        };
        let count = match &row {
            Assistant(message) if !message.empty_response => self
                .text_sources
                .get(&message.item_id)
                .map_or(0, |state| state.block_count),
            _ => 0,
        };
        let entries = row_entries(index, &row, count);
        self.replace_row_entries(index, entries)
    }

    fn replace_row_entries(&mut self, index: usize, new_entries: Vec<TimelineEntry>) -> bool {
        let Some(old_range) = self.entry_ranges.get(index).cloned() else {
            return false;
        };
        let unchanged = {
            let entries = self.entries.borrow();
            entries.get(old_range.clone()) == Some(new_entries.as_slice())
        };
        if unchanged {
            self.remeasure_row(index);
            return false;
        }
        let old_len = old_range.len();
        let new_len = new_entries.len();
        let header = self.header_offset();
        let list_range =
            old_range.start.saturating_add(header)..old_range.end.saturating_add(header);
        self.list.splice(list_range, new_len);
        self.entries
            .borrow_mut()
            .splice(old_range.clone(), new_entries);
        let new_end = old_range.start.saturating_add(new_len);
        if let Some(range) = self.entry_ranges.get_mut(index) {
            *range = old_range.start..new_end;
        }
        for range in self.entry_ranges.iter_mut().skip(index.saturating_add(1)) {
            if new_len >= old_len {
                let delta = new_len - old_len;
                range.start = range.start.saturating_add(delta);
                range.end = range.end.saturating_add(delta);
            } else {
                let delta = old_len - new_len;
                range.start = range.start.saturating_sub(delta);
                range.end = range.end.saturating_sub(delta);
            }
        }
        self.entry_count = if new_len >= old_len {
            self.entry_count.saturating_add(new_len - old_len)
        } else {
            self.entry_count.saturating_sub(old_len - new_len)
        };
        true
    }
}
