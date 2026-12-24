//! Render context construction of the conversation timeline view.

use std::rc::Rc;

use super::TimelineView;
use crate::approval_card::{ApprovalCard, ApprovalCardInputs};
use crate::control_look::{
    ApprovalActionStamp, update_window_approval_actions, window_focus_origin,
};
use crate::theme::Theme;
use crate::timeline_row_view::RenderContext;
use crate::timeline_rows::TimelineRow;
use crate::timeline_view::FocusMap;

impl TimelineView {
    pub(super) fn publish_approval_actions(
        &self,
        window: &gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let mut actions = Vec::new();
        let focus = self.focus.borrow();
        let approval_ctx = self.approval.render_context(&self.model);
        for row in self.rows.borrow().iter() {
            let TimelineRow::Approval(approval) = row else {
                continue;
            };
            let Some(record) = approval.pending.as_ref().filter(|_| approval.shows_card()) else {
                continue;
            };
            let id = approval.item_id.as_str();
            let req = approval.request_id.as_str();
            let card = ApprovalCard::build(ApprovalCardInputs {
                row: approval,
                record,
                has_state_operate: approval_ctx.has_state_operate,
                connection_ready: approval_ctx.connection_ready,
                answer_unavailable: approval_ctx.answers.answer_unavailable(req),
                running_answer: approval_ctx.answers.running(req),
                failed_answer: approval_ctx.answers.failed_reason(req),
            });
            if !card.actions_visible {
                continue;
            }
            let stamp = ApprovalActionStamp {
                item_id: approval.item_id.clone(),
                request_id: approval.request_id.clone(),
                kind_word: card.kind_word,
                detail: ApprovalCard::detail_source(approval).to_string(),
                reason: approval.reason.clone(),
            };
            if card.approve_enabled
                && let Some(handle) = focus.get(&format!("approve:{id}"))
            {
                actions.push((handle.clone(), stamp.clone()));
            }
            if card.decline_enabled
                && let Some(handle) = focus.get(&format!("decline:{id}"))
            {
                actions.push((handle.clone(), stamp));
            }
        }
        update_window_approval_actions(window, actions, cx);
    }

    pub(super) fn render_context(
        &self,
        theme: &Theme,
        column_width: f32,
        focus: &FocusMap,
        weak: &gpui::WeakEntity<Self>,
        window: &gpui::Window,
        cx: &gpui::Context<Self>,
    ) -> RenderContext {
        let now = self.now(cx);
        RenderContext {
            theme: *theme,
            focus_origin: window_focus_origin(window, cx),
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
            tool: self.tool_views.render_state(&self.model),
        }
    }
}
