//! Shell event routing and identity-change root replacement for `MainWindow`.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{AnyView, App, Context, Task, Window};

use crate::app_lifecycle::{
    last_environment_identity, local_state, set_drafts, set_last_environment_identity,
    set_shortcut_bindings, set_thread_texts, set_window_replacement_pending, snapshot_error,
    take_save_outcomes, write_drafts_now, write_thread_texts_now,
};
use crate::composer_model::changed_environment_identity;
use crate::environment_view::default_shortcuts;
use crate::error_notice::ErrorOrigin;
use crate::main_window::{MainWindow, QueuedReplacementEvents, open_error_window};
use crate::promoting_draft_recovery::PromotingAnswer;
use crate::route_view::CatalogData;
use crate::saved_text::delete_environment_saved_data;
use crate::shell_runner::{ShellEvent, ShellSnapshot};
use crate::thread_data::{non_empty_identity, thread_data_fits_identity};

impl MainWindow {
    pub fn connection_view(&self) -> &crate::local_connection::LocalConnectionView {
        &self.state.connection
    }

    pub fn connection_identity(&self) -> Option<&str> {
        self.state.connection.identity.as_deref()
    }

    pub fn environment_identity(&self) -> Option<&str> {
        self.environment.environment_identity()
    }

    pub fn apply_shell_event(
        &mut self,
        event: ShellEvent,
        now: Duration,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(queue) = self.internals.replaced_events.as_ref() {
            queue.borrow_mut().push((event, now));
            return false;
        }
        match event {
            ShellEvent::Migration(report) => {
                self.state.apply_migration(report, now);
                true
            }
            ShellEvent::ProcessEnded => {
                self.state.process_ended();
                self.timeline_connection_lost(cx);
                true
            }
            ShellEvent::Effects(effects) => {
                self.state.apply_effects(&effects);
                if let Some(message) = crate::second_start::fatal_effect_message(&effects) {
                    open_error_window(cx, ErrorOrigin::Startup, message);
                }
                true
            }
            ShellEvent::Snapshot(snapshot) => self.handle_snapshot_event(snapshot, now, cx),
            ShellEvent::Catalog {
                environment_id,
                data,
            } => self.apply_catalog_shell_event(environment_id, data, cx),
            ShellEvent::Thread(data) => {
                self.apply_thread_data(data, cx);
                true
            }
            ShellEvent::Environment(data) => {
                self.apply_environment_data(data, cx);
                true
            }
            event => self.apply_workspace_or_thread_event(event, cx),
        }
    }

    fn apply_workspace_or_thread_event(
        &mut self,
        event: ShellEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        match event {
            ShellEvent::Error(error) => {
                open_error_window(cx, ErrorOrigin::Running, error.message().to_string());
                false
            }
            ShellEvent::RetryStarted => {
                self.welcome_gate.end_reload_wait();
                false
            }
            ShellEvent::ProjectCreate { command_id, result } => {
                self.add_step
                    .update(cx, |s, cx| s.apply_project_result(&command_id, result, cx));
                true
            }
            ShellEvent::FileContent { read_id, result } => {
                self.apply_file_content_event(read_id, result, cx);
                true
            }
            ShellEvent::FileDiff { read_id, result } => {
                self.apply_file_diff_event(read_id, result, cx);
                true
            }
            event => self.apply_settings_or_thread_event(event, cx),
        }
    }

    fn apply_settings_or_thread_event(
        &mut self,
        event: ShellEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        match event {
            ShellEvent::LocalAgentSettingsUpdate { command_id, result } => {
                self.apply_providers_event(
                    crate::providers_form_model::ProvidersEvent::SaveReply { command_id, result },
                    cx,
                );
                true
            }
            ShellEvent::ServerSettingsReset { command_id, result } => {
                self.apply_settings_reset_reply(command_id, result.map(|_| ()), cx);
                true
            }
            ShellEvent::CheckRequest { command_id, result } => {
                self.observe_notice_check_result(&command_id, &result, cx);
                self.apply_providers_event(
                    crate::providers_form_model::ProvidersEvent::CheckReply { command_id, result },
                    cx,
                );
                true
            }
            ShellEvent::KeyboardBindingSave { command_id, result } => {
                self.on_keyboard_binding_save_reply(command_id, result, cx);
                true
            }
            ShellEvent::KeyboardBindingReset { command_id, result } => {
                self.on_keyboard_binding_reset_reply(command_id, result, cx);
                true
            }
            event => self.apply_thread_shell_event(event, cx),
        }
    }

    pub(crate) fn handle_snapshot_event(
        &mut self,
        snapshot: ShellSnapshot,
        now: Duration,
        cx: &mut Context<Self>,
    ) -> bool {
        let old_identity = self.last_known_environment_identity(cx);
        let new_identity =
            non_empty_identity(snapshot.view.identity.as_deref()).map(str::to_string);
        if let Some(old_id) =
            changed_environment_identity(old_identity.as_deref(), new_identity.as_deref())
                .map(str::to_string)
        {
            self.replace_window_for_identity_change(&old_id, new_identity, snapshot, now, cx);
            return true;
        }
        if let Some(current) = new_identity {
            self.drafts.last_environment_identity = Some(current.clone());
            set_last_environment_identity(cx, current);
        }
        self.apply_snapshot_event(snapshot, cx)
    }

    fn last_known_environment_identity(&self, cx: &Context<Self>) -> Option<String> {
        self.drafts
            .last_environment_identity
            .clone()
            .or_else(|| last_environment_identity(cx))
            .or_else(|| self.state.connection.identity.clone())
    }

    fn replace_window_for_identity_change(
        &mut self,
        old_identity: &str,
        new_identity: Option<String>,
        snapshot: ShellSnapshot,
        now: Duration,
        cx: &mut Context<Self>,
    ) {
        let had_pending_save = !self.composer.pending_saves.is_empty();
        self.composer.pending_saves.clear();
        self.composer.machines.clear();
        let _ = take_save_outcomes(cx);
        if let Some(next) =
            local_state(cx).map(|state| delete_environment_saved_data(state, old_identity))
        {
            set_drafts(cx, next.drafts);
            set_thread_texts(cx, next.thread_texts);
        }
        if had_pending_save {
            write_thread_texts_now(cx);
            write_drafts_now(cx);
        }
        if let Some(current) = new_identity {
            set_last_environment_identity(cx, current);
        }
        self.internals._poll_task = Task::ready(());
        let queue: QueuedReplacementEvents = Rc::new(RefCell::new(Vec::new()));
        self.internals.replaced_events = Some(queue.clone());
        let Some(handle) = self.internals.window_handle else {
            return;
        };
        set_window_replacement_pending(cx, true);
        cx.defer(move |cx| {
            // If the window already closed before replacement ran, clear the gate anyway.
            let _ = handle.update(cx, |old, window, cx| {
                install_replacement_main_window(window, old, snapshot, now, queue, cx);
            });
            set_window_replacement_pending(cx, false);
        });
    }

    pub(crate) fn apply_catalog_shell_event(
        &mut self,
        environment_id: Option<String>,
        data: CatalogData,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.event_fits_identity(environment_id.as_deref()) {
            return false;
        }
        self.apply_catalog_data_from_shell(data, cx);
        true
    }

    pub(crate) fn apply_thread_shell_event(
        &mut self,
        event: ShellEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        match event {
            ShellEvent::HistoryPage {
                environment_id,
                request_id,
                thread_id,
                token,
                result,
            } => self.apply_history_page_result(
                environment_id,
                request_id,
                thread_id,
                token,
                result,
                cx,
            ),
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
            ShellEvent::ThreadLookup {
                environment_id,
                thread_id,
                answer,
            } => self.apply_thread_lookup_event(environment_id, &thread_id, answer, cx),
            event => self.apply_thread_reply_event(event, cx),
        }
    }

    fn apply_thread_lookup_event(
        &mut self,
        environment_id: Option<String>,
        thread_id: &str,
        answer: PromotingAnswer,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.event_fits_identity(environment_id.as_deref()) {
            return false;
        }
        self.apply_thread_lookup(thread_id, answer, cx);
        true
    }

    fn apply_thread_reply_event(&mut self, event: ShellEvent, cx: &mut Context<Self>) -> bool {
        match event {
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
            ShellEvent::StopThread { command_id, result } => {
                self.apply_stop_reply(command_id, result, cx)
            }
            ShellEvent::RenameThread { command_id, result } => {
                self.apply_rename_result(&command_id, result, cx)
            }
            ShellEvent::DeleteThread { command_id, result } => {
                self.apply_delete_result(&command_id, result, cx)
            }
            ShellEvent::ThreadsDeleted {
                environment_id,
                thread_ids,
            } => {
                if !self.event_fits_identity(environment_id.as_deref()) {
                    return false;
                }
                self.apply_catalog_threads_deleted(&thread_ids, cx);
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

    fn event_fits_identity(&self, environment_id: Option<&str>) -> bool {
        thread_data_fits_identity(self.state.connection.identity.as_deref(), environment_id)
    }
}

fn install_replacement_main_window(
    window: &mut Window,
    old: AnyView,
    snapshot: ShellSnapshot,
    now: Duration,
    queued: QueuedReplacementEvents,
    cx: &mut App,
) {
    crate::control_hint::dismiss_window_hints(window, cx);
    crate::control_look::update_window_composer_focus(window, None, cx);
    crate::control_look::remove_window_focus_state(window.window_handle(), cx);
    set_shortcut_bindings(cx, default_shortcuts());
    let next = window.replace_root(cx, |window, cx| {
        let mut next = MainWindow::new(cx);
        next.install_window(window, cx);
        next
    });
    drop(old);
    set_window_replacement_pending(cx, false);
    if let Some(message) = snapshot_error(cx) {
        open_error_window(cx, ErrorOrigin::Running, message);
    }
    next.update(cx, |next, cx| {
        next.apply_shell_event(ShellEvent::Snapshot(snapshot), now, cx);
        for (event, event_now) in queued.borrow_mut().drain(..) {
            next.apply_shell_event(event, event_now, cx);
        }
        if next.state.app_ready() && !next.app_shown {
            next.set_app_shown();
        }
        next.refresh_connection_notice(now, cx);
    });
}
