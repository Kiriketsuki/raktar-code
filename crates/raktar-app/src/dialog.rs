use crate::focus_return::FocusReturn;
use crate::open_parts_state::{CloseHandler, OpenPartsState, handle_escape_key};
use crate::shared_texts::{DIALOG_BUSY_LABEL, DIALOG_CANCEL_LABEL, DISABLED_DESCRIPTION};
use crate::theme::{self, Palette};
use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, EventEmitter, FocusHandle, KeyDownEvent, Role,
    Subscription, Window, div, px, rgb,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dialog {
    pub title: String,
    pub text: String,
    pub confirm_label: String,
    pub busy_label: String,
    pub destructive: bool,
    pub busy: bool,
    confirmed: bool,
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
            confirmed: false,
        }
    }

    pub fn with_busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self.confirmed = false;
        self
    }

    pub fn reset_confirm(mut self) -> Self {
        self.confirmed = false;
        self
    }

    pub fn confirm_once(mut self) -> (Self, bool) {
        if self.busy || self.confirmed {
            return (self, false);
        }
        self.confirmed = true;
        (self, true)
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
    focus_return: FocusReturn,
    open_parts: Entity<OpenPartsState>,
    part_id: String,
    _release: Subscription,
}

impl EventEmitter<DialogEvent> for DialogView {}

impl DialogView {
    pub fn new(cx: &mut Context<Self>, open_parts: Entity<OpenPartsState>) -> Self {
        let part_id = format!("dialog-{}", cx.entity_id().as_u64());
        let release_parts = open_parts.clone();
        let release_id = part_id.clone();
        let release = cx.on_release(move |_view, cx| {
            release_parts.update(cx, |state, _| state.close(&release_id));
        });
        Self {
            dialog: None,
            focus_handle: cx.focus_handle().tab_stop(true),
            cancel_focus: cx.focus_handle().tab_stop(true),
            confirm_focus: cx.focus_handle().tab_stop(true),
            focus_return: FocusReturn::new(),
            open_parts,
            part_id,
            _release: release,
        }
    }

    pub fn open(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.is_none() {
            self.focus_return.remember(window, cx);
        }
        let busy = dialog.busy;
        self.dialog = Some(dialog.reset_confirm());
        window.focus(&self.focus_handle, cx);
        let weak = cx.entity().downgrade();
        let handler: CloseHandler = Box::new(move |window, cx| {
            let updated = weak.update(cx, |view, cx| view.close_from_state(window, cx));
            if updated.is_err() {
                // The view is gone, so no part is left to close.
            }
        });
        let part_id = self.part_id.clone();
        self.open_parts
            .update(cx, |state, _| state.open(part_id, handler));
        self.sync_busy(busy, cx);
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
        self.sync_busy(busy, cx);
        if busy {
            window.focus(&self.focus_handle, cx);
        }
        cx.notify();
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.is_none() {
            return;
        }
        let restore_focus = self.is_top(cx);
        self.remove_part(cx);
        self.finish_close(window, cx, restore_focus);
    }

    fn close_from_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .dialog
            .as_ref()
            .is_some_and(|dialog| dialog.escape_closes())
        {
            cx.emit(DialogEvent::Cancelled);
            self.finish_close(window, cx, true);
        }
    }

    fn is_top(&self, cx: &Context<Self>) -> bool {
        let part_id = self.part_id.clone();
        self.open_parts
            .read_with(cx, |state, _| state.top() == Some(part_id.as_str()))
    }

    fn sync_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        let part_id = self.part_id.clone();
        self.open_parts
            .update(cx, |state, _| state.set_busy(&part_id, busy));
    }

    fn remove_part(&mut self, cx: &mut Context<Self>) {
        let part_id = self.part_id.clone();
        self.open_parts.update(cx, |state, _| state.close(&part_id));
    }

    fn finish_close(&mut self, window: &mut Window, cx: &mut Context<Self>, restore_focus: bool) {
        self.dialog = None;
        if restore_focus {
            self.focus_return.restore(window, cx);
        }
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.is_none() {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            if handle_escape_key(&self.open_parts, event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if key == "tab" {
            cx.stop_propagation();
            self.cycle_focus(window, cx, event.keystroke.modifiers.shift);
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
            window.focus(handle, cx);
        }
    }

    fn on_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.as_ref().is_some_and(|dialog| !dialog.busy) {
            let restore_focus = self.is_top(cx);
            self.remove_part(cx);
            cx.emit(DialogEvent::Cancelled);
            self.finish_close(window, cx, restore_focus);
        }
    }

    fn on_confirm(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        let (next, emit) = dialog.confirm_once();
        self.dialog = Some(next);
        if emit {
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
