//! Main window wiring of the failed run notice and its place under the top bar.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{ClipboardItem, Context, Div, FocusHandle, div};

use crate::control_look::{control_focus_handle, window_focus_origin};
use crate::main_window::MainWindow;
use crate::notice_copy::{SelectableNoticeTextActions, write_clipboard_verified};
use crate::notice_copy_rule::{NOTICE_COPIED_DURATION, NoticeCopyFeedback, NoticeTextSelection};
use crate::run_failure_notice::{PresentedRunRef, RunFailureNotice, RunFailureNoticeModel};
use crate::run_failure_notice_view::{RunFailureNoticeProps, render_run_failure_notice};
use crate::run_failure_texts as texts;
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
    pub(crate) text_focus: FocusHandle,
    pub(crate) copy_feedback: NoticeCopyFeedback,
    pub(crate) text_selection: NoticeTextSelection,
}

impl RunFailureHost {
    pub fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            model: RunFailureNoticeModel::new(),
            notice: None,
            column: TopNoticeHeight::default(),
            close_focus: control_focus_handle(cx),
            copy_focus: control_focus_handle(cx),
            // Plain focus handle so selectable text does not add a Tab stop.
            text_focus: cx.focus_handle(),
            copy_feedback: NoticeCopyFeedback::new(),
            text_selection: NoticeTextSelection::new(),
        }
    }
}

fn run_failure_feedback_id(notice: &RunFailureNotice) -> String {
    format!("{}:{}", notice.thread_id, notice.run_id)
}

impl MainWindow {
    pub fn run_failure_notice(&self) -> Option<&RunFailureNotice> {
        self.run_failure.notice.as_ref()
    }

    pub(crate) fn reset_run_failure_for_environment_change(&mut self, cx: &mut Context<Self>) {
        self.run_failure.model = RunFailureNoticeModel::new();
        self.run_failure.notice = None;
        self.run_failure.column.forget_thread();
        self.run_failure.copy_feedback.clear();
        self.run_failure.text_selection.clear();
        cx.notify();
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
            self.run_failure.text_selection.clear();
            let same_key = match (self.run_failure.notice.as_ref(), next.as_ref()) {
                (Some(prev), Some(curr)) => {
                    run_failure_feedback_id(prev) == run_failure_feedback_id(curr)
                }
                _ => false,
            };
            if !same_key {
                self.run_failure.copy_feedback.clear();
            }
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
        let Some(notice) = self.run_failure.notice.as_ref() else {
            return;
        };
        let Some(reason) = notice.reason.clone() else {
            return;
        };
        let feedback_id = run_failure_feedback_id(notice);
        if !write_clipboard_verified(reason, cx) {
            return;
        }
        let generation = self.run_failure.copy_feedback.mark_copied(&feedback_id);
        self.schedule_run_failure_copy_expiry(generation, cx);
        cx.notify();
    }

    fn schedule_run_failure_copy_expiry(&self, generation: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE_COPIED_DURATION).await;
            let updated = this.update(cx, |view, cx| {
                if view.run_failure.copy_feedback.expire_generation(generation) {
                    cx.notify();
                }
            });
            if updated.is_err() {
                // The window is gone, so the timer stops.
            }
        })
        .detach();
    }

    /// The column under the top bar. It is in the tree without a notice too, so
    /// that each change of its height is measured.
    pub(crate) fn render_top_notices(
        &mut self,
        theme: &Theme,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut queue_edit = self.queue_edit_notice_element(theme, window, cx);
        let mut agent = self.agent_notice_element(theme, window, cx);
        let slots = top_notice_slots_with_queue(
            self.thread_ready(),
            queue_edit.is_some(),
            self.run_failure.notice.is_some(),
            agent.is_some(),
        );
        let mut column = div().flex().flex_col().flex_none().w_full();
        for slot in slots {
            column = match slot {
                TopNoticeSlot::QueueEdit => column.children(queue_edit.take()),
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

    fn run_failure_text_actions(
        &self,
        display: String,
        cx: &Context<Self>,
    ) -> SelectableNoticeTextActions {
        let (wb, bt) = (cx.weak_entity(), display.clone());
        let (we, et) = (cx.weak_entity(), display.clone());
        let (wf, wc) = (cx.weak_entity(), cx.weak_entity());
        SelectableNoticeTextActions {
            on_begin: Rc::new(move |offset, _window, cx| {
                let _ = wb.update(cx, |this, cx| {
                    this.run_failure
                        .text_selection
                        .begin(texts::TEXT_ID, offset, &bt);
                    cx.notify();
                });
            }),
            on_extend: Rc::new(move |offset, _window, cx| {
                let _ = we.update(cx, |this, cx| {
                    let sel = &mut this.run_failure.text_selection;
                    if sel.extend(texts::TEXT_ID, offset, &et) {
                        cx.notify();
                    }
                });
            }),
            on_finish: Rc::new(move |_window, cx| {
                let _ = wf.update(cx, |this, _cx| this.run_failure.text_selection.finish());
            }),
            on_copy: Rc::new(move |_window, cx| {
                let _ = wc.update(cx, |this, cx| {
                    let sel = &this.run_failure.text_selection;
                    if let Some(selected) = sel.selected_text(texts::TEXT_ID, &display) {
                        cx.write_to_clipboard(ClipboardItem::new_string(selected.to_string()));
                        cx.stop_propagation();
                    }
                });
            }),
        }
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
        let feedback_id = run_failure_feedback_id(notice);
        let props = RunFailureNoticeProps {
            theme,
            notice,
            close_focus: &self.run_failure.close_focus,
            copy_focus: &self.run_failure.copy_focus,
            text_focus: &self.run_failure.text_focus,
            origin: window_focus_origin(window, cx),
            copied: self.run_failure.copy_feedback.is_copied(&feedback_id),
            selection: self
                .run_failure
                .text_selection
                .selected_range(texts::TEXT_ID, &notice.display),
        };
        let actions = self.run_failure_text_actions(notice.display.clone(), cx);
        Some(render_run_failure_notice(props, actions, close, copy))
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
