use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use crate::control_look::{
    ControlLook, apply_control_look, control_focus_handle, cycle_focus_handles, is_plain_tab_key,
    record_keyboard_focus_step, restore_pending_focus_if_returned, sync_focus_origin,
    window_focus_origin,
};
use crate::control_look_rule::FocusOrigin;
use crate::focus_return::FocusReturn;
use crate::open_parts_state::{CloseHandler, OpenPartsState, handle_escape_key};
use crate::shared_texts::{DIALOG_BUSY_LABEL, DIALOG_CANCEL_LABEL, DISABLED_DESCRIPTION};
use crate::theme::{self, Palette};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, KeyDownEvent,
    MouseButton, MouseDownEvent, Role, Subscription, Window, canvas, div, px, rgb, rgba,
};

const REDACTED_DIALOG_TEXT: &str = "[redacted]";

#[derive(Clone, PartialEq, Eq)]
pub struct Dialog {
    pub title: String,
    pub text: String,
    pub confirm_label: String,
    pub busy_label: String,
    pub destructive: bool,
    pub busy: bool,
    confirmed: bool,
}

impl fmt::Debug for Dialog {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Dialog")
            .field("title", &REDACTED_DIALOG_TEXT)
            .field("text", &REDACTED_DIALOG_TEXT)
            .field("confirm_label", &self.confirm_label)
            .field("busy_label", &self.busy_label)
            .field("destructive", &self.destructive)
            .field("busy", &self.busy)
            .field("confirmed", &self.confirmed)
            .finish()
    }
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
    painted_since_open: Rc<Cell<bool>>,
    confirm_press_armed: bool,
    last_confirm_by_keyboard: bool,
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
            painted_since_open: Rc::new(Cell::new(false)),
            confirm_press_armed: false,
            last_confirm_by_keyboard: false,
            _release: release,
        }
    }

    pub(crate) fn last_confirm_by_keyboard(&self) -> bool {
        self.last_confirm_by_keyboard
    }

    pub fn open(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        self.open_internal(dialog, false, window, cx);
    }

    /// Open a confirmation dialog with initial focus on Cancel (spec 09 B25).
    pub fn open_focusing_cancel(
        &mut self,
        dialog: Dialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_internal(dialog, true, window, cx);
    }

    fn open_internal(
        &mut self,
        dialog: Dialog,
        focus_cancel: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dialog.is_none() {
            self.focus_return.remember(window, cx);
        }
        let busy = dialog.busy;
        self.painted_since_open.set(false);
        self.confirm_press_armed = false;
        self.last_confirm_by_keyboard = false;
        self.dialog = Some(dialog.reset_confirm());
        if focus_cancel && !busy {
            window.focus(&self.cancel_focus, cx);
        } else {
            window.focus(&self.focus_handle, cx);
        }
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
            let order = if dialog.destructive {
                [&self.cancel_focus, &self.confirm_focus]
            } else {
                [&self.confirm_focus, &self.cancel_focus]
            };
            for handle in order {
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
        self.painted_since_open.set(false);
        self.confirm_press_armed = false;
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
        if !event.keystroke.modifiers.modified()
            && matches!(key, "enter" | "space" | " ")
            && (event.is_held || !self.painted_since_open.get())
        {
            cx.stop_propagation();
            return;
        }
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

    fn on_confirm(&mut self, by_keyboard: bool, cx: &mut Context<Self>) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        let (next, emit) = dialog.confirm_once();
        self.dialog = Some(next);
        if emit {
            self.last_confirm_by_keyboard = by_keyboard;
            cx.emit(DialogEvent::Confirmed);
        }
    }

    fn arm_confirm_mouse_down(&mut self, event: &MouseDownEvent) {
        self.confirm_press_armed = self.painted_since_open.get() && event.click_count == 1;
    }

    fn handle_confirm_click(&mut self, event: &ClickEvent, cx: &mut Context<Self>) {
        let by_keyboard = event.is_keyboard();
        let armed = self.confirm_press_armed;
        self.confirm_press_armed = false;
        if !self.painted_since_open.get() {
            return;
        }
        if !by_keyboard && (!armed || event.click_count() != 1) {
            return;
        }
        self.on_confirm(by_keyboard, cx);
    }

    fn wire_button_handlers(
        &self,
        mut element: gpui::Stateful<gpui::Div>,
        confirm: bool,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        if busy {
            return element.aria_description(DISABLED_DESCRIPTION);
        }
        if confirm {
            element = element.on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _window, _cx| {
                    this.arm_confirm_mouse_down(event);
                }),
            );
        }
        element.on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            if confirm {
                this.handle_confirm_click(event, cx);
            } else {
                this.on_cancel(window, cx);
            }
        }))
    }

    fn button_descriptor<'a>(
        &'a self,
        dialog: &'a Dialog,
        confirm: bool,
        palette: Palette,
    ) -> (String, &'a FocusHandle, &'static str, u32) {
        if confirm {
            let color = if dialog.destructive {
                palette.danger
            } else {
                palette.foreground
            };
            (
                dialog.visible_confirm_label().to_string(),
                &self.confirm_focus,
                "dialog-confirm",
                color,
            )
        } else {
            (
                DIALOG_CANCEL_LABEL.to_string(),
                &self.cancel_focus,
                "dialog-cancel",
                palette.foreground,
            )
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
        let (label, focus, selector, color) = self.button_descriptor(dialog, confirm, palette);
        let element = div()
            .id(selector)
            .accessibility_id(selector)
            .role(Role::Button)
            .aria_label(label.clone())
            .debug_selector(move || selector.to_string())
            .px(px(theme::CONTROL_PADDING_X))
            .py(px(theme::CONTROL_PADDING_Y))
            .rounded_sm()
            .text_size(px(theme::TEXT_SIZE_BODY))
            .text_color(rgb(color))
            .child(label);
        let element = self.wire_button_handlers(element, confirm, dialog.busy, cx);
        let look = ControlLook::borderless_button(palette, origin, !dialog.busy);
        apply_control_look(element, Some(focus), look).into_any_element()
    }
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
        let title = dialog.title.clone();
        let text = dialog.text.clone();
        let cancel = self.render_button(false, palette, origin, cx);
        let confirm = self.render_button(true, palette, origin, cx);
        let card = self.render_dialog_card(title, text, cancel, confirm, palette, cx);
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
                    .bg(rgba(theme::OVERLAY_DIM_RGBA))
                    .occlude()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(card),
            )
            .into_any_element()
    }
}

impl DialogView {
    fn render_dialog_card(
        &self,
        title: String,
        text: String,
        cancel: AnyElement,
        confirm: AnyElement,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("shared-dialog")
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
            .gap(px(theme::CONTENT_GAP))
            .p(px(theme::ERROR_DIALOG_PADDING))
            .w(px(theme::DIALOG_WIDTH))
            .bg(rgb(palette.panel))
            .border_1()
            .border_color(rgb(palette.border))
            .rounded_sm()
            .text_color(rgb(palette.foreground))
            .child(dialog_paint_marker(Rc::clone(&self.painted_since_open)))
            .child(div().text_size(px(theme::TEXT_SIZE_HEADING)).child(title))
            .child(
                div()
                    .text_size(px(theme::TEXT_SIZE_BODY))
                    .text_color(rgb(palette.muted_foreground))
                    .child(text),
            )
            .child(dialog_card_actions(cancel, confirm))
            .into_any_element()
    }
}

fn dialog_paint_marker(painted_flag: Rc<Cell<bool>>) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |_, _, _, _| {
            painted_flag.set(true);
        },
    )
    .absolute()
    .size(px(0.0))
    .into_any_element()
}

fn dialog_card_actions(cancel: AnyElement, confirm: AnyElement) -> AnyElement {
    div()
        .flex()
        .justify_end()
        .gap(px(theme::CONTENT_GAP))
        .child(cancel)
        .child(confirm)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{
        AppContext, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent,
        MouseUpEvent, PlatformInput, TestAppContext, VisualTestContext,
    };

    use super::{Dialog, DialogEvent, DialogView, REDACTED_DIALOG_TEXT};
    use crate::open_parts_state::OpenPartsState;

    #[test]
    fn d10_dialog_debug_redacts_title_and_text() {
        let dialog = Dialog::new("Secret thread title", "Secret thread body", "Delete");
        let shown = format!("{dialog:?}");
        assert!(!shown.contains("Secret thread title"));
        assert!(!shown.contains("Secret thread body"));
        assert!(shown.contains(REDACTED_DIALOG_TEXT));
    }

    fn send_dialog_key(vis: &mut VisualTestContext, key: &'static str, is_held: bool) {
        let keystroke = Keystroke::parse(key).expect("keystroke");
        vis.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held,
            prefer_character_input: false,
        });
        vis.simulate_event(KeyUpEvent { keystroke });
        vis.run_until_parked();
    }

    fn dispatch_pre_paint_confirm_inputs(
        w: &mut gpui::Window,
        cx: &mut gpui::App,
        ok_pos: gpui::Point<gpui::Pixels>,
    ) {
        let enter = Keystroke::parse("enter").expect("keystroke");
        let _ = w.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke: enter.clone(),
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        );
        let _ = w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: enter }), cx);
        let modifiers = Modifiers::none();
        let _ = w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: ok_pos,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        let _ = w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: ok_pos,
                modifiers,
                click_count: 1,
            }),
            cx,
        );
    }

    fn destructive_dialog() -> Dialog {
        let mut dialog = Dialog::new("Delete thread", "Delete it?", "Delete");
        dialog.destructive = true;
        dialog
    }

    #[gpui::test]
    fn k6_dialog_alone_blocks_held_enter_and_pre_paint_confirm(cx: &mut TestAppContext) {
        let confirmed = Rc::new(Cell::new(0usize));
        let count_sub = Rc::clone(&confirmed);
        let (dialog, vis) = cx.add_window_view(|_w, cx| {
            let parts = cx.new(|_| OpenPartsState::new());
            DialogView::new(cx, parts)
        });
        vis.update(|w, cx| {
            w.activate_window();
            cx.subscribe(&dialog, move |_, event: &DialogEvent, _| {
                if *event == DialogEvent::Confirmed {
                    count_sub.set(count_sub.get() + 1);
                }
            })
            .detach();
            dialog.update(cx, |v, cx| {
                v.open_focusing_cancel(destructive_dialog(), w, cx);
            });
            w.draw(cx).clear(cx);
        });
        vis.run_until_parked();
        send_dialog_key(vis, "tab", false);
        send_dialog_key(vis, "enter", true);
        assert_eq!(confirmed.get(), 0);

        let ok_pos = vis.debug_bounds("dialog-confirm").expect("ok").center();
        vis.update(|w, cx| {
            dialog.update(cx, |v, cx| {
                v.open_focusing_cancel(destructive_dialog(), w, cx);
                w.focus(&v.confirm_focus, cx);
            });
            assert!(!dialog.read(cx).painted_since_open.get());
            dispatch_pre_paint_confirm_inputs(w, cx, ok_pos);
            assert!(!dialog.read(cx).painted_since_open.get());
            assert_eq!(confirmed.get(), 0);
        });
        vis.run_until_parked();
        assert_eq!(confirmed.get(), 0);

        vis.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
        vis.run_until_parked();
        assert!(vis.read(|cx| dialog.read(cx).painted_since_open.get()));
        send_dialog_key(vis, "enter", false);
        assert_eq!(confirmed.get(), 1);
    }
}
