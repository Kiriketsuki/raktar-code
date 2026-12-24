//! Main window wiring for the queued message list, edit, remove and notices.

use std::sync::Arc;

use gpui::{ClipboardItem, Context, Div, FocusHandle, Window};
use raktar_client::{
    ClientError, ConnectionState, EditQueuedMessageInput, EditQueuedMessageReply,
    RemoveQueuedMessageInput, RemoveQueuedMessageReply, ThreadPhase,
};

use crate::app_lifecycle::{
    has_shell, set_thread_text, start_edit_queued_message, start_remove_queued_message,
};
use crate::approval_card::LOCAL_SESSION_CAN_OPERATE;
use crate::client_ids::{new_command_id, random_id_source};
use crate::composer_model::text_check;
use crate::control_look::{control_focus_handle, record_keyboard_focus_step, window_focus_origin};
use crate::main_window::MainWindow;
use crate::notices::Notice;
use crate::queue_edit_model::{
    QueueEditAction, QueueEditButtonState, QueueEditModel, QueueEditNotice, QueueEditOutcome,
    QueueRemoveOutcome, map_edit_reply_error, map_remove_reply_error,
};
use crate::queue_model::{QueuedMessageRow, RemoveFocusChoice, queued_messages_from_projection};
use crate::queue_view::{TimelineTailUpdate, render_queue_edit_notice};
use crate::route_view::ThreadData;
use crate::theme::Theme;

const SHELL_UNAVAILABLE_MESSAGE: &str = "the shell worker is not running";

/// Test seam for queued message edit and remove commands.
pub trait QueueCall: Send + Sync + 'static {
    fn start_edit_queued_message(&self, command_id: String, input: EditQueuedMessageInput);
    fn start_remove_queued_message(&self, command_id: String, input: RemoveQueuedMessageInput);
}

pub struct QueueHost {
    pub(crate) model: QueueEditModel,
    pub(crate) rows: Vec<QueuedMessageRow>,
    pub(crate) call: Option<Arc<dyn QueueCall>>,
    pub(crate) can_operate: bool,
    pub(crate) pending_focus: Option<RemoveFocusChoice>,
    pub(crate) pending_composer_focus: bool,
    pub(crate) notice_close_focus: FocusHandle,
    pub(crate) notice_copy_focus: FocusHandle,
}

impl QueueHost {
    pub fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            model: QueueEditModel::new(),
            rows: Vec::new(),
            call: None,
            can_operate: LOCAL_SESSION_CAN_OPERATE,
            pending_focus: None,
            pending_composer_focus: false,
            notice_close_focus: control_focus_handle(cx),
            notice_copy_focus: control_focus_handle(cx),
        }
    }
}

impl MainWindow {
    pub fn set_queue_call(&mut self, call: Arc<dyn QueueCall>) {
        self.queue.call = Some(call);
    }

    pub fn set_queue_can_operate(&mut self, can_operate: bool, cx: &mut Context<Self>) {
        self.queue.can_operate = can_operate;
        cx.notify();
    }

    pub fn is_editing_queued_message(&self) -> bool {
        self.current_thread_key()
            .as_ref()
            .is_some_and(|key| self.queue.model.is_editing_thread(key))
    }

    pub fn queued_messages(&self) -> &[QueuedMessageRow] {
        &self.queue.rows
    }

    pub fn queue_edit_notice(&self) -> Option<&QueueEditNotice> {
        let thread_id = self.current_thread_id()?;
        self.queue.model.standing_notice(&thread_id)
    }

    pub fn timeline_shows_queue(&self) -> bool {
        !self.queue.rows.is_empty()
    }

    pub fn start_editing_queued_message(
        &mut self,
        run_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_queue_edit_start(run_id.to_string(), window, cx);
    }

    pub fn submit_queue_edit_for_picture(&mut self, cx: &mut Context<Self>) {
        self.on_queue_edit_submit(cx);
    }

    pub(crate) fn composer_queue_edit_button(&self) -> Option<QueueEditButtonState> {
        let key = self.current_thread_key()?;
        let connected = self.state.connection.state == ConnectionState::Connected;
        self.queue.model.composer_button(
            &key,
            self.composer.text_check,
            connected,
            self.queue.can_operate,
        )
    }

    pub(crate) fn on_queue_edit_text_changed(&mut self, text: &str, cx: &mut Context<Self>) {
        self.queue.model.on_text_changed(text);
        cx.notify();
    }

    pub(crate) fn on_queue_edit_submit(&mut self, cx: &mut Context<Self>) {
        let connected = self.state.connection.state == ConnectionState::Connected;
        let can_operate = self.queue.can_operate;
        let actions = self.queue.model.submit_edit(connected, can_operate, || {
            new_command_id(random_id_source).map_err(|error| error.message().to_string())
        });
        self.apply_queue_actions(actions, cx);
        self.sync_queue_tail_only(cx);
        cx.notify();
    }

    pub(crate) fn handle_queue_edit_start(
        &mut self,
        run_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.current_thread_key() else {
            return;
        };
        let Some(row) = self
            .queue
            .rows
            .iter()
            .find(|row| row.run_id == run_id)
            .cloned()
        else {
            return;
        };
        let current_text = self
            .drafts
            .composer
            .as_ref()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.text(cx)))
            .unwrap_or_default();
        let actions = self.queue.model.start_edit(key, &row, &current_text);
        self.apply_queue_actions(actions, cx);
        self.apply_queue_focus_requests(window, cx);
        self.sync_queue_tail_only(cx);
        cx.notify();
    }

    pub(crate) fn handle_queue_edit_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let actions = self.queue.model.cancel_edit();
        self.apply_queue_actions(actions, cx);
        self.apply_queue_focus_requests(window, cx);
        self.sync_queue_tail_only(cx);
        cx.notify();
    }

    pub(crate) fn handle_queue_remove(
        &mut self,
        run_id: String,
        by_keyboard: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.current_thread_key() else {
            return;
        };
        let connected = self.state.connection.state == ConnectionState::Connected;
        let rows = self.queue.rows.clone();
        let actions =
            self.queue
                .model
                .request_remove(&key, &run_id, &rows, by_keyboard, connected, || {
                    new_command_id(random_id_source).map_err(|error| error.message().to_string())
                });
        self.apply_queue_actions(actions, cx);
        self.sync_queue_tail_only(cx);
        cx.notify();
    }

    pub(crate) fn apply_queue_edit_reply(
        &mut self,
        command_id: String,
        result: Result<EditQueuedMessageReply, ClientError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let connected = self.state.connection.state == ConnectionState::Connected;
        let outcome = match result {
            Ok(_) => QueueEditOutcome::Accepted,
            Err(error) => map_edit_reply_error(&error, connected),
        };
        let actions = self.queue.model.on_edit_reply(&command_id, outcome);
        self.apply_queue_actions(actions, cx);
        self.sync_queue_tail_only(cx);
        cx.notify();
        true
    }

    pub(crate) fn apply_queue_remove_reply(
        &mut self,
        command_id: String,
        result: Result<RemoveQueuedMessageReply, ClientError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let connected = self.state.connection.state == ConnectionState::Connected;
        let outcome = match result {
            Ok(_) => QueueRemoveOutcome::Accepted,
            Err(error) => map_remove_reply_error(&error, connected),
        };
        let actions = self.queue.model.on_remove_reply(&command_id, outcome);
        self.apply_queue_actions(actions, cx);
        self.sync_queue_tail_only(cx);
        cx.notify();
        true
    }

    pub(crate) fn sync_queue_connection(&mut self, cx: &mut Context<Self>) {
        let connected = self.state.connection.state == ConnectionState::Connected;
        let actions = self.queue.model.on_connection_changed(connected);
        self.apply_queue_actions(actions, cx);
        self.sync_queue_tail_only(cx);
    }

    pub(crate) fn sync_queue_for_route_change(&mut self) {
        let key = self.current_thread_key();
        self.queue.model.on_thread_changed(key.as_ref());
        self.queue.pending_focus = None;
        self.queue.pending_composer_focus = false;
        if key.is_none() {
            self.queue.rows.clear();
        }
    }

    pub(crate) fn on_queue_environment_identity_changed(
        &mut self,
        old_identity: &str,
        cx: &mut Context<Self>,
    ) {
        self.queue
            .model
            .on_environment_identity_changed(old_identity);
        self.queue.rows.clear();
        self.queue.pending_focus = None;
        self.queue.pending_composer_focus = false;
        self.sync_queue_tail_only(cx);
    }

    pub(crate) fn sync_queue_and_timeline(
        &mut self,
        data: Option<ThreadData>,
        cx: &mut Context<Self>,
    ) {
        let key = self.current_thread_key();
        let rows = match (&key, data.as_ref()) {
            (Some(key), Some(thread)) if thread.thread_id == key.thread_id => {
                if thread.phase == ThreadPhase::Deleted {
                    self.queue.model.on_thread_deleted(key);
                    Vec::new()
                } else {
                    let next = queued_messages_from_projection(thread.content());
                    let actions = self.queue.model.on_queue_updated(key, &next);
                    self.apply_queue_actions(actions, cx);
                    next
                }
            }
            _ => Vec::new(),
        };
        self.queue.rows = rows;
        self.sync_stop_state_without_tail(cx);
        let tail = self.queue_tail_update(cx);
        self.timeline.update(cx, |timeline, cx| {
            timeline.apply_thread_data_and_tail(data, tail, cx)
        });
    }

    pub(crate) fn sync_queue_tail_only(&mut self, cx: &mut Context<Self>) {
        let tail = self.queue_tail_update(cx);
        self.timeline
            .update(cx, |timeline, cx| timeline.set_queue_tail(tail, cx));
    }

    pub(crate) fn apply_queue_focus_requests(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.queue.pending_composer_focus {
            self.queue.pending_composer_focus = false;
            self.focus_composer_handle(window, cx);
        }
        let Some(choice) = self.queue.pending_focus.take() else {
            return;
        };
        match choice {
            RemoveFocusChoice::QueueRow(run_id) => {
                let handle = self.timeline.update(cx, |timeline, cx| {
                    timeline.queue_row_focus_handle(&run_id, cx)
                });
                if let Some(handle) = handle {
                    window.focus(&handle, cx);
                    record_keyboard_focus_step(window, cx);
                } else {
                    self.focus_composer_handle(window, cx);
                }
            }
            RemoveFocusChoice::Composer => self.focus_composer_handle(window, cx),
        }
    }

    pub(crate) fn queue_edit_notice_element(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let notice = self.queue_edit_notice()?;
        let close_target = cx.weak_entity();
        let copy_target = cx.weak_entity();
        let origin = window_focus_origin(window, cx);
        Some(render_queue_edit_notice(
            theme,
            notice,
            &self.queue.notice_close_focus,
            &self.queue.notice_copy_focus,
            origin,
            move |_window, cx| {
                let _ = close_target.update(cx, |this, cx| this.close_queue_edit_notice(cx));
            },
            move |_window, cx| {
                let _ = copy_target.update(cx, |this, cx| this.copy_queue_edit_notice(cx));
            },
        ))
    }

    pub(crate) fn close_queue_edit_notice(&mut self, cx: &mut Context<Self>) {
        self.queue.model.close_standing_notice();
        cx.notify();
    }

    pub(crate) fn copy_queue_edit_notice(&mut self, cx: &mut Context<Self>) {
        if let Some(notice) = self.queue_edit_notice() {
            cx.write_to_clipboard(ClipboardItem::new_string(notice.text.clone()));
        }
    }

    fn queue_tail_update(&self, cx: &Context<Self>) -> TimelineTailUpdate {
        let key = self.current_thread_key();
        let editing_run_id = key
            .as_ref()
            .and_then(|key| self.queue.model.editing_run_id(key))
            .map(str::to_string);
        let connected = self.state.connection.state == ConnectionState::Connected;
        TimelineTailUpdate {
            rows: self.queue.rows.clone(),
            editing_run_id,
            updating: self.queue.model.is_updating(),
            removing: self.queue.model.removing_ids(),
            connected,
            stop_line: self.stop_line().cloned(),
            emergency_focus: Some(self.stop.emergency_focus.clone()),
            target: cx.weak_entity(),
        }
    }

    fn apply_queue_actions(&mut self, actions: Vec<QueueEditAction>, cx: &mut Context<Self>) {
        for action in actions {
            self.apply_queue_action(action, cx);
        }
    }

    fn apply_queue_action(&mut self, action: QueueEditAction, cx: &mut Context<Self>) {
        match action {
            QueueEditAction::SetComposerText {
                key,
                text,
                persist_unsent,
                focus,
            } => {
                if persist_unsent {
                    set_thread_text(cx, &key, text.clone());
                }
                if self.current_thread_key().as_ref() == Some(&key) {
                    self.composer.text_check = text_check(&text);
                    if let Some(composer) = self.drafts.composer.clone() {
                        composer.update(cx, |composer, cx| composer.set_text(&text, cx));
                    }
                    if focus {
                        self.queue.pending_composer_focus = true;
                    }
                }
            }
            QueueEditAction::SendEdit {
                command_id,
                thread_id,
                run_id,
                text,
            } => self.start_queue_edit_command(
                command_id,
                EditQueuedMessageInput {
                    thread_id,
                    run_id,
                    text,
                },
                cx,
            ),
            QueueEditAction::SendRemove {
                command_id,
                thread_id,
                run_id,
            } => self.start_queue_remove_command(
                command_id,
                RemoveQueuedMessageInput { thread_id, run_id },
                cx,
            ),
            QueueEditAction::PushTimedNotice { id, kind, text } => {
                self.push_notice(Notice::timed(id, kind, text), cx);
            }
            QueueEditAction::MoveFocusAfterRemove(choice) => {
                self.queue.pending_focus = Some(choice);
            }
        }
    }

    fn start_queue_edit_command(
        &mut self,
        command_id: String,
        input: EditQueuedMessageInput,
        cx: &mut Context<Self>,
    ) {
        let started = if has_shell(cx) {
            start_edit_queued_message(cx, command_id.clone(), input)
        } else if let Some(call) = self.queue.call.clone() {
            call.start_edit_queued_message(command_id.clone(), input);
            true
        } else {
            false
        };
        if !started {
            self.apply_queue_edit_reply(
                command_id,
                Err(ClientError::runtime(SHELL_UNAVAILABLE_MESSAGE)),
                cx,
            );
        }
    }

    fn start_queue_remove_command(
        &mut self,
        command_id: String,
        input: RemoveQueuedMessageInput,
        cx: &mut Context<Self>,
    ) {
        let started = if has_shell(cx) {
            start_remove_queued_message(cx, command_id.clone(), input)
        } else if let Some(call) = self.queue.call.clone() {
            call.start_remove_queued_message(command_id.clone(), input);
            true
        } else {
            false
        };
        if !started {
            self.apply_queue_remove_reply(
                command_id,
                Err(ClientError::runtime(SHELL_UNAVAILABLE_MESSAGE)),
                cx,
            );
        }
    }

    fn focus_composer_handle(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(composer) = self.drafts.composer.clone() {
            let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
            window.focus(&handle, cx);
        }
    }
}
