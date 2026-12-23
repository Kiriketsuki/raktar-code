use crate::shared_texts::{DIALOG_BUSY_LABEL, DIALOG_CANCEL_LABEL, DISABLED_DESCRIPTION};
use crate::theme::{self, Palette};
use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, EventEmitter, FocusHandle, KeyDownEvent, Role, Window, div,
    px, rgb,
};
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dialog {
    pub title: String,
    pub text: String,
    pub confirm_label: String,
    pub busy_label: String,
    pub destructive: bool,
    pub busy: bool,
}
impl Dialog {
    pub fn new(
        title: impl Into<String>,
        text: impl Into<String>,
        confirm_label: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            text: text.into(),
            confirm_label: confirm_label.into(),
            busy_label: DIALOG_BUSY_LABEL.to_string(),
            destructive: false,
            busy: false,
        }
    }
    pub fn with_busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }
    pub fn visible_confirm_label(&self) -> &str {
        if self.busy {
            &self.busy_label
        } else {
            &self.confirm_label
        }
    }
    pub const fn escape_closes(&self) -> bool {
        !self.busy
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogEvent {
    Confirmed,
    Cancelled,
}
pub struct DialogView {
    dialog: Option<Dialog>,
    focus_handle: FocusHandle,
    cancel_focus: FocusHandle,
    confirm_focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
}
impl EventEmitter<DialogEvent> for DialogView {}
impl DialogView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            dialog: None,
            focus_handle: cx.focus_handle().tab_stop(true),
            cancel_focus: cx.focus_handle().tab_stop(true),
            confirm_focus: cx.focus_handle().tab_stop(true),
            previous_focus: None,
        }
    }
    pub fn open(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        self.previous_focus = window.focused(cx);
        self.dialog = Some(dialog);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }
    pub fn is_open(&self) -> bool {
        self.dialog.is_some()
    }
    pub fn set_busy(&mut self, busy: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        self.dialog = Some(dialog.with_busy(busy));
        if busy {
            window.focus(&self.focus_handle, cx);
        }
        cx.notify();
    }
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.take().is_none() {
            return;
        }
        if let Some(previous) = self.previous_focus.take()
            && previous.is_rendered(window)
        {
            window.focus(&previous, cx);
        }
        cx.notify();
    }
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.is_none() {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                if self.dialog.as_ref().is_some_and(Dialog::escape_closes) {
                    self.on_cancel(window, cx);
                }
            }
            "tab" => {
                cx.stop_propagation();
                self.cycle_focus(window, cx, event.keystroke.modifiers.shift);
            }
            _ => {}
        }
    }
    fn cycle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>, backwards: bool) {
        let Some(busy) = self.dialog.as_ref().map(|dialog| dialog.busy) else {
            return;
        };
        if busy {
            window.focus(&self.focus_handle, cx);
            return;
        }
        let order = [&self.focus_handle, &self.cancel_focus, &self.confirm_focus];
        let current = order.iter().position(|handle| handle.is_focused(window));
        let next = match current {
            Some(index) if backwards => (index + order.len() - 1) % order.len(),
            Some(index) => (index + 1) % order.len(),
            None => 0,
        };
        if let Some(handle) = order.get(next) {
            window.focus(*handle, cx);
        }
    }
    fn on_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.as_ref().is_some_and(|dialog| !dialog.busy) {
            cx.emit(DialogEvent::Cancelled);
            self.close(window, cx);
        }
    }
    fn on_confirm(&mut self, cx: &mut Context<Self>) {
        if self.dialog.as_ref().is_some_and(|dialog| !dialog.busy) {
            cx.emit(DialogEvent::Confirmed);
        }
    }
    fn render_button(&self, confirm: bool, palette: Palette, cx: &mut Context<Self>) -> AnyElement {
        let Some(dialog) = self.dialog.as_ref() else {
            return div().into_any_element();
        };
        let label = if confirm {
            dialog.visible_confirm_label()
        } else {
            DIALOG_CANCEL_LABEL
        };
        let label = label.to_string();
        let focus = if confirm {
            &self.confirm_focus
        } else {
            &self.cancel_focus
        };
        let selector = if confirm {
            "dialog-confirm"
        } else {
            "dialog-cancel"
        };
        let color = if confirm && dialog.destructive {
            rgb(palette.danger)
        } else {
            rgb(palette.foreground)
        };
        let mut element = div()
            .id(selector)
            .role(Role::Button)
            .aria_label(label.clone())
            .debug_selector(move || selector.to_string())
            .text_color(color)
            .child(label);
        if !dialog.busy {
            element = element.track_focus(focus).on_click(cx.listener(
                move |this, _: &ClickEvent, window, cx| {
                    if confirm {
                        this.on_confirm(cx);
                    } else {
                        this.on_cancel(window, cx);
                    }
                },
            ));
        } else {
            element = element.aria_description(DISABLED_DESCRIPTION);
        }
        element.into_any_element()
    }
}
impl Render for DialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::palette_for(cx);
        let Some(dialog) = self.dialog.as_ref() else {
            return div().into_any_element();
        };
        let title = dialog.title.clone();
        let text = dialog.text.clone();
        let cancel = self.render_button(false, palette, cx);
        let confirm = self.render_button(true, palette, cx);
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("shared-dialog-backdrop")
                    .absolute()
                    .top(px(0.0))
                    .left(px(0.0))
                    .size_full()
                    .occlude()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .id("shared-dialog")
                            .role(Role::Dialog)
                            .aria_label(title.clone())
                            .aria_description(text.clone())
                            .track_focus(&self.focus_handle)
                            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                                this.on_key(event, window, cx)
                            }))
                            .flex()
                            .flex_col()
                            .w(px(theme::DIALOG_WIDTH))
                            .bg(rgb(palette.panel))
                            .child(title)
                            .child(text)
                            .child(div().flex().child(cancel).child(confirm)),
                    ),
            )
            .into_any_element()
    }
}
