//! Send flow, save-before-send outcomes, early row and send notices.

use raktar_client::{
    ClientError, ClientErrorKind, ConnectionState, FailureReason, MessageDelivery,
    SendMessageInput, SendMessageReply,
};

use crate::app_lifecycle::{
    accept_saved_copy, dismiss_saved_copy, fail_saved_send, has_shell, record_sent_copy,
    save_before_send, start_send_message, take_save_outcomes, thread_text_is_empty,
};
use crate::client_ids::{new_command_id, new_message_id, random_id_source};
use crate::composer_host::SendMessageCall;
use crate::composer_model::{
    TextCheck, delivery_for_projection, projection_message_ids, send_blocker_from_check,
    text_check, trimmed_send_text,
};
use crate::composer_texts;
use crate::local_state::ThreadTextKey;
use crate::main_window::MainWindow;
use crate::model_choice::{ProviderData, provider_available};
use crate::notices::{Notice, NoticeEnd, NoticeKind};
use crate::saved_text::{SaveBeforeSendError, SavedTextEffect, SendSave};
use crate::send_machine::{
    ComposerNoticeSpec, SendAction, SendEnd, SendEvent, SendMachine, SendOutcome, SendRequest,
    SendState,
};
use crate::timeline_rows::EarlyMessage;

const SHELL_UNAVAILABLE_MESSAGE: &str = "the shell worker is not running";
const SEND_ID_NOTICE_ID: &str = "send-id-failed";

impl MainWindow {
    pub fn set_send_call(&mut self, call: std::sync::Arc<dyn SendMessageCall>) {
        self.composer.send_call = Some(call);
    }

    pub fn composer_send_state(&self) -> SendState {
        self.current_thread_key()
            .and_then(|key| self.composer.machines.get(&key))
            .map(|machine| machine.state().clone())
            .unwrap_or(SendState::Idle)
    }

    pub fn composer_machine_count(&self) -> usize {
        self.composer.machines.len()
    }

    pub fn timeline_early_message_id(&self, cx: &gpui::App) -> Option<String> {
        self.timeline
            .read_with(cx, |timeline, _| timeline.early_message_id())
    }

    pub fn apply_send_result(
        &mut self,
        command_id: &str,
        result: Result<SendMessageReply, ClientError>,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(key) = self.machine_key_for_command(command_id) else {
            return;
        };
        let outcome = match result {
            Ok(_) => SendOutcome::Accepted,
            Err(error) => map_send_error(&error),
        };
        let composer_empty = thread_text_is_empty(cx, &key);
        let actions = self.machine_mut(&key).on_event(SendEvent::CommandFinished {
            command_id: command_id.to_string(),
            outcome,
            composer_empty,
        });
        self.apply_send_actions(actions, cx);
    }

    fn machine_key_for_command(&self, command_id: &str) -> Option<ThreadTextKey> {
        self.composer
            .machines
            .iter()
            .find(|(_, machine)| machine.has_command(command_id))
            .map(|(key, _)| key.clone())
    }

    fn machine_mut(&mut self, key: &ThreadTextKey) -> &mut SendMachine {
        self.composer.machines.entry(key.clone()).or_default()
    }

    fn prune_machines(&mut self) {
        let accepted: Vec<ThreadTextKey> = self
            .composer
            .machines
            .iter()
            .filter(|(_, machine)| {
                matches!(
                    machine.state(),
                    SendState::Ended {
                        end: SendEnd::Accepted,
                        ..
                    }
                )
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in accepted {
            if self.composer.early.contains_key(&key) {
                self.composer.accepted_early.insert(key);
            }
        }
        self.composer
            .machines
            .retain(|_, machine| match machine.state() {
                SendState::Idle => false,
                SendState::Ended {
                    end: SendEnd::Accepted | SendEnd::Refused,
                    ..
                } => false,
                SendState::Ended { .. } => machine.waits_for_late(),
                SendState::Saving(_) | SendState::Sent(_) => true,
            });
    }

    pub(crate) fn on_composer_send(&mut self, cx: &mut gpui::Context<Self>) {
        if !matches!(self.view.route(), crate::route_view::Route::Thread { .. }) {
            return;
        }
        let Some(key) = self.current_thread_key() else {
            return;
        };
        let Some(composer) = self.drafts.composer.clone() else {
            return;
        };
        let text = composer.read_with(cx, |composer, cx| composer.text(cx));
        let check = text_check(&text);
        self.composer.text_check = check;
        if check == TextCheck::Empty {
            return;
        }
        if !self.thread_can_send(check, &key) {
            return;
        }
        if self
            .composer
            .machines
            .get(&key)
            .is_some_and(SendMachine::is_sending)
        {
            self.push_notice(
                Notice::timed(
                    composer_texts::SEND_PENDING_NOTICE_ID,
                    NoticeKind::Warning,
                    composer_texts::SEND_PENDING_NOTICE_TEXT,
                ),
                cx,
            );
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
            .machine_mut(&key)
            .on_event(SendEvent::Requested(request));
        self.apply_send_actions(actions, cx);
    }

    fn thread_can_send(&self, check: TextCheck, key: &ThreadTextKey) -> bool {
        let connected = self.state.connection.state == ConnectionState::Connected;
        let chosen_provider = self
            .view
            .catalog()
            .thread(&key.thread_id)
            .map(|row| row.provider.as_str());
        let providers = ProviderData::from_environment(&self.environment);
        let available = provider_available(providers.view(), true, false, chosen_provider);
        send_blocker_from_check(check, connected, available).is_none()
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
        let Some(key) = self.composer.pending_saves.remove(&message_id) else {
            return;
        };
        let composer_empty = thread_text_is_empty(cx, &key);
        let outcome = result.map_err(|error| error.message().to_string());
        let actions = self.machine_mut(&key).on_event(SendEvent::SaveFinished {
            message_id,
            outcome,
            composer_empty,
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
            let Some((key, command_id, outcome)) = self.composer.deferred.pop() else {
                self.prune_machines();
                break;
            };
            let composer_empty = thread_text_is_empty(cx, &key);
            actions = self.machine_mut(&key).on_event(SendEvent::CommandFinished {
                command_id,
                outcome,
                composer_empty,
            });
        }
    }

    fn apply_send_action(&mut self, action: SendAction, cx: &mut gpui::Context<Self>) {
        match action {
            SendAction::SaveBeforeSend { message_id, save } => {
                self.apply_save_before_send(message_id, save, cx);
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
            SendAction::ClearEarlyRow { key } => self.clear_early_row(&key, cx),
            SendAction::PutTextBack {
                key,
                message_id,
                text,
            } => self.put_failed_text_back(&key, &message_id, &text, cx),
            SendAction::ClearSavedCopy { key, message_id } => {
                accept_saved_copy(cx, &key, &message_id);
            }
            SendAction::PushNotice(spec) => self.push_composer_notice(spec, cx),
        }
    }

    fn apply_save_before_send(
        &mut self,
        message_id: String,
        save: SendSave,
        cx: &mut gpui::Context<Self>,
    ) {
        let SendSave::Thread { key, text, .. } = &save else {
            save_before_send(cx, message_id, save);
            return;
        };
        let key = key.clone();
        record_sent_copy(cx, &key, &message_id, text);
        self.composer
            .pending_saves
            .insert(message_id.clone(), key.clone());
        if self.current_thread_key().as_ref() == Some(&key) {
            if let Some(composer) = self.drafts.composer.clone() {
                composer.update(cx, |composer, cx| composer.set_text("", cx));
            }
            self.composer.text_check = TextCheck::Empty;
        }
        save_before_send(cx, message_id, save);
    }

    fn start_send_command(
        &mut self,
        command_id: String,
        request: SendRequest,
        cx: &mut gpui::Context<Self>,
    ) {
        let key = request.key.clone();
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
                key,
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
        let message = EarlyMessage {
            message_id,
            text,
            created_at: None,
        };
        let matches_route = self.current_thread_key().as_ref() == Some(&key);
        self.composer.accepted_early.remove(&key);
        self.composer.early.insert(key, message.clone());
        if matches_route {
            let timeline = self.timeline.clone();
            timeline.update(cx, |timeline, cx| timeline.set_early(Some(message), cx));
        }
    }

    fn clear_early_row(&mut self, key: &ThreadTextKey, cx: &mut gpui::Context<Self>) {
        self.composer.accepted_early.remove(key);
        self.composer.early.remove(key);
        if self.current_thread_key().as_ref() == Some(key) {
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
        if !matches!(
            fail_saved_send(cx, key, message_id),
            Some(SavedTextEffect::PutInComposer { .. })
        ) {
            return;
        }
        if self.current_thread_key().as_ref() == Some(key)
            && let Some(composer) = self.drafts.composer.clone()
        {
            self.composer.text_check = text_check(text);
            composer.update(cx, |composer, cx| composer.restore_text(text, cx));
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
            let _ = fail_saved_send(cx, &copy.key, &copy.message_id);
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
        dismiss_saved_copy(cx, &key, &message_id);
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
        let Some(current_key) = self.current_thread_key() else {
            return;
        };
        let has_early = self.composer.early.contains_key(&current_key);
        let waiting = self
            .composer
            .machines
            .get(&current_key)
            .is_some_and(SendMachine::waits_for_late);
        if !has_early && !waiting {
            return;
        }
        let Some(thread) = self.view.thread() else {
            return;
        };
        let ids = thread
            .content()
            .map(projection_message_ids)
            .unwrap_or_default();
        let accepted = self.composer.accepted_early.remove(&current_key);
        if has_early {
            let remove = accepted
                || self
                    .composer
                    .early
                    .get(&current_key)
                    .is_some_and(|early| ids.contains(&early.message_id));
            if remove {
                self.composer.early.remove(&current_key);
                let timeline = self.timeline.clone();
                timeline.update(cx, |timeline, cx| timeline.set_early(None, cx));
            } else if let Some(early) = self.composer.early.get(&current_key).cloned() {
                let timeline = self.timeline.clone();
                timeline.update(cx, |timeline, cx| timeline.set_early(Some(early), cx));
            }
        }
        let actions = self
            .composer
            .machines
            .get_mut(&current_key)
            .map(|machine| machine.message_seen_actions(&ids))
            .unwrap_or_default();
        if actions.is_empty() {
            self.prune_machines();
        } else {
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
