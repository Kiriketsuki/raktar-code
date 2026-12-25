use crate::control_look::{
    ControlLook, apply_control_look, control_focus_handle, cycle_focus_handles, is_plain_tab_key,
    record_keyboard_focus_step, restore_pending_focus_if_returned, sync_focus_origin,
    window_focus_origin,
};
use crate::control_look_rule::FocusOrigin;
use crate::focus_return::FocusReturn;
use crate::open_parts_state::{CloseHandler, OpenPartsState, handle_escape_key};
use crate::settings_reset_model::dialog_box_bounds;
use crate::shared_texts::{DIALOG_BUSY_LABEL, DIALOG_CANCEL_LABEL, DISABLED_DESCRIPTION};
use crate::theme::{self, Palette};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle, KeyDownEvent,
    Role, Stateful, Subscription, Window, div, px, rgb, rgba,
};

const DIALOG_BODY_SHRINK: f32 = 1.0;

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

    pub fn with_busy_label(mut self, label: impl Into<String>) -> Self {
        self.busy_label = label.into();
        self
    }

    pub fn with_destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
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
            focus_handle: cx.focus_handle(),
            cancel_focus: control_focus_handle(cx),
            confirm_focus: control_focus_handle(cx),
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

    pub(crate) fn tab_stops(&self) -> Vec<FocusHandle> {
        let Some(dialog) = self.dialog.as_ref() else {
            return Vec::new();
        };
        if dialog.busy {
            Vec::new()
        } else {
            vec![self.cancel_focus.clone(), self.confirm_focus.clone()]
        }
    }

    pub(crate) fn container_focus(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub(crate) fn focus_fallback(&self, window: &mut Window, cx: &mut App) -> bool {
        let Some(dialog) = self.dialog.as_ref() else {
            return false;
        };
        if !dialog.busy {
            for handle in [&self.confirm_focus, &self.cancel_focus] {
                if handle.is_rendered(window) {
                    window.focus(handle, cx);
                    return true;
                }
            }
        }
        if self.focus_handle.is_rendered(window) {
            window.focus(&self.focus_handle, cx);
            return true;
        }
        false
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
        if is_plain_tab_key(event) {
            if crate::text_field::text_field_composition_open(window, cx) {
                return;
            }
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
            record_keyboard_focus_step(window, cx);
            return;
        }
        let handles = [self.cancel_focus.clone(), self.confirm_focus.clone()];
        let _ = cycle_focus_handles(&handles, backwards, window, cx);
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

    fn render_button(
        &self,
        confirm: bool,
        palette: Palette,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(dialog) = self.dialog.as_ref() else {
            return div().into_any_element();
        };
        let label = if confirm {
            dialog.visible_confirm_label()
        } else {
            DIALOG_CANCEL_LABEL
        };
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
        let mut element = dialog_button_base(selector, label.to_string(), color, palette);
        if !dialog.busy {
            element = element.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                if confirm {
                    this.on_confirm(cx);
                } else {
                    this.on_cancel(window, cx);
                }
            }));
        } else {
            element = element.aria_description(DISABLED_DESCRIPTION);
        }
        let look = ControlLook::button(palette, origin, !dialog.busy);
        apply_control_look(element, Some(focus), look).into_any_element()
    }
}

fn dialog_button_base(
    selector: &'static str,
    label: String,
    color: gpui::Rgba,
    palette: Palette,
) -> Stateful<Div> {
    div()
        .id(selector)
        .role(Role::Button)
        .aria_label(label.clone())
        .debug_selector(move || selector.to_string())
        .flex_none()
        .px(px(theme::CONTROL_PADDING_X))
        .py(px(theme::CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(palette.border))
        .rounded_sm()
        .text_size(px(theme::TEXT_SIZE_BODY))
        .text_color(color)
        .child(label)
}

impl DialogView {
    fn render_dialog_box(
        &self,
        title: String,
        text: String,
        palette: Palette,
        origin: FocusOrigin,
        bounds: (f32, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (width, max_height) = bounds;
        let buttons = self.render_dialog_buttons(palette, origin, cx);
        div()
            .id("shared-dialog")
            .debug_selector(|| "shared-dialog".to_string())
            .role(Role::Dialog)
            .aria_label(title.clone())
            .aria_description(text.clone())
            .track_focus(&self.focus_handle)
            .capture_key_down(
                cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    this.on_key(event, window, cx)
                }),
            )
            .flex()
            .flex_col()
            .w(px(width))
            .max_h(px(max_height))
            .p(px(theme::SETTINGS_CONTENT_PADDING))
            .gap(px(theme::CONTENT_GAP))
            .bg(rgb(palette.panel))
            .border_1()
            .border_color(rgb(palette.border))
            .rounded_sm()
            .child(dialog_title_element(title, palette))
            .child(dialog_body_element(text, palette))
            .child(buttons)
            .into_any_element()
    }

    fn render_dialog_buttons(
        &self,
        palette: Palette,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cancel = self.render_button(false, palette, origin, cx);
        let confirm = self.render_button(true, palette, origin, cx);
        div()
            .flex_none()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap(px(theme::CONTENT_GAP))
            .child(cancel)
            .child(confirm)
            .into_any_element()
    }
}

fn dialog_title_element(title: String, palette: Palette) -> Div {
    div()
        .flex_none()
        .text_size(px(theme::TEXT_SIZE_HEADING))
        .text_color(rgb(palette.foreground))
        .child(title)
}

fn dialog_body_element(text: String, palette: Palette) -> Stateful<Div> {
    div()
        .id("shared-dialog-body")
        .flex_shrink(DIALOG_BODY_SHRINK)
        .min_h(px(0.0))
        .overflow_y_scroll()
        .text_size(px(theme::TEXT_SIZE_BODY))
        .text_color(rgb(palette.foreground))
        .child(text)
}

impl Render for DialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        sync_focus_origin(window, cx);
        window.defer(cx, |window, cx| {
            restore_pending_focus_if_returned(window, cx);
        });
        let palette = theme::palette_for(cx);
        let origin = window_focus_origin(window, cx);
        let Some(dialog) = self.dialog.as_ref() else {
            return div().into_any_element();
        };
        let viewport = window.viewport_size();
        let bounds = dialog_box_bounds(
            viewport.width.as_f32(),
            viewport.height.as_f32(),
            theme::DIALOG_WIDTH,
            theme::CONTENT_GAP,
        );
        let box_view = self.render_dialog_box(
            dialog.title.clone(),
            dialog.text.clone(),
            palette,
            origin,
            bounds,
            cx,
        );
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
                    .bg(rgba(theme::OVERLAY_DIM_RGBA))
                    .p(px(theme::CONTENT_GAP))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(box_view),
            )
            .into_any_element()
    }
}
