//! Send flow, save-before-send outcomes, early row and send notices.

use raktar_client::{
    ClientError, ClientErrorKind, ConnectionState, FailureReason, MessageDelivery,
    SendMessageInput, SendMessageReply,
};

use crate::app_lifecycle::{
    has_shell, local_state, record_sent_copy, save_before_send, set_thread_texts,
    start_send_message, take_save_outcomes,
};
use crate::client_ids::{new_command_id, new_message_id, random_id_source};
use crate::composer_host::SendMessageCall;
use crate::composer_model::{
    delivery_for_projection, projection_message_ids, provider_available, thread_send_blocker,
    trimmed_send_text,
};
use crate::composer_texts;
use crate::local_state::ThreadTextKey;
use crate::main_window::MainWindow;
use crate::notices::{Notice, NoticeEnd, NoticeKind};
use crate::saved_text::{SaveBeforeSendError, accept_send_copy, dismiss_send_copy, fail_send};
use crate::send_machine::{
    ComposerNoticeSpec, SendAction, SendEvent, SendOutcome, SendRequest, SendState,
};
use crate::timeline_rows::EarlyMessage;

const SHELL_UNAVAILABLE_MESSAGE: &str = "the shell worker is not running";
const SEND_ID_NOTICE_ID: &str = "send-id-failed";

impl MainWindow {
    pub fn set_send_call(&mut self, call: std::sync::Arc<dyn SendMessageCall>) {
        self.composer.send_call = Some(call);
    }

    pub fn composer_send_state(&self) -> &SendState {
        self.composer.machine.state()
    }

    pub fn apply_send_result(
        &mut self,
        command_id: &str,
        result: Result<SendMessageReply, ClientError>,
        cx: &mut gpui::Context<Self>,
    ) {
        let outcome = match result {
            Ok(_) => SendOutcome::Accepted,
            Err(error) => map_send_error(&error),
        };
        let key = self
            .composer
            .machine
            .current_request()
            .map(|request| request.key.clone());
        let composer_empty = key
            .as_ref()
            .is_none_or(|key| self.thread_text_is_empty(key, cx));
        let actions = self.composer.machine.on_event(SendEvent::CommandFinished {
            command_id: command_id.to_string(),
            outcome,
            composer_empty,
        });
        self.apply_send_actions(actions, cx);
    }

    fn thread_text_is_empty(&self, key: &ThreadTextKey, cx: &gpui::Context<Self>) -> bool {
        local_state(cx).is_none_or(|state| state.thread_texts.unsent_text(key).is_none())
    }

    pub(crate) fn on_composer_send(&mut self, cx: &mut gpui::Context<Self>) {
        if !matches!(self.view.route(), crate::route_view::Route::Thread { .. }) {
            return;
        }
        if matches!(
            self.composer.machine.state(),
            SendState::Saving(_) | SendState::Sent(_)
        ) {
            return;
        }
        let Some(key) = self.current_thread_key() else {
            return;
        };
        let Some(composer) = self.drafts.composer.clone() else {
            return;
        };
        let text = composer.read_with(cx, |composer, cx| composer.text(cx));
        if !self.thread_can_send(&text) {
            return;
        }
        let Some((message_id, command_id)) = self.new_send_ids(cx) else {
            return;
        };
        let request = SendRequest {
            key: key.clone(),
            text: trimmed_send_text(&text),
            delivery: self.current_delivery(&key),
            message_id,
            command_id,
        };
        let actions = self
            .composer
            .machine
            .on_event(SendEvent::Requested(request));
        self.apply_send_actions(actions, cx);
    }

    fn thread_can_send(&self, text: &str) -> bool {
        let connected = self.state.connection.state == ConnectionState::Connected;
        let available = provider_available(&self.environment, true, false);
        thread_send_blocker(text, connected, available).is_none()
    }

    fn current_delivery(&self, key: &ThreadTextKey) -> MessageDelivery {
        let projection = self
            .view
            .thread()
            .filter(|thread| thread.thread_id == key.thread_id)
            .and_then(|thread| thread.content());
        delivery_for_projection(projection)
    }

    fn new_send_ids(&mut self, cx: &mut gpui::Context<Self>) -> Option<(String, String)> {
        let message_id = match new_message_id(random_id_source) {
            Ok(id) => id,
            Err(error) => {
                self.push_send_id_notice(error.message(), cx);
                return None;
            }
        };
        match new_command_id(random_id_source) {
            Ok(command_id) => Some((message_id, command_id)),
            Err(error) => {
                self.push_send_id_notice(error.message(), cx);
                None
            }
        }
    }

    fn push_send_id_notice(&mut self, reason: &str, cx: &mut gpui::Context<Self>) {
        self.push_notice(
            Notice::timed(
                SEND_ID_NOTICE_ID,
                NoticeKind::Error,
                format!("The message was not sent: {reason}"),
            ),
            cx,
        );
    }

    pub(crate) fn on_save_outcome(
        &mut self,
        message_id: String,
        result: Result<(), SaveBeforeSendError>,
        cx: &mut gpui::Context<Self>,
    ) {
        let outcome = result.map_err(|error| error.message().to_string());
        let actions = self.composer.machine.on_event(SendEvent::SaveFinished {
            message_id,
            outcome,
        });
        self.apply_send_actions(actions, cx);
    }

    pub(crate) fn poll_send_saves(&mut self, cx: &mut gpui::Context<Self>) {
        for (message_id, result) in take_save_outcomes(cx) {
            self.on_save_outcome(message_id, result, cx);
        }
    }

    fn apply_send_actions(&mut self, mut actions: Vec<SendAction>, cx: &mut gpui::Context<Self>) {
        loop {
            for action in actions {
                self.apply_send_action(action, cx);
            }
            let Some((command_id, outcome)) = self.composer.deferred.pop() else {
                break;
            };
            let key = self
                .composer
                .machine
                .current_request()
                .map(|request| request.key.clone());
            let composer_empty = key
                .as_ref()
                .is_none_or(|key| self.thread_text_is_empty(key, cx));
            actions = self.composer.machine.on_event(SendEvent::CommandFinished {
                command_id,
                outcome,
                composer_empty,
            });
        }
    }

    fn apply_send_action(&mut self, action: SendAction, cx: &mut gpui::Context<Self>) {
        match action {
            SendAction::SaveBeforeSend { message_id, save } => {
                save_before_send(cx, message_id, save);
            }
            SendAction::SendMessage {
                command_id,
                request,
            } => self.start_send_command(command_id, request, cx),
            SendAction::ShowEarlyRow {
                key,
                message_id,
                text,
            } => self.show_early_row(key, message_id, text, cx),
            SendAction::ClearEarlyRow => self.clear_early_row(cx),
            SendAction::PutTextBack {
                key,
                message_id,
                text,
            } => self.put_failed_text_back(&key, &message_id, &text, cx),
            SendAction::ClearSavedCopy { key, message_id } => {
                self.clear_saved_copy(&key, &message_id, cx);
            }
            SendAction::PushNotice(spec) => self.push_composer_notice(spec, cx),
        }
    }

    fn start_send_command(
        &mut self,
        command_id: String,
        request: SendRequest,
        cx: &mut gpui::Context<Self>,
    ) {
        let input = SendMessageInput {
            thread_id: request.key.thread_id.clone(),
            message_id: request.message_id.clone(),
            text: request.text,
            delivery: request.delivery,
        };
        let started = if has_shell(cx) {
            start_send_message(cx, command_id.clone(), input)
        } else if let Some(call) = self.composer.send_call.clone() {
            call.start_send_message(command_id.clone(), input);
            true
        } else {
            false
        };
        if !started {
            self.composer.deferred.push((
                command_id,
                SendOutcome::ConnectionLost {
                    reason: SHELL_UNAVAILABLE_MESSAGE.to_string(),
                },
            ));
        }
    }

    fn show_early_row(
        &mut self,
        key: ThreadTextKey,
        message_id: String,
        text: String,
        cx: &mut gpui::Context<Self>,
    ) {
        record_sent_copy(cx, &key, &message_id, &text);
        let matches_route = self.current_thread_key().as_ref() == Some(&key);
        if matches_route && let Some(composer) = self.drafts.composer.clone() {
            composer.update(cx, |composer, cx| composer.set_text("", cx));
        }
        let message = EarlyMessage {
            message_id,
            text,
            created_at: None,
        };
        self.composer.early = Some((key.clone(), message.clone()));
        if matches_route {
            let timeline = self.timeline.clone();
            timeline.update(cx, |timeline, cx| timeline.set_early(Some(message), cx));
        }
    }

    fn clear_early_row(&mut self, cx: &mut gpui::Context<Self>) {
        let Some((key, _message)) = self.composer.early.take() else {
            return;
        };
        if self.current_thread_key().as_ref() == Some(&key) {
            let timeline = self.timeline.clone();
            timeline.update(cx, |timeline, cx| timeline.set_early(None, cx));
        }
    }

    fn put_failed_text_back(
        &mut self,
        key: &ThreadTextKey,
        message_id: &str,
        text: &str,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(state) = local_state(cx) else {
            return;
        };
        let (next, _effect) = fail_send(state, key, message_id);
        set_thread_texts(cx, next.thread_texts);
        if self.current_thread_key().as_ref() == Some(key)
            && let Some(composer) = self.drafts.composer.clone()
        {
            composer.update(cx, |composer, cx| composer.set_text(text, cx));
        }
    }

    fn clear_saved_copy(
        &mut self,
        key: &ThreadTextKey,
        message_id: &str,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(state) = local_state(cx) else {
            return;
        };
        let next = accept_send_copy(state.clone(), key, message_id);
        if next != state {
            set_thread_texts(cx, next.thread_texts);
        }
    }

    fn push_composer_notice(&mut self, spec: ComposerNoticeSpec, cx: &mut gpui::Context<Self>) {
        let text = composer_texts::notice_text(&spec);
        let mut notice = match spec.end {
            NoticeEnd::AfterFiveSeconds => Notice::timed(spec.id.clone(), spec.kind, text),
            NoticeEnd::UntilRemoved => Notice::until_removed(spec.id.clone(), spec.kind, text),
        };
        if let Some(copy) = spec.copy.as_ref() {
            notice = notice.with_copy(copy.text.clone());
            if let Some(state) = local_state(cx) {
                let (next, _effect) = fail_send(state, &copy.key, &copy.message_id);
                set_thread_texts(cx, next.thread_texts);
            }
            self.composer
                .notice_copies
                .insert(spec.id.clone(), (copy.key.clone(), copy.message_id.clone()));
        }
        self.push_notice(notice, cx);
    }

    pub(crate) fn on_notice_dismissed(
        &mut self,
        event: &crate::notice_view::NoticeDismissed,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some((key, message_id)) = self.composer.notice_copies.remove(&event.id) else {
            return;
        };
        let Some(state) = local_state(cx) else {
            return;
        };
        let next = dismiss_send_copy(state, &key, &message_id);
        set_thread_texts(cx, next.thread_texts);
    }

    pub(crate) fn handle_send_click(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.on_composer_send(cx);
        if let Some(composer) = self.drafts.composer.clone() {
            let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
            window.focus(&handle, cx);
        }
    }

    pub(crate) fn check_abandoned_messages(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(thread) = self.view.thread() else {
            return;
        };
        let ids = thread
            .content()
            .map(projection_message_ids)
            .unwrap_or_default();
        let actions = self.composer.machine.message_seen_actions(&ids);
        if !actions.is_empty() {
            self.apply_send_actions(actions, cx);
        }
    }
}

fn map_send_error(error: &ClientError) -> SendOutcome {
    if error.reason() == Some(FailureReason::TimeLimit) {
        return SendOutcome::NotConfirmed;
    }
    let message = error.message();
    let reason = if message.trim().is_empty() {
        error.tag().to_string()
    } else {
        message.to_string()
    };
    match error.kind() {
        ClientErrorKind::Transport => SendOutcome::ConnectionLost { reason },
        _ => SendOutcome::Refused { reason },
    }
}
