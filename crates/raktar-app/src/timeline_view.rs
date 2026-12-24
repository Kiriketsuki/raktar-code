//! GPUI view state and scrolling of the conversation timeline of spec 11.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, ListState,
    ParentElement, Render, Styled, Subscription, Window, div,
};
use raktar_client::ThreadNote;

use crate::approval_view::ApprovalViewState;
use crate::control_look::window_focus_origin;
#[cfg(test)]
use crate::local_time::PresentTime;
use crate::main_window::current_theme;
use crate::message_text_view::{MessageTextBlockView, MessageTextView};
use crate::route_view::ThreadData;
use crate::timeline_follow::KeptPlace;
use crate::timeline_layout::column_layout;
use crate::timeline_model::{COPY_FEEDBACK, TimelineModel};
use crate::timeline_row_view::TimelineEntry;
use crate::timeline_rows::{EarlyMessage, TimelineRow, TimelineRow::Assistant};
pub(crate) use crate::timeline_view_parts::FocusMap;
use crate::timeline_view_parts::{
    GpuiClipboard, TextBlocks, TextHeightCache, TextHeights, build_blocks,
    build_entries_and_ranges, clock_style, distance_from_end, ensure_focus_in, place_from_top,
    prune_focus, restore_parsed_place, restore_place, row_entries, row_id, text_message,
};

struct TextSource {
    source: Entity<MessageTextView>,
    text: Arc<str>,
    block_count: usize,
    blocks: Vec<Entity<MessageTextBlockView>>,
    _subscription: Subscription,
}

pub struct TimelineView {
    pub(crate) model: TimelineModel,
    pub(crate) approval: ApprovalViewState,
    pub(crate) tool_views: crate::tool_row_view::ToolViewState,
    pub(crate) history: timeline_history_host::HistoryViewHost,
    pub(crate) list: ListState,
    rows: Rc<RefCell<Vec<TimelineRow>>>,
    entries: Rc<RefCell<Vec<TimelineEntry>>>,
    entry_ranges: Vec<Range<usize>>,
    row_positions: HashMap<String, usize>,
    expanded: Rc<BTreeSet<String>>,
    pub(crate) entry_count: usize,
    text_sources: HashMap<String, TextSource>,
    text_blocks: TextBlocks,
    text_heights: TextHeights,
    dirty_sources: BTreeSet<String>,
    pending_place: Option<KeptPlace>,
    container_focus: FocusHandle,
    free_focus: Option<FocusHandle>,
    pub(crate) focus: FocusMap,
    hovered: Option<String>,
    note: Option<ThreadNote>,
    started: Instant,
    last_column_width: f32,
    area_width: f32,
    #[cfg(test)]
    remeasure_log: RefCell<Vec<(usize, usize)>>,
    #[cfg(test)]
    full_sync_count: usize,
    #[cfg(test)]
    flush_batches: usize,
    #[cfg(test)]
    area_notifies: usize,
    #[cfg(test)]
    last_flush_batch: usize,
    #[cfg(test)]
    pub(crate) test_present: Option<PresentTime>,
}

impl TimelineView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::new_inner(None, cx)
    }

    pub fn new_with_free_focus(free_focus: FocusHandle, cx: &mut Context<Self>) -> Self {
        Self::new_inner(Some(free_focus), cx)
    }

    fn new_inner(free_focus: Option<FocusHandle>, cx: &mut Context<Self>) -> Self {
        let started = cx.background_executor().now();
        let list = Self::new_scroll_list(cx);
        Self {
            model: TimelineModel::new(),
            approval: ApprovalViewState::new(),
            tool_views: crate::tool_row_view::ToolViewState::new(),
            history: timeline_history_host::HistoryViewHost::default(),
            list,
            rows: Rc::new(RefCell::new(Vec::new())),
            entries: Rc::new(RefCell::new(Vec::new())),
            entry_ranges: Vec::new(),
            row_positions: HashMap::new(),
            expanded: Rc::new(BTreeSet::new()),
            entry_count: 0,
            text_sources: HashMap::new(),
            text_blocks: Rc::new(RefCell::new(HashMap::new())),
            text_heights: Rc::new(RefCell::new(TextHeightCache::new())),
            dirty_sources: BTreeSet::new(),
            pending_place: None,
            container_focus: cx.focus_handle(),
            free_focus,
            focus: Rc::new(RefCell::new(HashMap::new())),
            hovered: None,
            note: None,
            started,
            last_column_width: 0.0,
            area_width: 0.0,
            #[cfg(test)]
            remeasure_log: RefCell::new(Vec::new()),
            #[cfg(test)]
            full_sync_count: 0,
            #[cfg(test)]
            flush_batches: 0,
            #[cfg(test)]
            area_notifies: 0,
            #[cfg(test)]
            last_flush_batch: 0,
            #[cfg(test)]
            test_present: None,
        }
    }

    fn observe_area_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if width <= 0.0 || (width - self.area_width).abs() <= f32::EPSILON {
            return;
        }
        self.area_width = width;
        #[cfg(test)]
        {
            self.area_notifies = self.area_notifies.saturating_add(1);
        }
        cx.notify();
    }

    pub(crate) fn set_thread_route(&mut self, thread_id: Option<String>, cx: &mut Context<Self>) {
        let current = self.model.thread_id().map(str::to_string);
        if current == thread_id {
            return;
        }
        if current.is_some() {
            self.save_place();
        }
        let saved = self.model.open_thread(thread_id);
        self.pending_place = saved;
        self.rows = Rc::new(RefCell::new(Vec::new()));
        self.entries = Rc::new(RefCell::new(Vec::new()));
        self.entry_ranges.clear();
        self.row_positions.clear();
        self.expanded = Rc::new(BTreeSet::new());
        self.entry_count = 0;
        self.text_sources.clear();
        self.text_blocks = Rc::new(RefCell::new(HashMap::new()));
        self.text_heights.borrow_mut().clear();
        self.dirty_sources.clear();
        self.focus.borrow_mut().clear();
        self.approval.clear();
        self.tool_views.clear();
        self.hovered = None;
        self.note = None;
        self.history.header = false;
        self.clear_pending_anchor_gap();
        self.list.reset(0);
        cx.notify();
    }

    pub(crate) fn apply_thread_data(&mut self, data: Option<ThreadData>, cx: &mut Context<Self>) {
        self.sync_clock(cx);
        let next_note = data.as_ref().and_then(|value| value.note);
        let note_changed = self.note != next_note;
        self.note = next_note;
        let before_history = self.model.history_phase().clone();
        let change = self.model.apply_thread_data_change(data.as_ref());
        let history_changed = *self.model.history_phase() != before_history;
        let live_changed = if change.rows_reset {
            self.sync_rows_full(cx);
            false
        } else {
            if history_changed {
                self.sync_history_header_slot();
            }
            if let Some(index) = change.changed_row {
                self.update_changed_row(index, cx);
            }
            self.sync_live_run_labels()
        };
        self.ensure_run_status_timer(cx);
        if change.rows_changed() || live_changed || note_changed || history_changed {
            cx.notify();
        }
    }

    pub fn run_status_timer_active(&self) -> bool {
        self.tool_views.timer_active
    }

    pub(crate) fn refresh_clock(&mut self, cx: &mut Context<Self>) {
        self.sync_clock(cx);
        let _ = self.sync_live_run_labels();
        self.ensure_run_status_timer(cx);
        cx.notify();
    }

    pub fn set_early(&mut self, early: Option<EarlyMessage>, cx: &mut Context<Self>) {
        if self.model.set_early(early) {
            self.sync_rows_full(cx);
            cx.notify();
        }
    }

    pub(crate) fn contains_focused(&self, window: &Window, cx: &App) -> bool {
        self.container_focus.contains_focused(window, cx)
    }

    pub(crate) fn set_hovered(&mut self, id: &str, hovered: bool, cx: &mut Context<Self>) {
        let next = if hovered {
            Some(id.to_string())
        } else if self.hovered.as_deref() == Some(id) {
            None
        } else {
            self.hovered.clone()
        };
        if next != self.hovered {
            self.hovered = next;
            cx.notify();
        }
    }

    pub(crate) fn toggle_fold(&mut self, item_id: &str, cx: &mut Context<Self>) {
        self.clear_pending_anchor_gap();
        self.model.toggle_expanded(item_id);
        self.expanded = Rc::new(self.model.expanded_rows().clone());
        if self.entry_count > 0 {
            self.remeasure_entries(0..self.entry_count);
        }
        if self.model.follow().is_following() {
            self.list.scroll_to_end();
        }
        cx.notify();
    }

    pub(crate) fn jump_to_end(&mut self, cx: &mut Context<Self>) {
        self.pending_place = None;
        self.clear_pending_anchor_gap();
        self.model.jump_to_end();
        self.list.scroll_to_end();
        cx.notify();
    }

    pub(crate) fn dismiss_notice(&mut self, cx: &mut Context<Self>) {
        self.model.dismiss_notice();
        cx.notify();
    }

    pub(crate) fn copy_item(&mut self, item_id: &str, cx: &mut Context<Self>) {
        let now = self.now(cx);
        let success = {
            let app: &App = cx;
            let mut clipboard = GpuiClipboard { app };
            self.model.copy_row(item_id, &mut clipboard, now)
        };
        if success {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(COPY_FEEDBACK).await;
                let updated = this.update(cx, |view, cx| {
                    let now = view.now(cx);
                    view.model.expire_copied(now);
                    cx.notify();
                });
                if updated.is_err() {
                    // The timeline view is gone, so the timer stops.
                }
            })
            .detach();
        }
        cx.notify();
    }

    pub(super) fn on_list_scrolled(&mut self, list: &ListState, cx: &mut Context<Self>) {
        self.pending_place = None;
        self.clear_pending_anchor_gap();
        let distance = distance_from_end(list, self.list_item_count());
        self.model.person_scrolled(distance);
        self.maybe_auto_load_older(list, cx);
        cx.notify();
    }

    pub(crate) fn sync_clock(&mut self, cx: &mut Context<Self>) {
        self.model.set_clock_style(clock_style(cx));
        let now = {
            #[cfg(test)]
            {
                self.test_present
                    .or_else(|| crate::system_clock::current_present_time(cx))
            }
            #[cfg(not(test))]
            {
                crate::system_clock::current_present_time(cx)
            }
        };
        if let Some(now) = now {
            self.model.set_present(now);
        }
    }

    fn now(&self, cx: &Context<Self>) -> Duration {
        cx.background_executor()
            .now()
            .saturating_duration_since(self.started)
    }

    fn save_place(&mut self) {
        if let Some(place) = self.pending_place.take() {
            self.model.keep_place(place);
            return;
        }
        let (first_row, block_index, offset) = {
            let entries = self.entries.borrow();
            let rows = self.rows.borrow();
            place_from_top(&entries, &rows, self.adjusted_scroll_top())
        };
        self.model.leave_thread(&first_row, block_index, offset);
    }

    pub(crate) fn sync_rows_full(&mut self, cx: &mut Context<Self>) {
        self.sync_rows_with_policy(false, cx);
    }

    pub(super) fn sync_rows_with_policy(&mut self, preserve_anchor: bool, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            self.full_sync_count = self.full_sync_count.saturating_add(1);
        }
        let previous_entry = self.scroll_identity();
        let previous_visible = self.previous_visible_rows();
        let header_gap = if preserve_anchor {
            self.capture_header_gap()
        } else {
            None
        };
        let next_rows = self.model.rows().to_vec();
        self.row_positions.clear();
        for (index, row) in next_rows.iter().enumerate() {
            self.row_positions.insert(row_id(row), index);
        }
        *self.rows.borrow_mut() = next_rows;
        self.sync_text_sources_full(cx);
        let block_counts: HashMap<String, usize> = self
            .text_sources
            .iter()
            .map(|(id, state)| (id.clone(), state.block_count))
            .collect();
        let (next_entries, next_ranges) = {
            let rows = self.rows.borrow();
            build_entries_and_ranges(&rows, &block_counts)
        };
        let next_expanded = Rc::new(self.model.expanded_rows().clone());
        let new = next_entries.len();
        self.reset_list_for_entries(new);
        *self.entries.borrow_mut() = next_entries;
        self.entry_ranges = next_ranges;
        self.expanded = next_expanded;
        self.entry_count = new;
        prune_focus(&self.focus, &self.row_positions);
        let keep_ids: HashSet<String> = self.row_positions.keys().cloned().collect();
        self.approval.retain_ids(&keep_ids);
        self.text_heights.borrow_mut().retain_ids(&keep_ids);
        if preserve_anchor {
            self.pending_place = None;
            self.restore_previous_place(previous_entry, previous_visible);
            self.apply_header_gap(header_gap);
        } else {
            self.clear_pending_anchor_gap();
            self.restore_or_follow(previous_entry, previous_visible);
        }
    }

    fn resolve_parsed_place(&mut self, id: &str) {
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

    fn restore_or_follow(
        &mut self,
        previous_entry: Option<(String, Option<usize>, gpui::Pixels)>,
        previous_visible: Vec<String>,
    ) {
        if self.model.follow().is_following() {
            self.pending_place = None;
            if self.entry_count > 0 {
                self.list.scroll_to_end();
            }
        } else if let Some(place) = self.pending_place.clone() {
            if self.try_restore_place(&place) {
                self.pending_place = None;
            }
        } else {
            self.restore_previous_place(previous_entry, previous_visible);
        }
    }

    fn sync_text_sources_full(&mut self, cx: &mut Context<Self>) {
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

    fn ensure_source(&mut self, id: &str, text: &Arc<str>, preserve: bool, cx: &mut Context<Self>) {
        if let Some(state) = self.text_sources.get_mut(id) {
            if !Arc::ptr_eq(&state.text, text) && state.text.as_ref() != text.as_ref() {
                let next = text.to_string();
                crate::timeline_rows::note_text_copy(next.len());
                state.source.update(cx, |view, cx| view.set_text(next, cx));
                state.text = text.clone();
            }
            return;
        }
        let source = cx.new(|cx| MessageTextView::new(text.to_string(), preserve, cx));
        let key = id.to_string();
        let subscription = cx.observe(&source, move |view: &mut TimelineView, _source, cx| {
            view.on_text_source_changed(&key, cx);
        });
        self.text_sources.insert(
            id.to_string(),
            TextSource {
                source,
                text: text.clone(),
                block_count: 0,
                blocks: Vec::new(),
                _subscription: subscription,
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

    fn update_changed_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(next_row) = self.model.rows().get(index).cloned() else {
            return;
        };
        {
            let mut rows = self.rows.borrow_mut();
            if let Some(slot) = rows.get_mut(index) {
                *slot = next_row.clone();
            }
        }
        self.ensure_row_source(index, &next_row, cx);
        self.remeasure_row(index);
        if self.model.follow().is_following() {
            self.list.scroll_to_end();
        }
        if let Some(place) = self.pending_place.clone()
            && self.try_restore_place(&place)
        {
            self.pending_place = None;
        }
    }

    fn ensure_row_source(&mut self, index: usize, row: &TimelineRow, cx: &mut Context<Self>) {
        if let Some((id, text, preserve)) = text_message(row) {
            let id = id.to_string();
            self.ensure_source(&id, &text, preserve, cx);
            return;
        }
        let id = row_id(row);
        if self.text_sources.remove(&id).is_some() {
            self.text_blocks.borrow_mut().remove(&id);
            self.dirty_sources.remove(&id);
            self.resync_row_entries(index);
        }
    }

    fn flush_dirty_sources(&mut self, cx: &mut Context<Self>) {
        if self.dirty_sources.is_empty() {
            return;
        }
        let keep_anchor = !self.model.follow().is_following()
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
        let mut spliced_before_gap = false;
        for id in ids {
            let (changed, spliced) = self.flush_source(&id, cx);
            updated |= changed;
            if spliced && self.is_at_or_before_anchor_gap(&id) {
                spliced_before_gap = true;
            }
        }
        if !updated || self.on_sources_flushed_for_gap(spliced_before_gap) {
            return;
        }
        if self.model.follow().is_following() {
            self.list.scroll_to_end();
        } else if let Some(place) = self.pending_place.clone() {
            if self.try_restore_place(&place) {
                self.pending_place = None;
            }
        } else if let Some((row, block, offset)) = anchor {
            let _ = self.scroll_to_row(&row, block, offset);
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

    pub(super) fn sync_row_at(&self, index: usize) {
        let Some(next_row) = self.model.rows().get(index).cloned() else {
            return;
        };
        {
            let mut rows = self.rows.borrow_mut();
            if let Some(slot) = rows.get_mut(index) {
                *slot = next_row;
            }
        }
        self.remeasure_row(index);
    }

    fn remeasure_row(&self, index: usize) {
        let Some(range) = self.entry_ranges.get(index).cloned() else {
            return;
        };
        if range.start < range.end {
            self.remeasure_entries(range);
        }
    }

    pub(super) fn remeasure_entries(&self, range: Range<usize>) {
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

    fn try_restore_place(&mut self, place: &KeptPlace) -> bool {
        let entries = self.entries.borrow();
        let rows = self.rows.borrow();
        let header = self.header_offset();
        if restore_place(&self.list, &entries, &rows, self.entry_count, header, place) {
            return true;
        }
        if self.text_sources.contains_key(&place.first_row) {
            return false;
        }
        restore_parsed_place(&self.list, &entries, &rows, header, place)
    }
}

impl Render for TimelineView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = current_theme(cx);
        self.sync_clock(cx);
        self.prepare_tool_rows(cx);
        self.flush_dirty_sources(cx);
        let column_width = self.sync_column_width(window);
        let focus = self.focus.clone();
        let notice = self.model.notice().map(|item| item.reason.clone());
        let show_scroll = self.model.follow().shows_scroll_to_end();
        self.ensure_controls(&focus, cx, notice.is_some(), show_scroll);
        self.ensure_history_focus(cx);
        let focus_origin = window_focus_origin(window, cx);
        let weak = cx.weak_entity();
        self.publish_approval_actions(window, cx);
        let context = self.render_context(&theme, column_width, &focus, &weak, window, cx);
        let header = self.history_header_render(&theme, column_width, &weak);
        let list_el = self.render_list_with_header(context, header);
        let free_focus = self.free_focus.clone();
        let inner = div()
            .debug_selector(|| "timeline-list".to_string())
            .relative()
            .flex()
            .flex_col()
            .size_full()
            // Keep K4: a press in empty timeline space never moves focus to container_focus.
            .on_any_mouse_down(move |_event, window, cx| {
                if !window.default_prevented() {
                    if let Some(free) = free_focus.as_ref() {
                        window.focus(free, cx);
                    }
                    window.prevent_default();
                }
            });
        let inner = self.add_notice(inner, &theme, focus_origin, notice, &focus, &weak);
        let inner = self.add_body(inner, &theme, list_el);
        let inner = self.add_note(inner, &theme);
        let inner =
            self.add_scroll_control(inner, &theme, focus_origin, show_scroll, &focus, &weak);
        let area_weak = weak.clone();
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.container_focus)
            .child(inner)
            .on_children_prepainted(move |bounds, _window, cx| {
                let width = bounds
                    .iter()
                    .map(|bounds| bounds.size.width.as_f32())
                    .fold(0.0, f32::max);
                let _ = area_weak.update(cx, |view, cx| {
                    view.settle_anchor_gap(cx);
                    if width > 0.0 {
                        view.observe_area_width(width, cx);
                    }
                });
            })
    }
}

impl TimelineView {
    fn sync_column_width(&mut self, window: &Window) -> f32 {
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

    fn ensure_controls(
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

#[cfg(test)]
#[path = "timeline_view_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "timeline_view_tool_tests.rs"]
mod tool_tests;

mod timeline_chrome;
mod timeline_place;
mod timeline_render;
mod timeline_scroll;
mod tool_row_host;

mod timeline_history_host;
