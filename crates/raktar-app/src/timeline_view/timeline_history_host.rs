//! Timeline view host logic for older history paging of spec 11 B30 to B35 and E12 to E14.

use gpui::{App, Context, IntoElement, ListOffset, ListState, Styled, div, list, px};

use super::TimelineView;
use crate::control_look_rule::FocusOrigin;
use crate::theme::{
    TIMELINE_GAP, TIMELINE_MESSAGE_PADDING_Y, TIMELINE_ROW_HEIGHT_HINT, TIMELINE_TEXT_LINE_HEIGHT,
};
use crate::timeline_go_to_start::{GoToStartAction, GoToStartCancelReason};
use crate::timeline_history::{
    ANCHOR_GAP_EPSILON, AnchorGapAction, AnchorGapSample, AnchorGapTarget, HistoryLoadPort,
    HistoryLoadRequest, HistoryPageOutcome, HistoryPhase,
};
use crate::timeline_history_texts as history_texts;
use crate::timeline_history_view::{HistoryHeaderRender, render_history_header};
use crate::timeline_model::HistoryApplyChange;
use crate::timeline_row_view::{RenderContext, render_row};
use crate::timeline_rows::TimelineRow;
use crate::timeline_scroll_model::estimated_uniform_height;
use crate::timeline_view_parts::{distance_from_top, ensure_focus_in, entry_position, row_id};

#[derive(Default)]
pub(crate) struct HistoryViewHost {
    pub(crate) port: Option<Box<dyn HistoryLoadPort>>,
    pub(crate) header: bool,
    pub(crate) pending_anchor_gap: Option<AnchorGapTarget>,
}

impl TimelineView {
    pub fn set_history_port(&mut self, port: Box<dyn HistoryLoadPort>) {
        self.history.port = Some(port);
    }

    pub fn history_phase(&self) -> &HistoryPhase {
        self.model.history_phase()
    }

    pub(crate) fn header_offset(&self) -> usize {
        usize::from(self.history.header)
    }

    pub(crate) fn list_item_count(&self) -> usize {
        self.entry_count.saturating_add(self.header_offset())
    }

    pub(super) fn clear_pending_anchor_gap(&mut self) {
        self.history.pending_anchor_gap = None;
    }

    pub(super) fn has_pending_anchor_gap(&self) -> bool {
        self.history.pending_anchor_gap.is_some()
    }

    pub(super) fn is_at_or_before_anchor_gap(&self, id: &str) -> bool {
        let Some(target) = self.history.pending_anchor_gap.as_ref() else {
            return false;
        };
        let Some(&changed_index) = self.row_positions.get(id) else {
            return false;
        };
        let Some(&anchor_index) = self.row_positions.get(target.row_id()) else {
            return false;
        };
        changed_index <= anchor_index
    }

    pub(super) fn reset_pending_gap_progress(&mut self) {
        if let Some(target) = self.history.pending_anchor_gap.as_mut() {
            target.reset_progress();
        }
    }

    pub(super) fn on_sources_flushed_for_gap(&mut self, spliced_before_gap: bool) -> bool {
        if !self.has_pending_anchor_gap() {
            return false;
        }
        if spliced_before_gap {
            self.reanchor_pending_gap();
        } else {
            self.reset_pending_gap_progress();
        }
        true
    }

    pub(super) fn sync_rows_preserving_place(&mut self, cx: &mut Context<Self>) {
        let before_count = self.list_item_count();
        let before_y = (-self.list.scroll_px_offset_for_scrollbar().y.as_f32()).max(0.0);
        self.sync_rows_with_policy(true, cx);
        if self.is_scrollbar_dragging() {
            let added_entries = self.list_item_count().saturating_sub(before_count);
            let after_y = (-self.list.scroll_px_offset_for_scrollbar().y.as_f32()).max(0.0);
            self.bar_target
                .note_prepended(added_entries, (after_y - before_y).max(0.0));
        }
    }

    pub(super) fn reanchor_pending_gap(&mut self) {
        let Some((row, wanted_gap)) = self
            .history
            .pending_anchor_gap
            .as_ref()
            .map(|target| (target.row_id().to_string(), target.wanted_gap()))
        else {
            return;
        };
        let Some(entry_ix) = self.anchor_entry_index(&row) else {
            self.history.pending_anchor_gap = None;
            return;
        };
        let list_ix = entry_ix.saturating_add(self.header_offset());
        self.list.scroll_to(ListOffset {
            item_ix: list_ix,
            offset_in_item: px(0.0),
        });
        self.list.scroll_by(px(-wanted_gap));
        self.reset_pending_gap_progress();
    }

    pub(super) fn capture_header_gap(&self) -> Option<(String, f32)> {
        if !self.history.header || self.list.logical_scroll_top().item_ix != 0 {
            return None;
        }
        let bounds = self.list.bounds_for_item(1)?;
        let viewport = self.list.viewport_bounds();
        let gap = (bounds.top().as_f32() - viewport.top().as_f32()).max(0.0);
        if gap <= ANCHOR_GAP_EPSILON {
            return None;
        }
        let rows = self.rows.borrow();
        let first_id = rows.first().map(row_id)?;
        Some((first_id, gap))
    }

    pub(super) fn apply_header_gap(&mut self, gap: Option<(String, f32)>) {
        self.history.pending_anchor_gap = None;
        let Some((row, wanted_gap)) = gap else {
            return;
        };
        let Some(target) = AnchorGapTarget::new(row, wanted_gap) else {
            return;
        };
        let has_prepended = self
            .anchor_entry_index(target.row_id())
            .is_some_and(|index| index > 0);
        if has_prepended {
            self.list.scroll_by(px(-target.wanted_gap()));
            self.history.pending_anchor_gap = Some(target);
        }
    }

    pub(super) fn settle_anchor_gap(&mut self, cx: &mut Context<Self>) {
        let Some(anchor_row) = self
            .history
            .pending_anchor_gap
            .as_ref()
            .map(|target| target.row_id().to_string())
        else {
            return;
        };
        let Some(entry_ix) = self.anchor_entry_index(&anchor_row) else {
            self.history.pending_anchor_gap = None;
            return;
        };
        let list_ix = entry_ix.saturating_add(self.header_offset());
        let sample = self.sample_anchor_gap(list_ix);
        let pending_parse = self.has_pending_parse_up_to(&anchor_row, cx);
        let action = self
            .history
            .pending_anchor_gap
            .as_mut()
            .map(|target| target.step(sample, pending_parse))
            .unwrap_or(AnchorGapAction::Clear);
        self.apply_anchor_gap_action(list_ix, action, cx);
    }

    fn anchor_entry_index(&self, row: &str) -> Option<usize> {
        let entries = self.entries.borrow();
        let rows = self.rows.borrow();
        entry_position(&entries, &rows, row, None)
    }

    fn sample_anchor_gap(&self, list_ix: usize) -> AnchorGapSample {
        if let Some(bounds) = self.list.bounds_for_item(list_ix) {
            let actual_gap = bounds.top().as_f32() - self.list.viewport_bounds().top().as_f32();
            return AnchorGapSample::AnchorGap(actual_gap);
        }
        if list_ix > 0
            && let Some(prev_bounds) = self.list.bounds_for_item(list_ix - 1)
        {
            return AnchorGapSample::PreviousHeight(prev_bounds.size.height.as_f32());
        }
        AnchorGapSample::NeitherMeasured
    }

    fn has_pending_parse_up_to(&self, anchor_row: &str, cx: &App) -> bool {
        if !self.dirty_sources.is_empty() {
            return true;
        }
        let Some(&anchor_index) = self.row_positions.get(anchor_row) else {
            return false;
        };
        let rows = self.rows.borrow();
        rows.iter().take(anchor_index.saturating_add(1)).any(|row| {
            let id = row_id(row);
            self.text_sources.get(&id).is_some_and(|state| {
                state.source.read_with(cx, |view, _| {
                    let model = view.model();
                    model.applied_generation() < model.generation()
                })
            })
        })
    }

    fn apply_anchor_gap_action(
        &mut self,
        list_ix: usize,
        action: AnchorGapAction,
        cx: &mut Context<Self>,
    ) {
        match action {
            AnchorGapAction::ScrollBy(delta) => {
                self.list.scroll_by(px(delta));
                cx.notify();
            }
            AnchorGapAction::ScrollToPreviousOffset(offset) => {
                if list_ix > 0 {
                    self.list.scroll_to(ListOffset {
                        item_ix: list_ix - 1,
                        offset_in_item: px(offset),
                    });
                    cx.notify();
                } else {
                    self.history.pending_anchor_gap = None;
                }
            }
            AnchorGapAction::Reanchor { back_by } => {
                self.list.scroll_to(ListOffset {
                    item_ix: list_ix,
                    offset_in_item: px(0.0),
                });
                self.list.scroll_by(px(-back_by));
                cx.notify();
            }
            AnchorGapAction::WaitForParse => {}
            AnchorGapAction::Clear => {
                self.history.pending_anchor_gap = None;
            }
        }
    }

    pub(super) fn adjusted_scroll_top(&self) -> ListOffset {
        let top = self.list.logical_scroll_top();
        let header = self.header_offset();
        if top.item_ix < header {
            ListOffset {
                item_ix: 0,
                offset_in_item: px(0.0),
            }
        } else {
            ListOffset {
                item_ix: top.item_ix - header,
                offset_in_item: top.offset_in_item,
            }
        }
    }

    pub(super) fn compute_row_height_hint(&self) -> f32 {
        let rows = self.rows.borrow();
        estimated_uniform_height(rows.iter().map(estimate_row_height))
    }

    pub(super) fn reset_list_for_entries(&mut self, entry_count: usize) {
        let next_header = self.model.history_phase().is_visible();
        let old_total = self.list_item_count();
        let new_total = entry_count.saturating_add(usize::from(next_header));
        self.history.header = next_header;
        self.scroll.row_height_hint = self.compute_row_height_hint();
        match (old_total, new_total) {
            (_, 0) => self.list.reset(0),
            (old, total) if old != total => {
                self.list
                    .reset_with_uniform_height(total, px(self.scroll.row_height_hint));
            }
            (_, _) => {
                if next_header {
                    self.list.remeasure_items(0..1);
                }
                if entry_count > 0 {
                    self.remeasure_entries(0..entry_count);
                }
            }
        }
    }

    pub(super) fn render_list_with_header(
        &self,
        context: RenderContext,
        header: Option<HistoryHeaderRender>,
    ) -> gpui::List {
        let rows = self.rows.clone();
        let entries = self.entries.clone();
        let tail = self.queue_tail.data.clone();
        let tail_focus = self.queue_tail.focus.clone();
        let header_offset = usize::from(header.is_some());
        list(self.list.clone(), move |index, window, cx| {
            if let Some(header) = header.as_ref()
                && index == 0
            {
                return render_history_header(header, window, cx);
            }
            let entry_index = index.saturating_sub(header_offset);
            let base_len = entries.borrow().len();
            if entry_index >= base_len {
                return crate::queue_view::render_tail_entry(
                    entry_index.saturating_sub(base_len),
                    &tail,
                    &tail_focus,
                    &context,
                    cx,
                );
            }
            let Some(entry) = entries.borrow().get(entry_index).cloned() else {
                return div().into_any_element();
            };
            let rows = rows.borrow();
            render_row(&entry, rows.as_slice(), &context, window, cx)
        })
        .flex_1()
        .w_full()
    }

    pub fn press_load_older_history(&mut self, cx: &mut Context<Self>) {
        self.scroll
            .go_to_start
            .cancel(GoToStartCancelReason::ManualLoad);
        let Some(request) = self.model.request_older_history() else {
            return;
        };
        self.dispatch_history_load(request, cx);
    }

    pub(super) fn maybe_auto_load_older(&mut self, list: &ListState, cx: &mut Context<Self>) {
        let distance = distance_from_top(list, self.list_item_count());
        if self.is_scrollbar_dragging() && !self.bar_target.should_auto_load_at(distance) {
            return;
        }
        let Some(request) = self.model.request_older_history_near_top(distance) else {
            return;
        };
        self.dispatch_history_load(request, cx);
    }

    pub(super) fn maybe_auto_load_older_current(&mut self, cx: &mut Context<Self>) {
        let list = self.list.clone();
        self.maybe_auto_load_older(&list, cx);
    }

    pub(super) fn request_next_history_page_for_home(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.model.request_older_history_near_top(0.0) else {
            return;
        };
        self.dispatch_history_load(request, cx);
    }

    pub fn finish_history_load(
        &mut self,
        request_id: u64,
        thread_id: &str,
        request_token: &str,
        result: Result<HistoryPageOutcome, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let outcome = self
            .model
            .finish_older_history(request_id, thread_id, request_token, result);
        match outcome {
            HistoryApplyChange::Ignored => return false,
            HistoryApplyChange::StateOnly => {
                self.sync_history_header_slot();
            }
            HistoryApplyChange::RowsPrepended => {
                self.sync_rows_preserving_place(cx);
            }
        }
        self.advance_go_to_start_after_page(request_token, outcome, cx);
        cx.notify();
        true
    }

    fn advance_go_to_start_after_page(
        &mut self,
        _request_token: &str,
        outcome: HistoryApplyChange,
        cx: &mut Context<Self>,
    ) {
        if !self.scroll.go_to_start.is_active() {
            return;
        }
        let phase = self.model.history_phase();
        if phase.is_failed() {
            self.scroll
                .go_to_start
                .cancel(GoToStartCancelReason::PageFailed);
            self.scroll_to_start_item();
            return;
        }
        let rows_added = outcome == HistoryApplyChange::RowsPrepended;
        match self
            .scroll
            .go_to_start
            .on_page_arrived(phase.token(), phase.is_loading(), rows_added)
        {
            GoToStartAction::RequestNextPage => {
                self.scroll_to_start_item();
                self.request_next_history_page_for_home(cx);
            }
            GoToStartAction::ScrollToFirstItem => {
                self.scroll_to_start_item();
            }
            GoToStartAction::None => {}
        }
    }

    pub(super) fn sync_history_header_slot(&mut self) {
        let want = self.model.history_phase().is_visible();
        if want == self.history.header {
            if want {
                self.list.remeasure_items(0..1);
                if self.should_hold_end() && self.list_item_count() > 0 {
                    self.list.scroll_to_end();
                }
            }
            return;
        }
        let previous = self.capture_place();
        if want {
            self.history.header = true;
            self.list.splice(0..0, 1);
        } else {
            self.history.header = false;
            self.list.splice(0..1, 0);
        }
        if self.should_hold_end() {
            if self.list_item_count() > 0 {
                self.list.scroll_to_end();
            }
        } else if self.pending_place.is_none() {
            self.restore_previous_place(previous);
        }
    }

    pub(super) fn ensure_history_focus(&self, cx: &mut Context<Self>) {
        match self.model.history_phase() {
            HistoryPhase::Ready { .. } => {
                let _ = ensure_focus_in(&self.focus, history_texts::HISTORY_LOAD_CONTROL_ID, cx);
                self.focus
                    .borrow_mut()
                    .remove(history_texts::HISTORY_RETRY_CONTROL_ID);
            }
            HistoryPhase::Failed { .. } => {
                let _ = ensure_focus_in(&self.focus, history_texts::HISTORY_RETRY_CONTROL_ID, cx);
                self.focus
                    .borrow_mut()
                    .remove(history_texts::HISTORY_LOAD_CONTROL_ID);
            }
            HistoryPhase::Hidden | HistoryPhase::Loading { .. } => {
                let mut map = self.focus.borrow_mut();
                map.remove(history_texts::HISTORY_LOAD_CONTROL_ID);
                map.remove(history_texts::HISTORY_RETRY_CONTROL_ID);
            }
        }
    }

    pub(super) fn history_header_render(
        &self,
        theme: &crate::theme::Theme,
        focus_origin: FocusOrigin,
        column_width: f32,
        weak: &gpui::WeakEntity<Self>,
    ) -> Option<HistoryHeaderRender> {
        if !self.history.header {
            return None;
        }
        Some(HistoryHeaderRender {
            theme: *theme,
            focus_origin,
            column_width,
            phase: self.model.history_phase().clone(),
            focus: self.focus.clone(),
            weak: weak.clone(),
        })
    }

    fn dispatch_history_load(&mut self, request: HistoryLoadRequest, cx: &mut Context<Self>) {
        self.sync_history_header_slot();
        let started = if let Some(port) = self.history.port.as_mut() {
            port.start_history_load(request.clone())
        } else if crate::app_lifecycle::start_history_page_read(
            cx,
            request.request_id,
            request.thread_id.clone(),
            request.token.clone(),
        ) {
            Ok(())
        } else {
            Err(history_texts::HISTORY_UNAVAILABLE_REASON.to_string())
        };
        if let Err(reason) = started {
            let _ = self.finish_history_load(
                request.request_id,
                &request.thread_id,
                &request.token,
                Err(reason),
                cx,
            );
            return;
        }
        cx.notify();
    }
}

fn estimate_row_height(row: &TimelineRow) -> f32 {
    match row {
        TimelineRow::User(message) | TimelineRow::Assistant(message) => {
            let lines = message.text.lines().count().max(1) as f32;
            lines * TIMELINE_TEXT_LINE_HEIGHT + 2.0 * TIMELINE_MESSAGE_PADDING_Y + TIMELINE_GAP
        }
        TimelineRow::Tool(_) | TimelineRow::Approval(_) | TimelineRow::Fold(_) => {
            TIMELINE_ROW_HEIGHT_HINT
        }
    }
}
