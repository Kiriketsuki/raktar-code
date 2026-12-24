//! Render context construction of the conversation timeline view.

use std::rc::Rc;

use super::TimelineView;
use crate::control_look::current_focus_origin;
use crate::theme::Theme;
use crate::timeline_row_view::RenderContext;
use crate::timeline_view::FocusMap;

impl TimelineView {
    pub(super) fn render_context(
        &self,
        theme: &Theme,
        column_width: f32,
        focus: &FocusMap,
        weak: &gpui::WeakEntity<Self>,
        cx: &gpui::Context<Self>,
    ) -> RenderContext {
        let now = self.now(cx);
        RenderContext {
            theme: *theme,
            focus_origin: current_focus_origin(cx),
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
