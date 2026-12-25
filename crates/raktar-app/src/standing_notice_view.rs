//! Standing banner notice view with selectable text and optional reason copy control.
//! Spec 08 B49 and B72.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, ClickEvent, ClipboardItem, Context, Div, FocusHandle, Role, SharedString, Stateful,
    Window, div, px, rgb,
};

use crate::control_look::{ControlLook, apply_control_look, window_focus_origin};
use crate::control_look_rule::FocusOrigin;
use crate::notice_copy::{
    NOTICE_TEXT_MIN_WIDTH, NoticeCopyControlProps, SelectableNoticeTextActions,
    SelectableNoticeTextProps, render_notice_copy_control, render_selectable_notice_text,
    write_clipboard_verified,
};
use crate::notice_copy_rule::{
    COPY_REASON_ARIA_LABEL, NOTICE_COPIED_DURATION, NoticeCopyFeedback, NoticeTextSelection,
};
use crate::notices::NoticeKind;
use crate::theme::{self, Palette};

type NoticeAction = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub const STANDING_TEXT_ID: &str = "standing-notice-text";
pub const STANDING_COPY_ID: &str = "standing-notice-copy";

pub struct StandingNoticeView {
    kind: NoticeKind,
    text: String,
    reason: Option<String>,
    retry: Option<StandingNoticeRetry>,
    copy_focus: Option<FocusHandle>,
    text_focus: Option<FocusHandle>,
    copy_feedback: NoticeCopyFeedback,
    selection: NoticeTextSelection,
}

struct StandingNoticeRetry {
    focus: FocusHandle,
    label: SharedString,
    aria_label: SharedString,
    on_click: NoticeAction,
}

impl StandingNoticeView {
    pub fn new(kind: NoticeKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
            reason: None,
            retry: None,
            copy_focus: None,
            text_focus: None,
            copy_feedback: NoticeCopyFeedback::new(),
            selection: NoticeTextSelection::new(),
        }
    }

    pub fn with_retry(
        mut self,
        focus: FocusHandle,
        label: impl Into<SharedString>,
        aria_label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.retry = Some(StandingNoticeRetry {
            focus,
            label: label.into(),
            aria_label: aria_label.into(),
            on_click: Rc::new(on_click),
        });
        self
    }

    pub fn with_reason(mut self, reason: impl Into<String>, focus: FocusHandle) -> Self {
        let value = reason.into();
        if self.kind == NoticeKind::Error && !value.trim().is_empty() {
            self.reason = Some(value);
            self.copy_focus = Some(focus);
        }
        self
    }

    pub fn has_text_focus(&self, window: &Window) -> bool {
        self.text_focus
            .as_ref()
            .is_some_and(|handle| handle.is_focused(window))
    }

    fn copy_reason(&mut self, cx: &mut Context<Self>) {
        let Some(reason) = self.reason.clone() else {
            return;
        };
        if !write_clipboard_verified(reason, cx) {
            return;
        }
        let generation = self.copy_feedback.mark_copied(STANDING_COPY_ID);
        self.schedule_copy_timer(generation, cx);
        cx.notify();
    }

    fn schedule_copy_timer(&self, generation: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE_COPIED_DURATION).await;
            let updated = this.update(cx, |this, cx| {
                if this.copy_feedback.expire_generation(generation) {
                    cx.notify();
                }
            });
            if updated.is_err() {
                // The view is gone, so the timer stops.
            }
        })
        .detach();
    }

    fn text_actions(&self, cx: &Context<Self>) -> SelectableNoticeTextActions {
        let (wb, bt) = (cx.weak_entity(), self.text.clone());
        let (we, et) = (cx.weak_entity(), self.text.clone());
        let (wf, wc) = (cx.weak_entity(), cx.weak_entity());
        let ct = self.text.clone();
        SelectableNoticeTextActions {
            on_begin: Rc::new(move |offset, _window, cx| {
                let _ = wb.update(cx, |this, cx| {
                    this.selection.begin(STANDING_TEXT_ID, offset, &bt);
                    cx.notify();
                });
            }),
            on_extend: Rc::new(move |offset, _window, cx| {
                let _ = we.update(cx, |this, cx| {
                    if this.selection.extend(STANDING_TEXT_ID, offset, &et) {
                        cx.notify();
                    }
                });
            }),
            on_finish: Rc::new(move |_window, cx| {
                let _ = wf.update(cx, |this, _cx| this.selection.finish());
            }),
            on_copy: Rc::new(move |_window, cx| {
                let _ = wc.update(cx, |this, cx| {
                    if let Some(selected) = this.selection.selected_text(STANDING_TEXT_ID, &ct) {
                        cx.write_to_clipboard(ClipboardItem::new_string(selected.to_string()));
                        cx.stop_propagation();
                    }
                });
            }),
        }
    }

    fn render_copy_button(
        &self,
        palette: Palette,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if self.kind != NoticeKind::Error || self.reason.is_none() {
            return None;
        }
        let focus = self.copy_focus.as_ref()?;
        let props = NoticeCopyControlProps {
            id: STANDING_COPY_ID.to_string(),
            debug_id: STANDING_COPY_ID.to_string(),
            aria_label: COPY_REASON_ARIA_LABEL,
            copied: self.copy_feedback.is_copied(STANDING_COPY_ID),
            focus,
            palette,
            origin,
            bordered: true,
        };
        Some(render_notice_copy_control(
            props,
            cx.listener(|this, _: &ClickEvent, _window, cx| this.copy_reason(cx)),
        ))
    }
    fn render_actions(
        &self,
        palette: Palette,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let copy = self.render_copy_button(palette, origin, cx);
        let retry = self
            .retry
            .as_ref()
            .map(|retry| render_standing_retry(retry, palette, origin));
        if copy.is_none() && retry.is_none() {
            return None;
        }
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .flex_none()
            .max_w_full()
            .gap(px(theme::CONTENT_GAP));
        if let Some(copy) = copy {
            actions = actions.child(copy);
        }
        if let Some(retry) = retry {
            actions = actions.child(retry);
        }
        Some(actions)
    }
}

impl Render for StandingNoticeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::palette_for(cx);
        let origin = window_focus_origin(window, cx);
        let text_focus = self
            .text_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let text_el = render_selectable_notice_text(
            SelectableNoticeTextProps {
                id: STANDING_TEXT_ID.to_string(),
                debug_id: STANDING_TEXT_ID.to_string(),
                text: self.text.clone(),
                selection: self.selection.selected_range(STANDING_TEXT_ID, &self.text),
                palette,
                focus: &text_focus,
                single_line: false,
            },
            self.text_actions(cx),
        )
        .min_w(px(NOTICE_TEXT_MIN_WIDTH));
        let mut row = div()
            .id("standing-notice")
            .role(notice_role(self.kind))
            .aria_label(self.text.clone())
            .debug_selector(|| "standing-notice".to_string())
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .w_full()
            .gap(px(theme::CONTENT_GAP))
            .px(px(theme::CONTROL_PADDING_X))
            .py(px(theme::CONTROL_PADDING_Y))
            .bg(rgb(palette.panel))
            .border_b_1()
            .border_color(rgb(palette.border))
            .text_color(rgb(palette.foreground))
            .child(text_el);
        if let Some(actions) = self.render_actions(palette, origin, cx) {
            row = row.child(actions);
        }
        row
    }
}

fn render_standing_retry(
    retry: &StandingNoticeRetry,
    palette: Palette,
    origin: FocusOrigin,
) -> Stateful<Div> {
    let action = Rc::clone(&retry.on_click);
    let button = div()
        .id("standing-notice-retry")
        .debug_selector(|| "standing-notice-retry".to_string())
        .role(Role::Button)
        .aria_label(retry.aria_label.clone())
        .flex()
        .flex_none()
        .whitespace_nowrap()
        .items_center()
        .justify_center()
        .px(px(theme::CONTROL_PADDING_X))
        .py(px(theme::CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(palette.border))
        .rounded_sm()
        .on_click(
            move |event: &ClickEvent, window: &mut Window, cx: &mut App| action(event, window, cx),
        )
        .child(retry.label.clone());
    apply_control_look(
        button,
        Some(&retry.focus),
        ControlLook::button(palette, origin, true),
    )
}

fn notice_role(kind: NoticeKind) -> Role {
    match kind {
        NoticeKind::Info | NoticeKind::Success => Role::Status,
        NoticeKind::Warning | NoticeKind::Error => Role::Alert,
    }
}
