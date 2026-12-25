//! GPUI view state and scrolling of the conversation timeline of spec 11.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
#[cfg(test)]
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, ListState,
    ParentElement, Render, Styled, Window, div,
};
use raktar_client::ThreadNote;

use crate::approval_view::ApprovalViewState;
use crate::control_look::window_focus_origin;
#[cfg(test)]
use crate::local_time::PresentTime;
use crate::main_window::current_theme;
#[cfg(test)]
use crate::route_view::ThreadData;
use crate::scroll_bar_view::{ScrollBarView, ScrollSource};
use crate::scroll_keys_model::ScrollHoldState;
use crate::timeline_follow::KeptPlace;
use crate::timeline_go_to_start::{GoToStartCancelReason, GoToStartState};
use crate::timeline_model::{COPY_FEEDBACK, TimelineModel};
use crate::timeline_row_view::TimelineEntry;
use crate::timeline_rows::{EarlyMessage, TimelineRow};
use crate::timeline_scroll_model::{PendingPersonScroll, PersonScrollKind};
pub(crate) use crate::timeline_view_parts::FocusMap;
use crate::timeline_view_parts::{
    GpuiClipboard, TextBlocks, TextHeightCache, TextHeights, build_entries_and_ranges, clock_style,
    distance_from_end, place_from_top, prune_focus, restore_parsed_place, restore_place, row_id,
};

pub use frame_work::TimelineFrameWork;
pub use timeline_bar::TIMELINE_SCROLL_BAR_ID;
use timeline_bar::TimelineScrollTarget;
use timeline_place::{CapturedPlace, ScrollAnchor};
use timeline_text::TextSource;

#[cfg(test)]
pub(crate) use timeline_drag_text::merge_selection_highlights;
pub(crate) use timeline_drag_text::{
    DragTextProps, MessageSelectionHost, PaintedBlocks, SharedSelection, render_drag_text,
    render_highlighted_drag_text, render_plain_drag_text,
};
pub use tool_row_host::TimelineEvent;

pub(super) struct ScrollRuntimeState {
    pub(super) hold: ScrollHoldState,
    pub(super) go_to_start: GoToStartState,
    pub(super) pending_scroll: Option<PendingPersonScroll>,
}

impl Default for ScrollRuntimeState {
    fn default() -> Self {
        Self {
            hold: ScrollHoldState::new(),
            go_to_start: GoToStartState::new(),
            pending_scroll: None,
        }
    }
}

pub struct TimelineView {
    pub(crate) model: TimelineModel,
    pub(crate) approval: ApprovalViewState,
    pub(crate) tool_views: crate::tool_row_view::ToolViewState,
    pub(crate) queue_tail: crate::queue_view::TimelineTailState,
    pub(crate) history: timeline_history_host::HistoryViewHost,
    pub(crate) selection: timeline_selection_host::SelectionHostState,
    pub(crate) list: ListState,
    scroll_bar: Entity<ScrollBarView>,
    bar_target: Rc<TimelineScrollTarget>,
    pub(super) scroll: ScrollRuntimeState,
    rows: Rc<RefCell<Vec<TimelineRow>>>,
    pub(super) rows_generation: u64,
    pub(super) frame_work: Rc<frame_work::FrameWorkCounter>,
    entries: Rc<RefCell<Vec<TimelineEntry>>>,
    entry_ranges: Vec<Range<usize>>,
    row_positions: Rc<HashMap<String, usize>>,
    expanded: Rc<BTreeSet<String>>,
    // Count of timeline row entries plus queue tail entries, excluding the history header slot.
    pub(crate) entry_count: usize,
    text_sources: HashMap<String, TextSource>,
    pub(super) hovered_link_sources:
        Vec<gpui::WeakEntity<crate::message_text_view::MessageTextView>>,
    pub(super) focused_link_source:
        RefCell<Option<gpui::WeakEntity<crate::message_text_view::MessageTextView>>>,
    text_blocks: TextBlocks,
    text_heights: TextHeights,
    dirty_sources: BTreeSet<String>,
    pending_place: Option<KeptPlace>,
    pub(super) pinned_to_end: bool,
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
        let (list, bar_target, scroll_bar) = Self::new_scroll_parts(cx);
        Self {
            model: TimelineModel::new(),
            approval: ApprovalViewState::new(),
            tool_views: crate::tool_row_view::ToolViewState::new(),
            queue_tail: crate::queue_view::TimelineTailState::new(),
            history: timeline_history_host::HistoryViewHost::default(),
            selection: timeline_selection_host::SelectionHostState::new(),
            list,
            scroll_bar,
            bar_target,
            scroll: ScrollRuntimeState::default(),
            rows: Rc::new(RefCell::new(Vec::new())),
            rows_generation: 0,
            frame_work: Rc::new(frame_work::FrameWorkCounter::new()),
            entries: Rc::new(RefCell::new(Vec::new())),
            entry_ranges: Vec::new(),
            row_positions: Rc::new(HashMap::new()),
            expanded: Rc::new(BTreeSet::new()),
            entry_count: 0,
            text_sources: HashMap::new(),
            hovered_link_sources: Vec::new(),
            focused_link_source: RefCell::new(None),
            text_blocks: Rc::new(RefCell::new(HashMap::new())),
            text_heights: Rc::new(RefCell::new(TextHeightCache::new())),
            dirty_sources: BTreeSet::new(),
            pending_place: None,
            pinned_to_end: false,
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

    fn new_scroll_parts(
        cx: &mut Context<Self>,
    ) -> (ListState, Rc<TimelineScrollTarget>, Entity<ScrollBarView>) {
        let list = Self::new_scroll_list(cx);
        let bar_target = Rc::new(TimelineScrollTarget::new(list.clone(), cx.weak_entity()));
        let scroll_bar = ScrollBarView::spawn(
            ScrollSource::Custom(bar_target.clone()),
            TIMELINE_SCROLL_BAR_ID,
            cx.entity_id(),
            cx,
        );
        (list, bar_target, scroll_bar)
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
        self.scroll_bar.update(cx, |bar, cx| bar.cancel_drag(cx));
        self.bar_target.cancel();
        self.bar_target.clear_heights();
        self.scroll.hold.reset();
        self.scroll.pending_scroll = None;
        self.scroll
            .go_to_start
            .cancel(GoToStartCancelReason::ThreadChanged);
        let saved = self.model.open_thread(thread_id);
        self.pending_place = saved;
        self.pinned_to_end = false;
        self.rows = Rc::new(RefCell::new(Vec::new()));
        self.rows_generation = self.rows_generation.wrapping_add(1);
        self.entries = Rc::new(RefCell::new(Vec::new()));
        self.entry_ranges.clear();
        self.row_positions = Rc::new(HashMap::new());
        self.expanded = Rc::new(BTreeSet::new());
        self.entry_count = 0;
        self.text_sources.clear();
        self.hovered_link_sources.clear();
        *self.focused_link_source.borrow_mut() = None;
        self.text_blocks = Rc::new(RefCell::new(HashMap::new()));
        self.text_heights.borrow_mut().clear();
        self.dirty_sources.clear();
        self.focus.borrow_mut().clear();
        self.approval.clear();
        self.tool_views.clear();
        self.queue_tail.clear();
        self.selection.clear();
        self.hovered = None;
        self.note = None;
        self.history.header = false;
        self.clear_pending_anchor_gap();
        self.list.reset(0);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn apply_thread_data(&mut self, data: Option<ThreadData>, cx: &mut Context<Self>) {
        self.sync_clock(cx);
        let next_note = data.as_ref().and_then(|value| value.note);
        let note_visibility_changed = self.note.is_some() != next_note.is_some();
        let note_changed = self.note != next_note;
        self.note = next_note;
        let before_history = self.model.history_phase().clone();
        let change = self.model.apply_thread_data_change(data.as_ref());
        let history_changed = *self.model.history_phase() != before_history;
        if history_changed {
            self.scroll
                .go_to_start
                .cancel(GoToStartCancelReason::SnapshotReset);
        }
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
            let selection_changed = self.sync_selection_snapshot_after_model_change(cx);
            self.sync_live_run_labels(cx) || selection_changed
        };
        self.hold_end_for_note_change(note_visibility_changed);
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
        let _ = self.sync_live_run_labels(cx);
        self.ensure_run_status_timer(cx);
        cx.notify();
    }

    pub fn set_early(&mut self, early: Option<EarlyMessage>, cx: &mut Context<Self>) {
        if early.is_some() {
            self.scroll
                .go_to_start
                .cancel(GoToStartCancelReason::MessageSent);
        }
        if self.model.set_early(early) {
            self.sync_rows_full(cx);
            cx.notify();
        }
    }

    pub(crate) fn cancel_go_to_start(&mut self, reason: GoToStartCancelReason) -> bool {
        self.scroll.go_to_start.cancel(reason)
    }

    pub(crate) fn on_connection_lost(&mut self, cx: &mut Context<Self>) {
        if self
            .scroll
            .go_to_start
            .cancel(GoToStartCancelReason::ConnectionLost)
        {
            cx.notify();
        }
    }

    pub fn is_going_to_start(&self) -> bool {
        self.scroll.go_to_start.is_active()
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
        self.clear_pending_follow();
        self.pinned_to_end = false;
        self.clear_pending_anchor_gap();
        self.model.toggle_expanded(item_id);
        self.expanded = Rc::new(self.model.expanded_rows().clone());
        if self.entry_count > 0 {
            self.remeasure_entries(0..self.entry_count);
        }
        if self.should_follow_end() && self.list_item_count() > 0 {
            self.list.scroll_to_end();
        }
        self.bar_target.reanchor_drag();
        cx.notify();
    }

    pub(crate) fn jump_to_end(&mut self, cx: &mut Context<Self>) {
        self.list.scroll_to_end();
        self.record_person_scroll(PersonScrollKind::JumpToEnd, true, cx);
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
        self.cancel_go_to_start(GoToStartCancelReason::Wheel);
        self.clear_pending_person_scroll();
        self.bar_target.clear_pending_correction();
        self.pending_place = None;
        self.pinned_to_end = false;
        self.clear_pending_anchor_gap();
        let distance = distance_from_end(list, self.list_item_count());
        self.model.person_scrolled(distance);
        self.maybe_auto_load_older(list, cx);
        self.notify_scroll_bar(cx);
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

    pub(super) fn now(&self, cx: &Context<Self>) -> Duration {
        cx.background_executor()
            .now()
            .saturating_duration_since(self.started)
    }

    fn save_place(&mut self) {
        if let Some(place) = self.pending_place.take() {
            self.model.keep_place(place);
            return;
        }
        let (first_row, block_index, offset) = match self.scroll_identity() {
            Some(ScrollAnchor::Item { row, block, offset }) => {
                (row, block, offset.as_f32().round() as i32)
            }
            Some(ScrollAnchor::Header {
                first_item: Some((row, block)),
                ..
            }) => (row, block, 0),
            _ => {
                let entries = self.entries.borrow();
                let rows = self.rows.borrow();
                place_from_top(&entries, &rows, self.adjusted_scroll_top())
            }
        };
        self.model.leave_thread(&first_row, block_index, offset);
    }

    pub(crate) fn sync_rows_full(&mut self, cx: &mut Context<Self>) {
        self.sync_rows_with_policy(false, cx);
    }

    pub(super) fn sync_rows_with_policy(&mut self, preserve_anchor: bool, cx: &mut Context<Self>) {
        let previous = self.capture_place();
        self.sync_rows_with_policy_and_place(preserve_anchor, previous, cx);
    }

    fn sync_rows_with_policy_and_place(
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
        let header_gap = if preserve_anchor {
            self.capture_header_gap()
        } else {
            None
        };
        let (next_entries, next_ranges) = self.rebuild_row_entries(cx);
        self.rows_generation = self.rows_generation.wrapping_add(1);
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
            self.clear_pending_anchor_gap();
            self.restore_or_follow(previous);
        }
        self.sync_bar_row_ids();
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

    fn restore_or_follow(&mut self, previous: CapturedPlace) {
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
    fn on_prepaint_settled(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) {
        let heights_changed = self.bar_target.record_visible_heights();
        if self.bar_target.apply_one_time_correction() {
            let this = cx.entity_id();
            window.on_next_frame(move |_window, cx| cx.notify(this));
            return;
        }
        self.bar_target.finish_pending_reanchor();
        if self.settle_pending_person_scroll(cx) {
            let this = cx.entity_id();
            window.on_next_frame(move |_window, cx| cx.notify(this));
        }
        self.settle_anchor_gap(cx);
        self.settle_pending_drag_extend(cx);
        if heights_changed && !self.is_scrollbar_dragging() {
            let bar_id = self.scroll_bar.entity_id();
            window.on_next_frame(move |_window, cx| cx.notify(bar_id));
        }
        if width > 0.0 {
            self.observe_area_width(width, cx);
        }
    }

    fn prepare_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_selection_activation(window, cx);
        self.selection.render_count = self.selection.render_count.saturating_add(1);
        self.selection.painted.next_frame();
        self.sync_clock(cx);
        self.prepare_tool_rows(cx);
        self.flush_dirty_sources(cx);
    }

    pub fn last_frame_work(&self) -> TimelineFrameWork {
        let mut work = self.frame_work.snapshot();
        work.approval_text_bytes_copied = work
            .approval_text_bytes_copied
            .saturating_add(self.approval.frame_copied_bytes());
        work.total_approval_text_bytes_copied = self.approval.total_copied_bytes();
        work
    }
}

impl Render for TimelineView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frame_work.reset();
        self.approval.reset_frame_copied_bytes();
        let theme = current_theme(cx);
        self.prepare_frame(window, cx);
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
        let header = self.history_header_render(&theme, focus_origin, column_width, &weak);
        let list_el = self.render_list_with_header(context, header);
        let inner = self.timeline_inner_container(&weak);
        let inner = self.add_notice(inner, &theme, focus_origin, notice, &focus, &weak);
        let inner = self.add_body(inner, &theme, list_el);
        let inner = self.add_note(inner, &theme);
        let inner =
            self.add_scroll_control(inner, &theme, focus_origin, show_scroll, &focus, &weak);
        let inner = self.add_link_hint(inner, &theme, window, cx);
        let area_weak = weak.clone();
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.container_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.on_selection_key_down(event, cx);
                this.on_timeline_key_down(event, window, cx);
            }))
            .child(inner)
            .child(self.selection_mouse_overlay(cx))
            .on_children_prepainted(move |bounds, window, cx| {
                let width = bounds
                    .iter()
                    .map(|bounds| bounds.size.width.as_f32())
                    .fold(0.0, f32::max);
                let _ =
                    area_weak.update(cx, |view, cx| view.on_prepaint_settled(width, window, cx));
            })
    }
}

pub use timeline_chrome::OpenPathReference;

#[cfg(test)]
#[path = "timeline_view_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "timeline_view_tool_tests.rs"]
mod tool_tests;

#[cfg(test)]
#[path = "timeline_wheel_boxes_tests.rs"]
mod wheel_boxes_tests;

#[cfg(test)]
#[path = "timeline_wheel_horizontal_tests.rs"]
mod wheel_horizontal_tests;

mod frame_work;
mod timeline_bar;
mod timeline_chrome;
mod timeline_drag_text;
mod timeline_history_host;
mod timeline_place;
mod timeline_queue;
mod timeline_render;
mod timeline_scroll;
mod timeline_selection_host;
mod timeline_text;
mod tool_row_host;
