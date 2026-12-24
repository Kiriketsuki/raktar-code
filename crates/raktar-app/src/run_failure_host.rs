//! Main window wiring of the failed run notice and its place under the top bar.

use gpui::prelude::*;
use gpui::{ClipboardItem, Context, Div, FocusHandle, div};

use crate::main_window::MainWindow;
use crate::run_failure_notice::{PresentedRunRef, RunFailureNotice, RunFailureNoticeModel};
use crate::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopNoticeSlot {
    RunFailure,
    Agent,
}

pub fn top_notice_order(run_failure: bool, agent: bool) -> Vec<TopNoticeSlot> {
    let mut slots = Vec::new();
    if run_failure {
        slots.push(TopNoticeSlot::RunFailure);
    }
    if agent {
        slots.push(TopNoticeSlot::Agent);
    }
    slots
}

pub struct RunFailureHost {
    pub(crate) model: RunFailureNoticeModel,
    pub(crate) notice: Option<RunFailureNotice>,
    pub(crate) close_focus: FocusHandle,
    pub(crate) copy_focus: FocusHandle,
}

impl RunFailureHost {
    pub fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            model: RunFailureNoticeModel::new(),
            notice: None,
            close_focus: cx.focus_handle().tab_stop(true),
            copy_focus: cx.focus_handle().tab_stop(true),
        }
    }
}

impl MainWindow {
    pub fn run_failure_notice(&self) -> Option<&RunFailureNotice> {
        self.run_failure.notice.as_ref()
    }

    pub(crate) fn sync_run_failure_notice(&mut self, cx: &mut Context<Self>) {
        let thread_id = self.view.route().thread_id().map(str::to_string);
        let projection = self
            .view
            .thread()
            .filter(|thread| thread_id.as_deref() == Some(thread.thread_id.as_str()))
            .and_then(|thread| thread.content());
        let next = thread_id.as_deref().and_then(|thread_id| {
            let row = self.view.catalog().thread(thread_id)?;
            let presented = row.presented_run.as_ref().map(|run| PresentedRunRef {
                run_id: &run.run_id,
                status: &run.status,
            });
            self.run_failure
                .model
                .notice(thread_id, presented, projection)
        });
        let changed = self.run_failure.notice != next;
        let visibility = self.run_failure.notice.is_some() != next.is_some();
        self.run_failure.notice = next;
        if visibility {
            self.timeline
                .update(cx, |timeline, cx| timeline.on_viewport_changed(cx));
        }
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn close_run_failure_notice(&mut self, cx: &mut Context<Self>) {
        if let Some(notice) = self.run_failure.notice.take() {
            self.run_failure
                .model
                .close(&notice.thread_id, &notice.run_id);
        }
        self.sync_run_failure_notice(cx);
    }

    pub(crate) fn copy_run_failure_notice(&mut self, cx: &mut Context<Self>) {
        if let Some(notice) = self.run_failure.notice.as_ref() {
            cx.write_to_clipboard(ClipboardItem::new_string(notice.text.clone()));
        }
    }

    pub(crate) fn render_top_notices(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let notice = self.run_failure.notice.as_ref()?;
        let slots = top_notice_order(true, false);
        let mut column = div()
            .id("top-notices")
            .debug_selector(|| "top-notices".to_string())
            .flex()
            .flex_col()
            .flex_none()
            .w_full();
        for slot in slots {
            if slot != TopNoticeSlot::RunFailure {
                continue;
            }
            let close = cx.listener(|this: &mut MainWindow, _: &gpui::ClickEvent, _window, cx| {
                this.close_run_failure_notice(cx);
            });
            let copy = cx.listener(|this: &mut MainWindow, _: &gpui::ClickEvent, _window, cx| {
                this.copy_run_failure_notice(cx);
            });
            column = column.child(crate::run_failure_notice_view::render_run_failure_notice(
                theme,
                notice,
                &self.run_failure.close_focus,
                &self.run_failure.copy_focus,
                close,
                copy,
            ));
        }
        Some(column)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b47_notice_order_puts_run_failure_before_agent() {
        assert_eq!(
            top_notice_order(true, true),
            vec![TopNoticeSlot::RunFailure, TopNoticeSlot::Agent]
        );
        assert_eq!(top_notice_order(false, true), vec![TopNoticeSlot::Agent]);
        assert!(top_notice_order(false, false).is_empty());
    }
}
