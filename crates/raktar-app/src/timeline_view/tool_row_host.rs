//! Timeline view host state for open tool rows and the run status timer.

use std::collections::HashSet;
use std::sync::Arc;

use gpui::{AppContext, Context, EventEmitter};

use super::TimelineView;
use crate::message_text_view::MessageTextView;
use crate::run_status_row::RUN_STATUS_TICK;
use crate::timeline_rows::TimelineRow;
use crate::tool_row_view::ReasoningView;
use crate::tool_rows::ToolRowKind;

/// Events emitted from timeline row controls to the main window.
#[derive(Clone, PartialEq, Eq)]
pub enum TimelineEvent {
    OpenDiffFile(String),
    OpenUrlFailed(String),
}

impl std::fmt::Debug for TimelineEvent {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OpenDiffFile(path) => formatter
                .debug_struct("OpenDiffFile")
                .field("has_path", &!path.is_empty())
                .finish(),
            Self::OpenUrlFailed(reason) => formatter
                .debug_struct("OpenUrlFailed")
                .field("has_reason", &!reason.is_empty())
                .finish(),
        }
    }
}

impl EventEmitter<TimelineEvent> for TimelineView {}

impl TimelineView {
    pub(crate) fn open_diff_file(&mut self, path: &str, cx: &mut Context<Self>) {
        cx.emit(TimelineEvent::OpenDiffFile(path.to_string()));
    }

    pub(crate) fn prepare_tool_rows(&mut self, cx: &mut Context<Self>) {
        self.sync_reasoning_views(cx);
        let _ = self.sync_live_run_labels(cx);
        self.ensure_run_status_timer(cx);
    }

    pub(crate) fn set_reasoning_overflow(
        &mut self,
        id: &str,
        overflows: bool,
        cx: &mut Context<Self>,
    ) {
        let mut map = self.tool_views.reasoning_overflow.borrow_mut();
        if map.get(id).copied() == Some(overflows) {
            return;
        }
        map.insert(id.to_string(), overflows);
        drop(map);
        cx.notify();
    }

    pub(crate) fn sync_live_run_labels(&mut self, cx: &mut Context<Self>) -> bool {
        let present = self.model.present();
        let mut changed = false;
        let status = self.model.refresh_status_labels_at_counted(present);
        self.frame_work.add_rows_visited(status.rows_visited);
        if let Some(index) = status.changed {
            self.sync_row_at(index);
            changed = true;
        }
        let thinking = self.model.refresh_thinking_labels_at_counted(present);
        self.frame_work.add_rows_visited(thinking.rows_visited);
        if let Some(index) = thinking.changed {
            self.sync_row_at(index);
            changed = true;
        }
        if changed {
            let _ = self.sync_selection_snapshot_after_model_change(cx);
        }
        changed
    }

    pub(crate) fn toggle_tool_row(&mut self, item_id: &str, cx: &mut Context<Self>) {
        self.clear_pending_follow();
        self.pinned_to_end = false;
        self.clear_pending_anchor_gap();
        self.model.toggle_open_row(item_id);
        self.model.refresh_tool_details();
        let _ = self.sync_selection_snapshot_after_model_change(cx);
        if let Some(&index) = self.row_positions.get(item_id) {
            self.remeasure_row(index);
        }
        if self.should_follow_end() && self.list_item_count() > 0 {
            self.list.scroll_to_end();
        }
        self.bar_target.reanchor_drag();
        cx.notify();
    }

    pub(crate) fn toggle_fold_key(&mut self, key: &str, cx: &mut Context<Self>) {
        self.clear_pending_follow();
        self.pinned_to_end = false;
        self.clear_pending_anchor_gap();
        let changed = self.model.toggle_fold_key(key);
        if changed {
            self.sync_rows_full(cx);
        }
        if self.should_follow_end() && self.list_item_count() > 0 {
            self.list.scroll_to_end();
        }
        self.bar_target.reanchor_drag();
        cx.notify();
    }

    pub fn open_fold_keys(&mut self, keys: &[String], cx: &mut Context<Self>) {
        if self.model.open_fold_keys(keys) {
            self.sync_rows_full(cx);
        }
        cx.notify();
    }

    pub fn open_tool_rows(&mut self, ids: &[String], cx: &mut Context<Self>) {
        self.clear_pending_follow();
        self.pinned_to_end = false;
        self.clear_pending_anchor_gap();
        for id in ids {
            if !self.model.is_row_open(id) {
                self.model.toggle_open_row(id);
            }
        }
        self.model.refresh_tool_details();
        let _ = self.sync_selection_snapshot_after_model_change(cx);
        for id in ids {
            if let Some(&index) = self.row_positions.get(id) {
                self.remeasure_row(index);
            }
        }
        cx.notify();
    }

    fn sync_reasoning_views(&mut self, cx: &mut Context<Self>) {
        if self.model.open_rows().is_empty()
            && self.tool_views.reasoning.is_empty()
            && self.tool_views.scroll.borrow().is_empty()
            && self.tool_views.reasoning_overflow.borrow().is_empty()
        {
            return;
        }
        let wanted = self.collect_wanted_reasoning();
        let wanted_ids: HashSet<String> = wanted.iter().map(|(id, _)| id.clone()).collect();
        for (id, text) in wanted {
            if let Some(view) = self.tool_views.reasoning.get_mut(&id) {
                if view.text.as_ref() != text.as_ref() {
                    view.entity
                        .update(cx, |editor, cx| editor.set_text(text.to_string(), cx));
                    view.text = text;
                }
                continue;
            }
            self.insert_reasoning_view(id, text, cx);
        }
        self.tool_views
            .reasoning
            .retain(|id, _| wanted_ids.contains(id));
        let open = self.model.open_rows();
        self.tool_views
            .scroll
            .borrow_mut()
            .retain(|id, _| open.contains(id));
        self.tool_views
            .reasoning_overflow
            .borrow_mut()
            .retain(|id, _| wanted_ids.contains(id));
    }

    fn collect_wanted_reasoning(&self) -> Vec<(String, Arc<str>)> {
        let mut wanted = Vec::new();
        for id in self.model.open_rows() {
            self.frame_work.add_rows_visited(1);
            let Some(TimelineRow::Tool(tool)) = self.model.row_by_id(id) else {
                continue;
            };
            if tool.kind != ToolRowKind::Reasoning {
                continue;
            }
            if let Some(section) = self
                .model
                .tool_detail(&tool.item_id)
                .as_ref()
                .and_then(|detail| detail.first())
            {
                wanted.push((tool.item_id.clone(), section.text.clone()));
            }
        }
        wanted
    }

    fn insert_reasoning_view(&mut self, id: String, text: Arc<str>, cx: &mut Context<Self>) {
        let host = self.make_message_selection_host(
            &id,
            crate::timeline_model::REASONING_BLOCK_OFFSET,
            cx,
        );
        let entity = cx.new(|cx| {
            MessageTextView::new(text.to_string(), false, cx)
                .without_own_hint()
                .with_selection_host(host)
        });
        let observe_id = id.clone();
        let subscription = cx.observe(&entity, move |view: &mut TimelineView, _entity, cx| {
            view.clear_pending_follow();
            if let Some(&index) = view.row_positions.get(&observe_id) {
                view.remeasure_row(index);
            }
            cx.notify();
        });
        let event_subscription = self.subscribe_message_text(&entity, cx);
        self.tool_views.reasoning.insert(
            id,
            ReasoningView {
                text,
                entity,
                _subscriptions: [subscription, event_subscription],
            },
        );
    }

    pub(crate) fn ensure_run_status_timer(&mut self, cx: &mut Context<Self>) {
        if !self.model.has_active_run_status() {
            if self.tool_views.timer_active || self.tool_views.timer.is_some() {
                self.tool_views.timer = None;
                self.tool_views.timer_active = false;
                self.tool_views.timer_generation = self.tool_views.timer_generation.wrapping_add(1);
            }
            return;
        }
        if self.tool_views.timer_active && self.tool_views.timer.is_some() {
            return;
        }
        self.tool_views.timer_active = true;
        self.tool_views.timer_generation = self.tool_views.timer_generation.wrapping_add(1);
        let generation = self.tool_views.timer_generation;
        self.tool_views.timer = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(RUN_STATUS_TICK).await;
                let keep = this.update(cx, |view, cx| {
                    if view.tool_views.timer_generation != generation {
                        return false;
                    }
                    if !view.model.has_active_run_status() {
                        view.tool_views.timer_active = false;
                        return false;
                    }
                    #[cfg(test)]
                    {
                        view.tool_views.ticks = view.tool_views.ticks.saturating_add(1);
                    }
                    view.sync_clock(cx);
                    if view.sync_live_run_labels(cx) {
                        cx.notify();
                    }
                    true
                });
                match keep {
                    Ok(true) => {}
                    _ => break,
                }
            }
        }));
    }
}
