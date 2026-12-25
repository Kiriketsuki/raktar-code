//! GPUI host for thread deletion, confirmation dialog, B27 fallback routing and 14 B166 cleanup.
//! Covers spec 09 B24 to B30, E6 to E12, E14, spec 08 B37, B38 and spec 14 B161, B166.

use std::collections::BTreeMap;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Div, Entity, ScrollStrategy, Stateful, Subscription, Window, div,
};
use raktar_client::{
    ClientError, ClientErrorKind, ConnectionState, DeleteThreadInput, DeleteThreadReply,
    FailureReason, ThreadPhase,
};
use raktar_wire::{ErrorReason, ErrorTag};

use crate::app_lifecycle::{delete_thread_saved_texts, has_shell, start_delete_thread};
use crate::approval_card::LOCAL_SESSION_CAN_OPERATE;
use crate::catalog_data::CatalogData;
use crate::client_ids::{new_command_id, random_id_source};
use crate::control_look::{
    cycle_focus_handles, record_keyboard_focus_step, record_pointer_focus_step,
};
use crate::dialog::{Dialog, DialogEvent, DialogView};
use crate::local_state::ThreadTextKey;
use crate::main_window::MainWindow;
use crate::notices::{Notice, NoticeKind};
use crate::open_parts_state::OpenPartsState;
use crate::route_view::Route;
use crate::sidebar_frame::SidebarMode;
use crate::thread_actions_texts::thread_action_error_reason;
use crate::thread_data::ThreadData;
use crate::thread_delete_model::{
    DeleteCommandOutcome, DeleteEffect, ThreadDeleteKey, ThreadDeleteModel,
};
use crate::thread_list_view::thread_row_id;

const SHELL_UNAVAILABLE_MESSAGE: &str = "the shell worker is not running";

pub trait DeleteThreadCall: Send + Sync + 'static {
    fn start_delete_thread(&self, command_id: String, input: DeleteThreadInput);
}

#[derive(Clone)]
struct DeleteFocusPlan {
    thread_id: String,
    row_index: usize,
    by_keyboard: bool,
}

pub(crate) struct ThreadDeleteHost {
    model: ThreadDeleteModel,
    dialog: Entity<DialogView>,
    _dialog_sub: Option<Subscription>,
    delete_call: Option<Arc<dyn DeleteThreadCall>>,
    confirm_before_delete: bool,
    pending_dialog_close: bool,
    pending_focus_plans: BTreeMap<ThreadDeleteKey, DeleteFocusPlan>,
    pending_focus_apply: Option<DeleteFocusPlan>,
    navigation_error: Option<String>,
    state_operate_override: Option<bool>,
}

impl ThreadDeleteHost {
    pub(crate) fn new(cx: &mut Context<MainWindow>, open_parts: Entity<OpenPartsState>) -> Self {
        let dialog = cx.new(|cx| DialogView::new(cx, open_parts));
        Self {
            model: ThreadDeleteModel::new(),
            dialog,
            _dialog_sub: None,
            delete_call: None,
            confirm_before_delete: true,
            pending_dialog_close: false,
            pending_focus_plans: BTreeMap::new(),
            pending_focus_apply: None,
            navigation_error: None,
            state_operate_override: None,
        }
    }

    pub(crate) fn dialog(&self) -> Entity<DialogView> {
        self.dialog.clone()
    }
}

impl MainWindow {
    pub fn set_delete_call(&mut self, call: Arc<dyn DeleteThreadCall>) {
        self.thread_delete.delete_call = Some(call);
    }

    pub fn set_confirm_before_delete(&mut self, confirm: bool) {
        self.thread_delete.confirm_before_delete = confirm;
    }

    pub fn set_next_delete_navigation_error(&mut self, reason: Option<String>) {
        self.thread_delete.navigation_error = reason;
    }

    pub fn can_operate_threads(&self) -> bool {
        self.thread_delete
            .state_operate_override
            .unwrap_or(LOCAL_SESSION_CAN_OPERATE)
    }

    /// Override `state-operate` scope in tests and enforce 09 B49 / E21 on scope loss.
    pub fn set_state_operate(
        &mut self,
        allowed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.thread_delete.state_operate_override = Some(allowed);
        if !allowed {
            self.close_row_menu_for_scope(window, cx);
        }
        self.sync_rename_for_scope(allowed, window, cx);
        let model = std::mem::take(&mut self.thread_delete.model);
        let (next, effects) = model.on_scope_changed(allowed);
        self.thread_delete.model = next;
        let _ = self.apply_delete_effects(effects, Some(window), cx);
        cx.notify();
    }

    pub fn is_delete_dialog_open(&self, cx: &App) -> bool {
        self.thread_delete.dialog.read(cx).is_open()
    }

    pub fn delete_dialog_view(&self) -> Entity<DialogView> {
        self.thread_delete.dialog()
    }

    pub(crate) fn install_delete_dialog(&mut self, cx: &mut Context<Self>) {
        let dialog = self.thread_delete.dialog();
        let subscription = cx.subscribe(&dialog, |this, _dialog, event: &DialogEvent, cx| {
            this.on_delete_dialog_event(event.clone(), cx);
        });
        self.thread_delete._dialog_sub = Some(subscription);
    }

    /// Reset menu, rename and delete state on a new environment identity (14 B161).
    pub(crate) fn on_thread_actions_environment_changed(&mut self, cx: &mut Context<Self>) {
        self.close_row_menu_for_environment(cx);
        self.reset_rename_for_environment(cx);
        self.thread_delete.pending_focus_plans.clear();
        self.thread_delete.pending_focus_apply = None;
        let model = std::mem::take(&mut self.thread_delete.model);
        let (next, effects) = model.on_environment_changed();
        self.thread_delete.model = next;
        let _ = self.apply_delete_effects(effects, None, cx);
        cx.notify();
    }

    /// Request deletion of one thread (defaults to keyboard focus origin for direct callers).
    pub fn request_thread_delete(
        &mut self,
        thread_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let by_keyboard = crate::control_look::window_focus_origin(window, cx)
            == crate::control_look_rule::FocusOrigin::Keyboard;
        self.request_thread_delete_with_origin(thread_id, by_keyboard, window, cx);
    }

    fn sidebar_row_index(&self, thread_id: &str) -> usize {
        let row_key = thread_row_id(thread_id);
        self.ordered_sidebar_row_keys()
            .iter()
            .position(|candidate| candidate == &row_key)
            .unwrap_or(0)
    }

    fn record_delete_focus_plan(
        &mut self,
        environment_id: String,
        thread_id: String,
        row_index: usize,
        by_keyboard: bool,
    ) {
        if self.thread_delete.model.is_confirming()
            || self
                .thread_delete
                .model
                .is_own_delete(&environment_id, &thread_id)
        {
            let key = ThreadDeleteKey::new(environment_id, thread_id.clone());
            self.thread_delete.pending_focus_plans.insert(
                key,
                DeleteFocusPlan {
                    thread_id,
                    row_index,
                    by_keyboard,
                },
            );
        }
    }

    pub(crate) fn request_thread_delete_with_origin(
        &mut self,
        thread_id: &str,
        by_keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self
            .view
            .catalog()
            .thread(thread_id)
            .filter(|row| !row.retired)
            .cloned()
        else {
            return;
        };
        let row_index = self.sidebar_row_index(&row.thread_id);
        let environment_id = self.state.connection.identity.clone().unwrap_or_default();
        let can_operate = self.can_operate_threads();
        let connected = self.state.connection.state == ConnectionState::Connected;
        let confirm = self.thread_delete.confirm_before_delete;
        let model = std::mem::take(&mut self.thread_delete.model);
        let (next, effects) = model.request_delete(
            row.thread_id.clone(),
            environment_id.clone(),
            row.project_id,
            row.title,
            can_operate,
            connected,
            confirm,
            || new_command_id(random_id_source).map_err(|error| error.message().to_string()),
        );
        self.thread_delete.model = next;
        self.record_delete_focus_plan(environment_id, row.thread_id, row_index, by_keyboard);
        let _ = self.apply_delete_effects(effects, Some(window), cx);
        cx.notify();
    }

    fn on_delete_dialog_event(&mut self, event: DialogEvent, cx: &mut Context<Self>) {
        match event {
            DialogEvent::Cancelled => {
                if let Some(pending) = self.thread_delete.model.confirming() {
                    self.thread_delete
                        .pending_focus_plans
                        .remove(&pending.key());
                }
                let model = std::mem::take(&mut self.thread_delete.model);
                let (next, effects) = model.cancel_dialog();
                self.thread_delete.model = next;
                let _ = self.apply_delete_effects(effects, None, cx);
                cx.notify();
            }
            DialogEvent::Confirmed => {
                if let Some(pending) = self.thread_delete.model.confirming()
                    && let Some(plan) = self
                        .thread_delete
                        .pending_focus_plans
                        .get_mut(&pending.key())
                {
                    plan.by_keyboard = self
                        .thread_delete
                        .dialog
                        .read(cx)
                        .last_confirm_by_keyboard();
                }
                let connected = self.state.connection.state == ConnectionState::Connected;
                let can_operate = self.can_operate_threads();
                let model = std::mem::take(&mut self.thread_delete.model);
                let (next, effects) = model.confirm_dialog(connected, can_operate, || {
                    new_command_id(random_id_source).map_err(|error| error.message().to_string())
                });
                self.thread_delete.model = next;
                let _ = self.apply_delete_effects(effects, None, cx);
                cx.notify();
            }
        }
    }

    pub(crate) fn apply_delete_result(
        &mut self,
        command_id: &str,
        result: Result<DeleteThreadReply, ClientError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = self.thread_delete.model.key_for_command(command_id);
        let outcome = match result {
            Ok(reply) => DeleteCommandOutcome::Accepted(reply.cursor),
            Err(error) if is_unknown_delete_outcome(&error) => DeleteCommandOutcome::OutcomeUnknown,
            Err(error) => DeleteCommandOutcome::Refused {
                reason: thread_action_error_reason(&error, false),
                unknown_thread: is_unknown_thread_refusal(&error),
            },
        };
        let is_unknown = matches!(outcome, DeleteCommandOutcome::OutcomeUnknown);
        let before = self.current_thread_id();
        let route = self.view.route().clone();
        let catalog = self.view.catalog().clone();
        let model = std::mem::take(&mut self.thread_delete.model);
        let (next, effects) = model.on_command_finished(command_id, outcome, &route, &catalog);
        self.thread_delete.model = next;
        let failed = effects
            .iter()
            .any(|effect| matches!(effect, DeleteEffect::ShowError { .. }));
        if (is_unknown || failed)
            && let Some(key) = key
        {
            self.thread_delete.pending_focus_plans.remove(&key);
        }
        if let Some(replacement) = self.apply_delete_effects(effects, None, cx) {
            let _ = self.apply_delete_replacement_route(replacement, before, cx);
        }
        cx.notify();
        true
    }

    /// Process explicit thread removals from `thread_removed` catalog changes (14 B166, J3, K1e).
    pub fn apply_catalog_threads_deleted(&mut self, thread_ids: &[String], cx: &mut Context<Self>) {
        if thread_ids.is_empty() {
            return;
        }
        let before = self.current_thread_id();
        let environment_id = self.state.connection.identity.clone().unwrap_or_default();
        let route = self.view.route().clone();
        let catalog = self.view.catalog().clone();
        let model = std::mem::take(&mut self.thread_delete.model);
        let (next, effects) =
            model.on_threads_deleted(thread_ids, &environment_id, &route, &catalog);
        self.thread_delete.model = next;
        if let Some(replacement) = self.apply_delete_effects(effects, None, cx) {
            let _ = self.apply_delete_replacement_route(replacement, before, cx);
        }
        cx.notify();
    }

    /// Process a live catalog update before RouteView settles, returning any own-delete route.
    pub(crate) fn handle_delete_catalog_update(
        &mut self,
        catalog: &CatalogData,
        cx: &mut Context<Self>,
    ) -> Option<Route> {
        let environment_id = self.state.connection.identity.clone().unwrap_or_default();
        let route = self.view.route().clone();
        let model = std::mem::take(&mut self.thread_delete.model);
        let (next, effects) = model.on_catalog_changed(catalog, &route, &environment_id);
        self.thread_delete.model = next;
        if catalog.phase == raktar_client::CatalogPhase::Live {
            let gone_keys: Vec<ThreadDeleteKey> = self
                .thread_delete
                .pending_focus_plans
                .keys()
                .filter(|key| {
                    key.environment_id == environment_id && catalog.thread(&key.thread_id).is_none()
                })
                .cloned()
                .collect();
            for key in gone_keys {
                if let Some(plan) = self.thread_delete.pending_focus_plans.remove(&key) {
                    self.thread_delete.pending_focus_apply = Some(plan);
                }
            }
        }
        self.apply_delete_effects(effects, None, cx)
    }

    /// Process a `ThreadPhase::Deleted` update before RouteView settles (never `absent`).
    pub(crate) fn handle_delete_thread_update(
        &mut self,
        data: Option<&ThreadData>,
        cx: &mut Context<Self>,
    ) -> Option<Route> {
        let thread = data?;
        if thread.phase != ThreadPhase::Deleted
            || thread.absent
            || self.view.route().thread_id() != Some(thread.thread_id.as_str())
        {
            return None;
        }
        let environment_id = self.state.connection.identity.clone().unwrap_or_default();
        let route = self.view.route().clone();
        let catalog = self.view.catalog().clone();
        let model = std::mem::take(&mut self.thread_delete.model);
        let (next, effects) =
            model.on_thread_deleted_phase(&thread.thread_id, &environment_id, &route, &catalog);
        self.thread_delete.model = next;
        self.apply_delete_effects(effects, None, cx)
    }

    /// Replace the current route with the post-delete target under spec 08 B37, B38 and 09 B27.
    /// Returns true when the replacement route applied, false when navigation failed.
    pub(crate) fn apply_delete_replacement_route(
        &mut self,
        route: Route,
        before: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(reason) = self.thread_delete.navigation_error.take() {
            let effect = ThreadDeleteModel::navigation_failed_effect(reason);
            let _ = self.apply_delete_effects(vec![effect], None, cx);
            return false;
        }
        self.commit_rename_for_route_change(None, cx);
        self.close_sidebar_overlay_silently(cx);
        self.view = self.view.clone().replace(route);
        self.maybe_start_home_draft(cx);
        self.sync_thread_visit(None, cx);
        self.sync_work_panel_overlay(None, cx);
        self.sync_thread(before, cx);
        self.sync_run_failure_notice(cx);
        self.sync_composer_for_route(cx);
        cx.notify();
        true
    }

    pub(crate) fn flush_pending_delete_dialog_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.thread_delete.pending_dialog_close {
            self.thread_delete.pending_dialog_close = false;
            let dialog = self.thread_delete.dialog();
            if dialog.read(cx).is_open() {
                dialog.update(cx, |dialog, cx| dialog.close(window, cx));
            }
        }
        if let Some(plan) = self.thread_delete.pending_focus_apply.take()
            && !self.is_delete_dialog_open(cx)
            && !self.is_thread_rename_open()
        {
            self.apply_focus_after_thread_delete(plan, window, cx);
        }
    }

    fn apply_focus_after_thread_delete(
        &mut self,
        plan: DeleteFocusPlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.frame.view().sidebar == SidebarMode::Nothing {
            return;
        }
        if !self.focus_still_on_deleted_thread(&plan, window, cx) {
            return;
        }
        self.drafts.focus_pending = false;
        self.composer.focus_pending = false;
        self.thread_list.row_focus_from_pointer = None;
        self.update_thread_list(cx);
        let current_rows = self.ordered_sidebar_row_keys();
        let target_key = current_rows
            .get(plan.row_index)
            .or_else(|| current_rows.last())
            .cloned();
        if let Some(key) = target_key {
            if let Some(index) = self.sidebar_list_index_of_key(&key) {
                self.thread_list
                    .scroll_handle
                    .scroll_to_item_strict(index, ScrollStrategy::Nearest);
            }
            self.thread_list.row_focus_from_pointer = (!plan.by_keyboard).then(|| key.clone());
            let handle = self.sidebar_row_focus(key, window, cx);
            window.focus(&handle, cx);
        } else if self.discard_undo_count() > 0 {
            let undo = self.discard_undo_focus_handle().clone();
            window.focus(&undo, cx);
        } else {
            window.focus(&self.settings_ui.sidebar_focus, cx);
        }
        if plan.by_keyboard {
            record_keyboard_focus_step(window, cx);
        } else {
            record_pointer_focus_step(window, cx);
        }
    }

    fn focus_still_on_deleted_thread(
        &self,
        plan: &DeleteFocusPlan,
        window: &Window,
        cx: &Context<Self>,
    ) -> bool {
        let Some(focused) = window.focused(cx) else {
            return true;
        };
        if !focused.is_rendered(window) {
            return true;
        }
        if self.thread_row_focus_handle(&plan.thread_id).as_ref() == Some(&focused) {
            return true;
        }
        if self.thread_discard_focus_handle(&plan.thread_id).as_ref() == Some(&focused) {
            return true;
        }
        let dialog_focus = self.thread_delete.dialog.read(cx).container_focus().clone();
        if focused == dialog_focus || dialog_focus.contains_focused(window, cx) {
            return true;
        }
        if self.row_menu.open_thread_id() == Some(plan.thread_id.as_str()) {
            let menu_focus = self.row_menu.menu().read(cx).focus_handle();
            if focused == menu_focus || menu_focus.contains_focused(window, cx) {
                return true;
            }
        }
        focused == self.root_focus
    }

    pub(crate) fn apply_thread_shell_event(
        &mut self,
        event: crate::shell_runner::ShellEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::shell_runner::ShellEvent;
        match event {
            ShellEvent::SendMessage { command_id, result } => {
                self.apply_send_result(&command_id, result, cx);
                true
            }
            ShellEvent::ApprovalAnswer { command_id, result } => {
                self.apply_approval_answer(command_id, result, cx)
            }
            ShellEvent::CreateThread { command_id, result } => {
                self.apply_create_thread_result(&command_id, result, cx);
                true
            }
            ShellEvent::ThreadLookup { thread_id, answer } => {
                self.apply_thread_lookup(&thread_id, answer, cx);
                true
            }
            ShellEvent::VisitThread { command_id, result } => {
                self.apply_visit_thread_result(&command_id, result, cx);
                false
            }
            ShellEvent::SetThreadPermissionMode { command_id, result } => {
                self.apply_mode_command_result(command_id, result, cx);
                self.sync_queue_tail_only(cx);
                true
            }
            ShellEvent::EditQueuedMessage {
                command_id,
                attempt_id,
                result,
            } => self.apply_queue_edit_reply(command_id, attempt_id, result, cx),
            ShellEvent::RemoveQueuedMessage { command_id, result } => {
                self.apply_queue_remove_reply(command_id, result, cx)
            }
            event => self.apply_thread_action_reply_event(event, cx),
        }
    }

    fn apply_thread_action_reply_event(
        &mut self,
        event: crate::shell_runner::ShellEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::shell_runner::ShellEvent;
        match event {
            ShellEvent::StopThread { command_id, result } => {
                self.apply_stop_reply(command_id, result, cx)
            }
            ShellEvent::RenameThread { command_id, result } => {
                self.apply_rename_result(&command_id, result, cx)
            }
            ShellEvent::DeleteThread { command_id, result } => {
                self.apply_delete_result(&command_id, result, cx)
            }
            ShellEvent::ThreadsDeleted(ids) => {
                self.apply_catalog_threads_deleted(&ids, cx);
                true
            }
            ShellEvent::EmergencyStop {
                command_id,
                input,
                result,
            } => self.apply_emergency_reply(command_id, input, result, cx),
            _ => false,
        }
    }

    pub(crate) fn install_thread_actions(&mut self, cx: &mut Context<Self>) {
        self.install_row_menu(cx);
        self.install_delete_dialog(cx);
    }

    pub(crate) fn with_thread_action_layers(
        &self,
        mut root: Stateful<Div>,
        cx: &App,
    ) -> Stateful<Div> {
        if let Some(menu) = self.render_row_menu_layer(cx) {
            root = root.child(menu);
        }
        if let Some(dialog) = self.render_delete_dialog_layer(cx) {
            root = root.child(dialog);
        }
        root
    }

    pub(crate) fn handle_thread_action_tab(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_delete_dialog_open(cx) {
            let notice_stops = self.notice_layer.tab_stops(cx);
            let dialog = self.delete_dialog_view();
            return dialog.update(cx, |dialog, cx| {
                let mut stops = dialog.tab_stops();
                stops.extend(notice_stops);
                if stops.is_empty() {
                    window.focus(dialog.container_focus(), cx);
                    record_keyboard_focus_step(window, cx);
                } else {
                    let _ = cycle_focus_handles(&stops, backwards, window, cx);
                }
                true
            });
        }
        if self.is_row_menu_open() && self.row_menu.menu().read(cx).is_open() {
            record_keyboard_focus_step(window, cx);
            return true;
        }
        false
    }

    pub(crate) fn restore_thread_action_focus(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_delete_dialog_open(cx) {
            return false;
        }
        let dialog = self.delete_dialog_view();
        dialog.update(cx, |dialog, cx| dialog.focus_fallback(window, cx))
    }

    pub(crate) fn render_delete_dialog_layer(&self, cx: &App) -> Option<AnyElement> {
        if !self.is_delete_dialog_open(cx) {
            return None;
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .child(self.thread_delete.dialog.clone())
                .into_any_element(),
        )
    }

    fn apply_delete_effects(
        &mut self,
        effects: Vec<DeleteEffect>,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> Option<Route> {
        let mut replacement = None;
        for effect in effects {
            if let Some(route) = self.apply_one_delete_effect(effect, window.as_deref_mut(), cx) {
                replacement = Some(route);
            }
        }
        replacement
    }

    fn apply_one_delete_effect(
        &mut self,
        effect: DeleteEffect,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> Option<Route> {
        match effect {
            DeleteEffect::OpenDialog {
                title,
                text,
                confirm_label,
            } => self.open_delete_dialog(title, text, confirm_label, window, cx),
            DeleteEffect::CloseDialog => self.close_delete_dialog(window, cx),
            DeleteEffect::SendDelete {
                command_id,
                thread_id,
            } => self.dispatch_delete_command(command_id, thread_id, cx),
            DeleteEffect::ReplaceRoute(route) => return Some(route),
            DeleteEffect::ClearSavedText {
                environment_id,
                thread_id,
            } => self.clear_deleted_thread_text(environment_id, thread_id, cx),
            DeleteEffect::ShowWarning { id, text } => {
                self.push_notice(Notice::timed(id, NoticeKind::Warning, text), cx);
            }
            DeleteEffect::ShowError { id, text, reason } => {
                self.push_notice(delete_error_notice(id, text, reason), cx);
            }
        }
        None
    }

    fn clear_deleted_thread_text(
        &mut self,
        environment_id: String,
        thread_id: String,
        cx: &mut Context<Self>,
    ) {
        let key = ThreadTextKey::new(environment_id, thread_id);
        delete_thread_saved_texts(cx, &key);
        self.prune_discard_undo_for_deleted_thread(&key, cx);
        self.on_queue_thread_deleted(&key, cx);
        if self.current_thread_key().as_ref() == Some(&key) {
            self.clear_open_thread_composer(cx);
        }
    }

    fn open_delete_dialog(
        &mut self,
        title: String,
        text: String,
        confirm_label: String,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let mut dialog = Dialog::new(title, text, confirm_label);
        dialog.destructive = true;
        self.thread_delete.pending_dialog_close = false;
        if let Some(window) = window {
            let view = self.thread_delete.dialog();
            view.update(cx, |view, cx| view.open_focusing_cancel(dialog, window, cx));
        }
    }

    fn close_delete_dialog(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if let Some(window) = window {
            let view = self.thread_delete.dialog();
            view.update(cx, |view, cx| view.close(window, cx));
        } else {
            self.thread_delete.pending_dialog_close = true;
        }
    }

    fn dispatch_delete_command(
        &mut self,
        command_id: String,
        thread_id: String,
        cx: &mut Context<Self>,
    ) {
        let input = DeleteThreadInput { thread_id };
        let started = if has_shell(cx) {
            start_delete_thread(cx, command_id.clone(), input)
        } else if let Some(call) = self.thread_delete.delete_call.clone() {
            call.start_delete_thread(command_id.clone(), input);
            true
        } else {
            false
        };
        if !started {
            let error = ClientError::runtime(SHELL_UNAVAILABLE_MESSAGE);
            self.apply_delete_result(&command_id, Err(error), cx);
        }
    }
}

fn is_unknown_delete_outcome(error: &ClientError) -> bool {
    matches!(error.kind(), ClientErrorKind::Transport)
        || matches!(
            error.reason(),
            Some(
                FailureReason::ConnectionBreak
                    | FailureReason::TimeLimit
                    | FailureReason::NetworkFailure
                    | FailureReason::NoAnswer
            )
        )
}

fn is_unknown_thread_refusal(error: &ClientError) -> bool {
    error.refusal().is_some_and(|refusal| {
        refusal.tag == ErrorTag::NotFound
            || matches!(
                refusal.reason,
                Some(ErrorReason::UnknownThread | ErrorReason::NotFound)
            )
    })
}

pub(crate) fn delete_error_notice(id: String, text: String, reason: String) -> Notice {
    Notice::timed(id, NoticeKind::Error, text).with_reason(reason)
}
