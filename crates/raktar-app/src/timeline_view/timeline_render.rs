//! Render context construction of the conversation timeline view.

use std::rc::Rc;

use super::TimelineView;
use crate::approval_card::{APPROVAL_ROW_STATUS_WAITING, LOCAL_SESSION_CAN_OPERATE};
use crate::control_look::{update_window_approval_actions, window_focus_origin};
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
        let answers = self.model.approval_answers();
        let rows = self.model.rows();
        for &row_index in self.model.approval_card_indices() {
            self.frame_work.add_rows_visited(1);
            let Some(TimelineRow::Approval(approval)) = rows.get(row_index) else {
                continue;
            };
            let Some(record) = approval.pending.as_ref().filter(|_| approval.shows_card()) else {
                continue;
            };
            let id = approval.item_id.as_str();
            let req = approval.request_id.as_str();
            let live = record.is_live() && !answers.answer_unavailable(req);
            let enabled = live
                && approval.status == APPROVAL_ROW_STATUS_WAITING
                && LOCAL_SESSION_CAN_OPERATE
                && answers.running(req).is_none();
            if !enabled {
                continue;
            }
            let stamp = self
                .approval
                .action_stamp_for(approval, self.rows_generation);
            if let Some(handle) = focus.get(&format!("approve:{id}")) {
                actions.push((handle.clone(), stamp.clone()));
            }
            if let Some(handle) = focus.get(&format!("decline:{id}")) {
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
            code_font: crate::theme::code_font(cx),
            focus_origin: window_focus_origin(window, cx),
            column_width,
            clock: Rc::new(self.model.clock_config()),
            expanded: self.expanded.clone(),
            focus: focus.clone(),
            hovered: self.chrome.hovered.clone(),
            copied: self.model.copied_item(now).map(str::to_string),
            text_blocks: self.text_blocks.clone(),
            text_heights: self.text_heights.clone(),
            weak: weak.clone(),
            selection: self.selection.snapshot.clone(),
            painted: self.selection.painted.clone(),
            approval: self
                .approval
                .render_context(&self.model, self.rows_generation),
            tool: self.tool_views.render_state(&self.model),
        }
    }
}
