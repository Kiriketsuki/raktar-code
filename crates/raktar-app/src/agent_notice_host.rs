//! Copy control and text selection state for the agent notice. Spec 10 B81 and 08 B72.

use std::rc::Rc;

use gpui::{ClickEvent, ClipboardItem, Context, Div, FocusHandle, Stateful, Window};

use crate::agent_notice::{AgentNoticeKey, AgentNoticeView};
use crate::agent_notice_view::{AgentNoticeActions, render_agent_notice};
use crate::chooser_texts;
use crate::control_look::{control_focus_handle, window_focus_origin};
use crate::home_view::ClickAction;
use crate::main_window::MainWindow;
use crate::notice_copy::{SelectableNoticeTextActions, write_clipboard_verified};
use crate::notice_copy_rule::{NOTICE_COPIED_DURATION, NoticeCopyFeedback, NoticeTextSelection};
use crate::theme::Theme;

pub(crate) struct AgentNoticeHostState {
    pub copy_focus: FocusHandle,
    pub text_focus: FocusHandle,
    copy_feedback: NoticeCopyFeedback,
    text_selection: NoticeTextSelection,
    last_key: Option<AgentNoticeKey>,
}

impl AgentNoticeHostState {
    pub fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            copy_focus: control_focus_handle(cx),
            // Plain focus handle so selectable text does not add a Tab stop.
            text_focus: cx.focus_handle(),
            copy_feedback: NoticeCopyFeedback::new(),
            text_selection: NoticeTextSelection::new(),
            last_key: None,
        }
    }

    pub fn sync_key(&mut self, key: Option<&AgentNoticeKey>) {
        if self.last_key.as_ref() != key {
            self.last_key = key.cloned();
            self.copy_feedback.clear();
            self.text_selection.clear();
        }
    }

    pub fn is_copied(&self, key: &AgentNoticeKey) -> bool {
        self.copy_feedback.is_copied(&key.provider_id)
    }

    pub fn selected_range(&self, text: &str) -> Option<std::ops::Range<usize>> {
        self.text_selection
            .selected_range(chooser_texts::AGENT_NOTICE_MESSAGE_ID, text)
    }

    pub fn has_text_focus(&self, window: &Window) -> bool {
        self.text_focus.is_focused(window)
    }
}

impl MainWindow {
    fn agent_notice_copy_click(
        &self,
        view: &AgentNoticeView,
        cx: &Context<Self>,
    ) -> Option<ClickAction> {
        let provider_id = view.key.provider_id.clone();
        view.copy_reason.clone().map(|reason| {
            Box::new(
                cx.listener(move |this: &mut MainWindow, _: &ClickEvent, _window, cx| {
                    this.copy_agent_notice_reason(provider_id.clone(), reason.clone(), cx);
                }),
            ) as ClickAction
        })
    }

    pub(crate) fn agent_notice_element(
        &mut self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let view = self.agent_notice_view(cx);
        self.composer
            .agent_notice
            .sync_key(view.as_ref().map(|v| &v.key));
        let view = view?;
        let provider_id = view.key.provider_id.clone();
        let key = view.key.clone();
        let copy_click = self.agent_notice_copy_click(&view, cx);
        let text_actions = self.agent_notice_text_actions(&view, cx);
        let actions = AgentNoticeActions {
            copy_click,
            check_click: Box::new(cx.listener(
                move |this: &mut MainWindow, _: &ClickEvent, window, cx| {
                    this.check_agent_notice(provider_id.clone(), window, cx);
                },
            )),
            settings_click: Box::new(cx.listener(
                |this: &mut MainWindow, _: &ClickEvent, window, cx| {
                    this.open_provider_settings(window, cx);
                },
            )),
            close_click: Box::new(cx.listener(
                move |this: &mut MainWindow, _: &ClickEvent, _window, cx| {
                    this.dismiss_agent_notice(key.clone(), cx);
                },
            )),
            copy_focus: &self.composer.agent_notice.copy_focus,
            text_focus: &self.composer.agent_notice.text_focus,
            check_focus: &self.composer.notice_check_focus,
            settings_focus: &self.composer.notice_settings_focus,
            close_focus: &self.composer.notice_close_focus,
            focus_origin: window_focus_origin(window, cx),
            copied: self.composer.agent_notice.is_copied(&view.key),
            selection: self.composer.agent_notice.selected_range(&view.message),
            text_actions,
        };
        Some(render_agent_notice(theme, &view, actions))
    }

    pub(crate) fn copy_agent_notice_reason(
        &mut self,
        provider_id: String,
        reason: String,
        cx: &mut Context<Self>,
    ) {
        if !write_clipboard_verified(reason, cx) {
            return;
        }
        let generation = self
            .composer
            .agent_notice
            .copy_feedback
            .mark_copied(&provider_id);
        self.schedule_agent_notice_copy_expiry(generation, cx);
        cx.notify();
    }

    fn schedule_agent_notice_copy_expiry(&self, generation: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE_COPIED_DURATION).await;
            let updated = this.update(cx, |view, cx| {
                if view
                    .composer
                    .agent_notice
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

    pub(crate) fn agent_notice_text_actions(
        &self,
        view: &AgentNoticeView,
        cx: &Context<Self>,
    ) -> SelectableNoticeTextActions {
        let message = view.message.clone();
        let (wb, bt) = (cx.weak_entity(), message.clone());
        let (we, et) = (cx.weak_entity(), message.clone());
        let (wf, wc) = (cx.weak_entity(), cx.weak_entity());
        SelectableNoticeTextActions {
            on_begin: Rc::new(move |offset, _window, cx| {
                let _ = wb.update(cx, |this, cx| {
                    this.composer.agent_notice.text_selection.begin(
                        chooser_texts::AGENT_NOTICE_MESSAGE_ID,
                        offset,
                        &bt,
                    );
                    cx.notify();
                });
            }),
            on_extend: Rc::new(move |offset, _window, cx| {
                let _ = we.update(cx, |this, cx| {
                    let sel = &mut this.composer.agent_notice.text_selection;
                    if sel.extend(chooser_texts::AGENT_NOTICE_MESSAGE_ID, offset, &et) {
                        cx.notify();
                    }
                });
            }),
            on_finish: Rc::new(move |_window, cx| {
                let _ = wf.update(cx, |this, _cx| {
                    this.composer.agent_notice.text_selection.finish();
                });
            }),
            on_copy: Rc::new(move |_window, cx| {
                let _ = wc.update(cx, |this, cx| {
                    let sel = &this.composer.agent_notice.text_selection;
                    if let Some(selected) =
                        sel.selected_text(chooser_texts::AGENT_NOTICE_MESSAGE_ID, &message)
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(selected.to_string()));
                        cx.stop_propagation();
                    }
                });
            }),
        }
    }
}
