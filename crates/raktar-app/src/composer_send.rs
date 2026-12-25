//! Send flow, save-before-send outcomes, early row and send notices.

use std::sync::Arc;

use raktar_client::{
    ClientError, ClientErrorKind, FailureReason, MessageDelivery, SendMessageInput,
    SendMessageReply,
};

use crate::app_lifecycle::{
    accept_saved_copy, dismiss_saved_copy, fail_saved_send, has_shell, link_draft_for_save,
    record_sent_copy, save_before_send, start_send_message, take_save_outcomes, with_drafts,
};
use crate::client_ids::{new_command_id, new_message_id, random_id_source};
use crate::composer_host::SendMessageCall;
use crate::composer_model::{
    TextCheck, delivery_for_projection, projection_message_ids, text_check, trimmed_send_text,
};
use crate::composer_texts;
use crate::first_send_host::FirstSendFailure;
use crate::local_state::ThreadTextKey;
use crate::main_window::MainWindow;
use crate::notices::{Notice, NoticeEnd, NoticeKind};
use crate::permission_mode_view::ModeSendDecision;
use crate::route_view::Route;
use crate::saved_text::{SaveBeforeSendError, SavedTextEffect, SendSave};
use crate::send_machine::{
    ComposerNoticeSpec, SendAction, SendEnd, SendEvent, SendMachine, SendOutcome, SendRequest,
    SendState, ThreadSendRequest,
};
use crate::timeline_go_to_start::GoToStartCancelReason;
use crate::timeline_rows::EarlyMessage;

const SHELL_UNAVAILABLE_MESSAGE: &str = "the shell worker is not running";
const SEND_ID_NOTICE_ID: &str = "send-id-failed";

impl MainWindow {
    pub fn set_send_call(&mut self, call: Arc<dyn SendMessageCall>) {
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
        let composer_empty = self.composer_empty_for_key(cx, &key);
        let actions = self.machine_mut(&key).on_event(SendEvent::CommandFinished {
            command_id: command_id.to_string(),
            outcome,
            composer_empty,
        });
        self.apply_send_actions(actions, cx);
    }

    pub(crate) fn machine_key_for_command(&self, command_id: &str) -> Option<ThreadTextKey> {
        self.composer
            .machines
            .iter()
            .find(|(_, machine)| machine.has_command(command_id))
            .map(|(key, _)| key.clone())
    }

    pub(crate) fn machine_mut(&mut self, key: &ThreadTextKey) -> &mut SendMachine {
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
        crate::x11_key_proof_log::record_send_trigger("composer");
        match self.view.route().clone() {
            Route::Thread { .. } => self.on_thread_composer_send(cx),
            Route::Draft { draft_id } => self.on_draft_composer_send(draft_id, cx),
            Route::Home | Route::Unknown => {}
        }
    }

    pub(crate) fn on_thread_composer_send(&mut self, cx: &mut gpui::Context<Self>) {
        if self.is_editing_queued_message() {
            self.on_queue_edit_submit(cx);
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
        if self.is_thread_declining(&key) {
            self.on_decline_second_send(&key, check != TextCheck::Empty, cx);
            return;
        }
        if check == TextCheck::Empty {
            return;
        }
        if self
            .composer
            .machines
            .get(&key)
            .is_some_and(SendMachine::is_sending)
        {
            self.push_pending_send_notice(cx);
            return;
        }
        let Some(view) = self.chooser_view_model(cx) else {
            return;
        };
        if !view.send.enabled {
            return;
        }
        self.timeline.update(cx, |timeline, _| {
            timeline.cancel_go_to_start(GoToStartCancelReason::MessageSent);
        });
        let needs_mode = self.thread_needs_mode_command(&key.thread_id);
        self.begin_thread_decline_send(&key, &text, needs_mode, cx);
        self.sync_chooser_popup(cx);
        if needs_mode && self.is_thread_waiting_mode(&key) {
            self.start_mode_after_decline_start(&key.thread_id, cx);
        }
    }

    fn start_mode_after_decline_start(&mut self, thread_id: &str, cx: &mut gpui::Context<Self>) {
        match self.begin_thread_mode_send(thread_id, cx) {
            ModeSendDecision::StartModeCommand(command) => {
                self.start_mode_command(command, cx);
                self.sync_chooser_popup(cx);
                self.sync_queue_tail_only(cx);
            }
            ModeSendDecision::SendMessage => {
                self.on_mode_command_succeeded_for_send(thread_id, cx);
            }
            ModeSendDecision::DoNothing => {
                self.on_mode_command_aborted_for_send(thread_id, cx);
            }
        }
    }

    pub(crate) fn start_thread_send(
        &mut self,
        key: &ThreadTextKey,
        text: &str,
        cx: &mut gpui::Context<Self>,
    ) {
        self.timeline.update(cx, |timeline, _| {
            timeline.cancel_go_to_start(GoToStartCancelReason::MessageSent);
        });
        let Some((message_id, command_id)) = self.new_send_ids(cx) else {
            return;
        };
        let request = SendRequest::Thread(ThreadSendRequest {
            key: key.clone(),
            text: trimmed_send_text(text),
            delivery: self.current_delivery(key),
            message_id,
            command_id,
        });
        let actions = self
            .machine_mut(key)
            .on_event(SendEvent::Requested(request));
        self.apply_send_actions(actions, cx);
        self.sync_chooser_popup(cx);
    }

    pub(crate) fn push_pending_send_notice(&mut self, cx: &mut gpui::Context<Self>) {
        self.push_notice(
            Notice::timed(
                composer_texts::SEND_PENDING_NOTICE_ID,
                NoticeKind::Warning,
                composer_texts::SEND_PENDING_NOTICE_TEXT,
            ),
            cx,
        );
    }

    fn current_delivery(&self, key: &ThreadTextKey) -> MessageDelivery {
        let projection = self
            .view
            .thread()
            .filter(|thread| thread.thread_id == key.thread_id)
            .and_then(|thread| thread.content());
        delivery_for_projection(projection)
    }

    pub(crate) fn new_send_ids(
        &mut self,
        cx: &mut gpui::Context<Self>,
    ) -> Option<(String, String)> {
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

    pub(crate) fn push_send_id_notice(&mut self, reason: &str, cx: &mut gpui::Context<Self>) {
        self.push_notice(send_id_failed_notice(reason), cx);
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
        let composer_empty = self.composer_empty_for_key(cx, &key);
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

    pub(crate) fn apply_send_actions(
        &mut self,
        mut actions: Vec<SendAction>,
        cx: &mut gpui::Context<Self>,
    ) {
        loop {
            for action in actions {
                self.apply_send_action(action, cx);
            }
            let Some((key, command_id, outcome)) = self.composer.deferred.pop() else {
                self.prune_machines();
                self.sync_queue_tail_only(cx);
                break;
            };
            let composer_empty = self.composer_empty_for_key(cx, &key);
            actions = self.machine_mut(&key).on_event(SendEvent::CommandFinished {
                command_id,
                outcome,
                composer_empty,
            });
        }
    }

    fn apply_send_action(&mut self, action: SendAction, cx: &mut gpui::Context<Self>) {
        match action {
            SendAction::CreateThread { .. }
            | SendAction::FirstSendAccepted { .. }
            | SendAction::FirstSendRetry { .. }
            | SendAction::FirstSendFailed { .. } => self.apply_first_send_action(action, cx),
            action => self.apply_thread_send_action(action, cx),
        }
    }

    fn apply_thread_send_action(&mut self, action: SendAction, cx: &mut gpui::Context<Self>) {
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
            SendAction::CreateThread { .. }
            | SendAction::FirstSendAccepted { .. }
            | SendAction::FirstSendRetry { .. }
            | SendAction::FirstSendFailed { .. } => {}
        }
    }

    fn apply_first_send_action(&mut self, action: SendAction, cx: &mut gpui::Context<Self>) {
        match action {
            SendAction::CreateThread {
                command_id,
                request,
            } => self.start_create_thread_command(command_id, request, cx),
            SendAction::FirstSendAccepted { key, .. } => {
                self.composer.accepted_early.insert(key);
            }
            SendAction::FirstSendRetry { request } => {
                let command_id = request.command_id.clone();
                self.start_create_thread_command(command_id, request, cx);
            }
            SendAction::FirstSendFailed {
                draft_id,
                key,
                message_id,
                text,
                composer_empty,
                cause,
            } => self.apply_first_send_failed(
                FirstSendFailure {
                    draft_id: &draft_id,
                    key: &key,
                    message_id: &message_id,
                    text: &text,
                    composer_empty,
                    cause,
                },
                cx,
            ),
            _ => {}
        }
    }

    fn apply_save_before_send(
        &mut self,
        message_id: String,
        save: SendSave,
        cx: &mut gpui::Context<Self>,
    ) {
        match &save {
            SendSave::Thread { key, text, .. } => {
                self.prepare_thread_send_save(&message_id, key, text, cx);
            }
            SendSave::Draft {
                draft_id,
                target,
                message_id: first_message_id,
            } => {
                self.prepare_draft_send_save(&message_id, draft_id, target, first_message_id, cx);
            }
        }
        save_before_send(cx, message_id, save);
        cx.notify();
    }

    fn prepare_thread_send_save(
        &mut self,
        message_id: &str,
        key: &ThreadTextKey,
        text: &str,
        cx: &mut gpui::Context<Self>,
    ) {
        self.prune_discard_undo_for_send(
            crate::sidebar_discard_model::DiscardTarget::Thread { key: key.clone() },
            cx,
        );
        record_sent_copy(cx, key, message_id, text);
        self.composer
            .pending_saves
            .insert(message_id.to_string(), key.clone());
        if self.current_thread_key().as_ref() == Some(key)
            && !self.queue.model.is_editing_thread(key)
        {
            if let Some(composer) = self.drafts.composer.clone() {
                composer.update(cx, |composer, cx| composer.set_text("", cx));
            }
            self.composer.text_check = TextCheck::Empty;
        }
    }

    fn prepare_draft_send_save(
        &mut self,
        message_id: &str,
        draft_id: &str,
        target: &crate::local_state::PromotionTarget,
        first_message_id: &str,
        cx: &mut gpui::Context<Self>,
    ) {
        let key = ThreadTextKey::new(target.environment_id.clone(), target.thread_id.clone());
        self.prune_discard_undo_for_send(
            crate::sidebar_discard_model::DiscardTarget::Draft {
                environment_id: target.environment_id.clone(),
                draft_id: draft_id.to_string(),
            },
            cx,
        );
        link_draft_for_save(cx, draft_id, target.clone(), first_message_id);
        self.sync_chooser_popup(cx);
        self.composer
            .pending_saves
            .insert(message_id.to_string(), key);
        if matches!(
            self.view.route(),
            Route::Draft { draft_id: current } if current.as_str() == draft_id
        ) {
            if let Some(composer) = self.drafts.composer.clone() {
                composer.update(cx, |composer, cx| composer.set_text("", cx));
            }
            self.drafts.text_check = TextCheck::Empty;
        }
    }

    fn start_send_command(
        &mut self,
        command_id: String,
        request: SendRequest,
        cx: &mut gpui::Context<Self>,
    ) {
        let SendRequest::Thread(thread) = request else {
            return;
        };
        let key = thread.key.clone();
        let input = SendMessageInput {
            thread_id: thread.key.thread_id.clone(),
            message_id: thread.message_id.clone(),
            text: thread.text,
            delivery: thread.delivery,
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

    fn route_bound_to_key(&self, key: &ThreadTextKey, cx: &gpui::App) -> bool {
        if self.current_thread_key().as_ref() == Some(key) {
            return true;
        }
        let Route::Draft { draft_id } = self.view.route() else {
            return false;
        };
        with_drafts(cx, |drafts| {
            drafts
                .get(draft_id)
                .and_then(|draft| draft.promotion_target.as_ref())
                .is_some_and(|target| {
                    target.environment_id == key.environment_id && target.thread_id == key.thread_id
                })
        })
        .unwrap_or(false)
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
        let matches_route = self.route_bound_to_key(&key, cx);
        self.composer.accepted_early.remove(&key);
        self.composer.early.insert(key, message.clone());
        if matches_route {
            let timeline = self.timeline.clone();
            timeline.update(cx, |timeline, cx| timeline.set_early(Some(message), cx));
        }
    }

    pub(crate) fn clear_early_row(&mut self, key: &ThreadTextKey, cx: &mut gpui::Context<Self>) {
        self.composer.early.remove(key);
        self.composer.accepted_early.remove(key);
        if self.route_bound_to_key(key, cx) {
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
            && !self.queue.model.is_editing_thread(key)
            && let Some(composer) = self.drafts.composer.clone()
        {
            self.composer.text_check = text_check(text);
            composer.update(cx, |composer, cx| composer.restore_text(text, cx));
        }
    }

    fn push_composer_notice(&mut self, spec: ComposerNoticeSpec, cx: &mut gpui::Context<Self>) {
        let notice = composer_notice_from_spec(&spec);
        if let Some(copy) = spec.copy.as_ref() {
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
        self.on_settings_reset_notice_dismissed(&event.id, cx);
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
        crate::x11_key_proof_log::record_send_trigger("send_button");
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
        if has_early {
            let seen = self
                .composer
                .early
                .get(&current_key)
                .is_some_and(|early| ids.contains(&early.message_id));
            if seen {
                self.composer.early.remove(&current_key);
                self.composer.accepted_early.remove(&current_key);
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
        self.complete_promoting_drafts_for_current_thread(cx);
    }
}

pub(crate) fn send_id_failed_notice(reason: &str) -> Notice {
    Notice::timed(
        SEND_ID_NOTICE_ID,
        NoticeKind::Error,
        format!("The message was not sent: {reason}"),
    )
    .with_reason(reason)
}

pub(crate) fn composer_notice_from_spec(spec: &ComposerNoticeSpec) -> Notice {
    let text = composer_texts::notice_text(spec);
    let mut notice = match spec.end {
        NoticeEnd::AfterFiveSeconds => Notice::timed(spec.id.clone(), spec.kind, text),
        NoticeEnd::UntilRemoved => Notice::until_removed(spec.id.clone(), spec.kind, text),
    };
    if let Some(copy) = spec.copy.as_ref() {
        notice = notice.with_copy(copy.text.clone());
    } else if let Some(reason) = notice_cause_reason(&spec.cause) {
        notice = notice.with_reason(reason);
    }
    notice
}

pub(crate) fn notice_cause_reason(cause: &crate::send_machine::NoticeCause) -> Option<&str> {
    use crate::send_machine::NoticeCause;
    match cause {
        NoticeCause::SaveFailed { reason }
        | NoticeCause::SendRefused { reason }
        | NoticeCause::ConnectionLost { reason } => Some(reason.as_str()),
        NoticeCause::NotConfirmed => None,
    }
}

pub(crate) fn map_send_error(error: &ClientError) -> SendOutcome {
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
