//! GPUI view state and scrolling of the conversation timeline of spec 11.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, Context, Entity, IntoElement, ListAlignment, ListOffset, ListState,
    ParentElement, Render, Styled, Subscription, Window, div, list, px,
};
use raktar_client::ThreadNote;

use crate::approval_view::ApprovalViewState;
use crate::local_time::PresentTime;
use crate::main_window::current_theme;
use crate::message_text_view::{MessageTextBlockView, MessageTextView};
use crate::route_view::ThreadData;
use crate::texts;
use crate::theme::{TIMELINE_END_BAND, TIMELINE_ROW_HEIGHT_HINT, TIMELINE_SCROLL_INSET, Theme};
use crate::timeline_follow::KeptPlace;
use crate::timeline_layout::column_layout;
use crate::timeline_model::{COPY_FEEDBACK, TimelineModel};
use crate::timeline_row_view::{
    RenderContext, TimelineEntry, copy_notice_line, note_line, notice_close_button, render_row,
    scroll_to_end_button,
};
use crate::timeline_rows::{EarlyMessage, TimelineRow, TimelineRow::Assistant};
pub(crate) use crate::timeline_view_parts::FocusMap;
use crate::timeline_view_parts::{
    GpuiClipboard, TextBlocks, TextHeightCache, TextHeights, build_blocks,
    build_entries_and_ranges, centered_note, centered_row, clock_style, distance_from_end,
    ensure_focus_in, entry_identity, entry_position, focus_handle, note_text, place_from_top,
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
    list: ListState,
    rows: Rc<RefCell<Vec<TimelineRow>>>,
    entries: Rc<RefCell<Vec<TimelineEntry>>>,
    entry_ranges: Vec<Range<usize>>,
    row_positions: HashMap<String, usize>,
    expanded: Rc<BTreeSet<String>>,
    entry_count: usize,
    text_sources: HashMap<String, TextSource>,
    text_blocks: TextBlocks,
    text_heights: TextHeights,
    dirty_sources: BTreeSet<String>,
    pending_place: Option<KeptPlace>,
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
}

impl TimelineView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let started = cx.background_executor().now();
        let list = ListState::new(0, ListAlignment::Top, px(TIMELINE_END_BAND))
            .with_uniform_item_height(px(TIMELINE_ROW_HEIGHT_HINT));
        let weak = cx.weak_entity();
        let state = list.clone();
        list.set_scroll_handler(move |_event, window, cx| {
            let state = state.clone();
            let weak = weak.clone();
            window.defer(cx, move |_window, cx| {
                let _ = weak.update(cx, |view, cx| view.on_list_scrolled(&state, cx));
            });
        });
        Self {
            model: TimelineModel::new(),
            approval: ApprovalViewState::new(),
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
        self.hovered = None;
        self.note = None;
        self.list.reset(0);
        cx.notify();
    }

    pub(crate) fn apply_thread_data(&mut self, data: Option<ThreadData>, cx: &mut Context<Self>) {
        self.sync_clock(cx);
        let next_note = data.as_ref().and_then(|value| value.note);
        let note_changed = self.note != next_note;
        self.note = next_note;
        let change = self.model.apply_thread_data_change(data.as_ref());
        if change.rows_reset {
            self.sync_rows_full(cx);
        } else if let Some(index) = change.changed_row {
            self.update_changed_row(index, cx);
        }
        if change.rows_changed() || note_changed {
            cx.notify();
        }
    }

    pub(crate) fn refresh_clock(&mut self, cx: &mut Context<Self>) {
        self.sync_clock(cx);
        cx.notify();
    }

    pub fn set_early(&mut self, early: Option<EarlyMessage>, cx: &mut Context<Self>) {
        if self.model.set_early(early) {
            self.sync_rows_full(cx);
            cx.notify();
        }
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

    fn on_list_scrolled(&mut self, list: &ListState, cx: &mut Context<Self>) {
        self.pending_place = None;
        let distance = distance_from_end(list, self.entry_count);
        self.model.person_scrolled(distance);
        cx.notify();
    }

    fn sync_clock(&mut self, cx: &mut Context<Self>) {
        self.model.set_clock_style(clock_style(cx));
        if let Some(now) = PresentTime::now() {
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
            place_from_top(&entries, &rows, self.list.logical_scroll_top())
        };
        self.model.leave_thread(&first_row, block_index, offset);
    }

    fn sync_rows_full(&mut self, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            self.full_sync_count = self.full_sync_count.saturating_add(1);
        }
        let previous_entry = self.scroll_identity();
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
        let old = self.entry_count;
        let new = next_entries.len();
        match (old, new) {
            (_, 0) => self.list.reset(0),
            (old, new) if old != new => {
                self.list
                    .reset_with_uniform_height(new, px(TIMELINE_ROW_HEIGHT_HINT));
            }
            (_, new) => self.remeasure_entries(0..new),
        }
        *self.entries.borrow_mut() = next_entries;
        self.entry_ranges = next_ranges;
        self.expanded = next_expanded;
        self.entry_count = new;
        prune_focus(&self.focus, &self.row_positions);
        let keep_ids: HashSet<String> = self.row_positions.keys().cloned().collect();
        self.approval.retain_ids(&keep_ids);
        self.text_heights.borrow_mut().retain_ids(&keep_ids);
        self.restore_or_follow(previous_entry);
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
        restore_parsed_place(&self.list, &entries, &rows, &place);
        drop(rows);
        drop(entries);
        self.pending_place = None;
    }

    fn scroll_identity(&self) -> Option<(String, Option<usize>, gpui::Pixels)> {
        let top = self.list.logical_scroll_top();
        let entries = self.entries.borrow();
        let rows = self.rows.borrow();
        entry_identity(&entries, &rows, top.item_ix, top.offset_in_item)
    }

    fn restore_or_follow(&mut self, previous_entry: Option<(String, Option<usize>, gpui::Pixels)>) {
        if self.model.follow().is_following() {
            self.pending_place = None;
            if self.entry_count > 0 {
                self.list.scroll_to_end();
            }
        } else if let Some(place) = self.pending_place.clone() {
            if self.try_restore_place(&place) {
                self.pending_place = None;
            }
        } else if let Some((row, block, offset)) = previous_entry {
            let entries = self.entries.borrow();
            let rows = self.rows.borrow();
            if let Some(index) = entry_position(&entries, &rows, &row, block) {
                self.list.scroll_to(ListOffset {
                    item_ix: index,
                    offset_in_item: offset,
                });
            }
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
        for id in ids {
            updated |= self.flush_source(&id, cx);
        }
        if updated {
            if self.model.follow().is_following() {
                self.list.scroll_to_end();
            }
            if let Some(place) = self.pending_place.clone()
                && self.try_restore_place(&place)
            {
                self.pending_place = None;
            }
        }
    }

    fn flush_source(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some((source, existing, old_count)) = self.text_sources.get(id).map(|state| {
            (
                state.source.clone(),
                state.blocks.clone(),
                state.block_count,
            )
        }) else {
            return false;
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
            if let Some(&row_index) = self.row_positions.get(id) {
                self.resync_row_entries(row_index);
            }
            self.resolve_parsed_place(id);
            return true;
        }
        if let Some(&row_index) = self.row_positions.get(id) {
            self.remeasure_row(row_index);
            self.resolve_parsed_place(id);
            return true;
        }
        false
    }

    fn resync_row_entries(&mut self, index: usize) {
        let Some(row) = self.rows.borrow().get(index).cloned() else {
            return;
        };
        let count = match &row {
            Assistant(message) if !message.empty_response => self
                .text_sources
                .get(&message.item_id)
                .map_or(0, |state| state.block_count),
            _ => 0,
        };
        let entries = row_entries(index, &row, count);
        self.replace_row_entries(index, entries);
    }

    fn replace_row_entries(&mut self, index: usize, new_entries: Vec<TimelineEntry>) {
        let Some(old_range) = self.entry_ranges.get(index).cloned() else {
            return;
        };
        let unchanged = {
            let entries = self.entries.borrow();
            entries.get(old_range.clone()) == Some(new_entries.as_slice())
        };
        if unchanged {
            self.remeasure_row(index);
            return;
        }
        let old_len = old_range.len();
        let new_len = new_entries.len();
        self.list.splice(old_range.clone(), new_len);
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
    }

    fn remeasure_row(&self, index: usize) {
        let Some(range) = self.entry_ranges.get(index).cloned() else {
            return;
        };
        if range.start < range.end {
            self.remeasure_entries(range);
        }
    }

    fn remeasure_entries(&self, range: Range<usize>) {
        #[cfg(test)]
        {
            self.remeasure_log
                .borrow_mut()
                .push((range.start, range.end));
        }
        self.list.remeasure_items(range);
    }

    fn try_restore_place(&mut self, place: &KeptPlace) -> bool {
        let entries = self.entries.borrow();
        let rows = self.rows.borrow();
        if restore_place(&self.list, &entries, &rows, self.entry_count, place) {
            return true;
        }
        if self.text_sources.contains_key(&place.first_row) {
            return false;
        }
        restore_parsed_place(&self.list, &entries, &rows, place)
    }
}

impl Render for TimelineView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = current_theme(cx);
        self.sync_clock(cx);
        self.flush_dirty_sources(cx);
        let column_width = self.sync_column_width(window);
        let focus = self.focus.clone();
        let notice = self.model.notice().map(|item| item.reason.clone());
        let show_scroll = self.model.follow().shows_scroll_to_end();
        self.ensure_controls(&focus, cx, notice.is_some(), show_scroll);
        let weak = cx.weak_entity();
        let context = self.render_context(&theme, column_width, &focus, &weak, cx);
        let list_el = self.list_element(context);
        let root = div().relative().flex().flex_col().size_full();
        let root = self.add_notice(root, &theme, notice, &focus, &weak);
        let root = self.add_body(root, &theme, list_el);
        let root = self.add_note(root, &theme);
        let root = self.add_scroll_control(root, &theme, show_scroll, &focus, &weak);
        let area_weak = weak.clone();
        root.on_children_prepainted(move |bounds, _window, cx| {
            let width = bounds
                .iter()
                .map(|bounds| bounds.size.width.as_f32())
                .fold(0.0, f32::max);
            if width > 0.0 {
                let _ = area_weak.update(cx, |view, cx| view.observe_area_width(width, cx));
            }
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
        show_scroll: bool,
    ) {
        if show_scroll {
            let _ = ensure_focus_in(focus, "scroll-end", || cx.focus_handle());
        } else {
            focus.borrow_mut().remove("scroll-end");
        }
        if notice {
            let _ = ensure_focus_in(focus, "notice-close", || cx.focus_handle());
        } else {
            focus.borrow_mut().remove("notice-close");
        }
    }

    fn render_context(
        &self,
        theme: &Theme,
        column_width: f32,
        focus: &FocusMap,
        weak: &gpui::WeakEntity<Self>,
        cx: &Context<Self>,
    ) -> RenderContext {
        let now = self.now(cx);
        RenderContext {
            theme: *theme,
            column_width,
            clock: Rc::new(self.model.clock_config()),
            expanded: self.expanded.clone(),
            focus: focus.clone(),
            hovered: self.hovered.clone(),
            copied: self.model.copied_item(now).map(str::to_string),
            text_blocks: self.text_blocks.clone(),
            text_heights: self.text_heights.clone(),
            weak: weak.clone(),
            approval: self.approval.render_context(&self.model),
        }
    }

    fn list_element(&self, context: RenderContext) -> gpui::List {
        let rows = self.rows.clone();
        let entries = self.entries.clone();
        list(self.list.clone(), move |index, window, cx| {
            let Some(entry) = entries.borrow().get(index).cloned() else {
                return div().into_any_element();
            };
            let rows = rows.borrow();
            render_row(&entry, rows.as_slice(), &context, window, cx)
        })
        .flex_1()
        .w_full()
    }

    fn add_notice(
        &self,
        mut root: gpui::Div,
        theme: &Theme,
        notice: Option<String>,
        focus: &FocusMap,
        weak: &gpui::WeakEntity<Self>,
    ) -> gpui::Div {
        if let Some(reason) = notice {
            let close = focus_handle(focus, "notice-close")
                .map(|handle| notice_close_button(theme, &handle, weak))
                .unwrap_or_else(|| div().into_any_element());
            root = root.child(copy_notice_line(theme, &reason, close));
        }
        root
    }

    fn add_body(&self, mut root: gpui::Div, theme: &Theme, list_el: gpui::List) -> gpui::Div {
        if self.model.shows_empty_note() {
            root = root.child(centered_note(
                theme,
                "timeline-empty",
                texts::TIMELINE_EMPTY_NOTE,
            ));
        } else {
            root = root.child(list_el);
        }
        root
    }

    fn add_note(&self, mut root: gpui::Div, theme: &Theme) -> gpui::Div {
        if let Some(text) = self.note.map(note_text) {
            root = root.child(centered_row(note_line(theme, "timeline-note", text)));
        }
        root
    }

    fn add_scroll_control(
        &self,
        mut root: gpui::Div,
        theme: &Theme,
        show_scroll: bool,
        focus: &FocusMap,
        weak: &gpui::WeakEntity<Self>,
    ) -> gpui::Div {
        if show_scroll && let Some(handle) = focus_handle(focus, "scroll-end") {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(TIMELINE_SCROLL_INSET))
                    .right(px(TIMELINE_SCROLL_INSET))
                    .child(scroll_to_end_button(theme, &handle, weak)),
            );
        }
        root
    }
}

#[cfg(test)]
#[path = "timeline_view_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "approval_card_tests.rs"]
mod approval_card_tests;
