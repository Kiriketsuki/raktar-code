//! Main window wiring of the failed run notice and its place under the top bar.

use gpui::prelude::*;
use gpui::{ClipboardItem, Context, Div, FocusHandle, div};

use crate::control_look::{control_focus_handle, window_focus_origin};
use crate::main_window::MainWindow;
use crate::run_failure_notice::{PresentedRunRef, RunFailureNotice, RunFailureNoticeModel};
use crate::theme::Theme;
use crate::top_notice_height::TopNoticeHeight;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopNoticeSlot {
    QueueEdit,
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

pub fn top_notice_slots(thread_ready: bool, run_failure: bool, agent: bool) -> Vec<TopNoticeSlot> {
    top_notice_order(thread_ready && run_failure, agent)
}

pub fn top_notice_slots_with_queue(
    thread_ready: bool,
    queue_edit: bool,
    run_failure: bool,
    agent: bool,
) -> Vec<TopNoticeSlot> {
    let mut slots = Vec::new();
    if thread_ready && queue_edit {
        slots.push(TopNoticeSlot::QueueEdit);
    }
    slots.extend(top_notice_slots(thread_ready, run_failure, agent));
    slots
}

pub struct RunFailureHost {
    pub(crate) model: RunFailureNoticeModel,
    pub(crate) notice: Option<RunFailureNotice>,
    pub(crate) column: TopNoticeHeight,
    pub(crate) close_focus: FocusHandle,
    pub(crate) copy_focus: FocusHandle,
}

impl RunFailureHost {
    pub fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            model: RunFailureNoticeModel::new(),
            notice: None,
            column: TopNoticeHeight::default(),
            close_focus: control_focus_handle(cx),
            copy_focus: control_focus_handle(cx),
        }
    }
}

impl MainWindow {
    pub fn run_failure_notice(&self) -> Option<&RunFailureNotice> {
        self.run_failure.notice.as_ref()
    }

    pub(crate) fn sync_run_failure_notice(&mut self, cx: &mut Context<Self>) {
        let view = &self.view;
        let model = &mut self.run_failure.model;
        let thread_id = view.route().thread_id().map(str::to_string);
        let thread = view
            .thread()
            .filter(|thread| thread_id.as_deref() == Some(thread.thread_id.as_str()));
        let revision = thread.map_or(0, |thread| thread.revision);
        let projection = thread.and_then(|thread| thread.content());
        let next = thread_id.as_deref().and_then(|thread_id| {
            let row = view.catalog().thread(thread_id)?;
            let presented = row.presented_run.as_ref().map(|run| PresentedRunRef {
                run_id: &run.run_id,
                status: &run.status,
            });
            model.notice(thread_id, revision, presented, projection)
        });
        if self.run_failure.notice != next {
            self.run_failure.notice = next;
            cx.notify();
        }
    }

    pub(crate) fn top_notice_height(&self) -> f32 {
        self.run_failure.column.height()
    }

    fn thread_timeline_shown(&self) -> bool {
        self.thread_ready()
            && self
                .current_thread_id()
                .is_some_and(|thread_id| self.thread_has_data(&thread_id))
    }

    fn observe_notice_height(
        &mut self,
        thread_id: Option<&str>,
        timeline_shown: bool,
        height: f32,
        cx: &mut Context<Self>,
    ) {
        let before = self.run_failure.column.height();
        if let Some(delta) = self
            .run_failure
            .column
            .observe(thread_id, timeline_shown, height)
        {
            self.timeline
                .update(cx, |timeline, cx| timeline.adjust_for_notice(delta, cx));
        }
        if self.run_failure.column.height() != before {
            // A draft places its composer from this height, so it needs one more draw.
            let weak = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |_, cx| cx.notify());
            });
        }
    }

    pub(crate) fn close_run_failure_notice(&mut self, cx: &mut Context<Self>) {
        let key = self
            .run_failure
            .notice
            .as_ref()
            .map(|notice| (notice.thread_id.clone(), notice.run_id.clone()));
        if let Some((thread_id, run_id)) = key {
            self.run_failure.model.close(&thread_id, &run_id);
        }
        self.sync_run_failure_notice(cx);
    }

    pub(crate) fn copy_run_failure_notice(&mut self, cx: &mut Context<Self>) {
        if let Some(notice) = self.run_failure.notice.as_ref() {
            cx.write_to_clipboard(ClipboardItem::new_string(notice.text.clone()));
        }
    }

    /// The column under the top bar. It is in the tree without a notice too, so
    /// that each change of its height is measured.
    pub(crate) fn render_top_notices(
        &self,
        theme: &Theme,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut agent = self.agent_notice_element(theme, window, cx);
        let slots = top_notice_slots_with_queue(
            self.thread_ready(),
            self.queue_edit_notice().is_some(),
            self.run_failure.notice.is_some(),
            agent.is_some(),
        );
        let mut column = div().flex().flex_col().flex_none().w_full();
        for slot in slots {
            column = match slot {
                TopNoticeSlot::QueueEdit => {
                    column.children(self.queue_edit_notice_element(theme, window, cx))
                }
                TopNoticeSlot::RunFailure => {
                    column.children(self.run_failure_element(theme, window, cx))
                }
                TopNoticeSlot::Agent => column.children(agent.take()),
            };
        }
        let weak = cx.weak_entity();
        let thread_id = self.current_thread_id();
        let timeline_shown = self.thread_timeline_shown();
        column.on_children_prepainted(move |bounds, _window, cx| {
            let height = bounds
                .iter()
                .map(|bounds| bounds.size.height.as_f32())
                .sum();
            let _ = weak.update(cx, |view, cx| {
                view.observe_notice_height(thread_id.as_deref(), timeline_shown, height, cx)
            });
        })
    }

    fn run_failure_element(
        &self,
        theme: &Theme,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let notice = self.run_failure.notice.as_ref()?;
        let close = cx.listener(|this: &mut MainWindow, _: &gpui::ClickEvent, _window, cx| {
            this.close_run_failure_notice(cx);
        });
        let copy = cx.listener(|this: &mut MainWindow, _: &gpui::ClickEvent, _window, cx| {
            this.copy_run_failure_notice(cx);
        });
        Some(crate::run_failure_notice_view::render_run_failure_notice(
            theme,
            notice,
            &self.run_failure.close_focus,
            &self.run_failure.copy_focus,
            window_focus_origin(window, cx),
            close,
            copy,
        ))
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

    #[test]
    fn v2_loading_and_failed_threads_show_only_the_agent_notice() {
        assert_eq!(
            top_notice_slots(false, true, true),
            vec![TopNoticeSlot::Agent]
        );
        assert!(top_notice_slots(false, true, false).is_empty());
        assert_eq!(
            top_notice_slots(true, true, true),
            vec![TopNoticeSlot::RunFailure, TopNoticeSlot::Agent]
        );
    }
}
