//! GPUI host for inline thread rename in both sidebar rows and the top bar.
//! Covers spec 09 B19 to B23, B49, E1 to E5, E14, E21 and spec 11 B1 to B6, E2 to E5.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, KeyDownEvent, MouseButton, Subscription, Window, div, px};
use raktar_client::{ClientError, ConnectionState, RenameThreadInput, RenameThreadReply};

use crate::app_lifecycle::{has_shell, start_rename_thread};
use crate::client_ids::{new_command_id, random_id_source};
use crate::control_look::last_pointer_press_was_button;
use crate::main_window::MainWindow;
use crate::notices::{Notice, NoticeKind};
use crate::row_menu_model::RowMenuAction;
use crate::sidebar_frame::SidebarMode;
use crate::text_field::{
    TextConfig, TextEvent, TextFieldProps, TextFieldView, TextKey, TextKeyEvent, TextModel,
};
use crate::theme::{SIDEBAR_ROW_HEIGHT, SIDEBAR_ROW_PADDING_X, SIDEBAR_WIDTH, TOP_BAR_HEIGHT};
use crate::thread_actions_texts::{RENAME_FIELD_ARIA_LABEL, thread_action_error_reason};
use crate::thread_data::ThreadData;
use crate::thread_list_view::thread_row_id;
use crate::thread_rename_model::{
    RenameBlurCause, RenameEffect, RenameKey, RenameTarget, ThreadRenameModel,
};

pub const SIDEBAR_RENAME_FIELD_ID: &str = "sidebar-rename-field";
pub const TOP_BAR_RENAME_FIELD_ID: &str = "top-bar-rename-field";
const SHELL_UNAVAILABLE_MESSAGE: &str = "the shell worker is not running";
const SIDEBAR_RENAME_WIDTH: f32 = SIDEBAR_WIDTH - SIDEBAR_ROW_PADDING_X * 2.0;
const TOP_BAR_RENAME_WIDTH: f32 = 280.0;
const RENAME_FIELD_MAX_HEIGHT: f32 = SIDEBAR_ROW_HEIGHT;
const TOP_BAR_RENAME_MAX_HEIGHT: f32 = TOP_BAR_HEIGHT - 4.0;

pub trait RenameThreadCall: Send + Sync + 'static {
    fn start_rename_thread(&self, command_id: String, input: RenameThreadInput);
}

pub(crate) struct ThreadRenameHost {
    model: ThreadRenameModel,
    field: Option<Entity<TextFieldView>>,
    _field_sub: Option<Subscription>,
    pending_focus: bool,
    pending_action: Option<(String, RowMenuAction)>,
    rename_call: Option<Arc<dyn RenameThreadCall>>,
}

impl ThreadRenameHost {
    pub(crate) fn new() -> Self {
        Self {
            model: ThreadRenameModel::new(),
            field: None,
            _field_sub: None,
            pending_focus: false,
            pending_action: None,
            rename_call: None,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.model.is_open()
    }

    pub(crate) fn field(&self) -> Option<Entity<TextFieldView>> {
        self.field.clone()
    }

    pub(crate) fn is_editing(&self, thread_id: &str, target: RenameTarget) -> bool {
        self.model.is_editing(thread_id, target)
    }

    pub(crate) fn active_thread_id(&self) -> Option<&str> {
        self.model
            .active()
            .map(|session| session.thread_id.as_str())
    }

    pub(crate) fn active_target(&self) -> Option<RenameTarget> {
        self.model.active().map(|session| session.target)
    }
}

impl MainWindow {
    pub fn set_rename_call(&mut self, call: Arc<dyn RenameThreadCall>) {
        self.thread_rename.rename_call = Some(call);
    }

    pub fn is_thread_rename_open(&self) -> bool {
        self.thread_rename.is_open()
    }

    pub fn thread_rename_field(&self) -> Option<Entity<TextFieldView>> {
        self.thread_rename.field()
    }

    pub(crate) fn queue_row_menu_action(
        &mut self,
        thread_id: String,
        action: RowMenuAction,
        cx: &mut Context<Self>,
    ) {
        self.thread_rename.pending_action = Some((thread_id, action));
        cx.notify();
    }

    pub(crate) fn flush_pending_thread_action_ui(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.flush_pending_row_menu_close(window, cx);
        self.flush_pending_delete_dialog_close(window, cx);
        if let Some((thread_id, action)) = self.thread_rename.pending_action.take() {
            match action {
                RowMenuAction::Rename => {
                    self.start_thread_rename(&thread_id, RenameTarget::SidebarRow, window, cx);
                }
                RowMenuAction::Delete => {
                    self.request_thread_delete(&thread_id, window, cx);
                }
            }
        }
        self.flush_pending_rename_focus(window, cx);
    }

    /// Start inline rename in either the sidebar row or the top bar (09 B19, 11 B2).
    pub fn start_thread_rename(
        &mut self,
        thread_id: &str,
        target: RenameTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(title) = self.current_thread_title_for(thread_id) else {
            return;
        };
        let can_operate = self.can_operate_threads();
        let model = std::mem::take(&mut self.thread_rename.model);
        let (next, effects) = model.start(thread_id, target, title, can_operate);
        self.thread_rename.model = next;
        self.apply_rename_effects(effects, Some(window), cx);
        cx.notify();
    }

    /// Render the inline rename field inside a sidebar row when that row is being edited.
    pub(crate) fn render_sidebar_rename_row(
        &self,
        thread_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self
            .thread_rename
            .is_editing(thread_id, RenameTarget::SidebarRow)
        {
            return None;
        }
        let field = self.thread_rename.field()?;
        Some(self.wrap_rename_field(SIDEBAR_RENAME_FIELD_ID, field, SIDEBAR_RENAME_WIDTH, cx))
    }

    /// Render the inline rename field inside the top bar when the open thread title is editing.
    pub(crate) fn render_top_bar_rename_field(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let thread_id = self.current_thread_id()?;
        if !self
            .thread_rename
            .is_editing(&thread_id, RenameTarget::TopBar)
        {
            return None;
        }
        let field = self.thread_rename.field()?;
        Some(self.wrap_rename_field(TOP_BAR_RENAME_FIELD_ID, field, TOP_BAR_RENAME_WIDTH, cx))
    }

    fn wrap_rename_field(
        &self,
        id: &'static str,
        field: Entity<TextFieldView>,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let field_for_escape = field.clone();
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .w(px(width))
            .flex()
            .items_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .capture_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key.as_str() == "escape"
                    && !event.keystroke.modifiers.modified()
                    && !field_for_escape.read(cx).is_composing()
                {
                    cx.stop_propagation();
                    this.on_rename_key(RenameKey::Escape, event.is_held, false, window, cx);
                }
            }))
            .child(field)
            .into_any_element()
    }

    pub(crate) fn apply_rename_result(
        &mut self,
        command_id: &str,
        result: Result<RenameThreadReply, ClientError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let outcome = result
            .map(|reply| reply.cursor)
            .map_err(|error| thread_action_error_reason(&error, true));
        let model = std::mem::take(&mut self.thread_rename.model);
        let (next, effects) = model.on_command_finished(command_id, outcome);
        self.thread_rename.model = next;
        self.apply_rename_effects(effects, None, cx);
        cx.notify();
        true
    }

    pub(crate) fn sync_rename_for_catalog(&mut self, cx: &mut Context<Self>) {
        let model = std::mem::take(&mut self.thread_rename.model);
        let (next, effects) = model.on_catalog_changed(self.view.catalog());
        self.thread_rename.model = next;
        self.apply_rename_effects(effects, None, cx);
    }

    pub(crate) fn sync_rename_for_thread(
        &mut self,
        data: Option<&ThreadData>,
        cx: &mut Context<Self>,
    ) {
        let Some(data) = data else {
            return;
        };
        if data.phase == raktar_client::ThreadPhase::Deleted && !data.absent {
            let model = std::mem::take(&mut self.thread_rename.model);
            let (next, effects) = model.on_thread_deleted(&data.thread_id);
            self.thread_rename.model = next;
            self.apply_rename_effects(effects, None, cx);
            return;
        }
        if let Some(title) = data.title.as_deref() {
            let model = std::mem::take(&mut self.thread_rename.model);
            self.thread_rename.model = model.on_thread_title_changed(&data.thread_id, title);
        }
    }

    pub(crate) fn sync_rename_for_connection(&mut self, cx: &mut Context<Self>) {
        let connected = self.state.connection.state == ConnectionState::Connected;
        let model = std::mem::take(&mut self.thread_rename.model);
        let (next, effects) = model.on_connection_changed(connected);
        self.thread_rename.model = next;
        self.apply_rename_effects(effects, None, cx);
    }

    pub(crate) fn sync_rename_for_scope(
        &mut self,
        can_operate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let model = std::mem::take(&mut self.thread_rename.model);
        let (next, effects) = model.on_scope_changed(can_operate);
        self.thread_rename.model = next;
        self.apply_rename_effects(effects, Some(window), cx);
    }

    fn flush_pending_rename_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.thread_rename.pending_focus {
            return;
        }
        self.thread_rename.pending_focus = false;
        if let Some(field) = self.thread_rename.field.clone() {
            let handle = field.read(cx).focus_handle().clone();
            window.focus(&handle, cx);
        }
    }

    fn current_thread_title_for(&self, thread_id: &str) -> Option<String> {
        if let Some(thread) = self
            .view
            .thread()
            .filter(|data| data.thread_id == thread_id)
            && let Some(title) = thread.title.as_deref()
        {
            return Some(title.to_string());
        }
        self.view
            .catalog()
            .thread(thread_id)
            .map(|row| row.title.clone())
    }

    fn ensure_rename_field(
        &mut self,
        target: RenameTarget,
        initial_title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextFieldView> {
        let (width, max_height) = match target {
            RenameTarget::SidebarRow => (SIDEBAR_RENAME_WIDTH, RENAME_FIELD_MAX_HEIGHT),
            RenameTarget::TopBar => (TOP_BAR_RENAME_WIDTH, TOP_BAR_RENAME_MAX_HEIGHT),
        };
        if let Some(field) = self.thread_rename.field.clone() {
            field.update(cx, |field, cx| {
                field.set_width(width, window, cx);
                field.set_max_height(max_height, window, cx);
                field.set_value_selected(initial_title, window, cx);
            });
            return field;
        }
        let open_parts = self.open_parts.clone();
        let props = TextFieldProps::new(RENAME_FIELD_ARIA_LABEL)
            .width(width)
            .max_height(max_height);
        let field = cx.new(|cx| {
            TextFieldView::new(
                window,
                cx,
                open_parts,
                TextModel::new(TextConfig::single_line()),
                props,
            )
        });
        let sub = cx.subscribe_in(
            &field,
            window,
            |this, _field, event: &TextEvent, window, cx| {
                this.on_rename_field_event(event.clone(), window, cx);
            },
        );
        field.update(cx, |field, cx| {
            field.set_value_selected(initial_title, window, cx);
        });
        self.thread_rename.field = Some(field.clone());
        self.thread_rename._field_sub = Some(sub);
        field
    }

    fn on_rename_field_event(
        &mut self,
        event: TextEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextEvent::Changed => {
                if let Some(field) = self.thread_rename.field.as_ref() {
                    let value = field.read(cx).value();
                    let model = std::mem::take(&mut self.thread_rename.model);
                    self.thread_rename.model = model.set_draft(value);
                }
            }
            TextEvent::Key(key_event) => self.on_rename_text_key(key_event, window, cx),
            TextEvent::FocusOut => self.on_rename_focus_out(window, cx),
            TextEvent::FocusIn | TextEvent::Scroll(_) => {}
        }
    }

    fn on_rename_text_key(
        &mut self,
        event: TextKeyEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.key {
            TextKey::Enter => {
                self.on_rename_key(
                    RenameKey::Enter,
                    event.repeat,
                    event.composition_open,
                    window,
                    cx,
                );
            }
            TextKey::Escape => {
                self.on_rename_key(
                    RenameKey::Escape,
                    event.repeat,
                    event.composition_open,
                    window,
                    cx,
                );
            }
            TextKey::Tab => {}
        }
    }

    fn on_rename_key(
        &mut self,
        key: RenameKey,
        repeat: bool,
        composition_open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let connected = self.state.connection.state == ConnectionState::Connected;
        let can_operate = self.can_operate_threads();
        let active_thread = self.thread_rename.active_thread_id().map(str::to_string);
        let model = std::mem::take(&mut self.thread_rename.model);
        let (next, effects) = model.on_key(
            key,
            repeat,
            composition_open,
            connected,
            can_operate,
            || new_command_id(random_id_source).map_err(|error| error.message().to_string()),
        );
        self.thread_rename.model = next;
        self.apply_rename_effects_with_thread(effects, active_thread.as_deref(), Some(window), cx);
        cx.notify();
    }

    fn on_rename_focus_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.thread_rename.is_open() {
            return;
        }
        let cause = self.classify_rename_blur(window, cx);
        let connected = self.state.connection.state == ConnectionState::Connected;
        let can_operate = self.can_operate_threads();
        let active_thread = self.thread_rename.active_thread_id().map(str::to_string);
        let model = std::mem::take(&mut self.thread_rename.model);
        let (next, effects) = model.on_blur(cause, connected, can_operate, || {
            new_command_id(random_id_source).map_err(|error| error.message().to_string())
        });
        self.thread_rename.model = next;
        self.apply_rename_effects_with_thread(effects, active_thread.as_deref(), Some(window), cx);
        cx.notify();
    }

    fn classify_rename_blur(&self, window: &Window, cx: &Context<Self>) -> RenameBlurCause {
        if !window.is_window_active() {
            return RenameBlurCause::WindowDeactivated;
        }
        if self.thread_rename.active_target() == Some(RenameTarget::SidebarRow)
            && self.frame.view().sidebar != SidebarMode::Nothing
            && self.sidebar_rename_row_scrolled_out(window, cx)
        {
            return RenameBlurCause::RowScrolledOut;
        }
        if self.focus_moved_to_button(window, cx) {
            return RenameBlurCause::MovedToButton;
        }
        RenameBlurCause::Other
    }

    fn sidebar_rename_row_scrolled_out(&self, window: &Window, cx: &Context<Self>) -> bool {
        let not_rendered = self
            .thread_rename
            .field
            .as_ref()
            .is_some_and(|field| !field.read(cx).focus_handle().is_rendered(window));
        if not_rendered {
            return true;
        }
        self.thread_rename
            .active_thread_id()
            .is_some_and(|thread_id| !self.sidebar_thread_row_visible(thread_id))
    }

    fn focus_moved_to_button(&self, window: &Window, cx: &Context<Self>) -> bool {
        if last_pointer_press_was_button(window, cx) {
            return true;
        }
        let Some(focused) = window.focused(cx) else {
            return false;
        };
        let known_buttons = [
            &self.sidebar_toggle_focus,
            &self.minimize_focus,
            &self.maximize_focus,
            &self.close_focus,
            self.new_thread_button_focus(),
            &self.settings_ui.sidebar_focus,
            self.discard_undo_focus_handle(),
            &self.work_panel.toggle_focus,
            &self.composer.chooser_focus,
            &self.composer.mode_focus,
            &self.composer.send_focus,
            &self.composer.notice_check_focus,
            &self.composer.notice_settings_focus,
            &self.composer.notice_close_focus,
            &self.run_failure.close_focus,
            &self.run_failure.copy_focus,
            &self.stop.emergency_focus,
            &self.home_focus,
            &self.notice_focus,
        ];
        if known_buttons.contains(&&focused) {
            return true;
        }
        if self.discard_row_key_for_handle(&focused).is_some() {
            return true;
        }
        self.notice_layer.tab_stops(cx).contains(&focused)
    }

    fn apply_rename_effects(
        &mut self,
        effects: Vec<RenameEffect>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.apply_rename_effects_with_thread(effects, None, window, cx);
    }

    fn apply_rename_effects_with_thread(
        &mut self,
        effects: Vec<RenameEffect>,
        closed_thread_id: Option<&str>,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        for effect in effects {
            self.apply_one_rename_effect(effect, closed_thread_id, window.as_deref_mut(), cx);
        }
    }

    fn apply_one_rename_effect(
        &mut self,
        effect: RenameEffect,
        closed_thread_id: Option<&str>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        match effect {
            RenameEffect::OpenField {
                target,
                initial_title,
                ..
            } => {
                // Prevent a double-click thread open from stealing focus into the composer.
                self.composer.focus_pending = false;
                if let Some(window) = window {
                    let field = self.ensure_rename_field(target, &initial_title, window, cx);
                    let handle = field.read(cx).focus_handle().clone();
                    window.focus(&handle, cx);
                    self.thread_rename.pending_focus = true;
                }
            }
            RenameEffect::CloseField { restore_row_focus } => {
                self.thread_rename.pending_focus = false;
                if restore_row_focus
                    && let Some(thread_id) = closed_thread_id
                    && let Some(window) = window
                {
                    let handle = self.sidebar_row_focus(thread_row_id(thread_id), window, cx);
                    window.focus(&handle, cx);
                }
            }
            RenameEffect::SendRename {
                command_id,
                thread_id,
                title,
            } => self.dispatch_rename_command(command_id, thread_id, title, cx),
            RenameEffect::ShowWarning { id, text } => {
                self.push_notice(Notice::timed(id, NoticeKind::Warning, text), cx);
            }
            RenameEffect::ShowError { id, text, reason } => {
                self.push_notice(
                    Notice::timed(id, NoticeKind::Error, text).with_copy(reason),
                    cx,
                );
            }
        }
    }

    fn dispatch_rename_command(
        &mut self,
        command_id: String,
        thread_id: String,
        title: String,
        cx: &mut Context<Self>,
    ) {
        let input = RenameThreadInput { thread_id, title };
        let started = if has_shell(cx) {
            start_rename_thread(cx, command_id.clone(), input)
        } else if let Some(call) = self.thread_rename.rename_call.clone() {
            call.start_rename_thread(command_id.clone(), input);
            true
        } else {
            false
        };
        if !started {
            let error = ClientError::runtime(SHELL_UNAVAILABLE_MESSAGE);
            self.apply_rename_result(&command_id, Err(error), cx);
        }
    }
}
