//! Shell event routing for catalog and thread updates on `MainWindow`.

use gpui::Context;

use crate::main_window::MainWindow;
use crate::route_view::CatalogData;
use crate::shell_runner::ShellEvent;
use crate::thread_data::thread_data_fits_identity;

impl MainWindow {
    pub(crate) fn apply_catalog_shell_event(
        &mut self,
        environment_id: Option<String>,
        data: CatalogData,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.event_fits_identity(environment_id.as_deref()) {
            return false;
        }
        self.apply_catalog_data(data, cx);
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
        answer: crate::promoting_draft_recovery::PromotingAnswer,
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
