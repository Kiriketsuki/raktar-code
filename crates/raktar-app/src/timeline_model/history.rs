//! Older history paging state and item merging inside the timeline model.

use super::*;

use crate::timeline_history::{
    HistoryFinishOutcome, HistoryLoadRequest, HistoryPageOutcome, HistoryPhase, HistoryState,
    combine_timeline_items, merge_older_items,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryApplyChange {
    Ignored,
    StateOnly,
    RowsPrepended,
}

#[derive(Default)]
pub(super) struct TimelineHistoryData {
    state: HistoryState,
    older_items: Vec<Value>,
    merged_items: Vec<Value>,
    content_version: usize,
}

impl TimelineHistoryData {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn content_version(&self) -> usize {
        self.content_version
    }

    pub(super) fn bump_version(&mut self) {
        self.content_version = self.content_version.wrapping_add(1);
    }

    pub(super) fn effective_items<'a>(&'a self, content: Option<&'a Value>) -> &'a [Value] {
        if !self.older_items.is_empty() {
            return &self.merged_items;
        }
        content
            .map(|content| array_field(content, ITEMS_FIELD))
            .unwrap_or(&[])
    }
}

impl TimelineModel {
    pub fn history_phase(&self) -> &HistoryPhase {
        self.history_data.state.phase()
    }

    pub fn request_older_history(&mut self) -> Option<HistoryLoadRequest> {
        self.history_data.state.request_manual()
    }

    pub fn request_older_history_near_top(
        &mut self,
        distance_from_top: f32,
    ) -> Option<HistoryLoadRequest> {
        self.history_data.state.request_near_top(distance_from_top)
    }

    pub fn finish_older_history(
        &mut self,
        request_id: u64,
        thread_id: &str,
        request_token: &str,
        result: Result<HistoryPageOutcome, String>,
    ) -> HistoryApplyChange {
        let outcome = self
            .history_data
            .state
            .finish(request_id, thread_id, request_token, result);
        match outcome {
            HistoryFinishOutcome::Ignored => HistoryApplyChange::Ignored,
            HistoryFinishOutcome::AppliedNoRows | HistoryFinishOutcome::Failed => {
                self.empty_note = self.compute_empty_note();
                HistoryApplyChange::StateOnly
            }
            HistoryFinishOutcome::AppliedItems(page_items) => {
                self.history_data.older_items =
                    merge_older_items(&self.history_data.older_items, page_items);
                self.rebuild_merged_items();
                let base = self.build_rows_with_context();
                let rows_changed = self.write_rows(Some(base), FoldEvents::default());
                self.refresh_tool_details();
                self.empty_note = self.compute_empty_note();
                if rows_changed {
                    HistoryApplyChange::RowsPrepended
                } else {
                    HistoryApplyChange::StateOnly
                }
            }
        }
    }

    pub(super) fn effective_items(&self) -> &[Value] {
        if !self.history_data.older_items.is_empty() {
            return &self.history_data.merged_items;
        }
        self.content
            .as_deref()
            .map(|content| array_field(content, ITEMS_FIELD))
            .unwrap_or(&[])
    }

    pub(super) fn rebuild_merged_items(&mut self) {
        self.history_data.bump_version();
        if self.history_data.older_items.is_empty() {
            self.history_data.merged_items.clear();
            return;
        }
        let current = self
            .content
            .as_deref()
            .map(|content| array_field(content, ITEMS_FIELD))
            .unwrap_or(&[]);
        self.history_data.merged_items =
            combine_timeline_items(&self.history_data.older_items, current);
    }

    pub(super) fn sync_history_snapshot(&mut self, data: &ThreadData) -> bool {
        let reset = self.history_data.state.sync_snapshot(
            &data.thread_id,
            data.has_older_items(),
            data.older_page_token(),
        );
        if reset {
            self.history_data.older_items.clear();
            self.history_data.merged_items.clear();
        }
        reset
    }

    pub(super) fn reset_history(&mut self, thread_id: Option<String>) {
        self.history_data.state.open_thread(thread_id);
        self.history_data.older_items.clear();
        self.history_data.merged_items.clear();
        self.history_data.bump_version();
    }

    /// Drop cached thread content, scroll places, history and approvals on identity change.
    pub fn reset_for_environment_change(&mut self) {
        self.kept = KeptPlaces::new();
        self.answers = ApprovalAnswers::new();
        self.held_approvals.clear();
        let _ = self.open_thread(None);
    }
}
