//! Timeline view host logic for older history paging of spec 11 B30 to B35 and E12 to E14.

use gpui::{Context, IntoElement, ListOffset, ListState, Styled, div, list, px};

use super::TimelineView;
use crate::theme::TIMELINE_ROW_HEIGHT_HINT;
use crate::timeline_history::{
    HistoryLoadPort, HistoryLoadRequest, HistoryPageOutcome, HistoryPhase,
};
use crate::timeline_history_texts as history_texts;
use crate::timeline_history_view::{HistoryHeaderRender, render_history_header};
use crate::timeline_model::HistoryApplyChange;
use crate::timeline_row_view::{RenderContext, render_row};
use crate::timeline_view_parts::{distance_from_top, ensure_focus_in, entry_position, row_id};

const HISTORY_UNAVAILABLE_REASON: &str = "the connection client is not running";

impl TimelineView {
    pub fn set_history_port(&mut self, port: Box<dyn HistoryLoadPort>) {
        self.history_port = Some(port);
    }

    pub fn history_phase(&self) -> &HistoryPhase {
        self.model.history_phase()
    }

    pub(crate) fn header_offset(&self) -> usize {
        usize::from(self.history_header)
    }

    pub(crate) fn list_item_count(&self) -> usize {
        self.entry_count.saturating_add(self.header_offset())
    }

    pub(super) fn capture_header_gap(&self) -> Option<(String, f32)> {
        if !self.history_header || self.list.logical_scroll_top().item_ix != 0 {
            return None;
        }
        let bounds = self.list.bounds_for_item(1)?;
        let viewport = self.list.viewport_bounds();
        let gap = (bounds.top().as_f32() - viewport.top().as_f32()).max(0.0);
        if gap <= 0.5 {
            return None;
        }
        let rows = self.rows.borrow();
        let first_id = rows.first().map(row_id)?;
        Some((first_id, gap))
    }

    pub(super) fn apply_header_gap(&mut self, gap: Option<(String, f32)>) {
        self.pending_anchor_gap = None;
        let Some((row, wanted_gap)) = gap else {
            return;
        };
        let has_prepended = {
            let entries = self.entries.borrow();
            let rows = self.rows.borrow();
            entry_position(&entries, &rows, &row, None).is_some_and(|index| index > 0)
        };
        if has_prepended {
            self.list.scroll_by(px(-wanted_gap));
            self.pending_anchor_gap = Some((row, wanted_gap));
        }
    }

    pub(super) fn settle_anchor_gap(&mut self, cx: &mut Context<Self>) {
        let Some((row, wanted_gap)) = self.pending_anchor_gap.clone() else {
            return;
        };
        let index = {
            let entries = self.entries.borrow();
            let rows = self.rows.borrow();
            entry_position(&entries, &rows, &row, None)
        };
        let Some(entry_ix) = index else {
            self.pending_anchor_gap = None;
            return;
        };
        let list_ix = entry_ix.saturating_add(self.header_offset());
        if let Some(bounds) = self.list.bounds_for_item(list_ix) {
            let actual_gap = bounds.top().as_f32() - self.list.viewport_bounds().top().as_f32();
            let error = actual_gap - wanted_gap;
            if error.abs() > 0.5 {
                self.list.scroll_by(px(error));
                cx.notify();
            }
            return;
        }
        if list_ix > 0
            && let Some(prev_bounds) = self.list.bounds_for_item(list_ix - 1)
        {
            let offset = (prev_bounds.size.height.as_f32() - wanted_gap).max(0.0);
            self.list.scroll_to(ListOffset {
                item_ix: list_ix - 1,
                offset_in_item: px(offset),
            });
            cx.notify();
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

    pub(super) fn reset_list_for_entries(&mut self, entry_count: usize) {
        let next_header = self.model.history_phase().is_visible();
        let old_total = self.list_item_count();
        let new_total = entry_count.saturating_add(usize::from(next_header));
        self.history_header = next_header;
        match (old_total, new_total) {
            (_, 0) => self.list.reset(0),
            (old, total) if old != total => {
                self.list
                    .reset_with_uniform_height(total, px(TIMELINE_ROW_HEIGHT_HINT));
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
        let header_offset = usize::from(header.is_some());
        list(self.list.clone(), move |index, window, cx| {
            if let Some(header) = header.as_ref()
                && index == 0
            {
                return render_history_header(header, window, cx);
            }
            let entry_index = index.saturating_sub(header_offset);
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
        let Some(request) = self.model.request_older_history() else {
            return;
        };
        self.dispatch_history_load(request, cx);
    }

    pub(super) fn maybe_auto_load_older(&mut self, list: &ListState, cx: &mut Context<Self>) {
        let distance = distance_from_top(list, self.list_item_count());
        let Some(request) = self.model.request_older_history_near_top(distance) else {
            return;
        };
        self.dispatch_history_load(request, cx);
    }

    pub(super) fn maybe_auto_load_older_current(&mut self, cx: &mut Context<Self>) {
        let list = self.list.clone();
        self.maybe_auto_load_older(&list, cx);
    }

    pub fn finish_history_load(
        &mut self,
        request_id: u64,
        thread_id: &str,
        request_token: &str,
        result: Result<HistoryPageOutcome, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        match self
            .model
            .finish_older_history(request_id, thread_id, request_token, result)
        {
            HistoryApplyChange::Ignored => false,
            HistoryApplyChange::StateOnly => {
                self.sync_history_header_slot();
                cx.notify();
                true
            }
            HistoryApplyChange::RowsPrepended => {
                self.sync_rows_preserving_place(cx);
                cx.notify();
                true
            }
        }
    }

    pub(super) fn sync_history_header_slot(&mut self) {
        let want = self.model.history_phase().is_visible();
        if want == self.history_header {
            if want {
                self.list.remeasure_items(0..1);
            }
            return;
        }
        let anchor = self.scroll_identity();
        let visible = self.previous_visible_rows();
        if want {
            self.history_header = true;
            self.list.splice(0..0, 1);
        } else {
            self.history_header = false;
            self.list.splice(0..1, 0);
        }
        if !self.model.follow().is_following() {
            self.restore_previous_place(anchor, visible);
        }
    }

    pub(super) fn ensure_history_focus(&self, cx: &mut Context<Self>) {
        match self.model.history_phase() {
            HistoryPhase::Ready { .. } => {
                let _ =
                    ensure_focus_in(&self.focus, history_texts::HISTORY_LOAD_CONTROL_ID, || {
                        cx.focus_handle()
                    });
                self.focus
                    .borrow_mut()
                    .remove(history_texts::HISTORY_RETRY_CONTROL_ID);
            }
            HistoryPhase::Failed { .. } => {
                let _ =
                    ensure_focus_in(&self.focus, history_texts::HISTORY_RETRY_CONTROL_ID, || {
                        cx.focus_handle()
                    });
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
        column_width: f32,
        weak: &gpui::WeakEntity<Self>,
    ) -> Option<HistoryHeaderRender> {
        if !self.history_header {
            return None;
        }
        Some(HistoryHeaderRender {
            theme: *theme,
            column_width,
            phase: self.model.history_phase().clone(),
            focus: self.focus.clone(),
            weak: weak.clone(),
        })
    }

    fn dispatch_history_load(&mut self, request: HistoryLoadRequest, cx: &mut Context<Self>) {
        self.sync_history_header_slot();
        let started = if let Some(port) = self.history_port.as_mut() {
            port.start_history_load(request.clone())
        } else if crate::app_lifecycle::start_history_page_read(
            cx,
            request.request_id,
            request.thread_id.clone(),
            request.token.clone(),
        ) {
            Ok(())
        } else {
            Err(HISTORY_UNAVAILABLE_REASON.to_string())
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
