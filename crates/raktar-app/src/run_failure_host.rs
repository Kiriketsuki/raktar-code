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
    pub(crate) notice_height: f32,
    pub(crate) open_thread: Option<String>,
    pub(crate) scroll_on_measure: bool,
    pub(crate) close_focus: FocusHandle,
    pub(crate) copy_focus: FocusHandle,
}

impl RunFailureHost {
    pub fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            model: RunFailureNoticeModel::new(),
            notice: None,
            notice_height: 0.0,
            open_thread: None,
            scroll_on_measure: false,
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
        let was_visible = self.run_failure.notice.is_some();
        let next_visible = next.is_some();
        let changed = self.run_failure.notice != next;
        let same_thread_open = thread_id.is_some() && self.run_failure.open_thread == thread_id;
        if self.run_failure.open_thread != thread_id {
            self.run_failure.scroll_on_measure = false;
        }
        let scroll_delta = if was_visible && !next_visible && same_thread_open {
            let height = self.run_failure.notice_height;
            self.run_failure.notice_height = 0.0;
            self.run_failure.scroll_on_measure = false;
            -height
        } else {
            if was_visible && !next_visible {
                self.run_failure.notice_height = 0.0;
            }
            0.0
        };
        if was_visible && !next_visible {
            self.run_failure.scroll_on_measure = false;
        } else if !was_visible && next_visible {
            self.run_failure.scroll_on_measure = same_thread_open;
        }
        self.run_failure.notice = next;
        if was_visible != next_visible {
            self.timeline.update(cx, |timeline, cx| {
                timeline.adjust_for_notice(scroll_delta, cx)
            });
        }
        self.run_failure.open_thread = thread_id;
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn observe_notice_height(&mut self, height: f32, cx: &mut Context<Self>) {
        if (height - self.run_failure.notice_height).abs() < 0.5 {
            return;
        }
        let delta = height - self.run_failure.notice_height;
        self.run_failure.notice_height = height;
        if self.run_failure.scroll_on_measure {
            self.run_failure.scroll_on_measure = false;
            self.timeline
                .update(cx, |timeline, cx| timeline.adjust_for_notice(delta, cx));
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

    pub(crate) fn render_top_notices(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let slots = top_notice_order(self.run_failure.notice.is_some(), false);
        if slots.is_empty() {
            return None;
        }
        let weak = cx.weak_entity();
        let mut column = div().flex().flex_col().flex_none().w_full();
        for slot in slots {
            if slot != TopNoticeSlot::RunFailure {
                continue;
            }
            let Some(notice) = self.run_failure.notice.as_ref() else {
                continue;
            };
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
        Some(column.on_children_prepainted(move |bounds, _window, cx| {
            let height = bounds
                .iter()
                .map(|bounds| bounds.size.height.as_f32())
                .sum();
            if height > 0.0 {
                let _ = weak.update(cx, |view, cx| view.observe_notice_height(height, cx));
            }
        }))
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
