//! Copy control and text selection state for the standing queue edit notice. Spec 13 E19 and 08 B72.

use std::ops::Range;
use std::rc::Rc;

use gpui::{ClickEvent, ClipboardItem, Context, Div, FocusHandle, Window};

use crate::control_look::{control_focus_handle, window_focus_origin};
use crate::main_window::MainWindow;
use crate::notice_copy::{SelectableNoticeTextActions, write_clipboard_verified};
use crate::notice_copy_rule::{NOTICE_COPIED_DURATION, NoticeCopyFeedback, NoticeTextSelection};
use crate::notices::{Notice, NoticeKind};
use crate::queue_edit_model::QueueEditNotice;
use crate::queue_texts;
use crate::queue_view::{QueueEditNoticeProps, render_queue_edit_notice};
use crate::theme::Theme;

type QueueNoticeKey = (String, String, String);

pub(crate) struct QueueNoticeHostState {
    pub(crate) close_focus: FocusHandle,
    pub(crate) copy_focus: FocusHandle,
    pub(crate) text_focus: FocusHandle,
    copy_feedback: NoticeCopyFeedback,
    text_selection: NoticeTextSelection,
    last_key: Option<QueueNoticeKey>,
}

impl QueueNoticeHostState {
    pub(crate) fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            close_focus: control_focus_handle(cx),
            copy_focus: control_focus_handle(cx),
            // Plain focus handle so selectable text does not add a Tab stop.
            text_focus: cx.focus_handle(),
            copy_feedback: NoticeCopyFeedback::new(),
            text_selection: NoticeTextSelection::new(),
            last_key: None,
        }
    }

    pub(crate) fn sync_notice(&mut self, notice: Option<&QueueEditNotice>) {
        let next = notice.map(queue_notice_key);
        if self.last_key != next {
            self.last_key = next;
            self.copy_feedback.clear();
            self.text_selection.clear();
        }
    }

    pub(crate) fn clear(&mut self) {
        self.last_key = None;
        self.copy_feedback.clear();
        self.text_selection.clear();
    }

    pub(crate) fn has_text_focus(&self, window: &Window) -> bool {
        self.text_focus.is_focused(window)
    }

    fn is_copied(&self, notice: &QueueEditNotice) -> bool {
        self.copy_feedback
            .is_copied(&queue_notice_feedback_id(notice))
    }

    fn selected_range(&self, display: &str) -> Option<Range<usize>> {
        self.text_selection
            .selected_range(queue_texts::EDIT_NOTICE_TEXT_ID, display)
    }
}

pub(crate) fn queue_timed_notice(
    id: String,
    kind: NoticeKind,
    text: String,
    reason: Option<String>,
) -> Notice {
    let notice = Notice::timed(id, kind, text);
    match reason {
        Some(reason) => notice.with_reason(reason),
        None => notice,
    }
}

fn queue_notice_key(notice: &QueueEditNotice) -> QueueNoticeKey {
    (
        notice.thread_id.clone(),
        notice.run_id.clone(),
        notice.text.clone(),
    )
}

fn queue_notice_feedback_id(notice: &QueueEditNotice) -> String {
    format!("{}:{}", notice.thread_id, notice.run_id)
}

impl MainWindow {
    pub(crate) fn queue_edit_notice_element(
        &mut self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let notice = self
            .thread_ready()
            .then(|| self.queue_edit_notice().cloned())
            .flatten();
        self.queue.notice.sync_notice(notice.as_ref());
        let notice = notice?;
        let close = cx.listener(|this: &mut MainWindow, _: &ClickEvent, _window, cx| {
            this.close_queue_edit_notice(cx);
        });
        let copy = cx.listener(|this: &mut MainWindow, _: &ClickEvent, _window, cx| {
            this.copy_queue_edit_notice(cx);
        });
        let actions = self.queue_edit_notice_text_actions(notice.display.clone(), cx);
        let props = QueueEditNoticeProps {
            theme,
            notice: &notice,
            close_focus: &self.queue.notice.close_focus,
            copy_focus: &self.queue.notice.copy_focus,
            text_focus: &self.queue.notice.text_focus,
            origin: window_focus_origin(window, cx),
            copied: self.queue.notice.is_copied(&notice),
            selection: self.queue.notice.selected_range(&notice.display),
        };
        Some(render_queue_edit_notice(props, actions, close, copy))
    }

    pub fn close_queue_edit_notice(&mut self, cx: &mut Context<Self>) {
        self.queue.model.close_standing_notice();
        self.queue.notice.clear();
        cx.notify();
    }

    pub(crate) fn copy_queue_edit_notice(&mut self, cx: &mut Context<Self>) {
        let Some(notice) = self.queue_edit_notice() else {
            return;
        };
        let Some(reason) = notice.reason.clone() else {
            return;
        };
        let feedback_id = queue_notice_feedback_id(notice);
        if !write_clipboard_verified(reason, cx) {
            return;
        }
        let generation = self.queue.notice.copy_feedback.mark_copied(&feedback_id);
        self.schedule_queue_notice_copy_expiry(generation, cx);
        cx.notify();
    }

    fn schedule_queue_notice_copy_expiry(&self, generation: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE_COPIED_DURATION).await;
            let updated = this.update(cx, |view, cx| {
                if view
                    .queue
                    .notice
                    .copy_feedback
                    .expire_generation(generation)
                {
                    cx.notify();
                }
            });
            if updated.is_err() {
                // The window is gone, so the timer stops.
            }
        })
        .detach();
    }

    fn queue_edit_notice_text_actions(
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
                    this.queue.notice.text_selection.begin(
                        queue_texts::EDIT_NOTICE_TEXT_ID,
                        offset,
                        &bt,
                    );
                    cx.notify();
                });
            }),
            on_extend: Rc::new(move |offset, _window, cx| {
                let _ = we.update(cx, |this, cx| {
                    let sel = &mut this.queue.notice.text_selection;
                    if sel.extend(queue_texts::EDIT_NOTICE_TEXT_ID, offset, &et) {
                        cx.notify();
                    }
                });
            }),
            on_finish: Rc::new(move |_window, cx| {
                let _ = wf.update(cx, |this, _cx| {
                    this.queue.notice.text_selection.finish();
                });
            }),
            on_copy: Rc::new(move |_window, cx| {
                let _ = wc.update(cx, |this, cx| {
                    let sel = &this.queue.notice.text_selection;
                    if let Some(selected) =
                        sel.selected_text(queue_texts::EDIT_NOTICE_TEXT_ID, &display)
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(selected.to_string()));
                        cx.stop_propagation();
                    }
                });
            }),
        }
    }
}
