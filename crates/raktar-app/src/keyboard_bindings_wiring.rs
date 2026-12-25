//! Main window wiring of the keyboard bindings page of spec 15 B31 to B38.

use std::sync::Arc;

use gpui::{
    AnyElement, App, Context, DispatchPhase, Entity, IntoElement, KeyDownEvent, MouseDownEvent,
    Styled, Window, canvas, px,
};
use raktar_client::{BindingReply, ClientError};

use crate::app_lifecycle::has_shell;
use crate::binding_shell_calls::{start_keyboard_binding_reset, start_keyboard_binding_save};
use crate::environment_bindings::KeyboardBindings;
use crate::environment_data::EnvironmentViewData;
use crate::keyboard_bindings_model::{
    KeyboardBindingsAction, KeyboardBindingsEvent, ResetBindingRequest, SaveBindingRequest,
};
use crate::keyboard_bindings_page::KeyboardBindingsPage;
use crate::main_window::MainWindow;

const SHELL_UNAVAILABLE_MESSAGE: &str = "the shell worker is not running";

/// Test-injectable transport for keyboard binding save and reset calls.
pub trait BindingCall: Send + Sync + 'static {
    fn start_save(&self, request: SaveBindingRequest);
    fn start_reset(&self, request: ResetBindingRequest);
}

impl MainWindow {
    /// Install a test transport for keyboard binding save and reset calls.
    pub fn set_binding_call(&mut self, call: Arc<dyn BindingCall>) {
        self.binding_call = Some(call);
    }

    pub(crate) fn install_keyboard_bindings_events(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = self.bindings_page(cx);
        let subscription = cx.subscribe_in(
            &page,
            window,
            |this, _page, event: &KeyboardBindingsAction, _window, cx| {
                this.on_keyboard_bindings_action(event.clone(), cx);
            },
        );
        self._subscriptions.push(subscription);
    }

    pub(crate) fn sync_keyboard_bindings_page(&mut self, cx: &mut Context<Self>) {
        let page = self.bindings_page(cx);
        let environment = self.environment.clone();
        let connection = self.state.connection.state;
        page.update(cx, |page, cx| {
            page.sync_from_main(&environment, connection, cx);
        });
    }

    pub(crate) fn apply_keyboard_bindings_event(
        &mut self,
        event: KeyboardBindingsEvent,
        cx: &mut Context<Self>,
    ) {
        let page = self.bindings_page(cx);
        page.update(cx, |page, cx| page.apply_from_main(event, cx));
    }

    pub(crate) fn on_keyboard_binding_save_reply(
        &mut self,
        command_id: String,
        result: Result<BindingReply, ClientError>,
        cx: &mut Context<Self>,
    ) {
        self.apply_keyboard_bindings_event(
            KeyboardBindingsEvent::SaveReply { command_id, result },
            cx,
        );
    }

    pub(crate) fn on_keyboard_binding_reset_reply(
        &mut self,
        command_id: String,
        result: Result<BindingReply, ClientError>,
        cx: &mut Context<Self>,
    ) {
        self.apply_keyboard_bindings_event(
            KeyboardBindingsEvent::ResetReply { command_id, result },
            cx,
        );
    }

    pub(crate) fn is_keyboard_bindings_recording(&self, cx: &App) -> bool {
        self.settings_ui.screen.read(cx).is_open() && self.bindings_page(cx).read(cx).is_recording()
    }

    pub(crate) fn cancel_keyboard_bindings_recording(&mut self, cx: &mut Context<Self>) {
        let page = self.bindings_page(cx);
        page.update(cx, |page, cx| page.cancel_recording(cx));
    }

    pub(crate) fn recording_mouse_watcher(&self, cx: &Context<Self>) -> AnyElement {
        let page = self.bindings_page(cx);
        canvas(
            |_, _, _| {},
            move |_, _, window, _cx| {
                let page = page.clone();
                window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && page.read(cx).is_recording() {
                        page.update(cx, |page, cx| page.cancel_recording(cx));
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size(px(0.0))
        .into_any_element()
    }

    pub(crate) fn handle_keyboard_bindings_recording_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.settings_ui.screen.read(cx).is_open() {
            return false;
        }
        let page = self.bindings_page(cx);
        page.update(cx, |page, cx| page.handle_record_key(event, window, cx))
    }

    fn bindings_page(&self, cx: &App) -> Entity<KeyboardBindingsPage> {
        self.settings_ui
            .screen
            .read(cx)
            .keyboard_bindings_page()
            .clone()
    }

    fn on_keyboard_bindings_action(
        &mut self,
        action: KeyboardBindingsAction,
        cx: &mut Context<Self>,
    ) {
        match action {
            KeyboardBindingsAction::Notice(notice) => self.push_notice(notice, cx),
            KeyboardBindingsAction::BindingsApplied(bindings) => {
                self.apply_local_keyboard_bindings(bindings, cx);
            }
            KeyboardBindingsAction::Save(request) => self.dispatch_save_binding(request, cx),
            KeyboardBindingsAction::Reset(request) => self.dispatch_reset_binding(request, cx),
        }
    }

    fn dispatch_save_binding(&mut self, request: SaveBindingRequest, cx: &mut Context<Self>) {
        let command_id = request.command_id.clone();
        let started = if has_shell(cx) {
            start_keyboard_binding_save(
                cx,
                request.command_id,
                request.binding,
                request.replaced_binding,
            )
        } else if let Some(call) = self.binding_call.clone() {
            call.start_save(request);
            true
        } else {
            false
        };
        if !started {
            self.apply_keyboard_bindings_event(
                KeyboardBindingsEvent::SaveReply {
                    command_id,
                    result: Err(ClientError::runtime(SHELL_UNAVAILABLE_MESSAGE)),
                },
                cx,
            );
        }
    }

    fn dispatch_reset_binding(&mut self, request: ResetBindingRequest, cx: &mut Context<Self>) {
        let command_id = request.command_id.clone();
        let started = if has_shell(cx) {
            start_keyboard_binding_reset(
                cx,
                request.command_id,
                request.default_binding,
                request.replaced_binding,
            )
        } else if let Some(call) = self.binding_call.clone() {
            call.start_reset(request);
            true
        } else {
            false
        };
        if !started {
            self.apply_keyboard_bindings_event(
                KeyboardBindingsEvent::ResetReply {
                    command_id,
                    result: Err(ClientError::runtime(SHELL_UNAVAILABLE_MESSAGE)),
                },
                cx,
            );
        }
    }

    fn apply_local_keyboard_bindings(
        &mut self,
        bindings: KeyboardBindings,
        cx: &mut Context<Self>,
    ) {
        let (is_live, parts) = match &self.environment {
            EnvironmentViewData::Live(parts) => (true, parts),
            EnvironmentViewData::NotLive(parts) => (false, parts),
            EnvironmentViewData::NotReadYet => return,
        };
        let mut updated = (**parts).clone();
        updated.keyboard_bindings = Arc::new(bindings);
        let next = if is_live {
            EnvironmentViewData::Live(Arc::new(updated))
        } else {
            EnvironmentViewData::NotLive(Arc::new(updated))
        };
        self.apply_environment_data(next, cx);
    }
}
